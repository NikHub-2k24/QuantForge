//! Exact-decimal Level 2 order book with Kraken Spot WebSocket v2 CRC32 validation.
//!
//! Safety guarantee: whenever a snapshot or incremental update violates any price,
//! quantity, crossing, or CRC32 checksum invariant, the book transitions into
//! [`BookStatus::Corrupted`] and read accessors return `None` until a fresh
//! authoritative snapshot resets it.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use thiserror::Error;

/// Valid Kraken Spot WebSocket v2 subscription depths for the `book` channel.
pub const KRAKEN_VALID_DEPTHS: [usize; 5] = [10, 25, 100, 500, 1000];

/// Number of top levels per side included in Kraken's CRC32 checksum.
pub const KRAKEN_CHECKSUM_DEPTH: usize = 10;

/// Single price level with exact wire-scale decimals preserved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceLevel {
    pub price: Decimal,
    pub qty: Decimal,
}

impl PriceLevel {
    pub fn new(price: Decimal, qty: Decimal) -> Self {
        Self { price, qty }
    }
}

/// Book side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Bid,
    Ask,
}

/// Explicit synchronization state of the local order book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BookStatus {
    /// No valid snapshot has been applied yet (or the book was reset after disconnect).
    Uninitialized,
    /// Snapshot and all subsequent incremental updates passed validation.
    Synchronized,
    /// An invariant or checksum failed. Book must NOT be used until replaced by a snapshot.
    Corrupted(String),
}

/// Errors returned when applying invalid snapshots or updates to an [`OrderBook`].
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum OrderBookError {
    #[error("invalid book depth {0}; must be > 0")]
    InvalidDepth(usize),
    #[error("order book is not synchronized; awaiting snapshot")]
    NotSynchronized,
    #[error("order book is corrupted: {0}")]
    Corrupted(String),
    #[error("negative price {price} on {side:?}")]
    NegativePrice { side: Side, price: Decimal },
    #[error("negative quantity {qty} at price {price} on {side:?}")]
    NegativeQty {
        side: Side,
        price: Decimal,
        qty: Decimal,
    },
    #[error("zero quantity {price} in snapshot on {side:?}")]
    ZeroQtyInSnapshot { side: Side, price: Decimal },
    #[error("crossed order book: best_bid={best_bid} >= best_ask={best_ask}")]
    CrossedBook {
        best_bid: Decimal,
        best_ask: Decimal,
    },
    #[error("Kraken CRC32 checksum mismatch: expected {expected}, computed {computed}")]
    ChecksumMismatch { expected: u32, computed: u32 },
}

/// Validated Level 2 order book storing bids and asks using exact `Decimal` keys.
#[derive(Debug, Clone)]
pub struct OrderBook {
    symbol: String,
    depth: usize,
    status: BookStatus,
    bids: BTreeMap<Decimal, PriceLevel>,
    asks: BTreeMap<Decimal, PriceLevel>,
    last_checksum: Option<u32>,
    last_timestamp_ns: Option<i64>,
    snapshot_count: u64,
    update_count: u64,
    checksum_failures: u64,
    checksum_buf: String,
}

impl OrderBook {
    /// Creates an empty, uninitialized order book for `symbol` capped at `depth` levels per side.
    pub fn new(symbol: impl Into<String>, depth: usize) -> Result<Self, OrderBookError> {
        if depth == 0 {
            return Err(OrderBookError::InvalidDepth(depth));
        }
        Ok(Self {
            symbol: symbol.into(),
            depth,
            status: BookStatus::Uninitialized,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            last_checksum: None,
            last_timestamp_ns: None,
            snapshot_count: 0,
            update_count: 0,
            checksum_failures: 0,
            checksum_buf: String::with_capacity(512),
        })
    }

    /// Returns `true` if `depth` is accepted by Kraken Spot WebSocket v2 `book`.
    pub fn is_valid_kraken_depth(depth: usize) -> bool {
        KRAKEN_VALID_DEPTHS.contains(&depth)
    }

    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    pub fn depth(&self) -> usize {
        self.depth
    }

