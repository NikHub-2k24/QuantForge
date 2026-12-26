# Milestone 1 recovery

**Milestone 1 passed offline and live Kraken validation.** Work continued from 6ae1279 on feat/milestone-1-core-engine. The proxy-enabled recorder is at c1d6b71. All compilation and measurements ran in Codex Cloud on Linux, with two CPU cores, 8 GiB RAM, two Cargo jobs and Rust 1.101.0.

## Audit and completed work

The pushed baseline contained 11 crates, CI for Ubuntu and Windows, Criterion, Kraken reconnect handling, BacktestConfig equality, property tests and a checked-in synthetic fixture. The baseline passed formatting, strict Clippy and 26 tests, one more than previously reported.

- market-data and orderbook implement Kraken snapshots, incremental updates, trades and top-ten CRC32. Recovery now handles malformed frames and failed event writes explicitly. Historical trade snapshots cannot generate fills. Receipt time is shared across prints from one frame. The recorder CLI fails on a status-only session.
- storage and event-engine implement JSONL streaming, symbol and source checks, contiguous strict sequence validation, nondecreasing receipt time, optional pacing and book invalidation. Strict CLI commands require finalized SHA-256 sidecars.
- execution-simulator and backtester implement market and limit simulation, cancellation, latency, liquidity tracking, passive queues and two strategies. Added slippage price protection, cancellation across gaps and final passive fill marking. Unbookable fills abort reports.
- portfolio and risk contain working weighted-cost accounting, basic limits and partial analytics, stress parameters, chronological split helpers and seeded bootstrap. Advanced research and risk work remains in [Milestone 2 and later](ROADMAP.md).
- cli implements record, generate-fixture, inspect and replay. api and python-bindings are scaffolds. No HTTP service, Python SDK, Parquet, DuckDB or dashboard is present.

## Verification

