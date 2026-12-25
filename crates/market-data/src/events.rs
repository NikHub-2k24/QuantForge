//! Canonical event schema distinguishing observed exchange data from synthetic fixtures.

use quantforge_orderbook::PriceLevel;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Origin of a recorded or replayed market event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSource {
    /// Observed live from Kraken Spot public WebSocket v2 (`wss://ws.kraken.com/v2`).
    KrakenSpotWsV2,
    /// Generated locally by the offline seeded fixture generator (NOT real market data).
    SyntheticFixture,
}

impl EventSource {
    pub fn is_synthetic(self) -> bool {
        matches!(self, Self::SyntheticFixture)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::KrakenSpotWsV2 => "OBSERVED: Kraken Spot WS v2",
            Self::SyntheticFixture => "SYNTHETIC: Offline fixture (NOT real market data)",
        }
    }
}

/// Taker side of an observed trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TradeSide {
    Buy,
    Sell,
}

/// Taker order type reported on Kraken's `trade` channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TradeOrderType {
    Limit,
    Market,
}

/// Executed market trade event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeData {
    pub trade_id: u64,
    pub side: TradeSide,
    pub price: Decimal,
    pub qty: Decimal,
    pub ord_type: TradeOrderType,
}

/// Connection lifecycle state emitted into the event log for faithful replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Connected,
    Disconnected,
    Reconnecting,
    ResubscribingBook,
}

/// Typed payload of a canonical [`MarketEvent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventPayload {
    BookSnapshot {
        depth: usize,
        bids: Vec<PriceLevel>,
        asks: Vec<PriceLevel>,
        checksum: Option<u32>,
    },
    BookUpdate {
        bids: Vec<PriceLevel>,
        asks: Vec<PriceLevel>,
        checksum: Option<u32>,
    },
    Trade(TradeData),
    /// Emitted when the recorder detects a CRC32 mismatch, crossed book, or gap
    /// and discards local book state to await a fresh snapshot.
    BookInvalidated {
        reason: String,
    },
    ConnectionStatus {
        state: ConnectionState,
        detail: String,
    },
    SystemStatus {
        system: String,
        version: Option<String>,
        api_version: Option<String>,
    },
}

/// Single ordered market event with both exchange and local receipt timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketEvent {
    /// Strictly monotonically increasing sequence assigned by the recorder/fixture.
    pub seq: u64,
    /// Provenance (observed live feed vs. synthetic offline fixture).
    pub source: EventSource,
    /// Instrument symbol, e.g. `"BTC/USD"`.
    pub symbol: String,
    /// Exchange event timestamp in UTC Unix nanoseconds, if provided by the message.
    pub exchange_ts_ns: Option<i64>,
    /// Local wall-clock receipt timestamp in UTC Unix nanoseconds.
    pub local_receipt_ts_ns: i64,
    /// Event payload.
    pub payload: EventPayload,
}

impl MarketEvent {
    /// Primary timestamp used for simulation time progression (prefers exchange timestamp
    /// when available, otherwise falls back to local receipt timestamp).
    pub fn sim_timestamp_ns(&self) -> i64 {
        self.exchange_ts_ns.unwrap_or(self.local_receipt_ts_ns)
    }

    /// Returns `true` if this event originates from synthetic fixture generation.
    pub fn is_synthetic(&self) -> bool {
        self.source.is_synthetic()
    }
}