    pub fn status(&self) -> &BookStatus {
        &self.status
    }

    pub fn is_synchronized(&self) -> bool {
        matches!(self.status, BookStatus::Synchronized)
    }

    pub fn last_checksum(&self) -> Option<u32> {
        self.last_checksum
    }

    pub fn last_timestamp_ns(&self) -> Option<i64> {
        self.last_timestamp_ns
    }

    pub fn snapshot_count(&self) -> u64 {
        self.snapshot_count
    }

    pub fn update_count(&self) -> u64 {
        self.update_count
    }

    pub fn checksum_failures(&self) -> u64 {
        self.checksum_failures
    }

    /// Discards all levels and transitions back to [`BookStatus::Uninitialized`].
    /// Call on WebSocket disconnect or before requesting a fresh snapshot.
    pub fn reset(&mut self) {
        self.bids.clear();
        self.asks.clear();
        self.last_checksum = None;
        self.last_timestamp_ns = None;
        self.status = BookStatus::Uninitialized;
    }

    /// Explicitly marks the order book corrupted and clears visible depth.
    pub fn mark_corrupted(&mut self, reason: impl Into<String>) {
        self.bids.clear();
        self.asks.clear();
        self.last_checksum = None;
        self.status = BookStatus::Corrupted(reason.into());
    }

