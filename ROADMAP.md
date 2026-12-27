# QuantForge roadmap

1. **Core engine** — Offline and public Kraken verification passed. See [results](PROGRESS.md).
2. **Execution and accounting** — Implemented pending reservations, delayed cancellation, passive price-time priority, daily risk metrics, round trips and scenario comparisons. Added BTC/USD venue constraints, rolling simulated fee tiers, level impact and reversal reconciliation. Daily risk passed six-year independent validation. Empirical execution calibration remains open.
3. **Storage and performance** — Complete. Native partitioned Parquet, deterministic streaming replay, DuckDB summaries and candles, event and memory budgets, and experiment metadata passed [validation](PROGRESS.md#milestone-3-validation). Full equity and fill histories still scale with the replay event budget.
4. **Research SDK** — [Complete](PROGRESS.md#milestone-4-validation). PyO3 bindings, NumPy and Polars workflows, configurable momentum, mean reversion and market making, chronological train/test evaluation, walk-forward orchestration and dependence-aware Monte Carlo.
5. **Service and dashboard** — [Complete](PROGRESS.md#milestone-5-validation). Axum and Next.js research workflows for market visualization, replay, configuration, costs, equity, drawdown, risk, comparisons and exports.
6. **Release preparation** — [Complete](PROGRESS.md#milestone-6-validation). Benchmarks, dependency checks, deployment, rollback and source packaging are documented. Public distribution remains a separate decision.
7. **Real market data integration** — [Complete](PROGRESS.md#milestone-7-validation). Recorded Kraken history, public live markets and explicit synthetic tests share the private dashboard.

8. **Historical research and paper trading** — [Validated locally](PROGRESS.md#milestone-8-validation). Follow-up work includes seamless depth rotation, streaming multi-segment portfolio accounting, large trade archive stress tests and an S3-compatible restore drill.

9. **Research workspace** — [Validation notes](PROGRESS.md#milestone-9-validation). Interactive charts, watchlists, saved experiments, execution analysis and paper accounting. Future work includes on-demand native-resolution historical zoom, persistent paper portfolios and server-side pagination of depth timelines.

10. **Strategy Lab** — [Validation notes](PROGRESS.md#milestone-10-validation). Local Python editing, isolated historical execution and comparisons. Future work includes independent sandbox review, stronger VM isolation and larger research runs with controlled resource budgets.

Validate each milestone before starting the next. No real-money trading is in scope.
