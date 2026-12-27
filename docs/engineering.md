# QuantForge

[Deployment and source packaging](../RELEASE.md) · [MIT license](../LICENSE) · [Validation](../PROGRESS.md)

QuantForge records public Kraken Spot WebSocket v2 events and replays a single instrument through a Rust Level 2 order book and simulated execution engine. It has no trading credentials or live order routing. The included BTC/USD dataset is synthetic. Its returns are useful for testing software only.

## Cloud quick start

Use the existing `feat/milestone-1-core-engine` checkout in Codex Cloud. The workspace requires Rust 1.88+ and limits Cargo to two jobs. With Rust installed under /workspace, run the following from the repository root.

```bash
export CARGO_HOME=/workspace/.cargo RUSTUP_HOME=/workspace/.rustup
export PATH="$CARGO_HOME/bin:$PATH" CARGO_PROFILE_DEV_DEBUG=0
bash scripts/setup.sh --core-only
cargo build --release
python3 scripts/verify_offline.py
q=target/release/quantforge
"$q" generate-fixture --output data/offline.jsonl --seed 42 --steps 400
"$q" inspect --input data/offline.jsonl --strict
"$q" replay --input data/offline.jsonl --strategy ma-cross --output-dir data/reports --verify-determinism
```

Use `--strategy buy-and-hold` for the second baseline. Replay defaults to unpaced processing. Set `--speed 1` for real time or a positive integer multiplier for faster playback. The verification pass always runs unpaced. JSON reports and equity CSVs are written under the output directory. Use separate paths for separate experiments. Existing files at output paths are overwritten.

## Public recording

On a cloud host with public Kraken DNS and WebSocket access, choose a fresh output path.

```bash
target/release/quantforge record --symbol BTC/USD --depth 10 --duration-secs 15 --output data/live.jsonl &&
target/release/quantforge inspect --input data/live.jsonl --depth 10 --strict
```

Match the recording depth on replay. Keep the adjacent SHA-256 file. A status-only recording fails the CLI check. Review disconnects and invalidations before using a capture. See [validation and resumption](../PROGRESS.md), [architecture and financial conventions](../ARCHITECTURE.md) and [roadmap](../ROADMAP.md).

For the complete live check, run `python3 scripts/verify_live.py` from the repository root after the release build. It records 15 seconds in a new ignored directory under data/, checks strict integrity, requires timestamped updates and trades without feed interruption, and verifies deterministic replay for both strategies. A quiet interval can be inconclusive. Pass a saved depth-10 BTC/USD JSONL path to reuse a cloud capture with its sidecar. Source labels cannot authenticate the origin of a third-party log.

## Milestone 2 research checks

Rebuild the release CLI after updating. Run the following once per new output directory.

```bash
python3 scripts/compare.py fixtures/synthetic_btcusd.jsonl data/comparison-01
```

The script runs both built-in strategies under baseline assumptions, doubled fees, and 500 ms latency. It verifies repeated replays and a shared input digest before writing comparison.csv. Each scenario keeps its JSON and CSV reports. The example uses synthetic data. These fixed scenarios are sensitivity checks, with no optimization or out-of-sample claims.

Replay now bounds market buy prices with `--buy-protection-bps` (default 100). Reports include outstanding reservations, completed round trips and daily risk estimates. Short recordings intentionally produce null annualized metrics. See [financial conventions](../ARCHITECTURE.md).

### Optional BTC/USD venue profile

```bash
target/release/quantforge replay --input fixtures/synthetic_btcusd.jsonl --venue profiles/kraken-btc-usd.json --strategy buy-and-hold --output-dir data/venue
python3 scripts/verify_venue.py
```

The profile pins four rules from a public Kraken WebSocket v2 instrument snapshot. Check the applicable rules for a historical dataset before using it. Omit `--venue` for the original execution model. Reports retain the resolved profile. Pass saved BTC/USD log paths to the verification script to check their simulated buy fills.

To model a hypothetical volume discount and market impact, add these fields to a copy of the profile.

