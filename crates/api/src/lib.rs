//! Read-only research service metadata.

use serde::{Deserialize, Serialize};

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
            milestone: "milestone-10",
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
