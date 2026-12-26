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
type Feed =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Tunnel the public Kraken connection through an HTTP proxy when configured.
/// Custom endpoints (including local test servers) retain the direct transport.
async fn connect_feed(url: &str) -> Result<Feed, Box<dyn std::error::Error + Send + Sync>> {
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::{Connector, client_async_tls_with_config, tungstenite::http::Uri};
    let proxy = std::env::var("https_proxy")
        .or_else(|_| std::env::var("HTTPS_PROXY"))
        .unwrap_or_default();
    let bypass = std::env::var("no_proxy")
        .or_else(|_| std::env::var("NO_PROXY"))
        .unwrap_or_default();
    if url != KRAKEN_WS_V2_URL
        || proxy.is_empty()
        || bypass.split(',').any(|s| {
            matches!(
                s.trim().trim_start_matches('.'),
                "*" | "kraken.com" | "ws.kraken.com"
            )
        })
    {
        return Ok(connect_async(url).await?.0);
    }
    let uri: Uri = proxy.parse().map_err(|_| "invalid HTTPS_PROXY")?;
    if uri.scheme_str() != Some("http") || uri.authority().is_some_and(|a| a.as_str().contains('@'))
    {
        return Err("expected an HTTP proxy without embedded credentials".into());
    }
    let mut stream = tokio::net::TcpStream::connect((
        uri.host().ok_or("missing proxy host")?,
        uri.port_u16().unwrap_or(80),
    ))
    .await?;
    stream
        .write_all(b"CONNECT ws.kraken.com:443 HTTP/1.1\r\nHost: ws.kraken.com:443\r\n\r\n")
        .await?;
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() >= 16384 {
            return Err("oversized CONNECT response".into());
        }
        header.push(stream.read_u8().await?);
    }
    if header.split(|&b| b == b' ').nth(1) != Some(b"200") {
        return Err("proxy rejected Kraken CONNECT".into());
    }
    let connector = if let Some(path) = std::env::var_os("SSL_CERT_FILE") {
        let certs = CertificateDer::pem_file_iter(path)?.collect::<Result<Vec<_>, _>>()?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(certs);
        let tls = rustls::ClientConfig::builder_with_provider(
            rustls::crypto::CryptoProvider::get_default()
                .ok_or("missing TLS provider")?
                .clone(),
        )
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
        Some(Connector::Rustls(std::sync::Arc::new(tls)))
    } else {
        None
    };
    Ok(client_async_tls_with_config(url, stream, None, connector)
        .await?
        .0)
}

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
            include_trade_snapshot: false,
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
    #[error("event sink failed: {0}")]
    Sink(#[source] Box<dyn std::error::Error + Send + Sync>),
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

        let receipt = std::cell::Cell::new(None);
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
                local_receipt_ts_ns: receipt.get().unwrap_or_else(now_utc_ns),
                payload,
            };
            *events_seq += 1;
            *total += 1;
            cb(&ev).map_err(RecorderError::Sink)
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
                connect_feed(&self.cfg.ws_url),
            )
            .await;

            let mut ws = match connect_res {
                Ok(Ok(stream)) => {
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
                    )?;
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

                receipt.set(Some(now_utc_ns()));
                match frame {
                    Message::Text(text) => {
                        let parsed = match parse_kraken_v2_message(&text) {
                            Ok(m) => m,
                            Err(e) => {
                                stats.parse_errors += 1;
                                disconnect_reason = Some(format!("invalid frame: {e}"));
                                break;
                            }
                        };

                        match &parsed {
                            KrakenMessage::BookSnapshot { symbol, .. }
                            | KrakenMessage::BookUpdate { symbol, .. }
                            | KrakenMessage::Trades { symbol, .. }
                                if symbol != &self.cfg.symbol =>
                            {
                                disconnect_reason = Some(format!("unexpected symbol {symbol}"));
                                break;
                            }
                            _ => {}
                        }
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
                                )?;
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
                                if !success {
                                    disconnect_reason = Some("unsubscribe rejected".into());
                                    break;
                                }
                                if channel.as_deref() == Some("book") {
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
                                    if matches!(e, OrderBookError::ChecksumMismatch { .. }) {
                                        stats.checksum_failures += 1;
                                    }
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
                                    )?;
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
                                )?;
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
                                // Persist only validated updates or an explicit invalidation.
                                if let Err(e) =
                                    book.apply_update(&bids, &asks, checksum, exchange_ts_ns)
                                {
                                    if matches!(e, OrderBookError::ChecksumMismatch { .. }) {
                                        stats.checksum_failures += 1;
                                    }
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
                                    )?;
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
                                    )?;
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
                                )?;
                            }
                            // Historical prints must never execute newly submitted orders.
                            KrakenMessage::Trades {
                                is_snapshot: true, ..
                            } => {}
                            KrakenMessage::Trades { symbol, trades, .. } => {
                                for (trade, ts_ns) in trades {
                                    if self.cfg.max_events.is_some_and(|n| stats.total_events >= n)
                                    {
                                        return Ok(stats);
                                    }
                                    stats.trades += 1;
                                    emit(
                                        &mut seq,
                                        &mut stats.total_events,
                                        &symbol,
                                        ts_ns,
                                        EventPayload::Trade(trade),
                                        &mut on_event,
                                    )?;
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

            receipt.set(None);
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
            )?;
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
        on_event(&ev).map_err(RecorderError::Sink)?;
        tokio::time::sleep(sleep_dur).await;
        *backoff = (*backoff * 2).min(self.cfg.max_backoff);
        Ok(())
    }
}

