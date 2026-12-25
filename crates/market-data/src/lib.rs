//! Canonical market data events, Kraken Spot WebSocket v2 parser and resilient
//! async recorder, and clearly labeled offline synthetic fixtures.

pub mod client;
pub mod events;
pub mod fixtures;
pub mod kraken_v2;

pub use client::{KrakenRecorder, KrakenRecorderConfig, RecordStats, RecorderError};
pub use events::{
    ConnectionState, EventPayload, EventSource, MarketEvent, TradeData, TradeOrderType, TradeSide,
};
pub use fixtures::{SyntheticFixtureConfig, generate_synthetic_btcusd_events};
pub use kraken_v2::{KrakenMessage, KrakenParseError, parse_kraken_v2_message};
