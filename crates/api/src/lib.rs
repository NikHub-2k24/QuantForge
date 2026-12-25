//! HTTP API crate for QuantForge (Axum service planned for Milestone 2+).
//!
//! Milestone 1 focuses strictly on the core market data recorder, validated
//! order book, deterministic replay engine, execution simulator, and backtester.

use serde::{Deserialize, Serialize};

/// Static health/version descriptor to be exposed by the Axum API in Milestone 2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiStatus {
    pub service: &'static str,
    pub version: &'static str,
    pub milestone: &'static str,
    pub trading_enabled: bool,
}

impl Default for ApiStatus {
    fn default() -> Self {
        Self {
            service: "quantforge-api",
            version: env!("CARGO_PKG_VERSION"),
            milestone: "milestone-1-scaffold",
            trading_enabled: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_status_disables_live_trading() {
        let status = ApiStatus::default();
        assert!(!status.trading_enabled);
        assert_eq!(status.service, "quantforge-api");
    }
}