fn now_utc_ns() -> i64 {
    Utc::now().timestamp_nanos_opt().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn malformed_frame_requires_new_connection_and_snapshot() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = KrakenRecorderConfig {
            ws_url: format!("ws://{}", listener.local_addr().unwrap()),
            duration: Duration::from_secs(5),
            initial_backoff: Duration::from_millis(1),
            max_events: Some(9),
            ..Default::default()
        };
        let server = tokio::spawn(async move {
            for attempt in 0..2 {
                let (socket, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
                for _ in 0..2 {
                    ws.next().await.unwrap().unwrap();
                }
                let fixture =
                    crate::generate_synthetic_btcusd_events(&crate::SyntheticFixtureConfig {
                        steps: 1,
                        ..Default::default()
                    });
                let EventPayload::BookSnapshot {
                    bids,
                    asks,
                    checksum,
                    ..
                } = &fixture[0].payload
                else {
                    panic!()
                };
                let snapshot = serde_json::json!({"channel":"book","type":"snapshot","data":[{"symbol":"BTC/USD","bids":bids,"asks":asks,"checksum":checksum}]});
                ws.send(Message::text(snapshot.to_string())).await.unwrap();
                if attempt == 0 {
                    ws.send(Message::text("{")).await.unwrap();
                } else {
                    let bad = serde_json::json!({"channel":"book","type":"update","data":[{"symbol":"BTC/USD","checksum":checksum.unwrap()^1}]});
                    ws.send(Message::text(bad.to_string())).await.unwrap();
                    let unsub = ws.next().await.unwrap().unwrap();
                    assert!(unsub.to_text().unwrap().contains("unsubscribe"));
                    ws.send(Message::text(
                        r#"{"method":"unsubscribe","success":true,"result":{"channel":"book"}}"#,
                    ))
                    .await
                    .unwrap();
                    let sub = ws.next().await.unwrap().unwrap();
                    assert!(sub.to_text().unwrap().contains(r#""subscribe""#));
                    ws.send(Message::text(snapshot.to_string())).await.unwrap();
                }
            }
        });
        let mut events = Vec::new();
        let stats = KrakenRecorder::new(cfg)
            .unwrap()
            .record(|ev| {
                events.push(ev.clone());
                Ok(())
            })
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(stats.checksum_failures, 1);
        assert!(matches!(
            events[6].payload,
            EventPayload::BookInvalidated { .. }
        ));
        assert!(matches!(
            events[8].payload,
            EventPayload::BookSnapshot { .. }
        ));
        assert_eq!(
            (stats.parse_errors, stats.reconnects, stats.book_snapshots),
            (1, 1, 3)
        );
        assert!(matches!(
            events[2].payload,
            EventPayload::ConnectionStatus {
                state: ConnectionState::Disconnected,
                ..
            }
        ));
        assert!(matches!(
            events[5].payload,
            EventPayload::BookSnapshot { .. }
        ));
    }

    #[tokio::test]
    async fn sink_error_stops_reconnect() {
        let recorder = KrakenRecorder::new(KrakenRecorderConfig {
            ws_url: "invalid".into(),
            ..Default::default()
        })
        .unwrap();
        assert!(matches!(
            recorder.record(|_| Err("disk full".into())).await,
            Err(RecorderError::Sink(_))
        ));
    }
}