```json
{
  "impact_bps": "10",
  "tiers": [{"from_usd": "10000", "maker_bps": "10", "taker_bps": "15"}]
}
```

These illustrative rates do not represent a verified Kraken fee schedule. The CLI maker and taker rates apply below the first threshold.

### Daily risk without simulated execution

Run `target/release/quantforge daily-risk --input data/daily.json` on an ascending JSON array of UTC calendar dates and positive decimal strings. For example, `[["2024-02-28","100"],["2024-02-29","101"]]` covers one day. Missing dates, duplicate dates, reversals and nonpositive values fail validation. The command prints JSON to standard output. Short series yield null estimates under the [minimum history rules](../ARCHITECTURE.md).

For independently licensed data in a CSV with `time` (YYYY-MM-DD) and `PriceUSD`, run `python3 scripts/verify_daily.py data/btc.csv`. It checks the full 2020–2025 series and three nonoverlapping two-year windows against Python Decimal. The script makes no network requests. Price series describe asset risk and exclude trading costs and execution.

## Historical storage and DuckDB

The Rust CLI reads either a finalized JSONL file or a QuantForge dataset directory. A dataset contains one ordered recording, partitioned by venue, symbol and UTC receipt date. Each capture needs its own new output directory. No Python dependency is required for packing, inspection, replay or restoration.

```bash
cargo build --release --locked
q=target/release/quantforge
"$q" pack --input fixtures/synthetic_btcusd.jsonl --output data/example --batch-mib 4
"$q" inspect --input data/example --strict
"$q" replay --input data/example --strategy ma-cross --max-events 100000 --output-dir data/example-reports
"$q" unpack --input data/example --output data/recovered.jsonl
cmp fixtures/synthetic_btcusd.jsonl data/recovered.jsonl
```

Use the original `--depth` for pack, inspect and replay (default 10). Pass the directory containing manifest.json. Individual shards can start mid-book and are unsuitable for standalone replay. `pack` expects one header and one event per line, with no blank lines. Pack and unpack refuse existing output paths.

For analytical queries in the cloud workspace, install the pinned DuckDB wheel in a virtual environment.

```bash
python3 -m venv .venv
.venv/bin/python -m pip install --only-binary=:all: -r scripts/requirements-storage.txt
.venv/bin/python scripts/query_dataset.py data/example summary
.venv/bin/python scripts/query_dataset.py data/example candles --start 2026-01-01 --end 2026-01-02 --memory-mib 64
.venv/bin/python scripts/verify_storage.py fixtures/synthetic_btcusd.jsonl
.venv/bin/python scripts/profile_storage.py --sessions 128
```

Both queries emit CSV with source, instrument and dataset fingerprint. Date filters use UTC receipt days with inclusive start and exclusive end. Summary counts events by type. Candles aggregate observed or synthetic trade prints per minute, with no invented prices in empty minutes. Neither query includes simulated fills. See [storage details](../ARCHITECTURE.md) for memory controls, integrity and schema, and [measured results](../PROGRESS.md) for tradeoffs.

## Python research SDK

Build the native extension in the cloud checkout using the Rust environment above and CPython 3.10 or newer. The package is named `quantforge-research` and imports as `quantforge`. Use the checkout as the installation source.

```bash
cargo build --release
source .venv/bin/activate
python -m pip install 'maturin>=1.9,<2'
maturin build --locked --release -i python
python -m pip install target/wheels/quantforge_research-*.whl
python -m unittest discover -s python/tests
python scripts/research_demo.py
```

The integration tests require the corresponding Rust CLI at `target/release/quantforge` or `QF_BIN`. For editable development use `maturin develop --locked`. The regular Rust workspace build does not require Python.

