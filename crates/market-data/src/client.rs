//! Resilient async Tokio recorder for Kraken's public Spot WebSocket v2 feed.
//!
//! Public read-only market data only — never authenticates or sends trading orders.

use crate::events::{ConnectionState, EventPayload, EventSource, MarketEvent};
use crate::kraken_v2::{
    KRAKEN_WS_V2_URL, KrakenMessage, book_subscribe_json, book_unsubscribe_json,
    parse_kraken_v2_message, trade_subscribe_json,
};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use quantforge_orderbook::{OrderBook, OrderBookError};
use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use std::time::Duration;
use thiserror::Error;
use tokio::time::{Instant, timeout};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tracing::{error, info, warn};

/// Configuration for [`KrakenRecorder`].
#[derive(Debug, Clone)]
pub struct KrakenRecorderConfig {
    pub ws_url: String,
    pub symbol: String,
    pub depth: usize,
    pub include_trade_snapshot: bool,
    pub duration: Duration,
    /// Heartbeat/message silence deadline started after the first subscription ack.
    pub heartbeat_timeout: Duration,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    pub max_reconnects: u32,
    pub max_events: Option<usize>,
    pub jitter_seed: u64,
}

impl Default for KrakenRecorderConfig {
    fn default() -> Self {
        Self {
            ws_url: KRAKEN_WS_V2_URL.to_string(),
            symbol: "BTC/USD".to_string(),
            depth: 10,
            include_trade_snapshot: true,
            duration: Duration::from_secs(15),
            heartbeat_timeout: Duration::from_secs(5),
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(60),
            max_reconnects: 5,
            max_events: None,
            jitter_seed: 7,
        }
    }
}

/// Summary statistics from a live recording session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordStats {
    pub total_events: usize,
    pub book_snapshots: usize,
    pub book_updates: usize,
    pub trades: usize,
    pub checksum_failures: usize,
    pub book_invalidations: usize,
    pub reconnects: u32,
    pub heartbeats: usize,
    pub parse_errors: usize,
}

#[derive(Debug, Error)]
pub enum RecorderError {
    #[error("invalid Kraken book depth {0}; allowed values are 10, 25, 100, 500, 1000")]
    InvalidDepth(usize),
    #[error("order book error: {0}")]
    OrderBook(#[from] OrderBookError),
    #[error("websocket error: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),
    #[error("max reconnect attempts ({0}) exceeded: {1}")]
    MaxReconnectsExceeded(u32, String),
}

/// Async public market data recorder for Kraken Spot WS v2.
pub struct KrakenRecorder {
    cfg: KrakenRecorderConfig,
}

impl KrakenRecorder {
    pub fn new(cfg: KrakenRecorderConfig) -> Result<Self, RecorderError> {
        if !OrderBook::is_valid_kraken_depth(cfg.depth) {
            return Err(RecorderError::InvalidDepth(cfg.depth));
        }
        Ok(Self { cfg })
    }