    /// Replaces book contents with an authoritative snapshot and validates invariants.
    pub fn apply_snapshot(
        &mut self,
        bids: &[PriceLevel],
        asks: &[PriceLevel],
        expected_checksum: Option<u32>,
        timestamp_ns: Option<i64>,
    ) -> Result<(), OrderBookError> {
        let mut next_bids = BTreeMap::new();
        let mut next_asks = BTreeMap::new();

        for level in bids {
            if level.price.is_sign_negative() {
                let err = OrderBookError::NegativePrice {
                    side: Side::Bid,
                    price: level.price,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            if level.qty.is_sign_negative() {
                let err = OrderBookError::NegativeQty {
                    side: Side::Bid,
                    price: level.price,
                    qty: level.qty,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            if level.qty.is_zero() {
                let err = OrderBookError::ZeroQtyInSnapshot {
                    side: Side::Bid,
                    price: level.price,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            next_bids.insert(level.price, level.clone());
        }

        for level in asks {
            if level.price.is_sign_negative() {
                let err = OrderBookError::NegativePrice {
                    side: Side::Ask,
                    price: level.price,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            if level.qty.is_sign_negative() {
                let err = OrderBookError::NegativeQty {
                    side: Side::Ask,
                    price: level.price,
                    qty: level.qty,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            if level.qty.is_zero() {
                let err = OrderBookError::ZeroQtyInSnapshot {
                    side: Side::Ask,
                    price: level.price,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            next_asks.insert(level.price, level.clone());
        }

        truncate_bids(&mut next_bids, self.depth);
        truncate_asks(&mut next_asks, self.depth);

        self.bids = next_bids;
        self.asks = next_asks;
        self.last_timestamp_ns = timestamp_ns;

        if let Err(err) = self.validate_not_crossed() {
            self.mark_corrupted(err.to_string());
            return Err(err);
        }

        let computed = self.compute_kraken_crc32();
        if let Some(expected) = expected_checksum
            && computed != expected
        {
            self.checksum_failures += 1;
            let err = OrderBookError::ChecksumMismatch { expected, computed };
            self.mark_corrupted(err.to_string());
            return Err(err);
        }

        self.last_checksum = Some(computed);
        self.snapshot_count += 1;
        self.status = BookStatus::Synchronized;
        Ok(())
    }

    /// Applies an incremental batch of bid/ask updates in sequence, truncates to
    /// configured depth, verifies non-crossing, and validates the Kraken CRC32 checksum.
    pub fn apply_update(
        &mut self,
        bids: &[PriceLevel],
        asks: &[PriceLevel],
        expected_checksum: Option<u32>,
        timestamp_ns: Option<i64>,
    ) -> Result<(), OrderBookError> {
        match &self.status {
            BookStatus::Uninitialized => return Err(OrderBookError::NotSynchronized),
            BookStatus::Corrupted(reason) => return Err(OrderBookError::Corrupted(reason.clone())),
            BookStatus::Synchronized => {}
        }

        for level in bids {
            if level.price.is_sign_negative() {
                let err = OrderBookError::NegativePrice {
                    side: Side::Bid,
                    price: level.price,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            if level.qty.is_sign_negative() {
                let err = OrderBookError::NegativeQty {
                    side: Side::Bid,
                    price: level.price,
                    qty: level.qty,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            if level.qty.is_zero() {
                self.bids.remove(&level.price);
            } else {
                // Value stores PriceLevel with the latest wire scale for checksum formatting.
                self.bids.insert(level.price, level.clone());
            }
        }

        for level in asks {
            if level.price.is_sign_negative() {
                let err = OrderBookError::NegativePrice {
                    side: Side::Ask,
                    price: level.price,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            if level.qty.is_sign_negative() {
                let err = OrderBookError::NegativeQty {
                    side: Side::Ask,
                    price: level.price,
                    qty: level.qty,
                };
                self.mark_corrupted(err.to_string());
                return Err(err);
            }
            if level.qty.is_zero() {
                self.asks.remove(&level.price);
            } else {
                self.asks.insert(level.price, level.clone());
            }
        }

        // Kraken does not emit qty=0 for levels evicted past the subscribed depth.
        truncate_bids(&mut self.bids, self.depth);
        truncate_asks(&mut self.asks, self.depth);

        if let Err(err) = self.validate_not_crossed() {
            self.mark_corrupted(err.to_string());
            return Err(err);
        }

        let computed = self.compute_kraken_crc32();
        if let Some(expected) = expected_checksum
            && computed != expected
        {
            self.checksum_failures += 1;
            let err = OrderBookError::ChecksumMismatch { expected, computed };
            self.mark_corrupted(err.to_string());
            return Err(err);
        }

        self.last_checksum = Some(computed);
        self.last_timestamp_ns = timestamp_ns;
        self.update_count += 1;
        Ok(())
    }

    fn validate_not_crossed(&self) -> Result<(), OrderBookError> {
        if let (Some((best_bid, _)), Some((best_ask, _))) =
            (self.bids.last_key_value(), self.asks.first_key_value())
            && best_bid >= best_ask
        {
            return Err(OrderBookError::CrossedBook {
                best_bid: *best_bid,
                best_ask: *best_ask,
            });
        }
        Ok(())
    }

    /// Computes Kraken Spot WebSocket v2 CRC32 checksum over the top 10 asks
    /// (lowest → highest) followed by the top 10 bids (highest → lowest).
    ///
    /// Uses each `Decimal`'s exact preserved scale with no exponent, removing `.`
    /// and stripping leading zeros, matching Kraken's official guide.
    pub fn compute_kraken_crc32(&mut self) -> u32 {
        self.checksum_buf.clear();
        for level in self.asks.values().take(KRAKEN_CHECKSUM_DEPTH) {
            push_kraken_checksum_digits(&mut self.checksum_buf, level.price);
            push_kraken_checksum_digits(&mut self.checksum_buf, level.qty);
        }
        for level in self.bids.values().rev().take(KRAKEN_CHECKSUM_DEPTH) {
            push_kraken_checksum_digits(&mut self.checksum_buf, level.price);
            push_kraken_checksum_digits(&mut self.checksum_buf, level.qty);
        }
        crc32fast::hash(self.checksum_buf.as_bytes())
    }

    /// Computes Kraken CRC32 checksum without mutating the internal scratch buffer.
    pub fn preview_kraken_crc32(&self) -> u32 {
        let mut buf = String::with_capacity(512);
        for level in self.asks.values().take(KRAKEN_CHECKSUM_DEPTH) {
            push_kraken_checksum_digits(&mut buf, level.price);
            push_kraken_checksum_digits(&mut buf, level.qty);
        }
        for level in self.bids.values().rev().take(KRAKEN_CHECKSUM_DEPTH) {
            push_kraken_checksum_digits(&mut buf, level.price);
            push_kraken_checksum_digits(&mut buf, level.qty);
        }
        crc32fast::hash(buf.as_bytes())
    }

    /// Returns the best bid level if synchronized and non-empty.
    pub fn best_bid(&self) -> Option<&PriceLevel> {
        if !self.is_synchronized() {
            return None;
        }
        self.bids.last_key_value().map(|(_, lvl)| lvl)
    }

    /// Returns the best ask level if synchronized and non-empty.
    pub fn best_ask(&self) -> Option<&PriceLevel> {
        if !self.is_synchronized() {
            return None;
        }
        self.asks.first_key_value().map(|(_, lvl)| lvl)
    }

    /// Returns mid-price `(best_bid + best_ask) / 2` if synchronized and two-sided.
    pub fn mid_price(&self) -> Option<Decimal> {
        let bid = self.best_bid()?.price;
        let ask = self.best_ask()?.price;
        Some((bid + ask) / Decimal::TWO)
    }

    /// Returns spread `best_ask - best_bid` if synchronized and two-sided.
    pub fn spread(&self) -> Option<Decimal> {
        let bid = self.best_bid()?.price;
        let ask = self.best_ask()?.price;
        Some(ask - bid)
    }

    /// Returns up to `n` bid levels ordered highest price → lowest price.
    pub fn top_bids(&self, n: usize) -> Vec<PriceLevel> {
        if !self.is_synchronized() {
            return Vec::new();
        }
        self.bids.values().rev().take(n).cloned().collect()
    }

    /// Returns up to `n` ask levels ordered lowest price → highest price.
    pub fn top_asks(&self, n: usize) -> Vec<PriceLevel> {
        if !self.is_synchronized() {
            return Vec::new();
        }
        self.asks.values().take(n).cloned().collect()
    }

    /// Returns visible quantity at an exact price level on `side`, or `None` if unsynchronized.
    pub fn qty_at(&self, side: Side, price: Decimal) -> Option<Decimal> {
        if !self.is_synchronized() {
            return None;
        }
        let map = match side {
            Side::Bid => &self.bids,
            Side::Ask => &self.asks,
        };
        Some(map.get(&price).map(|l| l.qty).unwrap_or(Decimal::ZERO))
    }

    /// Number of stored bid levels (always `<= depth` when synchronized).
    pub fn bid_len(&self) -> usize {
        self.bids.len()
    }

    /// Number of stored ask levels (always `<= depth` when synchronized).
    pub fn ask_len(&self) -> usize {
        self.asks.len()
    }

    /// Checks structural invariants (used in tests and audits).
    pub fn check_invariants(&self) -> Result<(), OrderBookError> {
        if self.bids.len() > self.depth || self.asks.len() > self.depth {
            return Err(OrderBookError::Corrupted(format!(
                "depth exceeded: bids={} asks={} limit={}",
                self.bids.len(),
                self.asks.len(),
                self.depth
            )));
        }
        for (k, v) in &self.bids {
            if *k <= Decimal::ZERO && k.is_sign_negative() {
                return Err(OrderBookError::NegativePrice {
                    side: Side::Bid,
                    price: *k,
                });
            }
            if v.qty <= Decimal::ZERO {
                return Err(OrderBookError::Corrupted(format!(
                    "non-positive bid qty {} at {}",
                    v.qty, k
                )));
            }
        }
        for (k, v) in &self.asks {
            if k.is_sign_negative() {
                return Err(OrderBookError::NegativePrice {
                    side: Side::Ask,
                    price: *k,
                });
            }
            if v.qty <= Decimal::ZERO {
                return Err(OrderBookError::Corrupted(format!(
                    "non-positive ask qty {} at {}",
                    v.qty, k
                )));
            }
        }
        self.validate_not_crossed()
    }
}

/// Formats a non-negative `Decimal` using Kraken WS v2 checksum rules:
/// keep trailing zeros (fixed decimal representation, no exponent), remove `.`,
/// and strip leading `0` characters.
pub fn push_kraken_checksum_digits(out: &mut String, value: Decimal) {
    let mut tmp = String::with_capacity(32);
    let _ = write!(&mut tmp, "{value}");
    let mut started = false;
    for ch in tmp.chars() {
        if ch == '.' {
            continue;
        }
        if !started && ch == '0' {
            continue;
        }
        started = true;
        out.push(ch);
    }
}

/// Convenience helper for standalone Kraken checksum digit formatting.
pub fn kraken_checksum_digits(value: Decimal) -> String {
    let mut out = String::with_capacity(32);
    push_kraken_checksum_digits(&mut out, value);
    out
}

/// Computes Kraken WS v2 CRC32 checksum directly from raw slice levels (top 10 each).
/// Assumes `asks` and `bids` may be unsorted; sorts asks ascending and bids descending.
pub fn compute_kraken_checksum_from_levels(bids: &[PriceLevel], asks: &[PriceLevel]) -> u32 {
    let mut sorted_asks: Vec<&PriceLevel> = asks.iter().filter(|l| !l.qty.is_zero()).collect();
    sorted_asks.sort_by_key(|l| l.price);
    let mut sorted_bids: Vec<&PriceLevel> = bids.iter().filter(|l| !l.qty.is_zero()).collect();
    sorted_bids.sort_by_key(|a| std::cmp::Reverse(a.price));

    let mut buf = String::with_capacity(512);
    for lvl in sorted_asks.into_iter().take(KRAKEN_CHECKSUM_DEPTH) {
        push_kraken_checksum_digits(&mut buf, lvl.price);
        push_kraken_checksum_digits(&mut buf, lvl.qty);
    }
    for lvl in sorted_bids.into_iter().take(KRAKEN_CHECKSUM_DEPTH) {
        push_kraken_checksum_digits(&mut buf, lvl.price);
        push_kraken_checksum_digits(&mut buf, lvl.qty);
    }
    crc32fast::hash(buf.as_bytes())
}

fn truncate_bids(bids: &mut BTreeMap<Decimal, PriceLevel>, depth: usize) {
    while bids.len() > depth {
        // Evict lowest bid price.
        bids.pop_first();
    }
}

fn truncate_asks(asks: &mut BTreeMap<Decimal, PriceLevel>, depth: usize) {
    while asks.len() > depth {
        // Evict highest ask price.
        asks.pop_last();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::str::FromStr;

    fn lvl(price: &str, qty: &str) -> PriceLevel {
        PriceLevel::new(
            Decimal::from_str(price).unwrap(),
            Decimal::from_str(qty).unwrap(),
        )
    }

    /// Official test vector from:
    /// https://docs.kraken.com/exchange/guides/websockets/book-checksum-v2
    #[test]
    fn official_kraken_v2_checksum_vector() {
        let bids = vec![
            lvl("45283.5", "0.10000000"),
            lvl("45283.4", "1.54582015"),
            lvl("45282.1", "0.10000000"),
            lvl("45281.0", "0.10000000"),
            lvl("45280.3", "1.54592586"),
            lvl("45279.0", "0.07990000"),
            lvl("45277.6", "0.03310103"),
            lvl("45277.5", "0.30000000"),
            lvl("45277.3", "1.54602737"),
            lvl("45276.6", "0.15445238"),
        ];
        let asks = vec![
            lvl("45285.2", "0.00100000"),
            lvl("45286.4", "1.54571953"),
            lvl("45286.6", "1.54571109"),
            lvl("45289.6", "1.54560911"),
            lvl("45290.2", "0.15890660"),
            lvl("45291.8", "1.54553491"),
            lvl("45294.7", "0.04454749"),
            lvl("45296.1", "0.35380000"),
            lvl("45297.5", "0.09945542"),
            lvl("45299.5", "0.18772827"),
        ];

        let mut book = OrderBook::new("BTC/USD", 10).unwrap();
        book.apply_snapshot(&bids, &asks, Some(3310070434), None)
            .expect("official Kraken checksum must validate");
        assert!(book.is_synchronized());
        assert_eq!(
            book.best_bid().unwrap().price,
            Decimal::from_str("45283.5").unwrap()
        );
        assert_eq!(
            book.best_ask().unwrap().price,
            Decimal::from_str("45285.2").unwrap()
        );
        assert_eq!(book.spread().unwrap(), Decimal::from_str("1.7").unwrap());
        assert_eq!(
            book.mid_price().unwrap(),
            Decimal::from_str("45284.35").unwrap()
        );
        assert_eq!(
            kraken_checksum_digits(Decimal::from_str("0.00000010").unwrap()),
            "10"
        );
        assert_eq!(
            kraken_checksum_digits(Decimal::from_str("1371").unwrap()),
            "1371"
        );
    }

    #[test]
    fn checksum_mismatch_corrupts_book_and_blocks_reads() {
        let bids = vec![lvl("100.0", "1.00")];
        let asks = vec![lvl("101.0", "1.00")];
        let mut book = OrderBook::new("BTC/USD", 10).unwrap();
        let err = book
            .apply_snapshot(&bids, &asks, Some(12345), Some(1))
            .unwrap_err();
        assert!(matches!(err, OrderBookError::ChecksumMismatch { .. }));
        assert!(matches!(book.status(), BookStatus::Corrupted(_)));
        assert_eq!(book.best_bid(), None);
        assert_eq!(book.best_ask(), None);
        assert_eq!(book.mid_price(), None);
        assert_eq!(book.checksum_failures(), 1);

        // Incremental updates must be rejected while corrupted.
        let upd_err = book
            .apply_update(&[lvl("99.0", "2.00")], &[], None, Some(2))
            .unwrap_err();
        assert!(matches!(upd_err, OrderBookError::Corrupted(_)));
    }

    #[test]
    fn update_before_snapshot_is_rejected() {
        let mut book = OrderBook::new("BTC/USD", 10).unwrap();
        let err = book
            .apply_update(&[lvl("100.0", "1.0")], &[], None, Some(1))
            .unwrap_err();
        assert_eq!(err, OrderBookError::NotSynchronized);
    }

    #[test]
    fn update_applies_in_sequence_and_truncates_depth() {
        let mut book = OrderBook::new("BTC/USD", 2).unwrap();
        let bids = vec![lvl("100.0", "1.0"), lvl("99.0", "2.0")];
        let asks = vec![lvl("101.0", "1.0"), lvl("102.0", "2.0")];
        book.apply_snapshot(&bids, &asks, None, Some(10)).unwrap();

        // Multiple updates to same level + deeper level evicted by depth=2.
        let bid_updates = vec![lvl("99.5", "3.0"), lvl("99.5", "4.0"), lvl("98.0", "5.0")];
        let ask_updates = vec![lvl("101.0", "0.0"), lvl("103.0", "6.0")];
        book.apply_update(&bid_updates, &ask_updates, None, Some(20))
            .unwrap();

        assert_eq!(book.bid_len(), 2);
        assert_eq!(book.ask_len(), 2);
        assert_eq!(
            book.top_bids(10)
                .iter()
                .map(|l| (l.price, l.qty))
                .collect::<Vec<_>>(),
            vec![
                (
                    Decimal::from_str("100.0").unwrap(),
                    Decimal::from_str("1.0").unwrap()
                ),
                (
                    Decimal::from_str("99.5").unwrap(),
                    Decimal::from_str("4.0").unwrap()
                ),
            ]
        );
        assert_eq!(
            book.top_asks(10)
                .iter()
                .map(|l| (l.price, l.qty))
                .collect::<Vec<_>>(),
            vec![
                (
                    Decimal::from_str("102.0").unwrap(),
                    Decimal::from_str("2.0").unwrap()
                ),
                (
                    Decimal::from_str("103.0").unwrap(),
                    Decimal::from_str("6.0").unwrap()
                ),
            ]
        );
    }

    #[test]
    fn crossed_book_transitions_to_corrupted() {
        let mut book = OrderBook::new("BTC/USD", 10).unwrap();
        book.apply_snapshot(
            &[lvl("100.0", "1.0")],
            &[lvl("101.0", "1.0")],
            None,
            Some(1),
        )
        .unwrap();
        let err = book
            .apply_update(&[lvl("101.0", "2.0")], &[], None, Some(2))
            .unwrap_err();
        assert!(matches!(err, OrderBookError::CrossedBook { .. }));
        assert!(matches!(book.status(), BookStatus::Corrupted(_)));
        assert_eq!(book.mid_price(), None);
    }

    #[derive(Debug, Clone)]
    struct RandomUpdate {
        is_bid: bool,
        price_ticks: i64,
        qty_milli: u32,
    }

    fn arb_updates() -> impl Strategy<Value = Vec<RandomUpdate>> {
        prop::collection::vec(
            (any::<bool>(), 9_900i64..=10_100i64, 0u32..=5_000u32).prop_map(
                |(is_bid, price_ticks, qty_milli)| RandomUpdate {
                    is_bid,
                    price_ticks,
                    qty_milli,
                },
            ),
            1..30,
        )
    }

    proptest! {
        #[test]
        fn prop_orderbook_invariants_hold_or_corrupt_explicitly(
            depth in 1usize..=20usize,
            batches in prop::collection::vec(arb_updates(), 1..25),
        ) {
            let mut book = OrderBook::new("BTC/USD", depth).unwrap();
            let init_bids = vec![PriceLevel::new(Decimal::new(10_000, 2), Decimal::new(1000, 3))];
            let init_asks = vec![PriceLevel::new(Decimal::new(10_005, 2), Decimal::new(1000, 3))];
            book.apply_snapshot(&init_bids, &init_asks, None, Some(0)).unwrap();

            for (idx, batch) in batches.into_iter().enumerate() {
                if !book.is_synchronized() {
                    prop_assert_eq!(book.best_bid(), None);
                    prop_assert_eq!(book.best_ask(), None);
                    break;
                }
                let mut bids = Vec::new();
                let mut asks = Vec::new();
                for upd in batch {
                    let level = PriceLevel::new(
                        Decimal::new(upd.price_ticks, 2),
                        Decimal::new(upd.qty_milli as i64, 3),
                    );
                    if upd.is_bid {
                        bids.push(level);
                    } else {
                        asks.push(level);
                    }
                }
                match book.apply_update(&bids, &asks, None, Some((idx + 1) as i64)) {
                    Ok(()) => {
                        prop_assert!(book.check_invariants().is_ok());
                        prop_assert!(book.bid_len() <= depth);
                        prop_assert!(book.ask_len() <= depth);
                        if let (Some(b), Some(a)) = (book.best_bid(), book.best_ask()) {
                            prop_assert!(b.price < a.price);
                        }
                        let recomputed = book.preview_kraken_crc32();
                        prop_assert_eq!(book.last_checksum(), Some(recomputed));
                    }
                    Err(OrderBookError::CrossedBook { .. }) => {
                        prop_assert!(matches!(book.status(), BookStatus::Corrupted(_)));
                        prop_assert_eq!(book.mid_price(), None);
                    }
                    Err(other) => prop_assert!(false, "unexpected error: {other}"),
                }
            }
        }
    }
}
