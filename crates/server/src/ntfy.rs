use std::time::Duration;

use anyhow::{Context, Result};
use media_sorterr_core::config::NtfyConfig;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION};

/// Best-effort ntfy client. Failures are logged by callers and never block the
/// analysis or transfer pipeline.
pub struct NtfyClient {
    enabled: bool,
    url: String,
    priority: String,
    token: Option<String>,
    client: reqwest::Client,
}

impl NtfyClient {
    pub fn new(config: &NtfyConfig) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .context("build ntfy HTTP client")?;
        let token = std::env::var(&config.token_env)
            .ok()
            .filter(|s| !s.is_empty());
        Ok(Self {
            enabled: config.enabled,
            url: format!(
                "{}/{}",
                config.server.trim_end_matches('/'),
                config.topic.trim_matches('/')
            ),
            priority: config.priority.clone(),
            token,
            client,
        })
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub async fn notify(
        &self,
        title: &str,
        message: &str,
        priority: &str,
        tags: &[&str],
    ) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let mut headers = HeaderMap::new();
        headers.insert(
            "Title",
            HeaderValue::from_str(&ascii_header(title)).context("ntfy title header")?,
        );
        headers.insert(
            "Priority",
            HeaderValue::from_str(priority).unwrap_or_else(|_| HeaderValue::from_static("default")),
        );
        if !tags.is_empty() {
            headers.insert(
                "Tags",
                HeaderValue::from_str(&tags.join(","))
                    .unwrap_or_else(|_| HeaderValue::from_static("media")),
            );
        }
        if let Some(token) = &self.token {
            headers.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {token}")).context("ntfy auth header")?,
            );
        }
        let response = self
            .client
            .post(&self.url)
            .headers(headers)
            .body(message.to_string())
            .send()
            .await
            .context("ntfy request")?;
        if !response.status().is_success() {
            anyhow::bail!(
                "ntfy returned {}: {}",
                response.status(),
                response.text().await.unwrap_or_default()
            );
        }
        Ok(())
    }

    pub async fn approval_required(
        &self,
        batch_id: &str,
        items: usize,
        low_confidence: usize,
        link: Option<&str>,
    ) -> Result<()> {
        let mut message = format!(
            "Batch {batch_id} is ready for review: {items} item(s), {low_confidence} low-confidence cluster(s)."
        );
        if let Some(link) = link {
            message.push_str(&format!("\n{link}"));
        }
        self.notify(
            "media-sorterr: approval needed",
            &message,
            &self.priority,
            &["warning", "media-sorterr"],
        )
        .await
    }

    pub async fn job_complete(&self, kind: &str, message: &str, link: Option<&str>) -> Result<()> {
        let mut body = message.to_string();
        if let Some(link) = link {
            body.push_str(&format!("\n{link}"));
        }
        self.notify(
            &format!("media-sorterr: {kind} complete"),
            &body,
            &self.priority,
            &["white_check_mark", "media-sorterr"],
        )
        .await
    }

    pub async fn job_failed(&self, kind: &str, error: &str) -> Result<()> {
        self.notify(
            &format!("media-sorterr: {kind} failed"),
            error,
            "high",
            &["rotating_light", "media-sorterr"],
        )
        .await
    }
}

fn ascii_header(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '?'
            }
        })
        .take(120)
        .collect()
}
