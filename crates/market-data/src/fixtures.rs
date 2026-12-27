//! Deterministic, clearly labeled offline synthetic market data generator.
//!
//! IMPORTANT: Events produced here are tagged [`EventSource::SyntheticFixture`]
//! and are intended strictly for offline integration testing, determinism audits,
//! and benchmarking — NOT for performance claims about real trading strategies.

use crate::events::{EventPayload, EventSource, MarketEvent, TradeData, TradeOrderType, TradeSide};
use quantforge_orderbook::{PriceLevel, compute_kraken_checksum_from_levels};
use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

/// Configuration for synthetic BTC/USD order book and trade fixture generation.
#[derive(Debug, Clone)]
pub struct SyntheticFixtureConfig {
    pub symbol: String,
    pub seed: u64,
    pub depth: usize,
    pub steps: usize,
    /// Fixed starting UTC timestamp in Unix nanoseconds (ensures deterministic replays).
    pub start_ts_ns: i64,
    /// Step interval in milliseconds.
    pub step_interval_ms: i64,
    /// Starting mid-price in integer tenths of a dollar (e.g., `900_000` => `$90,000.0`).
    pub start_mid_tenths: i64,
    /// Optional step index at which to inject a deliberate bad checksum to exercise resync.
    pub inject_bad_checksum_at: Option<usize>,
}

impl Default for SyntheticFixtureConfig {
    fn default() -> Self {
        Self {
            symbol: "BTC/USD".to_string(),
            seed: 42,
            depth: 10,
            steps: 300,
            // 2026-01-01T00:00:00Z
            start_ts_ns: 1_767_225_600_000_000_000,
            step_interval_ms: 250,
            start_mid_tenths: 900_000, // 90000.0
            inject_bad_checksum_at: None,
        }
    }
}