```python
import quantforge as qf

path = "fixtures/synthetic_btcusd.jsonl"  # or a packed dataset directory
print(qf.describe(path))
run = qf.backtest(path, "momentum", params={"window": 12, "threshold_bps": "0.2"},
                  config={"execution": {"latency_ns": 50_000_000}, "monte_carlo": None})
print(run.report["metrics"])
print(run.equity().tail(3))  # Polars
print(run.fills())
print(run.returns().shape)  # NumPy
print(qf.monte_carlo(run, seed=42, paths=1000, block=8))

for fold in qf.walk_forward(path, "ma-cross", [{"fast_window": 5}, {"fast_window": 8}],
                            train=300, test=120, config={"monte_carlo": None}):
    trial = fold["out_of_sample"]
    print(trial.start, trial.end, fold["selected"], trial.report["metrics"]["net_pnl_usd"])
```

Use `qf.defaults()` to inspect the configuration. Pass nested overrides to `backtest`. Set `book_depth` to the recording depth. The header determines the symbol, and validation is strict. Monetary configuration values should use decimal strings. The native strategies are `buy-and-hold` and `ma-cross`. Python strategies are `momentum`, `mean-reversion` and `market-maker`. Constructor parameters are documented in [the Python strategy module](../python/quantforge/strategies.py).

### Custom strategy

Pass a class or factory that constructs a fresh instance on each call. The following submits one simulated market order. Returning a decision with `cancel=(order_id,)` requests cancellation of an open order.

```python
import quantforge as qf

class EnterOnce(qf.Strategy):
    def __init__(self, size="0.001"):
        self.parameters = {"size": size}
        self.sent = False

    def on_event(self, state):
        if not self.sent:
            self.sent = True
            return qf.Decision((qf.Order("buy", self.parameters["size"]),))
        return qf.Decision()

result = qf.backtest("fixtures/synthetic_btcusd.jsonl", EnterOnce)
```

