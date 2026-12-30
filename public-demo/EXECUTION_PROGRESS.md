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
