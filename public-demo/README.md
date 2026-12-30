# QuantForge · browser research demo

Run `npm ci` with Node 22+ in `public-demo`. Use the existing Cloudflare static settings.

| Root | Build | Output |
| --- | --- | --- |
| public-demo | npm run build | dist |

Only publish dist when authorized. No Worker script, bindings, server functions, environment variables, API keys or database services are required. Serve over HTTPS for browser storage, WebAssembly and clipboard support. Opening via file:// can prevent access to assets. Preserve _headers and disable injected analytics. The build rejects individual files at or above 25 MiB. Third-party licenses and QuantForge's MIT license are included in licenses.txt. Lightweight Charts links to TradingView on each terminal chart.

## Data and execution

The landing page uses 286 explicitly synthetic trade prints from the [MIT fixture](../fixtures/synthetic_btcusd.jsonl). Launch Application opens the original dashboard shell with Kraken history selected. Public requests go directly from the browser to api.kraken.com and ws.kraken.com. No exchange data ships in the bundle. Access depends on network, geography and provider terms.

- Overview, Historical Replay and Strategy Backtesting share a candle selection. Kraken returns a limited recent window, up to 720 completed candles. The open bucket is discarded. Missing intervals or invalid OHLC values reject the response. Data Management supports separate local Kraken JSON imports. A failed request identifies cached data or an unavailable feed. Synthetic BTC/USD requires explicit selection.
- Replay advances by completed candles. No historical depth is fabricated. Live Market Explorer and Paper Trading subscribe to the selected pair's trades and depth 10, verify CRC32 and reconnect on failure. Paper accounts use the original eight-decimal wallet, next observed book, fill-or-kill market orders and 26 bp fees. Each starts at 10,000 simulated USD. Pending orders are local to the active view. No queue, network latency or real trading.
- Candle runs are long-only and use next-open pricing, adverse slippage and per-fill fees. Cash and position use eight decimal places. Notional, fees and closing marks round half up. Entries size down to affordable satoshis. Open positions are marked without forced liquidation. No depth constraints. Annualized risk ratios are omitted. Save named runs to compare normalized curves.
- IndexedDB stores pair-specific wallets, candle windows and Strategy Lab projects. Settings and comparison summaries use localStorage. Storage is local to this browser and origin. Export before clearing site data. The Lab includes ten editable templates and Ruff WASM diagnostics. Arbitrary Python execution is disabled. No strategy source is uploaded.

## Verification

Run `npm test`, then `rustc reference.rs -o reference-bin && node verify.mjs`. Optionally append paths to downloaded Kraken OHLC response files for additional parity checks. This independent Rust oracle compares candle equity, drawdown, fees and fill counts at every step. It does not certify equivalence to the full Rust depth engine.

After building, run `python browser.py` and `python static_test.py` with Playwright and Chrome or Chromium. Tests intercept static requests from dist without an app server and exercise offline errors, explicit fixture selection, all nine workspaces, chart studies, simulated book validation and local storage. Live market access is intentionally separate from reproducible CI.

## Execution Analytics · Milestone 11

Open **Execution Analytics** in the Research group. Choose **Load synthetic test** for a deterministic software example or import a permitted pair of recorded BTC/USD ladders. The ordinary build does not enable live paired recording. Anonymous connectivity is separate from permission to use, benchmark or redistribute venue data.

[Methods, licensing, dataset format, validation and rollback](EXECUTION.md) · [Progress](EXECUTION_PROGRESS.md)

The existing Workers configuration runs from the **repository root** with Node 22 and `npm ci --prefix public-demo && npm --prefix public-demo run build`. The static assets are in `public-demo/dist`. The subdirectory instructions above remain useful for local builds. The additional workspace uses a same-origin static Web Worker. No Cloudflare function, server-side compute or external data service is required for replay.

### Historical BTC/USDT execution

Open **Execution Analytics → Historical BTC/USDT · Zenodo 2022** or use
`app.html#zenodo`. Pick two venues, side, BTC quantity, fee assumptions in
basis points and percentage depth haircuts. Navigate matched snapshots or
choose **Compare matched hours**. The annual study runs locally in a worker.
Download Hourly JSON for replication or Hourly CSV for spreadsheets.
[Data attribution, methodology and results](ZENODO.md).
