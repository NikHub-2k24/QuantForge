//! Deterministic, look-ahead-free event-driven replay engine.
//!
//! Guarantees:
//! - Events are strictly validated for monotonically increasing `seq` ordering.
//! - Strategies and simulators only ever receive an immutable [`MarketView`]
//!   at the current simulated time; future events are never exposed.
//! - Book checksum or crossing failures invalidate the book immediately instead
//!   of propagating corrupted prices.

use quantforge_market_data::{ConnectionState, EventPayload, MarketEvent, TradeData};
use quantforge_orderbook::{OrderBook, OrderBookError};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Borrow,
    time::{Duration, Instant},
};
use thiserror::Error;

/// Immutable point-in-time market view exposed to handlers during replay.
pub struct MarketView<'a> {
    pub seq: u64,
    pub sim_time_ns: i64,
    pub symbol: &'a str,
    pub orderbook: &'a OrderBook,
    pub last_trade: Option<&'a TradeData>,
    pub event: &'a MarketEvent,
}

impl<'a> MarketView<'a> {
    pub fn is_synthetic(&self) -> bool {
        self.event.is_synthetic()
    }
}

/// Callback implemented by replay consumers (e.g., the backtester).
pub trait EventHandler {
    type Error;
    fn on_market_event(&mut self, view: &MarketView<'_>) -> Result<(), Self::Error>;
}

/// Diagnostics collected during a deterministic replay pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayStats {
    pub total_events: usize,
    pub observed_events: usize,
    pub synthetic_events: usize,
    pub book_snapshots: usize,
    pub book_updates: usize,
    pub trades: usize,
    pub book_invalidations: usize,
    pub checksum_failures: usize,
    pub skipped_updates_while_unsync: usize,
    pub exchange_ts_regressions: usize,
    pub first_sim_time_ns: Option<i64>,
    pub last_sim_time_ns: Option<i64>,
}

/// Configuration for [`ReplayEngine`].
#[derive(Debug, Clone)]
pub struct ReplayConfig {
    pub symbol: String,
    pub depth: usize,
    /// If `true`, abort replay immediately on an order book error (checksum mismatch,
    /// crossing, etc.). If `false`, invalidate the book, record the failure, and wait
    /// for the next authoritative snapshot.
    pub strict_book_validation: bool,
}

impl Default for ReplayConfig {
    fn default() -> Self {
        Self {
            symbol: "BTC/USD".to_string(),
            depth: 10,
            strict_book_validation: false,
        }
    }
}

/// Errors produced by [`ReplayEngine`].
#[derive(Debug, Error)]
pub enum ReplayError<H = String> {
    #[error("invalid replay input: {0}")]
    Input(String),
    #[error("non-monotonic event sequence: prev={prev}, got={got}")]
    NonMonotonicSequence { prev: u64, got: u64 },
    #[error("order book error at seq {seq}: {source}")]
    OrderBook {
        seq: u64,
        #[source]
        source: OrderBookError,
    },
    #[error("invalid order book configuration: {0}")]
    InvalidConfig(#[from] OrderBookError),
    #[error("handler error at seq {seq}: {source}")]
    Handler { seq: u64, source: H },
}

/// Deterministic event-driven historical replay engine.
pub struct ReplayEngine {
    cfg: ReplayConfig,
}

impl ReplayEngine {
    pub fn new(cfg: ReplayConfig) -> Result<Self, OrderBookError> {
        // Validate depth eagerly.
        let _ = OrderBook::new(&cfg.symbol, cfg.depth)?;
        Ok(Self { cfg })
    }

    /// Replays `events` sequentially, enforcing monotonic `seq` order, maintaining
    /// a validated order book, and exposing only point-in-time [`MarketView`] slices.
    pub fn replay<H: EventHandler>(
        &self,
        events: &[MarketEvent],
        handler: &mut H,
    ) -> Result<ReplayStats, ReplayError<H::Error>> {
        self.replay_stream(
            events.iter().map(Ok::<_, std::convert::Infallible>),
            handler,
            0,
        )
    }

