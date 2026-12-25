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

criterion_group!(benches, bench_replay_and_orderbook, bench_full_backtest);
criterion_main!(benches);
