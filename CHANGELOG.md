# QuantForge changelog

## Unreleased

- Added historical candle research, paper simulation and Strategy Lab with optional isolated Python execution.
- Bounded HTTP payloads and exchange imports, restricted browser origins, added CSP and reduced sensitive error output.
- Documented private reporting, contributor checks and third-party notices. Added scheduled dependency reviews.

## 0.1.0 — source release candidate

- Record public Kraken BTC/USD market data and replay verified JSONL or partitioned Parquet with deterministic book validation.
- Simulate orders with latency, fees, position and cash reservations, queue assumptions and portfolio risk checks. Compare scenarios using exported reports.
- Query historical data with DuckDB and use the Python research SDK for callbacks, walk-forward evaluation and seeded bootstrap simulations.
- Explore market replay, simulated fills, equity and costs in a private Next.js workspace backed by Axum.
- Serialize replay frames incrementally, preserve fixture bytes across platforms and include the MIT license in source and Python packages.

The dashboard loads up to 200,000 events across verified depth-10 BTC/USD, ETH/USD and SOL/USD datasets. Historical replay defaults to recorded data. Synthetic fixtures require explicit selection. It offers two native strategies. Execution assumptions still need empirical calibration. Live depth uses the public feed only. The project has no order-routing integration.

See [release instructions](RELEASE.md) and [measurement details](PROGRESS.md#milestone-6-validation).
