use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use crate::AppState;

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub username: String,
    pub groups: Vec<String>,
}

/// Authentik forward-auth + explicit dev bypass.
///
/// Forward-auth trusts headers only from configured proxies and/or when the
/// reverse-proxy shared secret matches the env-supplied value. Missing or
/// ambiguous identity fails closed.
pub async fn require_auth(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut request: Request,
    next: Next,
) -> Response {
    let config = state.config();
    let user = match config.auth.mode {
        media_sorterr_core::config::AuthMode::Dev => AuthUser {
            username: "local-dev".into(),
            groups: vec!["dev".into()],
        },
        media_sorterr_core::config::AuthMode::ForwardAuth => {
            match forward_auth_user(&state, peer, &request) {
                Ok(user) => user,
                Err(err) => return unauthorized(err),
            }
        }
        media_sorterr_core::config::AuthMode::Oidc => {
            return unauthorized(
                "auth.mode=oidc is not implemented; use forward_auth behind Authentik",
            );
        }
    };
    request.extensions_mut().insert(user);
    next.run(request).await
}

fn forward_auth_user(
    state: &AppState,
    peer: SocketAddr,
    request: &Request,
) -> Result<AuthUser, &'static str> {
    let config = state.config();
    let cfg = &config.auth.forward_auth;
    if !cfg.trusted_proxies.is_empty()
        && !cfg
            .trusted_proxies
            .iter()
            .any(|entry| ip_matches(entry, peer.ip()))
    {
        return Err("request did not come from a trusted reverse proxy");
    }

    if !cfg.shared_secret_header.trim().is_empty() {
        let expected = std::env::var(&cfg.shared_secret_env).unwrap_or_default();
        if expected.is_empty() {
            return Err("forward-auth shared secret is not configured");
        }
        let presented = request
            .headers()
            .get(&cfg.shared_secret_header)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if !constant_time_eq(presented.as_bytes(), expected.as_bytes()) {
            return Err("forward-auth shared secret mismatch");
        }
    } else if cfg.trusted_proxies.is_empty() {
        return Err("forward-auth has neither a shared secret nor trusted_proxies");
    }

    let username = request
        .headers()
        .get(&cfg.user_header)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("missing authenticated user header")?
        .to_string();
    let groups: Vec<String> = request
        .headers()
        .get(&cfg.groups_header)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if !cfg.allowed_groups.is_empty()
        && !groups.iter().any(|group| {
            cfg.allowed_groups
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(group))
        })
    {
        return Err("authenticated user is not in an allowed group");
    }
    Ok(AuthUser { username, groups })
}

fn unauthorized(message: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Authentik")],
        Json(json!({"error": {"message": message}})),
    )
        .into_response()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn ip_matches(entry: &str, ip: IpAddr) -> bool {
    let entry = entry.trim();
    if let Ok(exact) = entry.parse::<IpAddr>() {
        return exact == ip;
    }
    let Some((network, prefix)) = entry.split_once('/') else {
        return false;
    };
    let Ok(network) = network.parse::<IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    match (network, ip) {
        (IpAddr::V4(net), IpAddr::V4(addr)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(net) & mask) == (u32::from(addr) & mask)
        }
        (IpAddr::V6(net), IpAddr::V6(addr)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(net) & mask) == (u128::from(addr) & mask)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_compare() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secret2"));
    }

    #[test]
    fn cidr_matching() {
        assert!(ip_matches("10.0.0.0/8", "10.1.2.3".parse().unwrap()));
        assert!(!ip_matches("10.0.0.0/8", "11.1.2.3".parse().unwrap()));
        assert!(ip_matches("192.168.1.5", "192.168.1.5".parse().unwrap()));
        assert!(ip_matches("::1/128", "::1".parse().unwrap()));
    }
}
