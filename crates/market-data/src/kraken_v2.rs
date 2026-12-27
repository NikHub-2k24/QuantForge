//! Strict parser for Kraken Spot WebSocket v2 JSON messages.
//!
//! Uses `serde_json::value::RawValue` for `price` and `qty` so JSON numbers are
//! parsed directly into exact `rust_decimal::Decimal` values without passing
//! through IEEE-754 `f64`, preserving trailing zeros required by Kraken's CRC32
//! book checksum.

use crate::events::{TradeData, TradeOrderType, TradeSide};
use chrono::{DateTime, Utc};
use quantforge_orderbook::PriceLevel;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::value::RawValue;

use thiserror::Error;

/// Official Kraken Spot public WebSocket v2 endpoint.
pub const KRAKEN_WS_V2_URL: &str = "wss://ws.kraken.com/v2";

/// Errors raised while decoding Kraken WS v2 frames.
#[derive(Debug, Error)]
pub enum KrakenParseError {
    #[error("invalid JSON frame: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid decimal number '{raw}': {reason}")]
    InvalidDecimal { raw: String, reason: String },
    #[error("invalid RFC3339 timestamp '{0}': {1}")]
    InvalidTimestamp(String, String),
    #[error("unknown side '{0}'")]
    UnknownSide(String),
    #[error("unknown order type '{0}'")]
    UnknownOrderType(String),
    #[error("unsupported book message type '{0}'")]
    UnknownBookType(String),
    #[error("unsupported trade message type '{0}'")]
    UnknownTradeType(String),
    #[error("invalid market data: {0}")]
    InvalidData(&'static str),
    #[error("missing field '{0}'")]
    MissingField(&'static str),
}

/// Decoded Kraken Spot WebSocket v2 message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KrakenMessage {
    Heartbeat,
    Status {
        system: String,
        version: Option<String>,
        api_version: Option<String>,
    },
    SubscribeAck {
        channel: Option<String>,
        symbol: Option<String>,
        depth: Option<usize>,
        success: bool,
        error: Option<String>,
        req_id: Option<u64>,
    },
    UnsubscribeAck {
        channel: Option<String>,
        symbol: Option<String>,
        success: bool,
        error: Option<String>,
        req_id: Option<u64>,
    },
    BookSnapshot {
        symbol: String,
        bids: Vec<PriceLevel>,
        asks: Vec<PriceLevel>,
        checksum: Option<u32>,
        exchange_ts_ns: Option<i64>,
    },
    BookUpdate {
        symbol: String,
        bids: Vec<PriceLevel>,
        asks: Vec<PriceLevel>,
        checksum: Option<u32>,
        exchange_ts_ns: Option<i64>,
    },
    Trades {
        is_snapshot: bool,
        symbol: String,
        trades: Vec<(TradeData, Option<i64>)>,
    },
    /// Other valid JSON frames (e.g., pong, unrelated channels) preserved for diagnostics.
    Ignored(String),
}

#[derive(Deserialize)]
struct Envelope<'a> {
    channel: Option<String>,
    #[serde(rename = "type")]
    msg_type: Option<String>,
    method: Option<String>,
    success: Option<bool>,
    error: Option<String>,
    req_id: Option<u64>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    #[serde(borrow)]
    data: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct RawSubResult {
    channel: Option<String>,
    symbol: Option<String>,
    depth: Option<usize>,
}

#[derive(Deserialize)]
struct RawStatusItem {
    system: String,
    version: Option<String>,
    api_version: Option<String>,
}

#[derive(Deserialize)]
struct RawBookItem<'a> {
    symbol: String,
    #[serde(borrow, default)]
    bids: Vec<RawLevel<'a>>,
    #[serde(borrow, default)]
    asks: Vec<RawLevel<'a>>,
    checksum: u32,
    timestamp: Option<String>,
}

#[derive(Deserialize)]
struct RawLevel<'a> {
    #[serde(borrow)]
    price: &'a RawValue,
    #[serde(borrow)]
    qty: &'a RawValue,
}

#[derive(Deserialize)]
struct RawTradeItem<'a> {
    symbol: String,
    side: String,
    #[serde(borrow)]
    price: &'a RawValue,
    #[serde(borrow)]
    qty: &'a RawValue,
    ord_type: String,
    trade_id: u64,
    timestamp: Option<String>,
}

