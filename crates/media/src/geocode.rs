use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use media_sorterr_core::config::GeocodingConfig;
use media_sorterr_core::store::atomic_write_json;
use media_sorterr_core::traits::Geocoder;
use media_sorterr_core::types::{GeoPoint, Place};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

#[derive(Debug, Default, Clone)]
pub struct NoopGeocoder;

#[async_trait]
impl Geocoder for NoopGeocoder {
    fn name(&self) -> &'static str {
        "noop"
    }

    async fn reverse(&self, _point: &GeoPoint) -> Result<Option<Place>> {
        Ok(None)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct GeocodeCache {
    schema_version: u32,
    entries: BTreeMap<String, CachedPlace>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedPlace {
    place: Place,
    fetched_at: DateTime<Utc>,
}

pub struct NominatimGeocoder {
    endpoint: String,
    user_agent: String,
    client: reqwest::Client,
    cache_path: PathBuf,
    cache: Mutex<GeocodeCache>,
    ttl_days: u64,
    min_interval: Duration,
    last_request: Mutex<Option<Instant>>,
}

impl NominatimGeocoder {
    pub fn new(config: &GeocodingConfig, cache_path: PathBuf) -> Result<Arc<Self>> {
        let cache = match std::fs::read(&cache_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                tracing::warn!(path = %cache_path.display(), error = %err, "ignoring corrupt geocode cache");
                GeocodeCache::default()
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => GeocodeCache::default(),
            Err(err) => {
                tracing::warn!(path = %cache_path.display(), error = %err, "cannot read geocode cache");
                GeocodeCache::default()
            }
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(&config.user_agent)
            .build()
            .context("build nominatim HTTP client")?;
        Ok(Arc::new(Self {
            endpoint: config.endpoint.clone(),
            user_agent: config.user_agent.clone(),
            client,
            cache_path,
            cache: Mutex::new(cache),
            ttl_days: config.cache_ttl_days,
            min_interval: Duration::from_millis(config.min_interval_ms),
            last_request: Mutex::new(None),
        }))
    }

    fn cache_key(point: &GeoPoint) -> String {
        format!("{:.4},{:.4}", point.lat, point.lon)
    }

    async fn cached(&self, key: &str) -> Option<Place> {
        let cache = self.cache.lock().await;
        let entry = cache.entries.get(key)?;
        let age_days = (Utc::now() - entry.fetched_at).num_days();
        if self.ttl_days > 0 && age_days > self.ttl_days as i64 {
            return None;
        }
        Some(entry.place.clone())
    }

    async fn rate_limit(&self) {
        let wait = {
            let last = self.last_request.lock().await;
            last.as_ref()
                .map(|instant| self.min_interval.saturating_sub(instant.elapsed()))
        };
        if let Some(wait) = wait {
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        *self.last_request.lock().await = Some(Instant::now());
    }
}

#[async_trait]
impl Geocoder for NominatimGeocoder {
    fn name(&self) -> &'static str {
        "nominatim"
    }

    async fn reverse(&self, point: &GeoPoint) -> Result<Option<Place>> {
        if !point.is_valid() {
            return Ok(None);
        }
        let key = Self::cache_key(point);
        if let Some(place) = self.cached(&key).await {
            return Ok(Some(place));
        }
        self.rate_limit().await;
        let response = self
            .client
            .get(&self.endpoint)
            .query(&[
                ("format", "jsonv2"),
                ("lat", &format!("{:.6}", point.lat)),
                ("lon", &format!("{:.6}", point.lon)),
                ("zoom", "18"),
                ("addressdetails", "1"),
                ("extratags", "1"),
            ])
            .header(reqwest::header::USER_AGENT, &self.user_agent)
            .send()
            .await
            .context("nominatim request")?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            bail!("nominatim rate limit hit; reduce geocoding frequency");
        }
        if !status.is_success() {
            bail!("nominatim returned {status}: {body}");
        }
        let parsed: NominatimResponse =
            serde_json::from_str(&body).context("parse nominatim response")?;
        let Some(place) = parsed.into_place() else {
            return Ok(None);
        };
        {
            let mut cache = self.cache.lock().await;
            if cache.schema_version == 0 {
                cache.schema_version = 1;
            }
            cache.entries.insert(
                key,
                CachedPlace {
                    place: place.clone(),
                    fetched_at: Utc::now(),
                },
            );
            if let Err(err) = atomic_write_json(&self.cache_path, &*cache) {
                tracing::warn!(path = %self.cache_path.display(), error = %err, "save geocode cache");
            }
        }
        Ok(Some(place))
    }
}

#[derive(Debug, Deserialize)]
struct NominatimResponse {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    address: Option<NominatimAddress>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default, rename = "type")]
    feature_type: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct NominatimResponseMeta {
    #[serde(default)]
    addresstype: Option<String>,
}

#[derive(Debug, Deserialize)]
struct NominatimAddress {
    #[serde(default)]
    city: Option<String>,
    #[serde(default)]
    town: Option<String>,
    #[serde(default)]
    village: Option<String>,
    #[serde(default)]
    municipality: Option<String>,
    #[serde(default)]
    county: Option<String>,
    #[serde(default)]
    country: Option<String>,
    #[serde(default)]
    neighbourhood: Option<String>,
    #[serde(default)]
    suburb: Option<String>,
    #[serde(default)]
    hamlet: Option<String>,
    #[serde(default)]
    city_district: Option<String>,
    #[serde(default)]
    road: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    country_code: Option<String>,
}

impl NominatimResponse {
    fn into_place(self) -> Option<Place> {
        let feature = self.name.and_then(|name| {
            let name = name.trim().to_string();
            (!name.is_empty()).then_some(name)
        });
        let mut place = Place {
            display_name: self.display_name,
            provider: Some("nominatim".into()),
            category: self.category,
            feature_type: self.feature_type,
            feature,
            ..Default::default()
        };
        if let Some(address) = self.address {
            place.city = address
                .city
                .or(address.town)
                .or(address.village)
                .or(address.municipality)
                .or(address.county);
            place.neighbourhood = address
                .neighbourhood
                .or(address.suburb)
                .or(address.hamlet)
                .or(address.city_district);
            place.road = address.road;
            place.state = address.state;
            place.country_code = address.country_code;
            place.country = address.country;
        }
        if place.city.is_none() && place.country.is_none() && place.display_name.is_none() {
            return None;
        }
        Some(place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nominatim_place() {
        let json = r#"{
            "display_name": "Lausanne, District de Lausanne, Vaud, Switzerland",
            "address": {"city": "Lausanne", "country": "Switzerland"}
        }"#;
        let parsed: NominatimResponse = serde_json::from_str(json).unwrap();
        let place = parsed.into_place().unwrap();
        assert_eq!(place.city.as_deref(), Some("Lausanne"));
        assert_eq!(place.country.as_deref(), Some("Switzerland"));
        assert_eq!(place.provider.as_deref(), Some("nominatim"));
    }

    #[test]
    fn parses_feature_category_and_neighbourhood() {
        let json = r#"{
            "display_name": "Vondelpark, Amsterdam, Nederland",
            "category": "leisure",
            "type": "park",
            "name": "Vondelpark",
            "address": {
                "city": "Amsterdam",
                "suburb": "Oud-West",
                "country": "Nederland",
                "country_code": "nl"
            }
        }"#;
        let parsed: NominatimResponse = serde_json::from_str(json).unwrap();
        let place = parsed.into_place().unwrap();
        assert_eq!(place.city.as_deref(), Some("Amsterdam"));
        assert_eq!(place.neighbourhood.as_deref(), Some("Oud-West"));
        assert_eq!(place.category.as_deref(), Some("leisure"));
        assert_eq!(place.feature_type.as_deref(), Some("park"));
        assert_eq!(place.feature.as_deref(), Some("Vondelpark"));
        assert_eq!(place.country_code.as_deref(), Some("nl"));
    }

    #[test]
    fn cache_key_is_rounded() {
        let p = GeoPoint {
            lat: 46.519661,
            lon: 6.632273,
            altitude_m: None,
        };
        assert_eq!(NominatimGeocoder::cache_key(&p), "46.5197,6.6323");
    }
}
