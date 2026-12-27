# QuantForge

**A Rust market replay engine and Python research workspace for crypto markets.** Record Kraken order books, test a hypothesis against historical candles and inspect the simulated fills behind the result.

[Quick start](#quick-start) · [Engineering guide](docs/engineering.md) · [Validation](PROGRESS.md) · [Security](SECURITY.md) · [MIT](LICENSE)

![Historical Replay with the bundled synthetic BTC/USD fixture](docs/images/replay.jpg)

*Offline replay of 687 synthetic events. Use this fixture to check the installation.*

## Why QuantForge?

A signal can look convincing until fees, timing and available depth enter the calculation. QuantForge aims to make each assumption inspectable, from the source recording to the portfolio ledger. It uses public market data and simulated orders only. No exchange keys are required.

| Research task | Available today |
| --- | --- |
| Study longer periods | Import Binance spot USDT candles and Kraken USD candles for BTC, ETH and SOL. Inspect coverage and gaps. |
| Examine execution | Replay recorded Kraken Level 2 updates with checksum checks, latency, depth and queue assumptions. |
| Test a strategy | Run built-in strategies or edit Python templates, save versions, compare experiments and export fills. Custom execution requires the optional isolated runner. |
| Observe markets | Follow public Kraken streams, record sessions and paper trade. Synthetic fixtures are explicitly labelled. |

## A reproducible comparison

On **2,160 hourly BTC/USDT bars** from Binance spot, January–March 2025 UTC, the built-in and Python 10/30 moving-average crossovers produced identical fills. Both used completed candles, next-open execution, 10 basis points in fees and 2 basis points of slippage per execution.

| Starting capital | Ending equity | Return | Maximum drawdown | Fees | Fills |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 10,000 USDT | 7,983.72 USDT | −20.16% | 27.08% | 848.18 USDT | 95 |

The strategy lost money. This single window checks implementation consistency and says little about performance in other markets. [Reproduce the run](docs/engineering.md#historical-research) · [Validation notes](PROGRESS.md#milestone-10-validation)

![Strategy Lab in an offline editor-only session](docs/images/strategy.jpg)

*Strategy Lab with the optional execution service unavailable. The editor remains usable. The results above come from a separate run with the isolated service enabled.*

## Quick start

Before this branch lands on main, check out `feat/milestone-1-core-engine` after cloning. Use stable Rust (1.88 or newer), Python 3.12 and Node.js 24. Run in a POSIX shell.

```bash
git clone https://github.com/NikHub-2k24/QuantForge-1.git
cd QuantForge-1
cargo build --release --locked
python -m venv .venv
.venv/bin/python -m pip install -r scripts/requirements-storage.txt
QF_LIVE=0 target/release/quantforge-api
```

In another terminal from the repository root run

```bash
cd dashboard
npm ci
npm run build
npm start
```

Open [localhost on port 3000](http://127.0.0.1:3000). In Historical Replay choose the synthetic fixture for an offline check. Overview needs real history. To reproduce the table, stop the API, run the following commands and restart the API.

```bash
.venv/bin/python scripts/history.py binance BTC 2025-01 2025-02 2025-03
.venv/bin/python scripts/verify_history.py
```

Select BTC/USDT, 1h, January 1 through March 31 and the settings above in Strategy Backtesting. Omit `QF_LIVE=0` to enable public feeds and dashboard imports. See [Python SDK setup](docs/engineering.md#python-research-sdk), [Strategy Lab tutorial](docs/engineering.md#strategy-lab) and [isolated runner prerequisites](docs/engineering.md#cloud-runner-setup).

## Architecture

```mermaid
flowchart LR
  K[Kraken WebSocket] --> R[Rust recorder]
  R --> D[JSONL / Parquet]
  H[Binance and Kraken HTTP] --> I[Python ingestion]
  I --> D
  D --> B[Rust book replay]
  D --> C[DuckDB candle simulation]
  B <--> P[Optional isolated Python strategy]
  C <--> P
  B --> A[Axum loopback API]
  C --> A
  A --> W[Next.js dashboard]
```

Rust and Tokio drive replay and streaming. PyO3 exposes the engine to Python. React, TypeScript, CodeMirror and [TradingView Lightweight Charts](https://www.tradingview.com/) power the workspace. [Architecture and accounting](ARCHITECTURE.md) · [Third-party notices](docs/notices.md)

## Limits and roadmap

- Candle simulations cannot establish queue position or intrabar liquidity. Depth replay depends on recording quality. Kraken REST history is limited to recent bars.
- Drafts live in the browser. Custom runs have strict [resource limits](docs/engineering.md#cloud-runner-setup). Keep both services private and single-user.
- Future work includes historical zoom, persistent paper portfolios and independent isolation review. See the [roadmap](ROADMAP.md).

## Participate

Read [Contributing](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md). Report security concerns [privately](SECURITY.md). See the [security assessment](docs/security-review.md), [changes](CHANGELOG.md), [source packaging](RELEASE.md) and [MIT license](LICENSE). Market data remains subject to provider terms.
