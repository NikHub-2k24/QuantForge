# Milestone 1 recovery

**Offline validation passed. Live Kraken verification remains open.** Work continued from 6ae1279 on feat/milestone-1-core-engine. The tested Rust code is at d025c3e. All compilation and measurements ran in Codex Cloud on Linux, with two CPU cores, 8 GiB RAM, two Cargo jobs and Rust 1.101.0.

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

1. Two public 15-second BTC/USD attempts failed DNS resolution for ws.kraken.com. Each produced four reconnect notices and zero market events. Strict inspection rejected the status-only log. The official guide returned HTTP 403. Recheck current exchange documentation and repeat the [public capture](README.md) in a network-enabled cloud environment. Confirm actual snapshots, updates, timestamps and CRCs, review any gaps and run both strategies twice. No private keys are needed.
2. Inspect and replay stream input, but backtests retain fills, trade IDs and equity history. The generator also builds its fixture in memory. Configurable memory limits and out-of-core analytics remain open. Sequence checks cannot detect exchange messages lost before local numbering. CRC covers only the top ten levels.
3. The enforced cloud proxy denied Kraken with HTTP 403. The published configuration disallowed adding ws.kraken.com and docs.kraken.com. Once the cloud environment permits the feed, run `python3 scripts/verify_live.py`. Negative checks rejected both the synthetic log and the reconnect-only capture. The live success path remains unverified. Complete the live gate before progressing to advanced execution. See [assumptions](ARCHITECTURE.md) for pending-order, queue and annualization limitations.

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
