# Execution research handoff

Work only on feat/multi-venue-execution in public-demo/. Base public-demo and public-demo-v2 2b47302. Main b0e3925. Preserve the untracked cloud preview helper. No Cloudflare changes. Existing npm, build, Rust oracle (2448 marks), landing and nine workspace tests passed. Cloud proxy blocked production byte comparison and Coinbase destinations. Original Kraken CRC, wallet and strategy behavior stay independent. Static CI runs verification only.

Implementation order follows phases 0–7. See EXECUTION.md for methods and operational checks.

- 0 · Record baseline and validate feature branch in static CI

- 1 · Add fixed-point depth routing and verify 432 exhaustive cases

- 2 · Normalize verified Kraken depth and opt-in Coinbase batches with receipt-time gates

- 3 · Add isolated versioned tape storage, gap-aware replay and arrival-time TWAP

- 4 · Integrate tenth workspace with decision snapshots, cost attribution and research exports

- 5 · Run bounded sensitivity grids in a worker and gate live use on venue permissions

- 6 · Validate ten workspaces, adverse fills, sequencing, volatility and storage isolation

### Compatibility and verification update

Additional host access resolved the initial proxy blocks. The four production assets /app, /app.js, /app.css and /ruff.wasm matched the original local 2b47302 build by SHA-256. Anonymous Coinbase level2_batch produced a snapshot and l2update in a temporary Chromium profile trusting the cloud proxy CA. No Coinbase prices or derived comparisons retained. Public paired streaming remains disabled on rights grounds.

Node 22.24.0 clean install/build, npm test, browser.py and static_test.py passed. Existing Rust candle oracle matched 2,448 marks. The unbundled mock dual-socket check exercised start, update, CRC invalidation, gap capture, save and reload. A separate genuine Kraken book snapshot at 2026-12-30T08:06:59.959062Z was CRC checked. A 0.05 BTC single-venue sweep independently summed both sides at 26 bp and matched the engine, both full in simulation. This is one transient QA observation, not a reproducible return estimate. No real orders placed.

One local Chromium run on the 602-event test tape took about 0.23 s wall and 0.29 s aggregate browser CPU for the default study. Approximate page JS heap after the run was 10.9 MB, not peak browser or worker memory. No claim for other hardware. The Node 22 output measured 12,476,710 bytes total, largest file ruff.wasm 11,032,180 bytes. No production changes.

- 7 · Document execution methods, rights constraints, reproducibility and release safety
