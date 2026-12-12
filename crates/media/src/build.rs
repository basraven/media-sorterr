use std::sync::Arc;

use anyhow::Result;
use media_sorterr_core::config::Config;
use media_sorterr_core::planner::Engine;
use media_sorterr_core::traits::Geocoder;

use crate::geocode::{NominatimGeocoder, NoopGeocoder};
use crate::inference::backend_from_config;
use crate::probe::CompositeProbe;

/// Wire configuration into the pure-Rust default engine. Optional FFmpeg/ONNX
/// adapters can replace these pieces without changing the planner/executor.
pub fn build_engine(config: Config) -> Result<Engine> {
    let probe = Arc::new(CompositeProbe::new());
    let inference = backend_from_config(&config.inference)?;
    let geocoder: Arc<dyn Geocoder> = if config.geocoding.enabled {
        NominatimGeocoder::new(
            &config.geocoding,
            config.paths.state_dir.join("geocode-cache.json"),
        )?
    } else {
        Arc::new(NoopGeocoder)
    };
    Engine::new(config, probe, inference, geocoder)
}
