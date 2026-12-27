//! Public depth and recent trade snapshots. No order routing or account access.
use super::*;
use axum::response::sse::{Event, Sse};
use quantforge_market_data::{KrakenRecorder, KrakenRecorderConfig};
use std::{
    collections::VecDeque,
    convert::Infallible,
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Feed {
    status: &'static str,
    depth: Option<(Instant, Value)>,
    trades: VecDeque<Value>,
    retries: u64,
}

impl Feed {
    fn reset(&mut self, status: &'static str) {
        self.status = status;
        self.depth = None;
        self.trades.clear();
    }
    fn current(&self) -> Option<&Value> {
        self.depth
            .as_ref()
            .filter(|(t, _)| t.elapsed() < Duration::from_secs(10))
            .map(|(_, d)| d)
    }
    fn snapshot(&self) -> Value {
        let book = self.current();
        let status = if book.is_some() {
            "Connected"
        } else if self.depth.is_some() {
            "Stale"
        } else {
            self.status
        };
        json!({"status":status,"book":book,"trades":self.trades,"retries":self.retries})
    }
}

type Shared = Arc<Mutex<Feed>>;
pub(super) type Feeds = BTreeMap<String, Shared>;
pub(super) fn init(enabled: bool) -> Feeds {
    PAIRS
        .iter()
        .map(|s| {
            (
                s.to_string(),
                Arc::new(Mutex::new(Feed {
                    status: if enabled { "Connecting" } else { "Disabled" },
                    ..Default::default()
                })),
            )
        })
        .collect()
}

async fn listen(symbol: String, shared: Shared) {
    loop {
        let mut book = OrderBook::new(&symbol, 10).unwrap();
        let recorder = KrakenRecorder::new(KrakenRecorderConfig {
            symbol: symbol.clone(),
            duration: Duration::from_secs(86400),
            ..Default::default()
        })
        .unwrap();
        let result=recorder.record(|e|{
            let mut feed=shared.lock().unwrap();
            let ts=e.exchange_ts_ns;
            match &e.payload{
                P::BookSnapshot{bids,asks,checksum,..}=>book.apply_snapshot(bids,asks,*checksum,ts)?,
                P::BookUpdate{bids,asks,checksum}=>book.apply_update(bids,asks,*checksum,ts)?,
                P::Trade(t) if book.is_synchronized()=>{
                    if feed.trades.len()>=500 {feed.trades.pop_front();}
                    feed.trades.push_back(json!({"time":ts.unwrap_or(e.local_receipt_ts_ns)/1_000_000,"trade":t.price,"qty":t.qty,"side":t.side}));
                    return Ok(());
                }
                P::BookInvalidated{..}|P::ConnectionStatus{..}=>{
                    book.reset();
                    if matches!(e.payload,P::ConnectionStatus{state:quantforge_market_data::ConnectionState::Connected,..}){
                        feed.reset("Awaiting snapshot");
                    }else{
                        feed.retries+=1;
                        feed.reset("Resynchronizing");
                    }
                    return Ok(());
                }
                _=>return Ok(())
            }
            feed.depth=Some((Instant::now(),depth_view(&book,e)));
            Ok(())
        }).await;
        {
            let mut feed = shared.lock().unwrap();
            feed.reset("Reconnecting");
            feed.retries += 1;
        }
        if result.is_err() {
            eprintln!("{symbol} public stream interrupted");
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

pub(super) async fn start(feeds: Feeds) {
    futures_util::future::join_all(feeds.into_iter().map(|(s, f)| listen(s, f))).await;
}

#[derive(Deserialize)]
pub(super) struct Pair {
    symbol: Option<String>,
}
fn lookup(s: &Research, q: Pair) -> Result<Shared, StatusCode> {
    s.feeds
        .get(q.symbol.as_deref().unwrap_or(PAIRS[0]))
        .cloned()
        .ok_or(StatusCode::BAD_REQUEST)
}

pub(super) async fn book(
    State(s): State<Arc<Research>>,
    Query(q): Query<Pair>,
) -> Result<Json<Option<Value>>, StatusCode> {
    Ok(Json(lookup(&s, q)?.lock().unwrap().current().cloned()))
}

pub(super) async fn stream(
    State(s): State<Arc<Research>>,
    Query(q): Query<Pair>,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    let shared = lookup(&s, q)?;
    let timer = tokio::time::interval(Duration::from_millis(500));
    let stream = futures_util::stream::unfold((timer, shared), |(mut timer, shared)| async move {
        timer.tick().await;
        let data = shared.lock().unwrap().snapshot();
        Some((
            Ok::<_, Infallible>(Event::default().data(data.to_string())),
            (timer, shared),
        ))
    });
    Ok((
        [
            ("x-accel-buffering", "no"),
            ("cache-control", "no-cache, no-transform"),
        ],
        Sse::new(stream),
    ))
}

#[test]
fn stale_depth_and_reconnect_do_not_expose_old_levels() {
    let mut feed = Feed {
        depth: Some((
            Instant::now() - Duration::from_secs(11),
            json!({"asks":[1]}),
        )),
        ..Default::default()
    };
    assert_eq!(feed.snapshot()["status"], "Stale");
    assert!(feed.current().is_none());
    feed.trades.push_back(json!(1));
    feed.reset("Reconnecting");
    assert!(feed.depth.is_none() && feed.trades.is_empty());
}
