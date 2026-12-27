use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use quantforge_backtester::{BacktestConfig, MovingAverageCrossoverStrategy, run_backtest};
use quantforge_event_engine::{EventHandler, MarketView, ReplayConfig, ReplayEngine};
use quantforge_market_data::{SyntheticFixtureConfig, generate_synthetic_btcusd_events};
use std::hint::black_box;

struct NoopHandler;
impl EventHandler for NoopHandler {
    type Error = ();
    fn on_market_event(&mut self, _view: &MarketView<'_>) -> Result<(), Self::Error> {
        Ok(())
    }
}

fn bench_replay_and_orderbook(c: &mut Criterion) {
    let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
        seed: 42,
        steps: 5_000,
        ..Default::default()
    });
    let engine = ReplayEngine::new(ReplayConfig {
        symbol: "BTC/USD".to_string(),
        depth: 10,
        strict_book_validation: true,
    })
    .unwrap();

    let mut group = c.benchmark_group("replay_orderbook_crc32");
    group.throughput(Throughput::Elements(events.len() as u64));
    group.bench_function("5000_steps_validated_book", |b| {
        b.iter(|| {
            let mut h = NoopHandler;
            let stats = engine.replay(black_box(&events), &mut h).unwrap();
            black_box(stats)
        });
    });
    group.finish();
}

fn bench_full_backtest(c: &mut Criterion) {
    let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
        seed: 42,
        steps: 5_000,
        ..Default::default()
    });
    // Isolate event-loop throughput from bootstrap iterations.
    let cfg = BacktestConfig {
        monte_carlo: None,
        ..Default::default()
    };

    let mut group = c.benchmark_group("full_backtest_ma_cross");
    group.throughput(Throughput::Elements(events.len() as u64));
    group.bench_function("5000_steps_ma_crossover", |b| {
        b.iter(|| {
            let mut strat = MovingAverageCrossoverStrategy::default();
            let out = run_backtest(black_box(&events), black_box(&cfg), &mut strat).unwrap();
            black_box(out.report.metrics.final_equity_usd)
        });
    });
    group.finish();
}

fn bench_update_and_storage(c: &mut Criterion) {
    use quantforge_market_data::{EventPayload, EventSource};
    use quantforge_orderbook::OrderBook;
    use quantforge_storage::{EventReader, sha256_sidecar_path, write_events_jsonl};
    let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
        seed: 42,
        steps: 5000,
        ..Default::default()
    });
    let mut book = OrderBook::new("BTC/USD", 10).unwrap();
    let EventPayload::BookSnapshot {
        bids,
        asks,
        checksum,
        ..
    } = &events[0].payload
    else {
        unreachable!()
    };
    book.apply_snapshot(bids, asks, *checksum, None).unwrap();
    let updates: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.payload {
            EventPayload::BookUpdate {
                bids,
                asks,
                checksum,
            } => Some((bids, asks, *checksum)),
            _ => None,
        })
        .collect();
    let mut group = c.benchmark_group("book_updates");
    group.throughput(Throughput::Elements(updates.len() as u64));
    group.bench_function("crc32", |b| {
        b.iter_batched(
            || book.clone(),
            |mut book| {
                for &(bids, asks, checksum) in &updates {
                    book.apply_update(bids, asks, checksum, None).unwrap();
                }
                black_box(book)
            },
            criterion::BatchSize::SmallInput,
        )
    });
    group.finish();
    let path = std::env::temp_dir().join(format!("quantforge-bench-{}.jsonl", std::process::id()));
    write_events_jsonl(
        &path,
        "BTC/USD",
        EventSource::SyntheticFixture,
        &events,
        Some(0),
    )
    .unwrap();
    let mut group = c.benchmark_group("jsonl_read");
    group.throughput(Throughput::Bytes(path.metadata().unwrap().len()));
    group.bench_function("decode_sha256", |b| {
        b.iter(|| {
            let mut reader = EventReader::open(&path, true).unwrap();
            for event in &mut reader {
                black_box(event.unwrap());
            }
            black_box(reader.digest().unwrap());
        })
    });
    group.finish();
    std::fs::remove_file(sha256_sidecar_path(&path)).unwrap();
    std::fs::remove_file(path).unwrap();
}

criterion_group!(
    benches,
    bench_update_and_storage,
    bench_replay_and_orderbook,
    bench_full_backtest
);
criterion_main!(benches);
