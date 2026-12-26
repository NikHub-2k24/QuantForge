# QuantForge roadmap

1. **Core engine** — Offline checks pass. Retain the live Kraken verification gate in [PROGRESS.md](PROGRESS.md). Review current exchange documentation and confirm Linux and Windows CI on the pushed branch.
2. **Execution and accounting** — Reserve pending cash and inventory across orders. Add cancel latency, price-time priority across competing orders, lot and tick sizes, fee tiers, deeper queue and impact scenarios, and reconciliation for partial exits. Validate realized and unrealized PnL under reversals. Define regular sampling and minimum histories for volatility, annualized return, Sharpe, Sortino, Calmar, VaR and Expected Shortfall. Define round trips for win rate and profit factor. Test stress scenarios, exposure, turnover and strategy comparisons.
3. **Storage and performance** — Partition immutable Parquet datasets by venue, instrument and time, add DuckDB queries, bounded report storage, configurable memory budgets and experiment manifests.
4. **Research SDK** — PyO3 bindings, NumPy and Polars workflows, configurable momentum, mean reversion and market making, chronological train/test evaluation, walk-forward orchestration and dependence-aware Monte Carlo.
5. **Service and dashboard** — Axum and Next.js research workflows for market visualization, replay, configuration, costs, equity, drawdown, risk, comparisons and exports.
6. **Release** — Profile representative datasets, audit dependencies and licensing, document deployment and reproducibility, and prepare open-source distribution.

Validate each milestone before starting the next. No real-money trading is in scope.
