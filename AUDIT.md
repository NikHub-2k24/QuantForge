# QuantForge pre-release engineering audit

Reviewed feature branch `feat/milestone-1-core-engine` at 75669cb. Corrections through 9418ea7. This is a code and runtime review by the same assistant that worked on the implementation. Independent checks use separate Python calculations. No external reviewer has signed off.

**Decision — hold public release.** A private research preview is reasonable. All six milestones have working implementations. Some requirements are partial. No live trading, public deployment, registry upload or merge was performed.

## Reproduced defects

| Impact | Reproduction and correction | Regression |
| --- | --- | --- |
| High, accounting | On a valid-checksum asks-only snapshot, one pending buy incurred $140.40 in fees while net P&L remained zero. The backtester now rejects a synchronized book without a two-sided mark before matching. | Backtester test for a one-sided book |
| High, exposure | With shorts enabled and the drawdown breaker active, three separate sells of 0.6 BTC could take +0.6 to −1.2 BTC. Each order passed in isolation. Aggregate same-side reservations now cap absolute exposure at the current size while the breaker is active. | Split-exit test in backtester |
| High, fill timing | A late print at exchange time 199 filled an order first resting at 200. The simulator now ignores such prints for that order, while allowing an eligible print at 201. Visibility remains receipt ordered. | Final passive-fill test in backtester |
| Medium, data quality | The API had a separate reconstruction path accepting missing CRCs and sequence gaps. Dashboard replay now uses the strict engine and requires a verified snapshot. | API frame tests for gap and missing checksum |
| Medium, charts | Trades arriving at 800, 1000, then 300 ms produced duplicate one-second candles. Aggregation now stably sorts only the received prefix by exchange milliseconds. | Dashboard smoke test checks both prefix and late OHLC |

## Milestone coverage and gaps

1. **Core.** Public Kraken Spot v2, strict replay, snapshots, deltas, decimal CRC32, simulated matching and CLI are present. Local sequence numbers can establish recording order only. They cannot prove that the upstream feed delivered every change. Kraken CRC covers the top ten levels. The independent reconstruction uses normalized events, so a shared raw-message parsing or omission error remains possible.
2. **Execution and risk.** Reservations, latency, cancellation, partial fills, fee tiers, slippage, position limits, round trips and daily risk are implemented. Passive queue and depth impact remain assumptions. A disappearing level can reappear with fresh modeled liquidity. Level 2 cannot identify the actual queue or hidden volume. Equal or missing exchange timestamps leave ordering ambiguous. The drawdown guard operates at submission and does not recall previously accepted orders. Strategy protection caps may result in no execution.
3. **Storage.** JSONL, Snappy Parquet, partitioning, manifest checks, DuckDB and bounded batches work. The event budget and query memory setting do not impose a hard RSS cap on a replay. Trade IDs, fills, equity points and CSV output can grow with input. Determinism checks run twice. Use process limits and explicit event budgets for untrusted sizes.
4. **SDK.** Tested installed PyO3 bindings, both native and three Python strategies, callbacks, chronological selection and seeded resampling. Replay matches outstanding orders before dispatching the current observation. Tests check suffix isolation and train-only selection. Prefix state rebuilds depth without training the test strategy. No future read was demonstrated in the engine. Python user code is trusted and can read future data independently. Adjacent windows have no automatic embargo or carry-over. Bootstrap paths are conditional simulations.
5. **Dashboard.** Production Next.js and Axum run together. Browser checks exercised live depth, pause/replay, strategy selection, comparison and JSON download. Checked horizontal overflow at 390 and 1440 px. Replay covers one depth-10 BTC/USD recording of up to 10,000 events. Only the book switches to live. Backtests use the full recording. Playback is event paced, not exchange paced. There are two native strategies and eight in-memory results. Risk ratios can be absent on short runs.
6. **Release.** Source packaging, MIT license, CI, benchmark scripts and rollback instructions exist. No authenticated multi-user deployment, operational load test, dependency vendoring, or signed distribution was verified. The earlier 75669cb archive predates these fixes.