/// Parses a single JSON text frame from Kraken Spot WebSocket v2 without float loss.
pub fn parse_kraken_v2_message(raw_json: &str) -> Result<KrakenMessage, KrakenParseError> {
    let env: Envelope<'_> = serde_json::from_str(raw_json)?;

    if let Some(method) = env.method.as_deref() {
        let sub_res = match env.result {
            Some(raw) => Some(serde_json::from_str::<RawSubResult>(raw.get())?),
            None => None,
        };
        let channel = sub_res.as_ref().and_then(|r| r.channel.clone());
        let symbol = sub_res.as_ref().and_then(|r| r.symbol.clone());
        let depth = sub_res.as_ref().and_then(|r| r.depth);
        let success = env.success.unwrap_or(false);
        return match method {
            "subscribe" => Ok(KrakenMessage::SubscribeAck {
                channel,
                symbol,
                depth,
                success,
                error: env.error,
                req_id: env.req_id,
            }),
            "unsubscribe" => Ok(KrakenMessage::UnsubscribeAck {
                channel,
                symbol,
                success,
                error: env.error,
                req_id: env.req_id,
            }),
            other => Ok(KrakenMessage::Ignored(format!("method:{other}"))),
        };
    }

    match env.channel.as_deref() {
        Some("heartbeat") => Ok(KrakenMessage::Heartbeat),
        Some("status") => {
            let data = env.data.ok_or(KrakenParseError::MissingField("data"))?;
            let items: Vec<RawStatusItem> = serde_json::from_str(data.get())?;
            let first = items
                .into_iter()
                .next()
                .ok_or(KrakenParseError::MissingField("data[0]"))?;
            Ok(KrakenMessage::Status {
                system: first.system,
                version: first.version,
                api_version: first.api_version,
            })
        }
        Some("book") => {
            let msg_type = env
                .msg_type
                .as_deref()
                .ok_or(KrakenParseError::MissingField("type"))?;
            let data = env.data.ok_or(KrakenParseError::MissingField("data"))?;
            let items: Vec<RawBookItem<'_>> = serde_json::from_str(data.get())?;
            if items.len() != 1 {
                return Err(KrakenParseError::InvalidData("expected one book"));
            }
            let item = items
                .into_iter()
                .next()
                .ok_or(KrakenParseError::MissingField("data[0]"))?;

            let mut bids = Vec::with_capacity(item.bids.len());
            for lvl in item.bids {
                bids.push(PriceLevel::new(
                    parse_exact_decimal(lvl.price)?,
                    parse_exact_decimal(lvl.qty)?,
                ));
            }
            let mut asks = Vec::with_capacity(item.asks.len());
            for lvl in item.asks {
                asks.push(PriceLevel::new(
                    parse_exact_decimal(lvl.price)?,
                    parse_exact_decimal(lvl.qty)?,
                ));
            }
            let exchange_ts_ns = match item.timestamp {
                Some(ts) => Some(parse_rfc3339_ns(&ts)?),
                None => None,
            };
            match msg_type {
                "snapshot" => Ok(KrakenMessage::BookSnapshot {
                    symbol: item.symbol,
                    bids,
                    asks,
                    checksum: Some(item.checksum),
                    exchange_ts_ns,
                }),
                "update" => Ok(KrakenMessage::BookUpdate {
                    symbol: item.symbol,
                    bids,
                    asks,
                    checksum: Some(item.checksum),
                    exchange_ts_ns,
                }),
                other => Err(KrakenParseError::UnknownBookType(other.to_string())),
            }
        }
        Some("trade") => {
            let msg_type = env
                .msg_type
                .as_deref()
                .ok_or(KrakenParseError::MissingField("type"))?;
            let is_snapshot = match msg_type {
                "snapshot" => true,
                "update" => false,
                other => return Err(KrakenParseError::UnknownTradeType(other.to_string())),
            };
            let data = env.data.ok_or(KrakenParseError::MissingField("data"))?;
            let items: Vec<RawTradeItem<'_>> = serde_json::from_str(data.get())?;
            let symbol = items.first().map(|t| t.symbol.clone()).unwrap_or_default();
            let mut trades = Vec::with_capacity(items.len());
            for t in items {
                if t.symbol != symbol {
                    return Err(KrakenParseError::InvalidData("mixed trade symbols"));
                }
                let price = parse_exact_decimal(t.price)?;
                let qty = parse_exact_decimal(t.qty)?;
                if price <= Decimal::ZERO || qty <= Decimal::ZERO {
                    return Err(KrakenParseError::InvalidData("nonpositive trade"));
                }
                let side = match t.side.as_str() {
                    "buy" => TradeSide::Buy,
                    "sell" => TradeSide::Sell,
                    other => return Err(KrakenParseError::UnknownSide(other.to_string())),
                };
                let ord_type = match t.ord_type.as_str() {
                    "limit" => TradeOrderType::Limit,
                    "market" => TradeOrderType::Market,
                    other => return Err(KrakenParseError::UnknownOrderType(other.to_string())),
                };
                let ts_ns = match t.timestamp {
                    Some(ts) => Some(parse_rfc3339_ns(&ts)?),
                    None => None,
                };
                trades.push((
                    TradeData {
                        trade_id: t.trade_id,
                        side,
                        price,
                        qty,
                        ord_type,
                    },
                    ts_ns,
                ));
            }
            Ok(KrakenMessage::Trades {
                is_snapshot,
                symbol,
                trades,
            })
        }
        Some(other) => Ok(KrakenMessage::Ignored(format!("channel:{other}"))),
        None => Ok(KrakenMessage::Ignored("unknown".to_string())),
    }
}