    /// Connects to Kraken's public WebSocket v2 API, maintains a CRC32-validated
    /// order book, handles disconnects and checksum resynchronization, and calls
    /// `on_event` for every canonical event emitted until `cfg.duration` or `cfg.max_events`.
    pub async fn record<F>(&self, mut on_event: F) -> Result<RecordStats, RecorderError>
    where
        F: FnMut(&MarketEvent) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
    {
        // Use `ring` for clean cross-platform builds on Linux and Windows CI without NASM/aws-lc-rs.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();

        let deadline = Instant::now() + self.cfg.duration;
        let mut stats = RecordStats::default();
        let mut seq = 1u64;
        let mut req_id = 1u64;
        let mut backoff = self.cfg.initial_backoff;
        let mut jitter_rng = ChaCha8Rng::seed_from_u64(self.cfg.jitter_seed);
        let mut book = OrderBook::new(&self.cfg.symbol, self.cfg.depth)?;

        let emit = |events_seq: &mut u64,
                    total: &mut usize,
                    symbol: &str,
                    exchange_ts_ns: Option<i64>,
                    payload: EventPayload,
                    cb: &mut F| {
            let ev = MarketEvent {
                seq: *events_seq,
                source: EventSource::KrakenSpotWsV2,
                symbol: symbol.to_string(),
                exchange_ts_ns,
                local_receipt_ts_ns: now_utc_ns(),
                payload,
            };
            *events_seq += 1;
            *total += 1;
            if let Err(err) = cb(&ev) {
                warn!("event sink error on seq {}: {}", ev.seq, err);
            }
        };

        loop {
            if Instant::now() >= deadline {
                return Ok(stats);
            }
            if let Some(max) = self.cfg.max_events
                && stats.total_events >= max
            {
                return Ok(stats);
            }

            // Always discard local book state before connecting/reconnecting.
            book.reset();
            let remaining = deadline.saturating_duration_since(Instant::now());
            let connect_res = timeout(
                remaining.min(Duration::from_secs(10)),
                connect_async(&self.cfg.ws_url),
            )
            .await;

            let mut ws = match connect_res {
                Ok(Ok((stream, _resp))) => {
                    info!(url = %self.cfg.ws_url, symbol = %self.cfg.symbol, "connected to Kraken WS v2");
                    backoff = self.cfg.initial_backoff;
                    emit(
                        &mut seq,
                        &mut stats.total_events,
                        &self.cfg.symbol,
                        None,
                        EventPayload::ConnectionStatus {
                            state: ConnectionState::Connected,
                            detail: self.cfg.ws_url.clone(),
                        },
                        &mut on_event,
                    );
                    stream
                }
                Ok(Err(e)) => {
                    self.wait_backoff(
                        &mut stats,
                        &mut backoff,
                        &mut jitter_rng,
                        deadline,
                        &mut seq,
                        &mut on_event,
                        e.to_string(),
                    )
                    .await?;
                    continue;
                }
                Err(_) => {
                    if Instant::now() >= deadline {
                        return Ok(stats);
                    }
                    self.wait_backoff(
                        &mut stats,
                        &mut backoff,
                        &mut jitter_rng,
                        deadline,
                        &mut seq,
                        &mut on_event,
                        "connect timeout".to_string(),
                    )
                    .await?;
                    continue;
                }
            };

            let sub_book = book_subscribe_json(&self.cfg.symbol, self.cfg.depth, req_id);
            req_id += 1;
            let sub_trade =
                trade_subscribe_json(&self.cfg.symbol, self.cfg.include_trade_snapshot, req_id);
            req_id += 1;
            if let Err(e) = ws.send(Message::Text(sub_book.into())).await {
                warn!("failed sending book subscribe: {e}");
                self.wait_backoff(
                    &mut stats,
                    &mut backoff,
                    &mut jitter_rng,
                    deadline,
                    &mut seq,
                    &mut on_event,
                    e.to_string(),
                )
                .await?;
                continue;
            }
            if let Err(e) = ws.send(Message::Text(sub_trade.into())).await {
                warn!("failed sending trade subscribe: {e}");
                self.wait_backoff(
                    &mut stats,
                    &mut backoff,
                    &mut jitter_rng,
                    deadline,
                    &mut seq,
                    &mut on_event,
                    e.to_string(),
                )
                .await?;
                continue;
            }

            let mut subscription_acked = false;
            let mut awaiting_book_snapshot = true;
            let disconnect_reason: Option<String>;

            loop {
                let now = Instant::now();
                if now >= deadline {
                    let _ = ws.close(None).await;
                    return Ok(stats);
                }
                if let Some(max) = self.cfg.max_events
                    && stats.total_events >= max
                {
                    let _ = ws.close(None).await;
                    return Ok(stats);
                }

                // Per Kraken WS v2 docs, heartbeats only begin after the first subscription ack.
                let wait_dur = if subscription_acked {
                    deadline
                        .saturating_duration_since(now)
                        .min(self.cfg.heartbeat_timeout)
                } else {
                    deadline
                        .saturating_duration_since(now)
                        .min(Duration::from_secs(10))
                };

                let next = timeout(wait_dur, ws.next()).await;
                let frame = match next {
                    Ok(Some(Ok(msg))) => msg,
                    Ok(Some(Err(e))) => {
                        disconnect_reason = Some(format!("ws read error: {e}"));
                        break;
                    }
                    Ok(None) => {
                        disconnect_reason = Some("ws stream closed by server".to_string());
                        break;
                    }
                    Err(_) => {
                        if Instant::now() >= deadline {
                            let _ = ws.close(None).await;
                            return Ok(stats);
                        }
                        disconnect_reason = Some("heartbeat deadline exceeded".to_string());
                        break;
                    }
                };

                match frame {
                    Message::Text(text) => {
                        let parsed = match parse_kraken_v2_message(&text) {
                            Ok(m) => m,
                            Err(e) => {
                                stats.parse_errors += 1;
                                warn!("Kraken WS v2 parse error: {e}");
                                continue;
                            }
                        };

                        match parsed {
                            KrakenMessage::Heartbeat => {
                                stats.heartbeats += 1;
                            }
                            KrakenMessage::Status {
                                system,
                                version,
                                api_version,
                            } => {
                                info!(system = %system, "Kraken system status update");
                                emit(
                                    &mut seq,
                                    &mut stats.total_events,
                                    &self.cfg.symbol,
                                    None,
                                    EventPayload::SystemStatus {
                                        system,
                                        version,
                                        api_version,
                                    },
                                    &mut on_event,
                                );
                            }
                            KrakenMessage::SubscribeAck {
                                channel,
                                success,
                                error,
                                ..
                            } => {
                                if success {
                                    subscription_acked = true;
                                    info!(?channel, "subscription acknowledged");
                                } else {
                                    disconnect_reason = Some(format!(
                                        "subscription rejected for {channel:?}: {error:?}"
                                    ));
                                    break;
                                }
                            }
                            KrakenMessage::UnsubscribeAck {
                                channel, success, ..
                            } => {
                                if success && channel.as_deref() == Some("book") {
                                    let resub = book_subscribe_json(
                                        &self.cfg.symbol,
                                        self.cfg.depth,
                                        req_id,
                                    );
                                    req_id += 1;
                                    if let Err(e) = ws.send(Message::Text(resub.into())).await {
                                        disconnect_reason =
                                            Some(format!("book resubscribe send failed: {e}"));
                                        break;
                                    }
                                    awaiting_book_snapshot = true;
                                }
                            }
                            KrakenMessage::BookSnapshot {
                                symbol,
                                bids,
                                asks,
                                checksum,
                                exchange_ts_ns,
                            } => {
                                if let Err(e) =
                                    book.apply_snapshot(&bids, &asks, checksum, exchange_ts_ns)
                                {
                                    stats.checksum_failures += 1;
                                    stats.book_invalidations += 1;
                                    error!("snapshot validation failed: {e}");
                                    emit(
                                        &mut seq,
                                        &mut stats.total_events,
                                        &symbol,
                                        exchange_ts_ns,
                                        EventPayload::BookInvalidated {
                                            reason: e.to_string(),
                                        },
                                        &mut on_event,
                                    );
                                    book.reset();
                                    let unsub = book_unsubscribe_json(
                                        &self.cfg.symbol,
                                        self.cfg.depth,
                                        req_id,
                                    );
                                    req_id += 1;
                                    if ws.send(Message::Text(unsub.into())).await.is_err() {
                                        disconnect_reason = Some(
                                            "failed sending book unsubscribe after bad snapshot"
                                                .to_string(),
                                        );
                                        break;
                                    }
                                    awaiting_book_snapshot = true;
                                    continue;
                                }
                                awaiting_book_snapshot = false;
                                stats.book_snapshots += 1;
                                emit(
                                    &mut seq,
                                    &mut stats.total_events,
                                    &symbol,
                                    exchange_ts_ns,
                                    EventPayload::BookSnapshot {
                                        depth: self.cfg.depth,
                                        bids,
                                        asks,
                                        checksum,
                                    },
                                    &mut on_event,
                                );
                            }
                            KrakenMessage::BookUpdate {
                                symbol,
                                bids,
                                asks,
                                checksum,
                                exchange_ts_ns,
                            } => {
                                if awaiting_book_snapshot {
                                    continue;
                                }
                                // Persist update event before checking so replays see exact faulty frame
                                // followed by BookInvalidated, or only valid events + invalidation marker.
                                if let Err(e) =
                                    book.apply_update(&bids, &asks, checksum, exchange_ts_ns)
                                {
                                    stats.checksum_failures += 1;
                                    stats.book_invalidations += 1;
                                    error!("book update validation failed, forcing resync: {e}");
                                    emit(
                                        &mut seq,
                                        &mut stats.total_events,
                                        &symbol,
                                        exchange_ts_ns,
                                        EventPayload::BookInvalidated {
                                            reason: e.to_string(),
                                        },
                                        &mut on_event,
                                    );
                                    book.reset();
                                    emit(
                                        &mut seq,
                                        &mut stats.total_events,
                                        &symbol,
                                        exchange_ts_ns,
                                        EventPayload::ConnectionStatus {
                                            state: ConnectionState::ResubscribingBook,
                                            detail: "checksum/invariant mismatch".to_string(),
                                        },
                                        &mut on_event,
                                    );
                                    let unsub = book_unsubscribe_json(
                                        &self.cfg.symbol,
                                        self.cfg.depth,
                                        req_id,
                                    );
                                    req_id += 1;
                                    if ws.send(Message::Text(unsub.into())).await.is_err() {
                                        disconnect_reason = Some(
                                            "failed sending book unsubscribe after bad update"
                                                .to_string(),
                                        );
                                        break;
                                    }
                                    awaiting_book_snapshot = true;
                                    continue;
                                }
                                stats.book_updates += 1;
                                emit(
                                    &mut seq,
                                    &mut stats.total_events,
                                    &symbol,
                                    exchange_ts_ns,
                                    EventPayload::BookUpdate {
                                        bids,
                                        asks,
                                        checksum,
                                    },
                                    &mut on_event,
                                );
                            }
                            KrakenMessage::Trades { symbol, trades, .. } => {
                                for (trade, ts_ns) in trades {
                                    stats.trades += 1;
                                    emit(
                                        &mut seq,
                                        &mut stats.total_events,
                                        &symbol,
                                        ts_ns,
                                        EventPayload::Trade(trade),
                                        &mut on_event,
                                    );
                                }
                            }
                            KrakenMessage::Ignored(_) => {}
                        }
                    }
                    Message::Ping(payload) => {
                        let _ = ws.send(Message::Pong(payload)).await;
                    }
                    Message::Close(_) => {
                        disconnect_reason = Some("server sent close frame".to_string());
                        break;
                    }
                    Message::Binary(_) | Message::Pong(_) | Message::Frame(_) => {}
                }
            }

            let reason = disconnect_reason.unwrap_or_else(|| "disconnected".to_string());
            warn!(%reason, "Kraken WS v2 disconnected");
            book.reset();
            emit(
                &mut seq,
                &mut stats.total_events,
                &self.cfg.symbol,
                None,
                EventPayload::ConnectionStatus {
                    state: ConnectionState::Disconnected,
                    detail: reason.clone(),
                },
                &mut on_event,
            );
            self.wait_backoff(
                &mut stats,
                &mut backoff,
                &mut jitter_rng,
                deadline,
                &mut seq,
                &mut on_event,
                reason,
            )
            .await?;
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn wait_backoff<F>(
        &self,
        stats: &mut RecordStats,
        backoff: &mut Duration,
        jitter_rng: &mut ChaCha8Rng,
        deadline: Instant,
        seq: &mut u64,
        on_event: &mut F,
        reason: String,
    ) -> Result<(), RecorderError>
    where
        F: FnMut(&MarketEvent) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
    {
        if Instant::now() >= deadline {
            return Ok(());
        }
        stats.reconnects += 1;
        if stats.reconnects > self.cfg.max_reconnects {
            return Err(RecorderError::MaxReconnectsExceeded(
                self.cfg.max_reconnects,
                reason,
            ));
        }
        let jitter_ms = jitter_rng.random_range(0..=(backoff.as_millis() as u64 / 10).max(1));
        let sleep_dur = (*backoff + Duration::from_millis(jitter_ms))
            .min(deadline.saturating_duration_since(Instant::now()));
        let ev = MarketEvent {
            seq: *seq,
            source: EventSource::KrakenSpotWsV2,
            symbol: self.cfg.symbol.clone(),
            exchange_ts_ns: None,
            local_receipt_ts_ns: now_utc_ns(),
            payload: EventPayload::ConnectionStatus {
                state: ConnectionState::Reconnecting,
                detail: format!(
                    "attempt {} after {}ms ({reason})",
                    stats.reconnects,
                    sleep_dur.as_millis()
                ),
            },
        };
        *seq += 1;
        stats.total_events += 1;
        let _ = on_event(&ev);
        tokio::time::sleep(sleep_dur).await;
        *backoff = (*backoff * 2).min(self.cfg.max_backoff);
        Ok(())
    }
}

fn now_utc_ns() -> i64 {
    Utc::now().timestamp_nanos_opt().unwrap_or(0)
}