## Release gates

- Before source publication, package the reviewed commit, verify the exact source archive and dependency notices, and decide how to handle the chrono maintenance advisory. Before binary distribution also review native and transitive redistribution obligations.
- Before any shared or Internet-facing service, provide authentication, isolation, request and memory limits, monitoring and a tested restore path. Both listeners are intended for a private environment.
- Before relying on simulated execution or making performance claims about strategies, calibrate queue, impact, latency and fees against representative data across market regimes. A short public feed test cannot establish that a strategy is profitable.

## Evidence

[CI at 9418ea7](https://github.com/NikHub-2k24/QuantForge-1/actions/runs/51992416478) passed on Ubuntu and Windows, including the release job. In the cloud, 53 Rust and six installed release-wheel tests passed along with all-feature Clippy, formatting, production build, Next.js smoke checks and offline corruption tests. Rust, npm and Python audits found no known vulnerabilities in the scanned sets. RustSec flags chrono 0.4.46 as unmaintained ([RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543)). The Python audit resolves runtime ranges, so future installs may differ.

### Public Kraken BTC/USD depth 10

Recorded for 1,830 seconds on December 26, 2026 from 18:41:50 UTC. Receipt span was 1,829.123 seconds. The longest interval between logged events was 4.778 seconds. The recorder counted 1,827 heartbeats and no reconnects, invalidations, parse errors or checksum failures. The 66,831 events comprised one connection, one system status, one snapshot, 64,309 updates and 2,519 trades. All 18 exchange timestamp regressions were trade-to-book transitions of one microsecond each. Receipt time remained monotonic.

The independent Python book rechecked all 64,310 CRCs with zlib and rejected a deliberately flipped CRC in a separate test. File SHA-256 was `3f9777f409e5ea25128d5e91bec6eb7d9ec053cdb7ad8ddc73577289e77f9103`. Parquet round-trip, corruption and DuckDB checks passed on 17 parts and 32 candle buckets. The recording stays outside Git.

```bash
python scripts/audit_capture.py data/audit1830.jsonl --minimum-seconds 1800
python scripts/verify_live.py data/audit1830.jsonl
.venv/bin/python scripts/verify_storage.py data/audit1830.jsonl
python scripts/verify_venue.py data/audit1830.jsonl
```

Each default CLI strategy repeated deterministically. A separate Decimal calculation reconstructed signed cash flows, average entry, realized and unrealized P&L, fees, position, equity and percentage drawdown at all 64,310 marks per strategy. Differences were below 1e-15 in the reported units. A separate synthetic daily series of 2,192 observations plus three subwindows matched seven reference risk calculations in scripts/verify_daily.py.

| Simulated strategy | Fills | Fees USD | Net P&L USD |
| --- | ---: | ---: | ---: |
| Buy and hold | 1 | 234.00 | −666.20 |
| MA crossover | 1,099 | 24,589.12 | −25,141.64 |

The crossover submitted 234 orders. Its 888 partial fills contributed to the fill count. Turnover was 94.57 times initial equity. Fees at 26 bp dominated losses. The 25% breaker rejected further risk increases but did not guarantee a loss ceiling. Maximum drawdown was 25.14%. Both runs used simulated taker fills. The capture does not validate passive execution quality.

### Resource measurements

On this Linux cloud machine, one release CLI crossover replay of the live file with report export took 1.648 s and peaked at 50,608 KiB RSS. The 8,489-event synthetic CLI profile sampled 8,052 KiB for replay. The 4,243-event API profile peaked at 15,808 KiB with 1.26 ms median replay download and 37.86 ms median backtest over ten sequential loopback requests after warm-up. Different workloads are not a scaling study. No concurrent or sustained production capacity claim follows.
