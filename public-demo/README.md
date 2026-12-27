# QuantForge static demo

Use Node 22 or newer. Run `npm run build` and open `dist/index.html` directly. Cloudflare Pages settings are root `public-demo`, build `npm run build`, output `dist`. The output contains only HTML, CSS, JS and Pages security headers. No runtime dependencies, API, Python, secrets, telemetry or network access. Do not enable injected analytics. Local file previews do not apply HTTP headers.

The MIT-licensed project fixture [synthetic_btcusd.jsonl](../fixtures/synthetic_btcusd.jsonl) supplies 286 synthetic trades. ticks.json stores elapsed milliseconds, tenths of USD and millionths of BTC. No exchange data is redistributed. Bars group observed prints only. Replay speed is in bars per second. SMA windows count bars. EMA starts at the first close.

Each long entry uses the selected cash fraction including fees. All exits sell the complete position. Each fill uses the next observed open, adjusted adversely by the configured basis points. Notional, fees and close marks round half up to 10⁻⁸ USD. Quantities floor to affordable satoshis. Drawdown uses the running equity peak including starting cash. No leverage, queue, spread model beyond slippage or terminal liquidation. These short simulated returns have no predictive meaning.

Run `npm test` for offline checks. From this directory run `rustc reference.rs -o reference-bin && node verify.mjs` to check the source trades and compare every portfolio mark with an independent integer Rust calculation across 27 scenarios. This verifies the candle rules only. The full depth engine uses different execution assumptions. browser.py is a CI-only Playwright test outside dist.
<!-- Cloudflare deployment -->
