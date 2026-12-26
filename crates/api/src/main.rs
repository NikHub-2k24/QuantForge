use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use quantforge_api::ApiStatus;
use quantforge_backtester::{
    BacktestConfig, BuyAndHoldStrategy, MovingAverageCrossoverStrategy, run_backtest,
};
use quantforge_event_engine::{EventHandler, MarketView, ReplayConfig, ReplayEngine};
use quantforge_market_data::{
    EventPayload as P, KrakenRecorder, KrakenRecorderConfig, MarketEvent,
};
use quantforge_orderbook::OrderBook;
use quantforge_storage::EventReader;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, watch};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Live = Option<(Instant, Value)>;
#[derive(Clone)]
struct Research {
    events: Arc<Vec<MarketEvent>>,
    replay: Bytes,
    digest: String,
    live: watch::Receiver<Live>,
    slots: Arc<Semaphore>,
}

fn frame(book: &mut OrderBook, e: &MarketEvent) -> Result<Value, Error> {
    let ts = e.exchange_ts_ns;

    match &e.payload {
        P::BookSnapshot {
            bids,
            asks,
            checksum,
            ..
        } => book.apply_snapshot(bids, asks, *checksum, ts)?,
        P::BookUpdate {
            bids,
            asks,
            checksum,
        } => book.apply_update(bids, asks, *checksum, ts)?,

        P::BookInvalidated { .. } | P::ConnectionStatus { .. } => book.reset(),
        _ => {}
    }
    Ok(depth_view(book, e))
}

fn depth_view(book: &OrderBook, e: &MarketEvent) -> Value {
    let trade = match &e.payload {
        P::Trade(t) => Some(t.price),
        _ => None,
    };
    json!({"time":e.exchange_ts_ns.unwrap_or(e.local_receipt_ts_ns)/1_000_000,"trade":trade,"bids":book.top_bids(8),"asks":book.top_asks(8)})
}

struct Frames<'a>(&'a mut Vec<u8>);
impl EventHandler for Frames<'_> {
    type Error = serde_json::Error;
    fn on_market_event(&mut self, view: &MarketView<'_>) -> Result<(), Self::Error> {
        if view.seq > 1 {
            self.0.push(b',');
        }
        serde_json::to_writer(&mut *self.0, &depth_view(view.orderbook, view.event))
    }
}

fn write_frames(events: &[MarketEvent], data: &mut Vec<u8>) -> Result<(), Error> {
    ReplayEngine::new(ReplayConfig {
        strict_book_validation: true,
        ..Default::default()
    })?
    .replay(events, &mut Frames(data))?;
    Ok(())
}

async fn feed(tx: watch::Sender<Live>) {
    loop {
        let mut book = OrderBook::new("BTC/USD", 10).unwrap();
        let recorder = KrakenRecorder::new(KrakenRecorderConfig {
            duration: Duration::from_secs(86400),
            ..Default::default()
        })
        .unwrap();
        let result = recorder
            .record(|e| {
                let view = frame(&mut book, e)?;
                if matches!(
                    e.payload,
                    P::BookSnapshot { .. }
                        | P::BookUpdate { .. }
                        | P::BookInvalidated { .. }
                        | P::ConnectionStatus { .. }
                ) {
                    tx.send_replace(book.is_synchronized().then(|| (Instant::now(), view)));
                }
                Ok(())
            })
            .await;
        tx.send_replace(None);
        if let Err(err) = result {
            eprintln!("Public feed: {err}");
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    strategy: String,
    fast: usize,
    slow: usize,
    allocation: u32,
    fee: u32,
    slippage: u32,
    latency: u32,
}

fn simulate(state: &Research, p: Run) -> Result<Json<Value>, String> {
    if p.fast == 0
        || p.fast >= p.slow
        || p.slow > 10000
        || !(1..=100).contains(&p.allocation)
        || p.fee > 500
        || p.slippage > 500
        || p.latency > 60000
    {
        return Err("Check windows, allocation, fees and latency".into());
    }
    let mut cfg = BacktestConfig {
        strict_book_validation: true,
        ..Default::default()
    };
    cfg.execution.taker_fee_bps = p.fee.into();
    cfg.execution.extra_taker_slippage_bps = p.slippage.into();
    cfg.execution.latency_ns = i64::from(p.latency) * 1_000_000;
    let size = Decimal::new(p.allocation.into(), 2);
    let mut out = match p.strategy.as_str() {
        "hold" => run_backtest(&state.events, &cfg, &mut BuyAndHoldStrategy::new(size)),
        "cross" => run_backtest(
            &state.events,
            &cfg,
            &mut MovingAverageCrossoverStrategy::new(p.fast, p.slow, size, 0),
        ),
        _ => return Err("Unknown strategy".into()),
    }
    .map_err(|e| e.to_string())?;
    out.report.input_sha256 = Some(state.digest.clone());
    Ok(Json(json!({"report":out.report,"curve":out.equity_curve})))
}

async fn run(
    State(state): State<Research>,
    Json(p): Json<Run>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "Busy, retry shortly".into()))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        simulate(&state, p)
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Simulation failed".to_string(),
        )
    })?
    .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))
}