/// Generates a deterministic sequence of synthetic BTC/USD L2 snapshots, incremental
/// updates (with valid Kraken WS v2 CRC32 checksums), and matched trades.
pub fn generate_synthetic_btcusd_events(cfg: &SyntheticFixtureConfig) -> Vec<MarketEvent> {
    let mut rng = ChaCha8Rng::seed_from_u64(cfg.seed);
    let mut events = Vec::with_capacity(cfg.steps * 2 + 4);
    let mut seq = 1u64;
    let mut trade_id = 10_000u64;
    let mut mid_tenths = cfg.start_mid_tenths;
    let depth = cfg.depth.max(1);
    let spread_half_tenths = 5i64; // $1.00 spread ($0.50 each side)

    let build_levels =
        |center_tenths: i64, rng: &mut ChaCha8Rng| -> (Vec<PriceLevel>, Vec<PriceLevel>) {
            let mut bids = Vec::with_capacity(depth);
            let mut asks = Vec::with_capacity(depth);
            for i in 0..depth as i64 {
                let bid_px = Decimal::new(center_tenths - spread_half_tenths - i * 5, 1);
                let ask_px = Decimal::new(center_tenths + spread_half_tenths + i * 5, 1);
                let bid_qty = Decimal::new(rng.random_range(150_000..=3_000_000i64), 6);
                let ask_qty = Decimal::new(rng.random_range(150_000..=3_000_000i64), 6);
                bids.push(PriceLevel::new(bid_px, bid_qty));
                asks.push(PriceLevel::new(ask_px, ask_qty));
            }
            (bids, asks)
        };

    let mut ts_ns = cfg.start_ts_ns;
    let (mut cur_bids, mut cur_asks) = build_levels(mid_tenths, &mut rng);
    let snap_checksum = compute_kraken_checksum_from_levels(&cur_bids, &cur_asks);
    events.push(MarketEvent {
        seq,
        source: EventSource::SyntheticFixture,
        symbol: cfg.symbol.clone(),
        exchange_ts_ns: Some(ts_ns),
        local_receipt_ts_ns: ts_ns + 500_000,
        payload: EventPayload::BookSnapshot {
            depth,
            bids: cur_bids.clone(),
            asks: cur_asks.clone(),
            checksum: Some(snap_checksum),
        },
    });
    seq += 1;

    // Gentle deterministic cycle + random walk so moving-average crossover executes
    // both entries and exits during offline validation without curve-fitting.
    for step in 0..cfg.steps {
        ts_ns += cfg.step_interval_ms * 1_000_000;
        let phase = (step as f64) * 0.045;
        let drift_tenths = if phase.sin() > 0.15 {
            4
        } else if phase.sin() < -0.15 {
            -4
        } else {
            0
        };
        let noise_tenths: i64 = rng.random_range(-6..=6);
        let prev_mid = mid_tenths;
        mid_tenths = (mid_tenths + drift_tenths + noise_tenths).max(100_000);

        let (next_bids, next_asks) = build_levels(mid_tenths, &mut rng);

        // Compute minimal incremental diff (qty=0 deletes removed levels).
        let mut old_bid_map: BTreeMap<Decimal, Decimal> =
            cur_bids.iter().map(|l| (l.price, l.qty)).collect();
        let mut old_ask_map: BTreeMap<Decimal, Decimal> =
            cur_asks.iter().map(|l| (l.price, l.qty)).collect();

        let mut bid_updates = Vec::new();
        for lvl in &next_bids {
            let changed = old_bid_map
                .remove(&lvl.price)
                .map(|q| q != lvl.qty)
                .unwrap_or(true);
            if changed {
                bid_updates.push(lvl.clone());
            }
        }
        for (px, _) in old_bid_map {
            bid_updates.push(PriceLevel::new(px, Decimal::new(0, 6)));
        }

        let mut ask_updates = Vec::new();
        for lvl in &next_asks {
            let changed = old_ask_map
                .remove(&lvl.price)
                .map(|q| q != lvl.qty)
                .unwrap_or(true);
            if changed {
                ask_updates.push(lvl.clone());
            }
        }
        for (px, _) in old_ask_map {
            ask_updates.push(PriceLevel::new(px, Decimal::new(0, 6)));
        }

        cur_bids = next_bids;
        cur_asks = next_asks;
        let mut checksum = compute_kraken_checksum_from_levels(&cur_bids, &cur_asks);
        if cfg.inject_bad_checksum_at == Some(step) {
            checksum ^= 0xDEAD_BEEF;
        }

        events.push(MarketEvent {
            seq,
            source: EventSource::SyntheticFixture,
            symbol: cfg.symbol.clone(),
            exchange_ts_ns: Some(ts_ns),
            local_receipt_ts_ns: ts_ns + rng.random_range(150_000..=1_500_000),
            payload: EventPayload::BookUpdate {
                bids: bid_updates,
                asks: ask_updates,
                checksum: Some(checksum),
            },
        });
        seq += 1;

        if cfg.inject_bad_checksum_at == Some(step) {
            // Emit explicit invalidation + fresh recovery snapshot mimicking recorder resync.
            events.push(MarketEvent {
                seq,
                source: EventSource::SyntheticFixture,
                symbol: cfg.symbol.clone(),
                exchange_ts_ns: Some(ts_ns + 5_000_000),
                local_receipt_ts_ns: ts_ns + 5_500_000,
                payload: EventPayload::BookInvalidated {
                    reason: "injected synthetic checksum mismatch test".to_string(),
                },
            });
            seq += 1;
            let recovery_checksum = compute_kraken_checksum_from_levels(&cur_bids, &cur_asks);
            events.push(MarketEvent {
                seq,
                source: EventSource::SyntheticFixture,
                symbol: cfg.symbol.clone(),
                exchange_ts_ns: Some(ts_ns + 15_000_000),
                local_receipt_ts_ns: ts_ns + 15_500_000,
                payload: EventPayload::BookSnapshot {
                    depth,
                    bids: cur_bids.clone(),
                    asks: cur_asks.clone(),
                    checksum: Some(recovery_checksum),
                },
            });
            seq += 1;
        }

        // Emit trade events roughly 70% of steps at best bid or best ask.
        if rng.random_bool(0.7) {
            let side = if mid_tenths >= prev_mid {
                if rng.random_bool(0.65) {
                    TradeSide::Buy
                } else {
                    TradeSide::Sell
                }
            } else if rng.random_bool(0.65) {
                TradeSide::Sell
            } else {
                TradeSide::Buy
            };
            let price = match side {
                TradeSide::Buy => cur_asks[0].price,
                TradeSide::Sell => cur_bids[0].price,
            };
            let qty = Decimal::new(rng.random_range(10_000..=600_000i64), 6);
            let ord_type = if rng.random_bool(0.55) {
                TradeOrderType::Market
            } else {
                TradeOrderType::Limit
            };
            trade_id += 1;
            events.push(MarketEvent {
                seq,
                source: EventSource::SyntheticFixture,
                symbol: cfg.symbol.clone(),
                exchange_ts_ns: Some(ts_ns + 2_000_000),
                local_receipt_ts_ns: ts_ns + 2_800_000,
                payload: EventPayload::Trade(TradeData {
                    trade_id,
                    side,
                    price,
                    qty,
                    ord_type,
                }),
            });
            seq += 1;
        }
    }

    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use quantforge_orderbook::OrderBook;

    #[test]
    fn synthetic_fixture_validates_every_kraken_crc32_checksum() {
        let cfg = SyntheticFixtureConfig {
            steps: 100,
            ..Default::default()
        };
        let events = generate_synthetic_btcusd_events(&cfg);
        assert!(!events.is_empty());
        assert!(events.iter().all(|e| e.is_synthetic()));

        let mut book = OrderBook::new(&cfg.symbol, cfg.depth).unwrap();
        for ev in &events {
            match &ev.payload {
                EventPayload::BookSnapshot {
                    bids,
                    asks,
                    checksum,
                    ..
                } => {
                    book.apply_snapshot(bids, asks, *checksum, ev.exchange_ts_ns)
                        .unwrap();
                }
                EventPayload::BookUpdate {
                    bids,
                    asks,
                    checksum,
                } => {
                    book.apply_update(bids, asks, *checksum, ev.exchange_ts_ns)
                        .unwrap();
                }
                _ => {}
            }
        }
        assert!(book.is_synchronized());
        assert_eq!(book.update_count(), 100);
        assert_eq!(book.checksum_failures(), 0);
    }

    #[test]
    fn synthetic_fixture_is_seed_deterministic() {
        let cfg = SyntheticFixtureConfig {
            seed: 12345,
            steps: 40,
            ..Default::default()
        };
        assert_eq!(
            generate_synthetic_btcusd_events(&cfg),
            generate_synthetic_btcusd_events(&cfg)
        );
    }
}
