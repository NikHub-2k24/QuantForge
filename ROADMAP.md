# QuantForge roadmap

1. **Core engine** — Offline and public Kraken verification passed. See [results](PROGRESS.md).
2. **Execution and accounting** — Implemented pending reservations, delayed cancellation, passive price-time priority, daily risk metrics, round trips and scenario comparisons. Added BTC/USD venue constraints, rolling simulated fee tiers, level impact and reversal reconciliation. Daily risk passed six-year independent validation. Empirical execution calibration remains open.
3. **Storage and performance** — Complete. Native partitioned Parquet, deterministic streaming replay, DuckDB summaries and candles, event and memory budgets, and experiment metadata passed [validation](PROGRESS.md#milestone-3-validation). Full equity and fill histories still scale with the replay event budget.
4. **Research SDK** — [Complete](PROGRESS.md#milestone-4-validation). PyO3 bindings, NumPy and Polars workflows, configurable momentum, mean reversion and market making, chronological train/test evaluation, walk-forward orchestration and dependence-aware Monte Carlo.
5. **Service and dashboard** — [Complete](PROGRESS.md#milestone-5-validation). Axum and Next.js research workflows for market visualization, replay, configuration, costs, equity, drawdown, risk, comparisons and exports.
6. **Release** — Profile representative datasets, audit dependencies and licensing, document deployment and reproducibility, and prepare open-source distribution.

Validate each milestone before starting the next. No real-money trading is in scope.