fn load(path: String, live: watch::Receiver<Live>) -> Result<Research, Error> {
    let mut reader = EventReader::open_strict(path)?;
    let header = reader.header().clone();
    if header.symbol != "BTC/USD" {
        return Err("Expected BTC/USD".into());
    }
    let events = reader.by_ref().take(10001).collect::<Result<Vec<_>, _>>()?;
    if events.is_empty() || events.len() > 10000 {
        return Err("Dashboard accepts 1–10000 events".into());
    }
    let digest = reader.digest()?.to_string();
    // Serialize one depth frame at a time. Keep stable, sorted response keys.
    let mut data = Vec::new();
    data.extend_from_slice(br#"{"digest":"#);
    serde_json::to_writer(&mut data, &digest)?;
    data.extend_from_slice(br#","frames":["#);
    write_frames(&events, &mut data)?;
    data.extend_from_slice(br#"],"header":"#);
    serde_json::to_writer(&mut data, &json!(header))?;
    data.push(b'}');
    let replay = Bytes::from(data);
    Ok(Research {
        events: Arc::new(events),
        replay,
        digest,
        live,
        slots: Arc::new(Semaphore::new(2)),
    })
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let (tx, rx) = watch::channel(None);
    let state = load(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "fixtures/synthetic_btcusd.jsonl".into()),
        rx,
    )?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8787").await?;
    let app = Router::new()
        .route("/api/health", get(|| async { Json(ApiStatus::default()) }))
        .route(
            "/api/replay",
            get(|State(s): State<Research>| async move {
                (
                    [(axum::http::header::CONTENT_TYPE, "application/json")],
                    s.replay,
                )
            }),
        )
        .route(
            "/api/book",
            get(|State(s): State<Research>| async move {
                Json(
                    s.live
                        .borrow()
                        .as_ref()
                        .filter(|(t, _)| t.elapsed() < Duration::from_secs(10))
                        .map(|(_, v)| v.clone()),
                )
            }),
        )
        .route("/api/backtest", post(run))
        .with_state(state);
    let server = async { axum::serve(listener, app).await };
    if std::env::var("QF_LIVE").as_deref() == Ok("1") {
        tokio::select! { result=server=>result?, _=feed(tx)=>{} }
    } else {
        server.await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verified_replay_and_simulation() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/synthetic_btcusd.jsonl"
        );
        let s = load(path.into(), watch::channel(None).1).unwrap();
        let v: Value = serde_json::from_slice(&s.replay).unwrap();
        assert_eq!(v["frames"].as_array().unwrap().len(), s.events.len());
        let mut invalid = s.events[..2].to_vec();
        invalid[1].seq += 1;
        assert!(write_frames(&invalid, &mut vec![]).is_err());
        if let P::BookSnapshot { checksum, .. } = &mut invalid[0].payload {
            *checksum = None;
        } else {
            panic!("expected fixture snapshot");
        }
        assert!(write_frames(&invalid[..1], &mut vec![]).is_err());
        let params = |fast| Run {
            fast,
            slow: 16,
            strategy: "cross".into(),
            allocation: 50,
            fee: 26,
            slippage: 0,
            latency: 0,
        };
        assert!(simulate(&s, params(16)).is_err());
        let result = simulate(&s, params(5)).unwrap().0;
        assert_eq!(result["report"]["input_sha256"], v["digest"]);
        assert!(!result["report"]["fills"].as_array().unwrap().is_empty());
    }
}
