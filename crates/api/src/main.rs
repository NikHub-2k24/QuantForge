mod history;
mod live;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};
use quantforge_api::ApiStatus;
use quantforge_backtester::{
    BacktestConfig, BuyAndHoldStrategy, MovingAverageCrossoverStrategy, Strategy, run_after_prefix,
};
use quantforge_event_engine::{EventHandler, MarketView, ReplayConfig, ReplayEngine};
use quantforge_market_data::{EventPayload as P, MarketEvent};
use quantforge_orderbook::OrderBook;
use quantforge_storage::EventReader;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Semaphore;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Failure = (StatusCode, String);
const PAIRS: [&str; 3] = ["BTC/USD", "ETH/USD", "SOL/USD"];
const FIXTURE: &str = "fixtures/synthetic_btcusd.jsonl";
const JSON: [(axum::http::HeaderName, &str); 1] =
    [(axum::http::header::CONTENT_TYPE, "application/json")];
type Body = ([(axum::http::HeaderName, &'static str); 1], Bytes);

struct Research {
    datasets: Vec<Entry>,
    session: std::sync::Mutex<Option<Arc<Dataset>>>,
    feeds: live::Feeds,
    slots: Arc<Semaphore>,
}
struct Entry {
    info: Info,
    path: PathBuf,
}
#[derive(Serialize)]
struct Info {
    digest: String,
    symbol: String,
    synthetic: bool,
    source: String,
    count: usize,
    first: i64,
    last: i64,
}
struct Dataset {
    info: Info,
    events: Vec<MarketEvent>,
    replay: Bytes,
    offsets: Vec<Range<usize>>,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    dataset: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
}

fn receipt(e: &MarketEvent) -> i64 {
    e.local_receipt_ts_ns.div_euclid(1_000_000)
}

impl Research {
    fn dataset(&self, id: Option<&str>) -> Result<Arc<Dataset>, Failure> {
        let known = self.datasets.iter().find(|d| match id {
            Some(key) => key == d.info.digest,
            None => !d.info.synthetic,
        });
        let selected = known.map(|d| d.info.digest.as_str()).or(id);
        if let Some(key) = selected
            && key.len() == 64
            && key.bytes().all(|c| c.is_ascii_hexdigit())
        {
            let mut cached = self.session.lock().unwrap();
            if let Some(d) = cached.as_ref()
                && d.info.digest == key
            {
                return Ok(d.clone());
            }
            let path = known
                .map(|d| d.path.clone())
                .unwrap_or_else(|| Path::new("data/sessions").join(key));
            if (known.is_some() || path.join("session.json").is_file())
                && let Ok(data) = load(&path, 200_000)
                && data.info.digest == key
            {
                let d = Arc::new(data);
                *cached = Some(d.clone());
                return Ok(d);
            }
        }
        Err((
            StatusCode::NOT_FOUND,
            "Requested recording unavailable".into(),
        ))
    }
    fn select(&self, q: &Selection) -> Result<(Arc<Dataset>, Range<usize>), Failure> {
        let d = self.dataset(q.dataset.as_deref())?;
        let start = d
            .events
            .partition_point(|e| receipt(e) < q.from.unwrap_or(i64::MIN));
        let end = d
            .events
            .partition_point(|e| receipt(e) <= q.to.unwrap_or(i64::MAX));
        if start >= end {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                "No events in that UTC range".into(),
            ));
        }
        Ok((d, start..end))
    }
}

fn depth_view(book: &OrderBook, e: &MarketEvent) -> Value {
    let trade = match &e.payload {
        P::Trade(t) => Some(t.price),
        _ => None,
    };
    json!({"time":e.exchange_ts_ns.unwrap_or(e.local_receipt_ts_ns)/1_000_000,"trade":trade,"bids":book.top_bids(8),"asks":book.top_asks(8)})
}
struct Frames<'a> {
    data: &'a mut Vec<u8>,
    offsets: Vec<Range<usize>>,
}
impl EventHandler for Frames<'_> {
    type Error = serde_json::Error;
    fn on_market_event(&mut self, v: &MarketView<'_>) -> Result<(), Self::Error> {
        if !self.offsets.is_empty() {
            self.data.push(b',');
        }
        let start = self.data.len();
        serde_json::to_writer(&mut *self.data, &depth_view(v.orderbook, v.event))?;
        self.offsets.push(start..self.data.len());
        Ok(())
    }
}
fn write_frames(events: &[MarketEvent], data: &mut Vec<u8>) -> Result<Vec<Range<usize>>, Error> {
    let mut frames = Frames {
        data,
        offsets: Vec::new(),
    };
    let symbol = events.first().ok_or("Empty recording")?.symbol.clone();
    ReplayEngine::new(ReplayConfig {
        symbol,
        strict_book_validation: true,
        ..Default::default()
    })?
    .replay(events, &mut frames)?;
    Ok(frames.offsets)
}
fn load(path: &Path, limit: usize) -> Result<Dataset, Error> {
    let mut reader = EventReader::open_strict(path)?;
    let header = reader.header().clone();
    if !PAIRS.contains(&header.symbol.as_str()) {
        return Err("Unsupported pair".into());
    }
    let events = reader
        .by_ref()
        .take(limit + 1)
        .collect::<Result<Vec<_>, _>>()?;
    if events.is_empty() || events.len() > limit {
        return Err("Empty or over dashboard event budget".into());
    }
    if events
        .windows(2)
        .any(|w| w[0].local_receipt_ts_ns > w[1].local_receipt_ts_ns)
    {
        return Err("Receipt times regressed".into());
    }
    let digest = reader.digest()?.to_owned();
    let mut data = Vec::new();
    data.extend_from_slice(br#"{"digest":"#);
    serde_json::to_writer(&mut data, &digest)?;
    data.extend_from_slice(br#","frames":["#);
    let offsets = write_frames(&events, &mut data)?;
    data.extend_from_slice(br#"],"header":"#);
    serde_json::to_writer(&mut data, &header)?;
    data.push(b'}');
    let info = Info {
        digest,
        symbol: header.symbol,
        synthetic: header.is_synthetic,
        source: header.source.label().into(),
        count: events.len(),
        first: receipt(&events[0]),
        last: receipt(events.last().unwrap()),
    };
    Ok(Dataset {
        info,
        events,
        replay: data.into(),
        offsets,
    })
}
fn catalog(paths: Vec<PathBuf>, enabled: bool) -> Research {
    let mut datasets = Vec::<Entry>::new();
    for path in paths {
        match load(&path, 200_000) {
            Ok(d) if !datasets.iter().any(|r| r.info.digest == d.info.digest) => {
                datasets.push(Entry { info: d.info, path })
            }
            Ok(_) => {}
            Err(_) => eprintln!("Skipped unavailable or invalid recording"),
        }
    }
    datasets.sort_by_key(|d| {
        (
            d.info.synthetic,
            d.info.symbol != "BTC/USD",
            std::cmp::Reverse(d.info.count),
        )
    });
    Research {
        datasets,
        session: Default::default(),
        feeds: live::init(enabled),
        slots: Arc::new(Semaphore::new(2)),
    }
}

async fn timeline(
    State(s): State<Arc<Research>>,
    Query(q): Query<Selection>,
) -> Result<Body, Failure> {
    let (d, range) = s.select(&q)?;
    let times: Vec<_> = d.events[range.clone()].iter().map(receipt).collect();
    let trades:Vec<_>=d.events[range.clone()].iter().enumerate().filter_map(|(i,e)|match &e.payload{
        P::Trade(t)=>Some(json!({"index":i,"time":e.exchange_ts_ns.unwrap_or(e.local_receipt_ts_ns)/1_000_000,"trade":t.price,"qty":t.qty,"side":t.side})),_=>None
    }).collect();
    Ok((
        JSON,
        json!({"digest":d.info.digest,"start":range.start,"times":times,"trades":trades})
            .to_string()
            .into(),
    ))
}

#[derive(Deserialize)]
struct Page {
    dataset: String,
    index: usize,
}
async fn depth(State(s): State<Arc<Research>>, Query(p): Query<Page>) -> Result<Body, Failure> {
    let d = s.dataset(Some(&p.dataset))?;
    let offset = d
        .offsets
        .get(p.index)
        .ok_or((StatusCode::BAD_REQUEST, "Invalid depth index".into()))?;
    Ok((JSON, d.replay.slice(offset.clone())))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    strategy: String,
    fast: usize,
    slow: usize,
    capital: Option<Decimal>,
    allocation: Decimal,
    fee: u32,
    slippage: u32,
    latency: u32,
}

fn simulate(d: &Dataset, range: Range<usize>, p: Run) -> Result<Body, String> {
    if p.fast == 0
        || p.fast >= p.slow
        || p.slow > 10000
        || p.allocation <= Decimal::ZERO
        || p.allocation > Decimal::from(100)
        || p.fee > 500
        || p.slippage > 500
        || p.latency > 60000
    {
        return Err("Check windows, allocation, fees and latency".into());
    }
    let mut cfg = BacktestConfig {
        symbol: d.info.symbol.clone(),
        strict_book_validation: true,
        ..Default::default()
    };
    if let Some(cash) = p.capital {
        if cash <= Decimal::ZERO || cash > Decimal::from(1_000_000_000u32) {
            return Err("Invalid capital".into());
        }
        cfg.portfolio.initial_cash_usd = cash;
    }
    cfg.execution.taker_fee_bps = p.fee.into();
    cfg.execution.extra_taker_slippage_bps = p.slippage.into();
    cfg.execution.latency_ns = i64::from(p.latency) * 1_000_000;
    let size = p.allocation / Decimal::from(100);
    fn evaluate(
        d: &Dataset,
        r: &Range<usize>,
        cfg: &BacktestConfig,
        strategy: &mut impl Strategy,
    ) -> Result<quantforge_backtester::BacktestOutcome, String> {
        run_after_prefix(
            d.events[..r.end]
                .iter()
                .map(Ok::<_, std::convert::Infallible>),
            cfg,
            strategy,
            0,
            r.start,
        )
        .map_err(|e| e.to_string())
    }
    let mut out = match p.strategy.as_str() {
        "hold" => evaluate(d, &range, &cfg, &mut BuyAndHoldStrategy::new(size)),
        "cross" => evaluate(
            d,
            &range,
            &cfg,
            &mut MovingAverageCrossoverStrategy::new(p.fast, p.slow, size, 0),
        ),
        _ => return Err("Unknown strategy".into()),
    }?;
    if out.equity_curve.is_empty() {
        return Err("No synchronized portfolio marks in range".into());
    }
    out.report.input_sha256 = Some(d.info.digest.clone());
    // Serialize the native report and full curve without a second history tree.
    let mut data = Vec::new();
    data.extend_from_slice(br#"{"window":"#);
    serde_json::to_writer(&mut data,&json!({"start":range.start,"end":range.end,"first":receipt(&d.events[range.start]),"last":receipt(&d.events[range.end-1])})).map_err(|e|e.to_string())?;
    data.extend_from_slice(br#","report":"#);
    serde_json::to_writer(&mut data, &out.report).map_err(|e| e.to_string())?;
    data.extend_from_slice(br#","curve":"#);
    serde_json::to_writer(&mut data, &out.equity_curve).map_err(|e| e.to_string())?;
    data.push(b'}');
    Ok((JSON, data.into()))
}

async fn run(
    State(s): State<Arc<Research>>,
    Query(q): Query<Selection>,
    Json(p): Json<Run>,
) -> Result<Body, Failure> {
    let permit = s
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "Busy, retry shortly".into()))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let (d, r) = s.select(&q)?;
        simulate(&d, r, p).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Simulation failed".to_string(),
        )
    })?
}

async fn browser_guard(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let headers = req.headers();
    let foreign = headers
        .get("sec-fetch-site")
        .is_some_and(|v| v != "same-origin" && v != "none");
    let invalid_host = headers
        .get("host")
        .is_none_or(|v| v != "127.0.0.1:8787" && v != "localhost:8787");
    if foreign || invalid_host {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(req).await;
    response.headers_mut().insert(
        "x-content-type-options",
        axum::http::HeaderValue::from_static("nosniff"),
    );
    response
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let enabled = std::env::var("QF_LIVE").as_deref() != Ok("0");
    let mut paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if paths.is_empty() {
        if let Ok(entries) = std::fs::read_dir("data/recordings") {
            paths.extend(entries.flatten().map(|e| e.path()).filter(|p| {
                p.join("manifest.json").is_file() || p.extension().is_some_and(|e| e == "jsonl")
            }));
            paths.sort();
        }
        if Path::new("data/audit1830.jsonl").exists()
            && !Path::new("data/recordings/BTC-audit").exists()
        {
            paths.insert(0, "data/audit1830.jsonl".into())
        }
    }
    paths.insert(0, FIXTURE.into());
    let state = Arc::new(catalog(paths, enabled));
    let feeds = state.feeds.clone();
    let app = Router::new()
        .route("/api/history", get(history::list).post(history::candles))
        .route("/api/session", post(history::save))
        .route("/api/import", post(history::import))
        .route("/api/lab", get(history::status).post(history::lab))
        .route("/api/lab/cancel", post(history::cancel))
        .route("/api/health", get(|| async { Json(ApiStatus::default()) }))
        .route(
            "/api/datasets",
            get(|State(s): State<Arc<Research>>| async move {
                let mut datasets: Vec<_> = s.datasets.iter().map(|d| json!(d.info)).collect();
                datasets.extend(history::sessions());
                Json(json!({"pairs":PAIRS,"datasets":datasets}))
            }),
        )
        .route(
            "/api/replay",
            get(
                |State(s): State<Arc<Research>>, Query(q): Query<Selection>| async move {
                    if q.from.is_some() || q.to.is_some() {
                        return Err((StatusCode::BAD_REQUEST, "Use timeline for ranges".into()));
                    }
                    Ok((JSON, s.dataset(q.dataset.as_deref())?.replay.clone()))
                },
            ),
        )
        .route("/api/timeline", get(timeline))
        .route("/api/depth", get(depth))
        .route("/api/book", get(live::book))
        .route("/api/live", get(live::stream))
        .route("/api/backtest", post(run))
        .layer(axum::extract::DefaultBodyLimit::max(65536))
        .layer(axum::middleware::from_fn(browser_guard))
        .with_state(state);
    let server =
        async { axum::serve(tokio::net::TcpListener::bind("127.0.0.1:8787").await?, app).await };
    if enabled {
        tokio::select! {result=server=>result?,_=live::start(feeds)=>{}}
    } else {
        server.await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Research {
        catalog(
            vec![
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .join(FIXTURE),
            ],
            false,
        )
    }
    fn params(fast: usize) -> Run {
        Run {
            fast,
            slow: 16,
            strategy: "cross".into(),
            capital: None,
            allocation: 50.into(),
            fee: 26,
            slippage: 0,
            latency: 0,
        }
    }
    #[test]
    fn explicit_synthetic_only_and_strict_replay() {
        let s = fixture();
        assert!(s.dataset(None).is_err());
        assert!(s.dataset(Some("unknown")).is_err());
        let d = &s.dataset(Some(&s.datasets[0].info.digest)).unwrap();
        let v: Value = serde_json::from_slice(&d.replay).unwrap();
        assert_eq!(v["frames"].as_array().unwrap().len(), d.events.len());
        let mut invalid = d.events[..2].to_vec();
        invalid[1].seq += 1;
        assert!(write_frames(&invalid, &mut vec![]).is_err());
        if let P::BookSnapshot { checksum, .. } = &mut invalid[0].payload {
            *checksum = None;
        } else {
            panic!("expected fixture snapshot");
        }
        assert!(write_frames(&invalid[..1], &mut vec![]).is_err());
        assert!(simulate(d, 0..d.events.len(), params(16)).is_err());
        let result: Value =
            serde_json::from_slice(&simulate(d, 0..d.events.len(), params(5)).unwrap().1).unwrap();
        assert_eq!(result["report"]["input_sha256"], v["digest"]);
        assert!(!result["report"]["fills"].as_array().unwrap().is_empty());
    }
    #[test]
    fn receipt_window_is_inclusive_with_no_suffix_access() {
        let mut s = fixture();
        let d = load(&s.datasets[0].path, 200_000).unwrap();
        let mut q = Selection {
            dataset: Some(d.info.digest.clone()),
            from: Some(receipt(&d.events[30])),
            to: Some(receipt(&d.events[200])),
        };
        let (d, r) = s.select(&q).unwrap();
        assert!(r.start > 0 && r.end < d.events.len());
        assert!(receipt(&d.events[r.start - 1]) < q.from.unwrap());
        assert!(receipt(&d.events[r.end]) > q.to.unwrap());
        let before = simulate(&d, r.clone(), params(5)).unwrap().1;
        let v: Value = serde_json::from_slice(&before).unwrap();
        for mark in v["curve"].as_array().unwrap() {
            let ms = mark["timestamp_ns"].as_i64().unwrap() / 1_000_000;
            assert!((q.from.unwrap()..=q.to.unwrap()).contains(&ms));
        }
        drop(d);
        let d = Arc::get_mut(s.session.get_mut().unwrap().as_mut().unwrap()).unwrap();
        d.events[r.end].seq = 0;
        assert_eq!(before, simulate(d, r, params(5)).unwrap().1);
        q.to = Some(0);
        assert!(s.select(&q).is_err());
    }
}
