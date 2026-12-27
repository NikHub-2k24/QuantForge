# QuantForge development progress

See the [pre-release audit](AUDIT.md) for corrected defects and remaining release gates.

**Milestones 1–7 are functionally complete.** See [real-data validation](#milestone-7-validation) and [release instructions](RELEASE.md).

## Milestone 1 recovery

**Milestone 1 passed offline and live Kraken validation.** Work continued from 6ae1279 on feat/milestone-1-core-engine. The proxy-enabled recorder is at c1d6b71. All compilation and measurements ran in Codex Cloud on Linux, with two CPU cores, 8 GiB RAM, two Cargo jobs and Rust 1.101.0.

## Audit and completed work

The pushed baseline contained 11 crates, CI for Ubuntu and Windows, Criterion, Kraken reconnect handling, BacktestConfig equality, property tests and a checked-in synthetic fixture. The baseline passed formatting, strict Clippy and 26 tests, one more than previously reported.

- market-data and orderbook implement Kraken snapshots, incremental updates, trades and top-ten CRC32. Recovery now handles malformed frames and failed event writes explicitly. Historical trade snapshots cannot generate fills. Receipt time is shared across prints from one frame. The recorder CLI fails on a status-only session.
- storage and event-engine implement JSONL streaming, symbol and source checks, contiguous strict sequence validation, nondecreasing receipt time, optional pacing and book invalidation. Strict CLI commands require finalized SHA-256 sidecars.
- execution-simulator and backtester implement market and limit simulation, cancellation, latency, liquidity tracking, passive queues and two strategies. Added slippage price protection, cancellation across gaps and final passive fill marking. Unbookable fills abort reports.
- portfolio and risk contain working weighted-cost accounting, basic limits and partial analytics, stress parameters, chronological split helpers and seeded bootstrap. Advanced research and risk work remains in [Milestone 2 and later](ROADMAP.md).
- The CLI supports recording, fixture generation, inspection, replay, packing and unpacking. Python bindings expose replay and research workflows. Axum and Next.js provide the research workspace.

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
2. Inspect and replay stream input, but backtests retain fills, trade IDs and equity history. The generator also builds its fixture in memory. The storage batch, replay event and DuckDB memory budgets are documented in ARCHITECTURE.md. Sequence checks cannot detect exchange messages lost before local numbering. CRC covers only the top ten levels.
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

This completes the functional execution, accounting and risk checks for Milestone 2. The historical cross-check validates formulas only. Queue position and market impact remain model assumptions without empirical execution calibration.

## Milestone 3 validation

Code revision 88135e4 on feat/milestone-1-core-engine passed formatting, strict all-target Clippy, 49 Rust tests, release compilation and offline accounting checks in Codex Cloud. Native Parquet 56.2.1 uses Snappy. Analytical queries use Python DuckDB 1.4.4. Python is optional for the Rust CLI.
[GitHub Actions run 51957094442](https://github.com/NikHub-2k24/QuantForge-1/actions/runs/51957094442) passed on Ubuntu and Windows, including the new storage verification step.

Both saved Kraken captures (811 and 167 events), the tracked fixture (687 events) and a two-day synthetic stress log (13,740 events, 14 files at 1 MiB) passed the following checks.

- JSONL to Parquet to JSONL restored the original bytes. Both built-in strategies produced identical JSON reports and equity CSVs across formats. Reports include input digest, resolved settings, strategy parameters and package version.
- DuckDB date counts, OHLC, volumes and trade counts matched an independent Python Decimal calculation. Filtering to the first UTC day matched the corresponding full summary.
- Corrupt partitions failed both Rust inspection and DuckDB queries. Missing files, changed manifests, sequence order across midnight, failed publication, replay budget exhaustion and overwrite protection have regression coverage.

### Storage benchmark

Single wall-clock runs on the two-core Linux cloud host with 8 GiB RAM. The benchmark reuses synthetic prices with distinct sequences, times and trade IDs. Timings exclude generation, include process startup and verification, and depend on the filesystem cache. Size includes manifests and excludes the JSONL sidecar. The benchmark samples Linux VmHWM about every millisecond. Peak estimates can miss late allocations.

| Measure | 128 synthetic sessions | 512 synthetic sessions |
| --- | ---: | ---: |
| Events | 87,936 | 351,744 |
| Receipt days / files | 8 / 24 | 32 / 96 |
| JSONL bytes | 88,116,784 | 352,846,993 |
| Dataset bytes | 22,870,098 | 91,532,017 |
| Pack including preflight and round trip | 1.718 s | 7.575 s |
| Pack sampled peak RSS | 18,512 KiB | 18,756 KiB |
| Strict JSONL inspection | 0.757 s | 3.250 s |
| Strict Parquet inspection | 0.918 s | 3.732 s |
| Strict Parquet sampled peak RSS | 9,968 KiB | 10,140 KiB |
| DuckDB full summary | 0.130 s | 0.303 s |
| DuckDB one-day summary | 0.105 s | 0.108 s |
| DuckDB minute candles | 0.447 s | 1.791 s |
| Restore | 0.344 s | 3.001 s |

The larger dataset used 74.1% less disk space. Full Parquet inspection was slower because it checks file hashes and decodes embedded event JSON. Partition selection helps date-scoped analytics. The benchmark does not establish backtest memory usage or compression ratios for live feeds.

Reproduce after the [cloud setup](docs/engineering.md#historical-storage-and-duckdb) with a 4 MiB batch and a 64 MiB DuckDB budget.

```bash
.venv/bin/python scripts/verify_storage.py fixtures/synthetic_btcusd.jsonl
.venv/bin/python scripts/profile_storage.py --sessions 128
.venv/bin/python scripts/profile_storage.py --sessions 512
```

No raw recordings or build products are committed. Keep the digest and manifest with each dataset. Longer retention, concurrent ingestion, arbitrary resumption inside a partition and persistent calibration of execution models remain outside this milestone.

## Milestone 4 validation

The [Python research SDK](docs/engineering.md#python-research-sdk) uses the Rust engine for native strategies and trusted Python callbacks. The cloud release build passed formatting, strict Clippy with default and all features, 50 Rust tests and offline verification. All six integration tests passed against the installed CPython 3.12 wheel, including CLI parity, suffix isolation, callback errors, walk-forward evaluation and seeded block resampling. All five strategies produced identical reports and equity paths across JSONL and Parquet on both saved Kraken captures (811 and 167 events).

Two runs of `python scripts/research_demo.py` produced byte-identical JSON. On 687 synthetic events, three rolling folds used 300 training events and 120 test events each. All selected the 5/16 moving averages. Test fill counts were 0, 1 and 0, with net P&L of $0, −$126.33 and $0. The final 27 events could not form another test window. The demo uses 1,000 bootstrap paths per strategy with block length 8 and seed 42. One out-of-sample fill cannot establish trading performance.

[Ubuntu and Windows CI](https://github.com/NikHub-2k24/QuantForge-1/actions/runs/51959855205) passed at `fad9eee`, including wheel installation and integration tests.

## Milestone 5 validation

The [dashboard quickstart](docs/engineering.md#research-dashboard) covers restart and smoke testing. Formatting, strict workspace Clippy, 51 Rust tests, the Next.js production build and proxy smoke tests passed in the cloud. Chromium exercised live public Kraken depth, replay and pause, both strategies, selection and JSON download. Page width checks passed at 390 and 1440 pixels. On the synthetic fixture at 50% allocation, 26 bp taker fee and zero latency and extra slippage, MA 5/16 returned −$497.44 across four fills and buy-and-hold returned −$129.89 on one fill. These are regression examples only.

Known limits include in-memory replay and comparisons, BTC/USD depth 10, two native strategies and private single-user access. The SDK remains necessary for Python callbacks. No dashboard load benchmark was performed. Milestone 6 should profile memory, latency and rendering before deployment.

## Milestone 6 validation

Release preparation targets a private, single-user cloud deployment. See [release and rollback instructions](RELEASE.md) and [changes](CHANGELOG.md). No registry upload, public deployment or real order routing is part of packaging.

### API measurements

Linux cloud workspace, two CPU quota, Rust 1.101.0, locked release build. Run `python3 scripts/profile_api.py` with port 8787 free. Seed 42 produced 4,243 synthetic events from 2,500 steps. Each endpoint had one warm-up followed by ten sequential requests over loopback. Peak memory is the server process's Linux VmHWM.

| Revision | Startup to health | Peak KiB | Replay median | Backtest median |
| --- | ---: | ---: | ---: | ---: |
| 0211eb1 baseline | 388 ms | 136,176 | 1.74 ms | 52.77 ms |
| acea6d7 incremental serialization | 73 ms | 16,196 | 1.55 ms | 38.28 ms |
| 1b9b99f dependency update | 63 ms | 16,020 | 1.43 ms | 40.68 ms |

Replay and backtest SHA-256 digests matched across all runs. The incremental change reduced measured peak memory by 88%. A repeat measured 16,100 KiB. Cloud scheduling and background work varied, so use the timings as observations only. This was a sequential service test. Concurrent load and browser memory remain unmeasured.

### Release checks

Revision 1b9b99f passed locked release compilation, strict all-feature Clippy, 51 Rust tests, six installed-wheel integrations and offline accounting and corruption checks. Verified storage round trips on 687 synthetic events and public Kraken recordings of 811 and 167 events. The first CI pass exposed Windows newline conversion and Rust advisories. Enforcing LF on fixture bytes preserved the digest. PyO3 0.29.3 and Parquet 60.3.0 replaced the affected dependencies and removed Thrift and paste. The chrono maintenance warning remains a follow-up. All 252 Cargo metadata entries declared licenses. See the [dependency review](RELEASE.md#licensing-and-redistribution).

Criterion on 1b9b99f measured 204.59 thousand CRC-checked updates/s, 156.51 MiB/s for JSONL decoding with SHA-256, 353.66 thousand validated replay events/s and 162.20 thousand MA backtest events/s with bootstrap disabled. These are central estimates on synthetic workloads. Reproduce with the following command.

```bash
cargo bench --locked -p quantforge-backtester --bench replay_bench -- --sample-size 20 --warm-up-time 1 --measurement-time 3
```

[Hosted checks on 1b9b99f](https://github.com/NikHub-2k24/QuantForge-1/actions/runs/51962750220) covered Linux and Windows workspace tests, offline replay, storage and wheel tests. The release job passed Rust, Python and npm audits and the Next.js production smoke test.

## Milestone 7 validation

The [private dashboard](docs/engineering.md#research-dashboard) now starts on verified recorded data. The previous audit describes the earlier 10,000-event API. The new startup budget is 200,000 events total. The live mode is for observation only. Backtests use immutable recordings or the explicitly selected synthetic fixture.

| Market | Observed events | Trades | Capture | Digest prefix |
| --- | ---: | ---: | ---: | --- |
| BTC/USD | 66,831 | 2,519 | Original 1,830 s session | 3f9777f409e5 |
| ETH/USD | 5,585 | 40 | New 180 s session | 6aa098cfa65c |
| SOL/USD | 4,656 | 46 | New 180 s session | 7b2bc2a4554e |

The BTC digest matched the pre-release audit. Both fresh recordings finished without parse errors, checksum failures, invalidations or reconnects. All three were packed into data/recordings and loaded from Parquet. No capture or market dataset was added to Git.

The cloud release passed formatting, strict all-feature Clippy, 55 Rust tests, six Python integrations, the production Next.js build and HTTP smoke tests. Chromium verified the real default, replay, range selection, mode changes, pair-specific exports, connected public feeds and 390 px layout. Compression initially delayed live messages. The smoke test now checks the first streamed status through Next.js with compression negotiation.

For each pair, a separate installed Python SDK replay read the original JSONL while the dashboard API used Parquet. The test started one quarter into each capture and ended 12 seconds before its last receipt, using MA 5/16, zero cooldown, zero latency, 26 bp taker fee and dashboard allocation defaults. Exact fills, curves and metrics matched across 51,627 BTC, 4,516 ETH and 3,507 SOL marks. Synthetic tests cover suffix isolation and missing real sources. These comparisons verify consistency, not profitability or empirical queue accuracy.

Resume with the README commands. The catalog is rebuilt on startup. New cloud environments require their own recorded data. The service does not download missing history or replace it with a fixture.

[Hosted checks at 2f14ffc](https://github.com/NikHub-2k24/QuantForge-1/actions/runs/52002658720) passed on Ubuntu and Windows, including the release job.

## Milestone 8 validation

Official Binance Spot archives for 1 January through 31 March 2025 UTC passed exchange SHA-256 verification and row-by-row OHLCV comparison against Parquet. Each pair had 129,600 minutes, zero missing intervals and 2,160 hourly bars. Independent worker runs used 10,000 USDT, fast/slow windows 10/30, 10 bp fees and 2 bp adverse slippage. Execution time includes reading and comparing both strategies. Peak Linux worker RSS excludes Next.js and Axum.

| Market | Strategy | Return | Fees USDT | Max drawdown | Fills | Seconds / MiB per pair |
|---|---|---:|---:|---:|---:|---:|
| BTC/USDT | MA | -20.16% | 848.18 | 27.08% | 95 | 0.323 / 62.1 |
| BTC/USDT | Hold | -12.66% | 9.99 | 28.31% | 1 | |
| ETH/USDT | MA | -46.20% | 622.82 | 50.58% | 83 | 0.308 / 62.2 |
| ETH/USDT | Hold | -45.89% | 9.99 | 51.91% | 1 | |
| SOL/USDT | MA | -17.09% | 908.00 | 43.58% | 93 | 0.243 / 61.8 |
| SOL/USDT | Hold | -35.39% | 9.99 | 59.59% | 1 | |

Kraken returned 720 closed 4h and 720 daily observations for each USD market. The dashboard uses complete UTC days. An August 2017 Binance BTC/USDT trade archive yielded 69,180 trades with contiguous IDs. These trades supply no depth history.

Validation included 55 Rust tests, strict Clippy, six SDK tests, three history tests, the Next production build and QF_HISTORY_TEST=1 node dashboard/smoke.mjs against nine candle datasets and 13 real recordings. Browser checks exercised market changes, paper buy and sell, saving a 602-event session, range replay, exports and mobile width. Concurrent Kraken recorder testing produced six segments across rotation and graceful shutdown. Long-duration soak testing, production-scale trade archives, cross-segment simulation and remote S3 recovery remain unverified.

## Milestone 9 validation

The new workspace keeps the Rust simulation and Parquet inputs. Replaying the hourly BTC/USDT January–March 2025 study with the Milestone 8 assumptions reproduced 7,983.72013844 USDT ending equity, 848.18473635 in fees, 95 fills and 27.0843% maximum drawdown. The dashboard defaults to 4h for minute archives. That run returned −21.68% with 30 fills. Different timeframes produce different signals.

- 55 Rust workspace tests, strict Clippy, six SDK tests, four history tests and the Next production build passed. New coverage includes next-open drawdown exits, unchanged indicator prefixes, warm-up, depth rejection, partial inventory disposal and realized P&L reconciliation.
- QF_HISTORY_TEST=1 node dashboard/smoke.mjs passed for nine candle datasets and 13 observed depth sessions. A SOL/USDT January archive import completed through the API.
- Browser validation used real Kraken data and a production dashboard at 1480 and 390 pixels. All eight sections fit the mobile viewport. Tests covered zoom, pan, fullscreen, indicators, ETH and BTC switching, step and timestamp replay, saved comparisons, CSV and JSON downloads, simulated round-trip orders, confirmed reset, integrity checks and an unavailable catalog.
- Chromium reported 5.9 MiB JavaScript heap on the initial overview. A separate five-cycle Market Explorer to Settings test used DOM clicks without retaining automation element handles. After garbage collection each Settings view measured 175 DOM nodes and 308 listeners. Used JS heap went from 4.0 to 4.4 MiB. These are short-run heap samples, excluding browser process and GPU memory.

Remaining limits include browser-local experiment storage, chart grouping, an in-memory session wallet, bounded execution overlays and the existing recording cap. The archive watchlist covers historical instruments. The live selector is limited to supported Kraken pairs. The depth timeline still transfers timestamp and trade arrays for the selected recording. The native report export retains its full curve. No continuous browser soak, physical touchscreen or remote object-store test was performed.

## Milestone 10 validation

Strategy Lab adds browser-local Python files, version recovery, templates, SDK help, isolated candle and depth simulations, diagnostics and experiment comparison. The production browser check covered draft refresh, restoration, CSV export, cancellation and a narrow viewport.

On Binance BTC/USDT from January through March 2025, the custom 10/30 hourly crossover matched the built-in strategy across all 2,160 candles and 95 fills. Starting with 10,000 USDT at 10 bp fees and 2 bp slippage produced 7,983.72013844 USDT after 848.18473635 USDT in fees, with 27.08% maximum drawdown. These results describe a historical simulation only.

The cloud isolation suite exercises denied host access, syntax errors, resource exhaustion, cancellation and cleanup. Run it separately on an enabled Linux host using the README instructions. Ordinary cross-platform CI does not establish container isolation.