/// Parses a raw JSON number token directly into an exact `Decimal`, keeping trailing zeros.
pub fn parse_exact_decimal(raw: &RawValue) -> Result<Decimal, KrakenParseError> {
    let text = raw.get().trim();
    // Accept raw JSON numbers (preferred on WS v2) and avoid silently accepting booleans/null.
    let unquoted = text
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(text);

    if unquoted.is_empty() {
        return Err(KrakenParseError::InvalidDecimal {
            raw: text.to_string(),
            reason: "empty token".to_string(),
        });
    }

    if let Some((base, _)) = unquoted.split_once(['e', 'E']) {
        // from_scientific uses a rounding parser for the mantissa.
        Decimal::from_str_exact(base).map_err(|e| KrakenParseError::InvalidDecimal {
            raw: text.to_string(),
            reason: e.to_string(),
        })?;
        Decimal::from_scientific(unquoted).map_err(|e| KrakenParseError::InvalidDecimal {
            raw: text.to_string(),
            reason: e.to_string(),
        })
    } else {
        Decimal::from_str_exact(unquoted).map_err(|e| KrakenParseError::InvalidDecimal {
            raw: text.to_string(),
            reason: e.to_string(),
        })
    }
}

/// Parses an RFC3339 UTC timestamp string into Unix nanoseconds.
pub fn parse_rfc3339_ns(ts: &str) -> Result<i64, KrakenParseError> {
    let dt: DateTime<Utc> = DateTime::parse_from_rfc3339(ts)
        .map_err(|e| KrakenParseError::InvalidTimestamp(ts.to_string(), e.to_string()))?
        .with_timezone(&Utc);
    dt.timestamp_nanos_opt().ok_or_else(|| {
        KrakenParseError::InvalidTimestamp(ts.to_string(), "timestamp out of i64 ns range".into())
    })
}

/// Builds the official Kraken WS v2 `book` subscribe request JSON.
pub fn book_subscribe_json(symbol: &str, depth: usize, req_id: u64) -> String {
    serde_json::json!({
        "method": "subscribe",
        "params": {
            "channel": "book",
            "symbol": [symbol],
            "depth": depth,
            "snapshot": true
        },
        "req_id": req_id
    })
    .to_string()
}

/// Builds the official Kraken WS v2 `book` unsubscribe request JSON (used on checksum mismatch).
pub fn book_unsubscribe_json(symbol: &str, depth: usize, req_id: u64) -> String {
    serde_json::json!({
        "method": "unsubscribe",
        "params": {
            "channel": "book",
            "symbol": [symbol],
            "depth": depth
        },
        "req_id": req_id
    })
    .to_string()
}