See [research assumptions](../ARCHITECTURE.md#python-research-and-evaluation) for fold boundaries, callback semantics and statistical limitations.

## Research dashboard

**Overview** opens by default and requires [downloaded history](#historical-research). **Historical Replay** selects order-book simulation. The largest verified BTC/USD recording is preferred, followed by other observed instruments. Select the market, recording and inclusive UTC receipt-time range, then use **Apply range**. The dashboard runs the selected strategy over that selection. The initial strategy is MA crossover. The replay cursor changes only the visible market history. The full selected range is used for each backtest. Compare runs using Inspect and export before switching ranges, recordings or modes. Only the latest eight results for a selection remain in browser memory.

**Market Explorer** streams public Kraken depth and recent trades for BTC/USD, ETH/USD and SOL/USD. The status shows connection, resynchronization, staleness or disabled access. Live mode neither sends orders nor runs a strategy. **Synthetic Test Data** explicitly selects the bundled fixture. A missing, corrupt or unsupported recording never selects synthetic data automatically.

### Add real data

Recordings are private cloud files excluded from Git. A fresh checkout will have no historical data until recordings are added. Use the locked release CLI and choose a new output name for each capture. This example records BTC/USD. Substitute ETH/USD or SOL/USD and a distinct file name as needed.

```bash
cargo build --release --locked
mkdir -p data/recordings
target/release/quantforge record --symbol BTC/USD --depth 10 --duration-secs 1830 --output data/btc-session.jsonl
target/release/quantforge pack --input data/btc-session.jsonl --output data/recordings/btc-session
```

Restart the API after adding files. It scans direct children of `data/recordings/` for verified JSONL with adjacent SHA-256 files or immutable Parquet directories with manifests. It also recognizes the previous `data/audit1830.jsonl` if its BTC-audit directory is absent. Passing one or more file or directory paths as arguments replaces discovery. Logs explain rejected sources. The synthetic fixture is always offered separately when valid.

### Private cloud startup

Run these commands from the repository root in separate cloud terminals. Set `QF_LIVE=0` to disable public connections. No account or private key is needed.

```bash
target/release/quantforge-api
```

```bash
cd dashboard
npm ci
npm run build
npm start
```

Use Node 24. The dashboard proxies requests on port 3000 to the API on loopback port 8787. Use only private access. Run `node dashboard/smoke.mjs` from the root with both services running. It explicitly requests the fixture and additionally checks discovered history, absent real-data handling and live status delivery.

### Interpretation and limits

- Candles use the last 100 populated exchange-time buckets from prints received so far. No empty candle is invented. Trade timestamps within a millisecond retain receipt order. Depth never interpolates. Replay speed is approximate and depends on request latency.
- Initial allocation is 50% for BTC, 2% for ETH and 0.1% for SOL to accommodate the existing five-unit risk limit with $100,000 simulated capital. Orders can still be rejected. The dashboard uses the generic execution model with configurable fees, latency and slippage. The BTC-only CLI venue profile is not applied to other assets.
- Equity and drawdown use every engine mark. The plot keeps extrema and original index positions for large runs. JSON export preserves the full curve, fills, parameters, dataset digest and window. Missing risk ratios display a dash. Short captures cannot substantiate long-term performance.
- Interactive depth replay accepts up to 200,000 events per recording. Larger workloads belong in the CLI or Python SDK. Live mode displays up to 500 recent trades since synchronization. Save next 15 seconds starts a separate public capture. Use the recorder and pack command for durable history.

## Historical research

Run from the repository root with Python 3.12. The API uses .venv/bin/python when present and otherwise python on PATH. Install scripts/requirements-storage.txt in that interpreter. Build both release binaries with `cargo build --release --locked` and start the existing dashboard and API. No exchange keys are needed.

```bash
python -m venv .venv
.venv/bin/python -m pip install -r scripts/requirements-storage.txt
.venv/bin/python scripts/history.py binance BTC,ETH,SOL 2025-01 2025-02 2025-03
.venv/bin/python scripts/verify_history.py
.venv/bin/python scripts/history.py kraken BTC,ETH,SOL 4h 1d
.venv/bin/python scripts/history.py trades BTC 2017-08
.venv/bin/python scripts/history.py catalog
```

Use one ingestion process per root. Append completed YYYY-MM months for longer Binance history. The trades command stores individual trades for offline analysis only. [Binance Spot archives](https://github.com/binance/binance-public-data) quote USDT. [Kraken OHLC](https://docs.kraken.com/api/docs/rest-api/get-ohlc-data/) quotes USD and returns a rolling window of approximately 720 bars. The last open bar is discarded. Re-run regularly to extend coverage. Requests are paced. Stop on HTTP errors and respect Retry-After before resuming. Review exchange terms before using or sharing data. No market archives are distributed here.

Select the exchange, pair, native dataset, complete UTC days and a multiple of the source interval. The dashboard polls local ingestion progress every 30 seconds. Missing intervals block the affected run. Overview candles group adjacent bars, with the full calculation at the selected resolution. Replay moves the display only. Full-period metrics remain visible. The MA strategy targets long when the fast average exceeds the slow after warm-up. Costs are basis points per fill. See [results](../PROGRESS.md#milestone-8-validation).

**Market Explorer** offers a timed save. Select its digest in **Historical Replay** after completion. **Paper trading** uses a separate in-tab USD wallet and virtual fill-or-kill orders. Changing market, leaving the tab mode or reloading resets the wallet. No exchange order endpoint exists.

For rotating captures run `.venv/bin/python scripts/recorder.py --seconds 900` under a single process supervisor from this directory. Defaults cover BTC, ETH and SOL against USD. Use SIGTERM or Ctrl-C to finalize. Each segment starts a new subscription and rotates after the requested time or 100,000 events. Expect gaps during reconnect, packing and rotation. Restart checks unfinished automatic logs, packs valid logs and quarantines invalid ones. Review disk use and archive sessions periodically. A sleeping cloud instance cannot provide continuous coverage.

### Persistence and retention

Local files survive process restarts. To migrate environments, stop writers and copy data/history, data/sessions and data/recordings to private persistent storage, then restore the directories before startup. Git does not carry these files. Set QF_HISTORY consistently for ingestion, verification and the API to relocate candle and trade partitions. Keep archives private. Allow space for monthly ZIPs, DuckDB spill and daily staging files.

`python scripts/archive.py prune --days 365` lists expired UTC partitions. Add --apply to delete them. This excludes download caches, depth sessions and remote objects. Optional boto3 commands `python scripts/archive.py push` and `python scripts/archive.py restore` use an existing private QF_BUCKET, optional QF_ENDPOINT and standard AWS credentials from the environment. Restore into an empty root. Only candle and trade partitions are transferred. No buckets are created. Remote storage may incur charges. The adapter was not exercised against a cloud provider.


## Research workspace

Use **Data Management** to import a closed Binance spot month or recent Kraken 4h or 1d data, verify complete-day partitions and save 15-second public Kraken recordings. The API accepts only the three supported assets and fixed providers. Use one writer per storage root. Setting QF_LIVE=0 disables dashboard acquisition and live feeds.

- **Overview** opens the selected historical series. Watchlist changes use each complete archive. Chart changes use the selected range. The native interval in the dataset picker can differ from the chart timeframe.
- **Market Explorer** switches between recorded candles and the live Kraken book. No depth is derived from candles. Live volume is limited to received trades in the rolling buffer.
- **Historical Replay** supports scrubbing, receipt-time jumps, individual steps and playback speed. The chart only consumes trades received through the cursor. Fills can be overlaid. Results below the player always describe the full requested range.
- **Strategy Backtesting** switches between candle research and recorded order books. The candle MA strategy can stop on peak-to-close drawdown. It exits at the next open, when available, and remains flat. Buy and hold invests all cash and ignores MA-specific limits. Cash earns zero. The book model uses native timing, constraints and depth.
- **Strategy Comparison** overlays up to six named browser-local experiments. CSV exports the summary and JSON includes the sampled curves. Compare unlike periods or currencies with care. Delete saved experiments here before clearing site storage.
- **Paper Trading** fills simulated market orders in full against the next observed depth or rejects them. Click a depth size to prefill quantity. Realized P&L uses average cost including fees. Remaining inventory is marked at the bid. The wallet resets on leaving that market. The latest 200 orders are retained in the tab.
- **Settings** controls sidebar and spacing. Preferences and saved comparisons are specific to the current origin and browser.

Use the mouse wheel to zoom, drag to pan, drag the lower-right resize handle to adjust chart height, or focus the chart and use plus, minus, left, right and Home. Fit, reset and fullscreen are available in the toolbar. The indicators menu configures SMA, EMA, Wilder RSI, MACD signal length, two-standard-deviation Bollinger bands, volume and cumulative HLC3 volume-weighted price. Studies use displayed OHLCV bars after warm-up. Larger ranges group bars into at most 600 display buckets. Strategy calculations retain the requested timeframe. Execution arrows identify the containing bar for up to the latest 300 fills. Use the execution table for actual prices.

Candle returns use closing equity. Sharpe uses sample standard deviation and Sortino uses root mean squared negative returns across all bars, both annualized on a 365-day basis with zero hurdle. Exposure is the share of bars held. Win rate and profit factor use completed positions after costs. A zero denominator yields no ratio. Each simulated candle order has one fill. Depth simulations may produce partial fills or rejections.

Charts use [TradingView Lightweight Charts™](https://www.tradingview.com/), Copyright (с) 2025 TradingView, Inc., under [Apache 2.0](https://github.com/tradingview/lightweight-charts/blob/v5.4.0/LICENSE). Inter is bundled via Fontsource. Icons use Lucide.

## Strategy Lab

Open **Strategy Lab** in the sidebar. CodeMirror and Ruff WebAssembly provide editing, syntax feedback and formatting in the browser. Each tab is a standalone Python file. Drafts, settings and the last 30 explicit checkpoints per file live in IndexedDB on the current origin. Use Export for a portable .py copy. Saving an experiment separately stores its source, inputs and comparison record in this browser's local storage. Avoid pasting credentials into strategies or sharing exports containing private logic.

### First strategy

1. Choose **Open example → Buy and hold**, give it a filename, and select a candle dataset. Try Binance BTC/USDT, 1 January to 31 March 2025, 1h. If unavailable, import the months under Data Management first.
2. Change fraction to 0.5. Press Ctrl+Enter. The first completed candle signals an entry at the following open. Inspect the console, then choose View last results and Fills. No last-bar decision receives a fabricated execution.
3. Change the strategy to the example below. Ctrl+Space suggests methods. Ctrl+Shift+F formats the file and Ctrl+S saves a version. Select a diagnostic or jump to a runtime error line to debug.
4. Save each result with a different name. **Strategy Comparison** overlays the runs. **Restore experiment** opens a new draft with the stored source and settings. Rerun against the same local files and confirm the fingerprints. Full JSON contains the submitted configuration and all fills. Fills CSV lists executions. Summary CSV and JSON are separate.

```python
# @param period int 20 2 100
# @param fraction decimal 0.5 0.01 1

def on_candle(ctx, bar):
    mean = ctx.sma(ctx.params.period)
    if mean is None:
        return
    if bar.close > mean:
        ctx.buy(ctx.params.fraction)
    else:
        ctx.sell()
```

A parameter declaration contains a name, type and default. Numeric types take inclusive bounds. Use `# @param verbose bool true` or `# @param basis enum close close average` for booleans and choices. The integrated SDK reference and ten templates cover lifecycle, indicators, entry, exit, risk and cancellation. Inputs are validated on the server. Use deterministic logic and Decimal-compatible prices.

| Capability | Candles | Recorded book or synthetic fixture |
|---|---|---|
| Handler | on_candle(ctx, bar) | Add # @mode book and on_book(ctx, event) or on_trade(ctx, trade) |
| Decisions | Buy a fraction of the allocation from flat, sell all, or do nothing | Market IOC or limit GTC, cancellation by order ID |
| Execution | Next open with adverse slippage and fee, no depth | Native replay with latency, depth, queue estimates and partial fills |
| Risk | Maximum allocation and optional drawdown stop | Native notional, position and drawdown checks, no shorting |
| Benchmark | Full buy and hold | Cash with zero interest |
| Studies | Closed bars through now, None during warm-up | Use current bids, asks and event payload to build event studies |

Both modes support initialize(ctx), finish(ctx), ctx.log(message), cash, position, equity and fees. Book receipt times select an inclusive UTC range. The default is the first minute or the shorter available recording. The fee input applies to both maker and taker fills. The book chart uses one-second observed trade prints. Positions and curves are sampled. Execution exports include all fills for successful runs. The chart overlays at most the last 300. Short replays can lack sufficient history for risk ratios.

### Cloud runner setup

Execution is off by default. The prepared private preview has it enabled. A fresh cloud environment requires Linux x86-64, rootless Docker with seccomp, Python 3.12, the installed QuantForge research wheel, DuckDB and the current workspace sources. Use the existing SDK setup and run the following from the repository root on the cloud machine. Do not expose this API publicly.

```bash
docker pull python@sha256:3ed2b2d6f92e4b4fce1ae0ea0e6759f05799626387ec288962e947565ab7d3dc
.venv/bin/python scripts/lab_runner.py --probe
QF_LAB=1 .venv/bin/python -m unittest discover -s scripts -p test_lab.py
QF_LAB=1 target/release/quantforge-api
```

Guest limits are 6 CPU seconds, 128 MiB virtual address space, one process and a 24-second host transport deadline. The UI reports overall wall time and host worker peak RSS separately. Limit runs to 20,000 candles or 100,000 raw book events. Shorten the range for busy markets. Book jobs above 10,000 fills fail explicitly. Logs retain up to 200 messages. Packages, external network and filesystem access are unavailable to strategy code. If the isolated runtime is unavailable use the local editor, export and predefined strategies in Strategy Backtesting. Never run unreviewed .py files through the trusted host SDK.