    /// Speed is a wall-clock multiplier. Zero runs as fast as possible.
    pub fn replay_stream<H: EventHandler, T: Borrow<MarketEvent>, E: std::fmt::Display>(
        &self,
        events: impl IntoIterator<Item = Result<T, E>>,
        handler: &mut H,
        speed: u32,
    ) -> Result<ReplayStats, ReplayError<H::Error>> {
        let start = Instant::now();
        let mut book = OrderBook::new(&self.cfg.symbol, self.cfg.depth)?;
        let mut stats = ReplayStats::default();
        let mut prev_seq: Option<u64> = None;
        let mut prev_exchange_ts: Option<i64> = None;
        let mut last_trade: Option<TradeData> = None;

        for item in events {
            let item = item.map_err(|e| ReplayError::Input(e.to_string()))?;
            let event = item.borrow();
            if event.symbol != self.cfg.symbol {
                return Err(ReplayError::Input(format!(
                    "unexpected symbol at seq {}",
                    event.seq
                )));
            }
            let strict = self.cfg.strict_book_validation;
            if let Some(p) = prev_seq
                && event.seq <= p
            {
                return Err(ReplayError::NonMonotonicSequence {
                    prev: p,
                    got: event.seq,
                });
            }
            if event.seq != prev_seq.unwrap_or(0) + 1 {
                if strict {
                    return Err(ReplayError::Input(format!("sequence gap at {}", event.seq)));
                }
                stats.book_invalidations += 1;
                book.mark_corrupted("sequence gap");
                last_trade = None;
            }
            prev_seq = Some(event.seq);
            match &event.payload {
                EventPayload::BookSnapshot { depth, .. } if *depth != self.cfg.depth => {
                    return Err(ReplayError::Input(format!(
                        "snapshot depth {depth} differs from configured depth {}",
                        self.cfg.depth
                    )));
                }
                EventPayload::BookSnapshot { checksum: None, .. }
                | EventPayload::BookUpdate { checksum: None, .. } => {
                    return Err(ReplayError::Input(format!(
                        "missing CRC32 at seq {}",
                        event.seq
                    )));
                }
                EventPayload::BookUpdate { .. } if strict && !book.is_synchronized() => {
                    return Err(ReplayError::Input(format!(
                        "update without snapshot at seq {}",
                        event.seq
                    )));
                }
                EventPayload::Trade(t) if t.price <= 0.into() || t.qty <= 0.into() => {
                    return Err(ReplayError::Input(format!(
                        "invalid trade at seq {}",
                        event.seq
                    )));
                }
                _ => {}
            }

            if let Some(ex_ts) = event.exchange_ts_ns {
                if let Some(prev_ts) = prev_exchange_ts
                    && ex_ts < prev_ts
                {
                    stats.exchange_ts_regressions += 1;
                }
                prev_exchange_ts = Some(ex_ts);
            }

            // Receipt order determines when information becomes available.
            let sim_time_ns = event
                .local_receipt_ts_ns
                .max(stats.last_sim_time_ns.unwrap_or(i64::MIN));
            if speed > 0
                && let Some(first) = stats.first_sim_time_ns
            {
                let target = Duration::from_nanos(sim_time_ns.abs_diff(first) / u64::from(speed));
                if let Some(delay) = target.checked_sub(start.elapsed()) {
                    std::thread::sleep(delay);
                }
            }
            if stats.first_sim_time_ns.is_none() {
                stats.first_sim_time_ns = Some(sim_time_ns);
            }
            stats.last_sim_time_ns = Some(sim_time_ns);
            stats.total_events += 1;
            if event.is_synthetic() {
                stats.synthetic_events += 1;
            } else {
                stats.observed_events += 1;
            }

            {
                match &event.payload {
                    EventPayload::BookSnapshot {
                        bids,
                        asks,
                        checksum,
                        ..
                    } => match book.apply_snapshot(bids, asks, *checksum, event.exchange_ts_ns) {
                        Ok(()) => {
                            stats.book_snapshots += 1;
                        }
                        Err(err) => {
                            if matches!(err, OrderBookError::ChecksumMismatch { .. }) {
                                stats.checksum_failures += 1;
                            }
                            stats.book_invalidations += 1;
                            if self.cfg.strict_book_validation {
                                return Err(ReplayError::OrderBook {
                                    seq: event.seq,
                                    source: err,
                                });
                            }
                        }
                    },
                    EventPayload::BookUpdate {
                        bids,
                        asks,
                        checksum,
                    } => {
                        if !book.is_synchronized() {
                            stats.skipped_updates_while_unsync += 1;
                        } else {
                            match book.apply_update(bids, asks, *checksum, event.exchange_ts_ns) {
                                Ok(()) => {
                                    stats.book_updates += 1;
                                }
                                Err(err) => {
                                    if matches!(err, OrderBookError::ChecksumMismatch { .. }) {
                                        stats.checksum_failures += 1;
                                    }
                                    stats.book_invalidations += 1;
                                    if self.cfg.strict_book_validation {
                                        return Err(ReplayError::OrderBook {
                                            seq: event.seq,
                                            source: err,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    EventPayload::Trade(trade) => {
                        stats.trades += 1;
                        last_trade = Some(trade.clone());
                    }
                    EventPayload::BookInvalidated { reason } => {
                        stats.book_invalidations += 1;
                        book.mark_corrupted(reason.clone());
                    }
                    EventPayload::ConnectionStatus {
                        state:
                            ConnectionState::Disconnected
                            | ConnectionState::Reconnecting
                            | ConnectionState::ResubscribingBook,
                        ..
                    } => {
                        // Never carry stale book levels across a disconnect/resubscribe gap.
                        book.reset();
                    }
                    EventPayload::ConnectionStatus { .. } | EventPayload::SystemStatus { .. } => {}
                }
            }

            if !book.is_synchronized() {
                last_trade = None;
            }
            let view = MarketView {
                seq: event.seq,
                sim_time_ns,
                symbol: &self.cfg.symbol,
                orderbook: &book,
                last_trade: last_trade.as_ref(),
                event,
            };
            handler
                .on_market_event(&view)
                .map_err(|source| ReplayError::Handler {
                    seq: event.seq,
                    source,
                })?;
        }

        if self.cfg.strict_book_validation && stats.book_snapshots == 0 {
            return Err(ReplayError::Input("no verified snapshot".into()));
        }
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quantforge_market_data::{SyntheticFixtureConfig, generate_synthetic_btcusd_events};
    use rust_decimal::Decimal;

    struct MidRecorder {
        mids: Vec<(u64, Option<Decimal>)>,
    }

    impl EventHandler for MidRecorder {
        type Error = String;
        fn on_market_event(&mut self, view: &MarketView<'_>) -> Result<(), Self::Error> {
            self.mids.push((view.seq, view.orderbook.mid_price()));
            Ok(())
        }
    }

    #[test]
    fn rejects_non_monotonic_sequences() {
        let mut events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 5,
            ..Default::default()
        });
        events[2].seq = events[1].seq;
        let engine = ReplayEngine::new(ReplayConfig::default()).unwrap();
        let mut rec = MidRecorder { mids: Vec::new() };
        let err = engine.replay(&events, &mut rec).unwrap_err();
        assert!(matches!(err, ReplayError::NonMonotonicSequence { .. }));
    }

    #[test]
    fn invalidation_blocks_reads_until_recovery_snapshot() {
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 10,
            inject_bad_checksum_at: Some(4),
            ..Default::default()
        });
        let engine = ReplayEngine::new(ReplayConfig {
            strict_book_validation: false,
            ..Default::default()
        })
        .unwrap();
        let mut rec = MidRecorder { mids: Vec::new() };
        let stats = engine.replay(&events, &mut rec).unwrap();
        assert!(stats.checksum_failures >= 1);
        assert!(stats.book_invalidations >= 1);
        // At least one callback saw None (corrupted book blocked reads), then recovered.
        assert!(rec.mids.iter().any(|(_, m)| m.is_none()));
        assert!(rec.mids.last().unwrap().1.is_some());
    }

    #[test]
    fn strict_replay_rejects_gaps_and_missing_crc_and_clamps_receipt_time() {
        let mut events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 1,
            ..Default::default()
        });
        events.truncate(2);
        let engine = ReplayEngine::new(ReplayConfig {
            strict_book_validation: true,
            ..Default::default()
        })
        .unwrap();
        let mut rec = MidRecorder { mids: vec![] };
        events[1].local_receipt_ts_ns = 0;
        let stats = engine.replay(&events, &mut rec).unwrap();
        assert_eq!(stats.first_sim_time_ns, stats.last_sim_time_ns);
        events[1].seq += 1;
        assert!(engine.replay(&events, &mut rec).is_err());
        events[1].seq -= 1;
        if let EventPayload::BookUpdate { checksum, .. } = &mut events[1].payload {
            *checksum = None;
        }
        assert!(engine.replay(&events, &mut rec).is_err());
    }

    mod prop_tests {
        use super::*;
        use proptest::prelude::*;
        use quantforge_market_data::{ConnectionState, EventSource};

        fn mk_status_event(seq: u64, ex_ts: Option<i64>, receipt_ts: i64) -> MarketEvent {
            MarketEvent {
                seq,
                source: EventSource::SyntheticFixture,
                symbol: "BTC/USD".to_string(),
                exchange_ts_ns: ex_ts,
                local_receipt_ts_ns: receipt_ts,
                payload: EventPayload::ConnectionStatus {
                    state: ConnectionState::Connected,
                    detail: "prop".to_string(),
                },
            }
        }

        proptest! {
            #[test]
            fn prop_tracks_exchange_timestamp_regressions_and_enforces_seq_order(
                deltas in prop::collection::vec(1u64..=5u64, 2..40),
                ex_timestamps in prop::collection::vec(1_000i64..=5_000i64, 2..40),
            ) {
                let len = deltas.len().min(ex_timestamps.len());
                let mut seq = 0u64;
                let mut events = Vec::with_capacity(len);
                let mut expected_regressions = 0usize;
                let mut prev_ex: Option<i64> = None;

                for i in 0..len {
                    seq += deltas[i];
                    let ex = ex_timestamps[i];
                    if let Some(p) = prev_ex
                        && ex < p
                    {
                        expected_regressions += 1;
                    }
                    prev_ex = Some(ex);
                    events.push(mk_status_event(seq, Some(ex), seq as i64 * 100));
                }

                let engine = ReplayEngine::new(ReplayConfig::default()).unwrap();
                let mut rec = MidRecorder { mids: Vec::new() };
                let stats = engine.replay(&events, &mut rec).unwrap();
                prop_assert_eq!(stats.exchange_ts_regressions, expected_regressions);
                prop_assert_eq!(rec.mids.len(), len);
                for pair in rec.mids.windows(2) {
                    prop_assert!(pair[0].0 < pair[1].0);
                }

                // Corrupting sequence monotonicity by duplicating seq must always fail.
                let mut bad = events;
                let mid = len / 2;
                bad[mid].seq = bad[mid - 1].seq;
                let mut rec2 = MidRecorder { mids: Vec::new() };
                let rejected = matches!(
                    engine.replay(&bad, &mut rec2),
                    Err(ReplayError::NonMonotonicSequence { .. })
                );
                prop_assert!(rejected, "expected NonMonotonicSequence");
            }
        }
    }
}