/// Builds the official Kraken WS v2 `trade` subscribe request JSON.
pub fn trade_subscribe_json(symbol: &str, snapshot: bool, req_id: u64) -> String {
    serde_json::json!({
        "method": "subscribe",
        "params": {
            "channel": "trade",
            "symbol": [symbol],
            "snapshot": snapshot
        },
        "req_id": req_id
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use quantforge_orderbook::OrderBook;

    /// Verifies exact wire-scale JSON parsing + CRC32 checksum validation on Kraken's
    /// official documentation snapshot example (including trailing zeros like `0.10000000`).
    #[test]
    fn parses_official_snapshot_and_preserves_trailing_zeros_for_checksum() {
        let frame = r#"{
            "channel": "book",
            "type": "snapshot",
            "data": [{
                "symbol": "BTC/USD",
                "bids": [
                    {"price": 45283.5, "qty": 0.10000000},
                    {"price": 45283.4, "qty": 1.54582015},
                    {"price": 45282.1, "qty": 0.10000000},
                    {"price": 45281.0, "qty": 0.10000000},
                    {"price": 45280.3, "qty": 1.54592586},
                    {"price": 45279.0, "qty": 0.07990000},
                    {"price": 45277.6, "qty": 0.03310103},
                    {"price": 45277.5, "qty": 0.30000000},
                    {"price": 45277.3, "qty": 1.54602737},
                    {"price": 45276.6, "qty": 0.15445238}
                ],
                "asks": [
                    {"price": 45285.2, "qty": 0.00100000},
                    {"price": 45286.4, "qty": 1.54571953},
                    {"price": 45286.6, "qty": 1.54571109},
                    {"price": 45289.6, "qty": 1.54560911},
                    {"price": 45290.2, "qty": 0.15890660},
                    {"price": 45291.8, "qty": 1.54553491},
                    {"price": 45294.7, "qty": 0.04454749},
                    {"price": 45296.1, "qty": 0.35380000},
                    {"price": 45297.5, "qty": 0.09945542},
                    {"price": 45299.5, "qty": 0.18772827}
                ],
                "checksum": 3310070434
            }]
        }"#;

        let msg = parse_kraken_v2_message(frame).unwrap();
        let KrakenMessage::BookSnapshot {
            symbol,
            bids,
            asks,
            checksum,
            exchange_ts_ns,
        } = msg
        else {
            panic!("expected BookSnapshot");
        };
        assert_eq!(symbol, "BTC/USD");
        assert_eq!(exchange_ts_ns, None);
        assert_eq!(bids[0].qty.scale(), 8);
        assert_eq!(bids[0].qty.to_string(), "0.10000000");

        let mut book = OrderBook::new("BTC/USD", 10).unwrap();
        book.apply_snapshot(&bids, &asks, checksum, None).unwrap();
        assert_eq!(book.last_checksum(), Some(3310070434));
    }

    #[test]
    fn parses_trade_update_with_exact_decimal_and_timestamp() {
        let frame = r#"{
            "channel": "trade",
            "type": "update",
            "data": [{
                "symbol": "BTC/USD",
                "side": "sell",
                "price": 94123.5,
                "qty": 0.02500000,
                "ord_type": "market",
                "trade_id": 4665906,
                "timestamp": "2026-12-25T13:45:00.123456Z"
            }]
        }"#;
        let msg = parse_kraken_v2_message(frame).unwrap();
        let KrakenMessage::Trades {
            is_snapshot,
            symbol,
            trades,
        } = msg
        else {
            panic!("expected Trades");
        };
        assert!(!is_snapshot);
        assert_eq!(symbol, "BTC/USD");
        assert_eq!(trades.len(), 1);
        let (trade, ts) = &trades[0];
        assert_eq!(trade.trade_id, 4665906);
        assert_eq!(trade.side, TradeSide::Sell);
        assert_eq!(trade.ord_type, TradeOrderType::Market);
        assert_eq!(trade.qty.to_string(), "0.02500000");
        assert!(ts.is_some());
    }

    #[test]
    fn parses_heartbeat_status_and_subscribe_ack() {
        assert_eq!(
            parse_kraken_v2_message(r#"{"channel":"heartbeat"}"#).unwrap(),
            KrakenMessage::Heartbeat
        );
        let ack = parse_kraken_v2_message(
            r#"{"method":"subscribe","result":{"channel":"book","depth":10,"snapshot":true,"symbol":"BTC/USD"},"success":true,"req_id":1}"#,
        )
        .unwrap();
        assert!(matches!(
            ack,
            KrakenMessage::SubscribeAck {
                success: true,
                depth: Some(10),
                req_id: Some(1),
                ..
            }
        ));
    }
    #[test]
    fn rejects_unverified_books_and_precision_loss() {
        assert!(
            parse_kraken_v2_message(
                r#"{"channel":"book","type":"update","data":[{"symbol":"BTC/USD"}]}"#
            )
            .is_err()
        );
        let raw: &RawValue = serde_json::from_str("0.12345678901234567890123456789").unwrap();
        assert!(parse_exact_decimal(raw).is_err());
    }
}