Formatting, strict all-target Clippy, 32 workspace tests and the optimized build passed. The loopback WebSocket test exercised malformed input, reconnect, a bad CRC, unsubscribe, resubscribe and recovery. The embedded Kraken reference checksum was 3310070434. The offline verification script is included in the CI workflow. [Hosted CI for e113ea5](https://github.com/NikHub-2k24/QuantForge-1/actions/runs/51932138113) passed on both Ubuntu and Windows.

The synthetic seed-42 run reproduced the tracked fixture digest `7a7532d722bab3b22252aa37cdf9e7e3597fbcb75393154065f80d82b1eaec18`. Strict inspection counted 1 snapshot, 400 updates and 286 trades with zero checksum failures. Tampering failed SHA-256 verification. A deliberately corrupted fixture failed strict CRC validation and recovered to a second snapshot in diagnostic mode.

Unpaced and 1000× runs produced identical JSON and CSV bytes. Python Decimal independently reconciled cash, positions, fees and equity from exported fills. On synthetic USD 100,000 starting capital, MA crossover had four simulated fills and closed at USD 99,499.9652. Buy-and-hold had one and closed at USD 99,766.2011. These are accounting checks only.

The final release build repeated the live test on 167 new events, including 158 book updates and six trades. Both captures had zero CRC failures, parser errors, reconnects and timestamp regressions. All 159 additional CRCs matched independently. Both strategies again reproduced identical reports. All 32 tests and strict Clippy passed locally in Codex Cloud.

## Measurements

Seed 42, depth 10, 5,000 steps, 8,489 synthetic events. Criterion central estimates and reported intervals from 10 samples, 1 s warm-up and 3 s target per case. Shared machines vary. These are throughput measurements, with no exchange or network latency included.

| Case | Batch time | Rate and interval |
| --- | ---: | ---: |
| Incremental book with CRC | 24.357 ms | 205.28k updates/s (188.41–222.12k) |
| JSONL decode with SHA-256, warm file cache | 53.444 ms | 152.69 MiB/s (147.53–158.98) |
| Validated in-memory replay | 24.984 ms | 339.77k events/s (325.77–348.11k) |
| MA backtest, bootstrap disabled | 50.415 ms | 168.38k events/s (159.95–172.90k) |

Replay averaged 2.94 µs/event from batch time. This is not a tail-latency estimate. One separate Linux release CLI run sampled /proc VmHWM at approximately 1 ms intervals. Strict inspection took 0.078 s and peaked at 3,556 KiB sampled RSS. MA replay with bootstrap, repeat verification and exports took 0.252 s and peaked at 7,556 KiB. Sampling can miss the final peak.

## Known limitations and next steps

1. The initial DNS and proxy failures were resolved by granting ws.kraken.com and docs.kraken.com on the running cloud instance and using HTTP CONNECT with verified TLS. The official checksum guide confirmed the top-ten rule and reference CRC. A 15-second public BTC/USD capture produced 811 events including one snapshot, 778 updates and 30 trades. All 779 book checksums also matched an independent Python Decimal and zlib reconstruction. Both simulated strategies replayed byte-for-byte. SHA-256 was `7daa747dc33767c287e311ef6488ebbb2cd5122aa3568ae13536645b3e085065`. Captures remain in ignored cloud storage.
2. Inspect and replay stream input, but backtests retain fills, trade IDs and equity history. The generator also builds its fixture in memory. Configurable memory limits and out-of-core analytics remain open. Sequence checks cannot detect exchange messages lost before local numbering. CRC covers only the top ten levels.
3. Repeat with `python3 scripts/verify_live.py`. Short captures verify transport and reconstruction only. See the Milestone 2 validation below. See [assumptions](ARCHITECTURE.md).

## Resume in Codex Cloud

Use the environment exports and setup in README.md. Verify the current branch and clean status before updating. Keep captures in ignored data/ and avoid overwriting an earlier capture.

```bash
git status -sb
git fetch origin feat/milestone-1-core-engine
git merge --ff-only FETCH_HEAD
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
python3 scripts/verify_offline.py
python3 scripts/profile_cli.py
cargo bench -p quantforge-backtester --bench replay_bench -- --sample-size 10 --warm-up-time 1 --measurement-time 3
```

## Milestone 2 implementation

Backtests now reserve pending cash, fees and inventory. Three targeted tests passed for competing orders and IOC price protection. Configure the default 100 bps cap with `--buy-protection-bps`.
Daily metrics now suppress short histories and report annualized return, volatility, Sharpe, Sortino, Calmar, 95% historical VaR and Expected Shortfall. Added fee-inclusive round trips, win rate and profit factor. All five risk tests passed.

Delayed cancellations, passive price-time ordering and shared displayed queue depletion are implemented. Simulated orders remain executable until cancellation takes effect. All 40 workspace tests, formatting, strict Clippy, release compilation and independent offline reconciliation passed in Codex Cloud. Both saved Kraken captures passed repeat verification for both strategies after the changes.

Run `python3 scripts/compare.py fixtures/synthetic_btcusd.jsonl data/new-comparison` after building release. The six synthetic scenarios returned identical comparison CSVs in debug and release builds. Baseline, doubled fees and 500 ms latency respectively produced net USD PnL of −233.80, −467.80 and −233.70 for buy-and-hold and −500.03, −1018.11 and −500.90 for MA crossover. These are regression checks only. Daily analytics were tested with constructed histories. The short Kraken captures cannot validate long-horizon estimates. Resume with the remaining execution and accounting work in ROADMAP.md.

### Milestone 2 execution profiles

Verified BTC/USD constraints against Kraken's public instrument snapshot. Added optional venue JSON, simulated rolling fee tiers, size-dependent impact and reversal reconciliation. Formatting, strict workspace Clippy, 45 tests, release build and offline verification passed at e4f0f8b. The reversal test reconciles a partial exit, long-to-short and short-to-long reversals, and a final close net of fees.

Run python3 scripts/verify_venue.py with the synthetic fixture and both saved captures. Six deterministic buy-and-hold runs independently verified tick and lot alignment and fee arithmetic for 24 simulated fills across baseline and illustrative stress settings. The 10 bps impact and USD 1 tier threshold deliberately exercise the model. They are not exchange estimates. Calibration of simulated impact requires additional execution observations.

### Milestone 2 functional validation

The release daily-risk command at 1070e87 passed 28 comparisons against independent Python Decimal calculations. The 2,192 BTC/USD observations from 2020 through 2025 yielded 2,191 daily returns. Annualized return, volatility, Sharpe, Sortino, Calmar, 95% historical VaR and Expected Shortfall matched within 1e-10 relative or absolute tolerance over the full span and separately for 2020–21, 2022–23 and 2024–25. All 46 workspace tests passed, as did formatting, strict Clippy and the release build.

Kraken WS returned ten daily candles and the published cloud policy denied api.kraken.com. For the independent research check, the source was Coin Metrics, Inc., [Community BTC archive](https://github.com/coinmetrics/data/blob/f1a36afb962731c387bb03982758ab0103063da5/csv/btc.csv), time and PriceUSD columns, [CC BY-NC 4.0](https://creativecommons.org/licenses/by-nc/4.0/). Source CSV SHA-256 was `06495ff8e643432e6948b7b4686ce44fc106217287dabdc1b38351d9ddec46c3`. No dataset is bundled. Use appropriately licensed data for commercial work.

This completes the functional execution, accounting and risk checks for Milestone 2. The historical cross-check validates formulas only. Queue position and market impact remain model assumptions without empirical execution calibration. Next development is Milestone 3 storage, beginning with lossless JSONL to Parquet round trips.

## Milestone 3 in progress

Cloud checkout started at 19442f0. Added Rust Parquet with Snappy and a pinned Python DuckDB dependency for analytical queries. Next validate partitioned conversion, bounded replay input, corruption rejection and measured storage performance.

A 687-event fixture converted to Snappy Parquet, passed direct strict inspection and restored byte-for-byte. The CLI now accepts a dataset directory for replay, records the input fingerprint and can enforce an event budget. Multiday, corruption and release checks pending.

DuckDB daily summaries and one-minute OHLCV queries passed independent checks on synthetic and captured Kraken logs. A two-day 13,740-event stress log split into 14 files with a 1 MiB batch. Restored bytes, repeated replay, date pruning, 40 candles and corruption checks passed. Added explicit strategy parameters to reports and moved portfolio histories without cloning them.
