//! Event-driven backtesting harness pairing [`ReplayEngine`], [`ExecutionSimulator`],
//! [`RiskManager`], [`Portfolio`], and validation benchmark strategies.

use quantforge_event_engine::{
    EventHandler, MarketView, ReplayConfig, ReplayEngine, ReplayError, ReplayStats,
};
use quantforge_execution_simulator::{
    ExecutionConfig, ExecutionSimulator, Fill, Order, OrderRequest, OrderSide, OrderType,
    QueueAssumption, TimeInForce,
};
use quantforge_market_data::{EventPayload, MarketEvent};
use quantforge_portfolio::{EquityPoint, Portfolio, PortfolioConfig, PortfolioError};
use quantforge_risk::{
    MonteCarloConfig, MonteCarloResult, PerformanceMetrics, RiskDecision, RiskLimits, RiskManager,
    StressScenario, compute_metrics, run_seeded_monte_carlo,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use thiserror::Error;

/// Strategy interface receiving strictly point-in-time market views (no look-ahead).
pub trait Strategy {
    fn name(&self) -> &str;
    /// Stable input parameters for the experiment report.
    fn parameters(&self) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
    /// Called after matching, before new submissions. IDs refer to current open orders.
    fn cancellations(&mut self, _view: &MarketView<'_>, _open: &[Order]) -> Vec<u64> {
        Vec::new()
    }
    fn on_event(&mut self, view: &MarketView<'_>, portfolio: &Portfolio) -> Vec<OrderRequest>;
    /// Fallible decision hook for language adapters. Cancellations execute first.
    fn decide(
        &mut self,
        view: &MarketView<'_>,
        portfolio: &Portfolio,
        open: &[Order],
    ) -> Result<(Vec<u64>, Vec<OrderRequest>), String> {
        Ok((
            self.cancellations(view, open),
            self.on_event(view, portfolio),
        ))
    }
}

/// Simple buy-and-hold validation benchmark strategy.
pub struct BuyAndHoldStrategy {
    allocation_fraction: Decimal,
    entered: bool,
}

impl BuyAndHoldStrategy {
    pub fn new(allocation_fraction: Decimal) -> Self {
        Self {
            allocation_fraction,
            entered: false,
        }
    }
}

impl Default for BuyAndHoldStrategy {
    fn default() -> Self {
        Self::new(Decimal::new(90, 2)) // 90% allocation leaves fee/slippage buffer.
    }
}

impl Strategy for BuyAndHoldStrategy {
    fn parameters(&self) -> BTreeMap<String, String> {
        BTreeMap::from([(
            "allocation_fraction".into(),
            self.allocation_fraction.to_string(),
        )])
    }
    fn name(&self) -> &str {
        "buy-and-hold"
    }

    fn on_event(&mut self, view: &MarketView<'_>, portfolio: &Portfolio) -> Vec<OrderRequest> {
        if self.entered || !view.orderbook.is_synchronized() {
            return Vec::new();
        }
        let Some(ask) = view.orderbook.best_ask() else {
            return Vec::new();
        };
        if ask.price <= Decimal::ZERO {
            return Vec::new();
        }
        let budget = portfolio.cash_usd() * self.allocation_fraction;
        let qty = (budget / ask.price).round_dp(6);
        if qty <= Decimal::ZERO {
            return Vec::new();
        }
        self.entered = true;
        vec![OrderRequest {
            side: OrderSide::Buy,
            order_type: OrderType::Market,
            qty,
            limit_price: None,
            time_in_force: TimeInForce::IOC,
            tag: "buy_and_hold_entry".to_string(),
        }]
    }
}

/// Simple unoptimized moving-average crossover benchmark strategy for engine validation.
///
/// Updates SMAs strictly on synchronized L2 mid-price snapshots/updates and enforces
/// a cooldown in events to prevent rapid flapping on noisy books.
pub struct MovingAverageCrossoverStrategy {
    fast_window: usize,
    slow_window: usize,
    allocation_fraction: Decimal,
    cooldown_events: usize,
    prices: VecDeque<Decimal>,
    prev_fast_above_slow: Option<bool>,
    events_since_trade: usize,
}

impl MovingAverageCrossoverStrategy {
    pub fn new(
        fast_window: usize,
        slow_window: usize,
        allocation_fraction: Decimal,
        cooldown_events: usize,
    ) -> Self {
        assert!(fast_window > 0 && slow_window > fast_window);
        Self {
            fast_window,
            slow_window,
            allocation_fraction,
            cooldown_events,
            prices: VecDeque::with_capacity(slow_window),
            prev_fast_above_slow: None,
            events_since_trade: cooldown_events,
        }
    }
}

impl Default for MovingAverageCrossoverStrategy {
    fn default() -> Self {
        Self::new(8, 24, Decimal::new(50, 2), 10)
    }
}

impl Strategy for MovingAverageCrossoverStrategy {
    fn parameters(&self) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("fast_window".into(), self.fast_window.to_string()),
            ("slow_window".into(), self.slow_window.to_string()),
            (
                "allocation_fraction".into(),
                self.allocation_fraction.to_string(),
            ),
            ("cooldown_events".into(), self.cooldown_events.to_string()),
        ])
    }
    fn name(&self) -> &str {
        "ma-crossover"
    }

    fn on_event(&mut self, view: &MarketView<'_>, portfolio: &Portfolio) -> Vec<OrderRequest> {
        if !matches!(
            view.event.payload,
            EventPayload::BookSnapshot { .. } | EventPayload::BookUpdate { .. }
        ) {
            return Vec::new();
        }
        self.events_since_trade = self.events_since_trade.saturating_add(1);
        let Some(mid) = view.orderbook.mid_price() else {
            return Vec::new();
        };
        if self.prices.len() == self.slow_window {
            self.prices.pop_front();
        }
        self.prices.push_back(mid);
        if self.prices.len() < self.slow_window {
            return Vec::new();
        }

        let slow_sum: Decimal = self.prices.iter().copied().sum();
        let fast_sum: Decimal = self
            .prices
            .iter()
            .rev()
            .take(self.fast_window)
            .copied()
            .sum();
        let fast_sma = fast_sum / Decimal::from(self.fast_window as u64);
        let slow_sma = slow_sum / Decimal::from(self.slow_window as u64);
        let fast_above = fast_sma > slow_sma;

        let prev = self.prev_fast_above_slow;
        self.prev_fast_above_slow = Some(fast_above);
        if self.events_since_trade < self.cooldown_events {
            return Vec::new();
        }

        match (prev, fast_above) {
            (Some(false), true) if portfolio.position_qty().is_zero() => {
                let ask_px = view.orderbook.best_ask().map(|l| l.price).unwrap_or(mid);
                let budget = portfolio.cash_usd() * self.allocation_fraction;
                let qty = (budget / ask_px).round_dp(6);
                if qty <= Decimal::ZERO {
                    return Vec::new();
                }
                self.events_since_trade = 0;
                vec![OrderRequest {
                    side: OrderSide::Buy,
                    order_type: OrderType::Market,
                    qty,
                    limit_price: None,
                    time_in_force: TimeInForce::IOC,
                    tag: "ma_cross_long_entry".to_string(),
                }]
            }
            (Some(true), false) if portfolio.position_qty() > Decimal::ZERO => {
                self.events_since_trade = 0;
                vec![OrderRequest {
                    side: OrderSide::Sell,
                    order_type: OrderType::Market,
                    qty: portfolio.position_qty(),
                    limit_price: None,
                    time_in_force: TimeInForce::IOC,
                    tag: "ma_cross_long_exit".to_string(),
                }]
            }
            _ => Vec::new(),
        }
    }
}

/// Complete configuration for a deterministic backtest run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BacktestConfig {
    pub symbol: String,
    pub book_depth: usize,
    pub strict_book_validation: bool,
    pub portfolio: PortfolioConfig,
    pub execution: ExecutionConfig,
    /// Maximum premium above the current ask on simulated market buys.
    #[serde(default = "default_protection")]
    pub buy_protection_bps: Decimal,
    #[serde(default)]
    pub cancel_latency_ns: i64,
    pub risk: RiskLimits,
    pub monte_carlo: Option<MonteCarloConfig>,
}

fn default_protection() -> Decimal {
    Decimal::from(100)
}

impl Default for BacktestConfig {
    fn default() -> Self {
        Self {
            symbol: "BTC/USD".to_string(),
            book_depth: 10,
            strict_book_validation: false,
            portfolio: PortfolioConfig::default(),
            execution: ExecutionConfig::default(),
            buy_protection_bps: default_protection(),
            cancel_latency_ns: 0,
            risk: RiskLimits::default(),
            monte_carlo: Some(MonteCarloConfig {
                seed: 42,
                iterations: 500,
            }),
        }
    }
}

impl BacktestConfig {
    /// Returns a stressed copy of this config without mutating the baseline.
    pub fn with_stress(&self, scenario: &StressScenario) -> Self {
        let mut out = self.clone();
        out.execution.maker_fee_bps *= scenario.fee_multiplier;
        out.execution.taker_fee_bps *= scenario.fee_multiplier;
        if let Some(venue) = &mut out.execution.venue {
            for tier in &mut venue.tiers {
                tier.maker_bps *= scenario.fee_multiplier;
                tier.taker_bps *= scenario.fee_multiplier;
            }
        }
        out.execution.latency_ns = out
            .execution
            .latency_ns
            .saturating_add(scenario.extra_latency_ns);
        out.execution.extra_taker_slippage_bps += scenario.extra_taker_slippage_bps;
        out
    }
}

/// Execution summary distinguishing modeled fills from observed market events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionSummary {
    pub fill_origin: String,
    pub queue_assumption: QueueAssumption,
    pub orders_submitted: usize,
    pub reserved_cash_usd: Decimal,
    pub pending_buy_qty: Decimal,
    pub pending_sell_qty: Decimal,
    pub risk_rejected_orders: usize,
    pub submission_errors: usize,
    pub rejected_fills: usize,
    pub total_fills: usize,
    pub partial_fills: usize,
    pub maker_fills: usize,
    pub taker_fills: usize,
    pub open_orders_at_end: usize,
    pub canceled_unfilled_qty: Decimal,
}

/// Full structured report exported as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_sha256: Option<String>,
    pub engine_version: String,
    pub strategy_parameters: BTreeMap<String, String>,
    pub strategy_name: String,
    pub symbol: String,
    pub is_synthetic_data: bool,
    pub data_source_notice: String,
    pub config: BacktestConfig,
    pub replay_stats: ReplayStats,
    pub execution_summary: ExecutionSummary,
    pub metrics: PerformanceMetrics,
    pub monte_carlo: Option<MonteCarloResult>,
    pub fills: Vec<Fill>,
}

/// Output of [`run_backtest`]: report + full mark-to-market equity curve.
#[derive(Debug, Clone)]
pub struct BacktestOutcome {
    pub report: BacktestReport,
    pub equity_curve: Vec<EquityPoint>,
}

#[derive(Debug, Error)]
pub enum BacktestError {
    #[error("strategy error: {0}")]
    Strategy(String),
    #[error("portfolio error: {0}")]
    Portfolio(#[from] PortfolioError),
    #[error("replay error: {0}")]
    Replay(String),
}

struct BacktestDriver<'a, S: Strategy> {
    start: usize,
    seen: usize,
    strategy: &'a mut S,
    cfg: &'a BacktestConfig,
    sim: ExecutionSimulator,
    risk: RiskManager,
    portfolio: Portfolio,
    orders_submitted: usize,
    risk_rejected_orders: usize,
    submission_errors: usize,
    rejected_fills: usize,
}

/// Recompute from residual orders so fills, IOC expiry and cancellation release funds.
#[derive(Default)]
struct Reservations {
    cash: Decimal,
    buys: Decimal,
    sells: Decimal,
}

impl<S: Strategy> BacktestDriver<'_, S> {
    fn buy_cost(&self, price: Decimal, qty: Decimal) -> Decimal {
        let fees = self
            .cfg
            .execution
            .maker_fee_bps
            .max(self.cfg.execution.taker_fee_bps);
        let fees = self
            .cfg
            .execution
            .venue
            .iter()
            .flat_map(|v| &v.tiers)
            .fold(fees, |max, t| max.max(t.maker_bps).max(t.taker_bps));
        let gross = price * qty;
        gross + gross * fees / Decimal::from(10000)
    }
    fn reservations(&self) -> Reservations {
        let mut held = Reservations::default();
        for order in self.sim.open_orders() {
            let qty = order.remaining_qty();
            match order.side {
                OrderSide::Buy => {
                    held.buys += qty;
                    held.cash += self.buy_cost(order.limit_price.expect("protected buy"), qty);
                }
                OrderSide::Sell => held.sells += qty,
            }
        }
        held
    }

    fn can_fund(&self, req: &mut OrderRequest, ask: Decimal) -> bool {
        if req.qty <= Decimal::ZERO {
            return false;
        }
        if req.order_type == OrderType::Market {
            req.limit_price = None;
            if req.side == OrderSide::Buy {
                // Bound the cost even if the market gaps during simulated latency.
                req.order_type = OrderType::Limit;
                req.time_in_force = TimeInForce::IOC;
                let cap = ask * (Decimal::ONE + self.cfg.buy_protection_bps / Decimal::from(10000));
                req.limit_price = Some(if let Some(v) = &self.cfg.execution.venue {
                    if ask * req.qty < v.cost_min {
                        return false;
                    }
                    v.floor_price(cap)
                } else {
                    cap
                });
            }
        }
        let held = self.reservations();
        let position = self.portfolio.position_qty();
        // Independent one-order checks miss exposure added by split orders.
        // Bound each side separately, since opposite orders may never fill.
        let mut limit = self.cfg.risk.max_position_base;
        if self.portfolio.max_drawdown_pct() >= self.cfg.risk.max_drawdown_pct {
            limit = limit.min(position.abs());
        }
        match req.side {
            OrderSide::Buy => {
                let Some(price) = req.limit_price else {
                    return false;
                };
                price > Decimal::ZERO
                    && position + held.buys + req.qty <= limit
                    && (self.cfg.portfolio.allow_negative_cash
                        || held.cash + self.buy_cost(price, req.qty) <= self.portfolio.cash_usd())
            }
            OrderSide::Sell => {
                let floor = if self.cfg.portfolio.allow_short && self.cfg.risk.allow_short {
                    -limit
                } else {
                    Decimal::ZERO
                };
                position - held.sells - req.qty >= floor
            }
        }
    }
}

impl<'a, S: Strategy> EventHandler for BacktestDriver<'a, S> {
    type Error = BacktestError;

    fn on_market_event(&mut self, view: &MarketView<'_>) -> Result<(), Self::Error> {
        self.seen += 1;
        if self.seen <= self.start {
            return Ok(());
        }
        if !view.orderbook.is_synchronized() {
            self.sim.invalidate_book();
            return Ok(());
        }
        // No fill may enter the ledger without a contemporaneous equity mark.
        let Some(mid) = view.orderbook.mid_price() else {
            return Err(BacktestError::Replay(format!(
                "expected a two-sided book at sequence {}",
                view.seq
            )));
        };
        let mut fills = Vec::new();
        match &view.event.payload {
            EventPayload::BookSnapshot { .. } | EventPayload::BookUpdate { .. } => {
                fills = self.sim.on_book(view.sim_time_ns, view.orderbook);
            }
            EventPayload::Trade(trade) => {
                fills = self.sim.on_timestamped_trade(
                    view.sim_time_ns,
                    view.orderbook,
                    trade,
                    view.event.exchange_ts_ns,
                );
            }
            _ => {}
        }

        let traded = !fills.is_empty();
        for fill in fills {
            // Never publish a report with fills missing from the cash ledger.
            self.portfolio.apply_fill(&fill)?;
        }

        // Mark portfolio to market on synchronized L2 mid-price.
        if traded
            || matches!(
                view.event.payload,
                EventPayload::BookSnapshot { .. } | EventPayload::BookUpdate { .. }
            )
        {
            self.portfolio.mark_to_market(view.sim_time_ns, mid)?;
        }

        self.sim.advance_time(view.sim_time_ns);
        let (cancellations, requests) = self
            .strategy
            .decide(view, &self.portfolio, self.sim.open_orders())
            .map_err(BacktestError::Strategy)?;
        for id in cancellations {
            self.sim
                .request_cancel(id, view.sim_time_ns, self.cfg.cancel_latency_ns);
        }

        for mut req in requests {
            let ask = view.orderbook.best_ask().expect("mid requires ask").price;
            if !self.can_fund(&mut req, ask) {
                self.risk_rejected_orders += 1;
                continue;
            }
            match self.risk.check_order(&req, mid, &self.portfolio) {
                RiskDecision::Approved => match self.sim.submit_with_reference(
                    req,
                    view.sim_time_ns,
                    view.orderbook.best_bid().map(|b| b.price),
                ) {
                    Ok(_) => self.orders_submitted += 1,
                    Err(_) => self.submission_errors += 1,
                },
                RiskDecision::Rejected { .. } => {
                    self.risk_rejected_orders += 1;
                }
            }
        }
        Ok(())
    }
}

/// Runs a deterministic end-to-end backtest over `events`.
pub fn run_backtest<S: Strategy>(
    events: &[MarketEvent],
    cfg: &BacktestConfig,
    strategy: &mut S,
) -> Result<BacktestOutcome, BacktestError> {
    run_backtest_stream(
        events.iter().map(Ok::<_, std::convert::Infallible>),
        cfg,
        strategy,
        0,
    )
}

/// Stream inputs while retaining fills and equity observations for the report.
pub fn run_backtest_stream<
    S: Strategy,
    T: std::borrow::Borrow<MarketEvent>,
    E: std::fmt::Display,
>(
    events: impl IntoIterator<Item = Result<T, E>>,
    cfg: &BacktestConfig,
    strategy: &mut S,
    speed: u32,
) -> Result<BacktestOutcome, BacktestError> {
    run_after_prefix(events, cfg, strategy, speed, 0)
}

/// Rebuild the book from the prefix without marking equity, invoking the strategy
/// or submitting orders until the first evaluated event. Stats include the prefix.
pub fn run_after_prefix<S: Strategy, T: std::borrow::Borrow<MarketEvent>, E: std::fmt::Display>(
    events: impl IntoIterator<Item = Result<T, E>>,
    cfg: &BacktestConfig,
    strategy: &mut S,
    speed: u32,
    start: usize,
) -> Result<BacktestOutcome, BacktestError> {
    if cfg.buy_protection_bps < Decimal::ZERO
        || cfg.execution.maker_fee_bps < Decimal::ZERO
        || cfg.execution.taker_fee_bps < Decimal::ZERO
        || cfg.execution.maker_fee_bps >= Decimal::from(10000)
        || cfg.execution.taker_fee_bps >= Decimal::from(10000)
    {
        return Err(BacktestError::Replay(
            "invalid fee or market protection".into(),
        ));
    }
    if cfg.cancel_latency_ns < 0
        || cfg.execution.latency_ns < 0
        || cfg.execution.extra_taker_slippage_bps < Decimal::ZERO
        || cfg.execution.extra_taker_slippage_bps >= Decimal::from(10000)
    {
        return Err(BacktestError::Replay("invalid latency or slippage".into()));
    }
    if let Some(venue) = &cfg.execution.venue
        && (venue.symbol != cfg.symbol || !venue.valid(&cfg.execution))
    {
        return Err(BacktestError::Replay(
            "invalid venue settings or symbol mismatch".into(),
        ));
    }
    let engine = ReplayEngine::new(ReplayConfig {
        symbol: cfg.symbol.clone(),
        depth: cfg.book_depth,
        strict_book_validation: cfg.strict_book_validation,
    })
    .map_err(|e| BacktestError::Replay(e.to_string()))?;

    let strategy_parameters = strategy.parameters();
    let mut driver = BacktestDriver {
        start,
        seen: 0,
        cfg,
        strategy,
        sim: ExecutionSimulator::new(cfg.execution.clone()),
        risk: RiskManager::new(cfg.risk.clone()),
        portfolio: Portfolio::new(cfg.portfolio.clone())?,
        orders_submitted: 0,
        risk_rejected_orders: 0,
        submission_errors: 0,
        rejected_fills: 0,
    };

    let replay_stats = engine
        .replay_stream(events, &mut driver, speed)
        .map_err(|e| match e {
            ReplayError::Handler { source, .. } => source,
            other => BacktestError::Replay(other.to_string()),
        })?;

    let is_synthetic_data = replay_stats.synthetic_events > 0;
    let data_source_notice = match (replay_stats.observed_events, replay_stats.synthetic_events) {
        (0, s) if s > 0 => "SYNTHETIC OFFLINE FIXTURE — NOT REAL MARKET DATA".to_string(),
        (o, 0) if o > 0 => {
            "OBSERVED: Kraken Spot public WebSocket v2 (simulated fills)".to_string()
        }
        _ => "MIXED OR EMPTY EVENT STREAM".to_string(),
    };

    let metrics = compute_metrics(&driver.portfolio);
    let monte_carlo = cfg
        .monte_carlo
        .as_ref()
        .and_then(|mc| run_seeded_monte_carlo(driver.portfolio.equity_curve(), mc));

    let held = driver.reservations();
    let (fills, equity_curve) = driver.portfolio.into_history();
    let report = BacktestReport {
        strategy_parameters,
        input_sha256: None,
        engine_version: env!("CARGO_PKG_VERSION").into(),
        strategy_name: driver.strategy.name().to_string(),
        symbol: cfg.symbol.clone(),
        is_synthetic_data,
        data_source_notice,
        config: cfg.clone(),
        replay_stats,
        execution_summary: ExecutionSummary {
            fill_origin: "simulated_model".to_string(),
            queue_assumption: QueueAssumption::ConservativeBackOfQueue,
            orders_submitted: driver.orders_submitted,
            reserved_cash_usd: held.cash,
            pending_buy_qty: held.buys,
            pending_sell_qty: held.sells,
            risk_rejected_orders: driver.risk_rejected_orders,
            submission_errors: driver.submission_errors,
            rejected_fills: driver.rejected_fills,
            total_fills: driver.sim.total_fills(),
            partial_fills: driver.sim.partial_fills(),
            maker_fills: driver.sim.maker_fills(),
            taker_fills: driver.sim.taker_fills(),
            open_orders_at_end: driver.sim.open_orders().len(),
            canceled_unfilled_qty: driver.sim.canceled_unfilled_qty(),
        },
        metrics,
        monte_carlo,
        fills,
    };

    Ok(BacktestOutcome {
        report,
        equity_curve,
    })
}

/// Formats an equity curve slice as CSV with explicit synthetic data labeling.
pub fn equity_curve_to_csv(curve: &[EquityPoint], is_synthetic: bool) -> String {
    let mut out = String::from(
        "timestamp_ns,mark_price,cash_usd,position_qty,gross_exposure_usd,equity_usd,gross_realized_pnl_usd,unrealized_pnl_usd,fees_paid_usd,drawdown_abs_usd,drawdown_pct,source_is_synthetic\n",
    );
    for p in curve {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{}\n",
            p.timestamp_ns,
            p.mark_price,
            p.cash_usd,
            p.position_qty,
            p.gross_exposure_usd,
            p.equity_usd,
            p.gross_realized_pnl_usd,
            p.unrealized_pnl_usd,
            p.fees_paid_usd,
            p.drawdown_abs_usd,
            p.drawdown_pct,
            is_synthetic,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    #[test]
    fn prefix_rebuilds_book_without_exposing_training_events() {
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 30,
            ..Default::default()
        });
        let start = 12;
        let mut strategy = BuyAndHoldStrategy::default();
        let result = run_after_prefix(
            events.iter().map(Ok::<_, std::convert::Infallible>),
            &BacktestConfig::default(),
            &mut strategy,
            0,
            start,
        )
        .unwrap();
        assert!(result.equity_curve[0].timestamp_ns >= events[start].local_receipt_ts_ns);
        assert_eq!(result.equity_curve[0].position_qty, Decimal::ZERO);
        assert!(result.report.fills[0].timestamp_ns > events[start].local_receipt_ts_ns);
    }

    #[test]
    fn callback_failure_is_terminal() {
        struct Failing;
        impl super::Strategy for Failing {
            fn name(&self) -> &str {
                "failing"
            }
            fn on_event(&mut self, _: &MarketView<'_>, _: &Portfolio) -> Vec<OrderRequest> {
                unreachable!()
            }
            fn decide(
                &mut self,
                _: &MarketView<'_>,
                _: &Portfolio,
                _: &[Order],
            ) -> Result<(Vec<u64>, Vec<OrderRequest>), String> {
                Err("cancel run".into())
            }
        }
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 1,
            ..Default::default()
        });
        assert!(
            matches!(run_backtest(&events,&BacktestConfig::default(),&mut Failing),Err(BacktestError::Strategy(s)) if s=="cancel run")
        );
    }

    struct CompetingOrders;
    impl super::Strategy for CompetingOrders {
        fn name(&self) -> &str {
            "competing"
        }
        fn on_event(&mut self, v: &MarketView<'_>, p: &Portfolio) -> Vec<OrderRequest> {
            if v.seq != 1 && (v.seq != 2 || p.position_qty().is_zero()) {
                return vec![];
            }
            let buy = v.seq == 1;
            vec![
                OrderRequest {
                    side: if buy { OrderSide::Buy } else { OrderSide::Sell },
                    order_type: OrderType::Market,
                    qty: if buy {
                        Decimal::new(6, 1)
                    } else {
                        p.position_qty()
                    },
                    limit_price: None,
                    time_in_force: TimeInForce::IOC,
                    tag: String::new()
                };
                2
            ]
        }
    }

    #[test]
    fn one_sided_book_cannot_execute_without_a_portfolio_mark() {
        use quantforge_orderbook::{PriceLevel, compute_kraken_checksum_from_levels};
        let mut events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig::default());
        let asks = vec![PriceLevel::new(Decimal::from(90000), Decimal::ONE)];
        let checksum = Some(compute_kraken_checksum_from_levels(&[], &asks));
        events[1].payload = EventPayload::BookSnapshot {
            depth: 10,
            bids: vec![],
            asks,
            checksum,
        };
        let mut cfg = BacktestConfig::default();
        cfg.execution.latency_ns = 0;
        let result = run_backtest(&events[..2], &cfg, &mut CompetingOrders);
        assert!(matches!(result, Err(BacktestError::Replay(ref msg)) if msg.contains("two-sided")));
    }

    #[test]
    fn pending_cash_includes_fees_and_cannot_be_spent_twice() {
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig::default());
        let cfg = BacktestConfig::default();
        let run = run_backtest(&events[..1], &cfg, &mut CompetingOrders).unwrap();
        let summary = run.report.execution_summary;
        assert_eq!(summary.pending_buy_qty, Decimal::new(6, 1));
        assert_eq!(summary.risk_rejected_orders, 1);
        assert_eq!(
            summary.reserved_cash_usd,
            rust_decimal_macros::dec!(90000.5)
                * rust_decimal_macros::dec!(1.01)
                * rust_decimal_macros::dec!(0.6)
                * rust_decimal_macros::dec!(1.0026)
        );
    }

    #[test]
    fn drawdown_limit_counts_pending_same_side_orders() {
        struct SplitExit;
        impl super::Strategy for SplitExit {
            fn name(&self) -> &str {
                "split-exit"
            }
            fn on_event(&mut self, v: &MarketView<'_>, p: &Portfolio) -> Vec<OrderRequest> {
                let mut orders = super::Strategy::on_event(&mut CompetingOrders, v, p);
                if v.seq == 2 && !orders.is_empty() {
                    orders.push(orders[0].clone());
                }
                orders
            }
        }
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig::default());
        let mut cfg = BacktestConfig::default();
        cfg.portfolio.allow_short = true;
        cfg.risk.allow_short = true;
        cfg.risk.max_drawdown_pct = Decimal::new(1, 4);
        let run = run_backtest(&events[..2], &cfg, &mut SplitExit).unwrap();
        let pos = run.equity_curve.last().unwrap().position_qty;
        assert!(
            pos > Decimal::ZERO && run.report.metrics.max_drawdown_pct >= cfg.risk.max_drawdown_pct
        );
        let sells = run.report.execution_summary.pending_sell_qty;
        assert_eq!(sells, pos * Decimal::TWO);
    }

    #[test]
    fn competing_sells_cannot_reuse_inventory_and_ioc_releases_cash() {
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig::default());
        let run = run_backtest(
            &events[..2],
            &BacktestConfig::default(),
            &mut CompetingOrders,
        )
        .unwrap();
        let summary = run.report.execution_summary;
        assert_eq!(summary.orders_submitted, 2);
        assert_eq!(summary.risk_rejected_orders, 2);
        assert_eq!(summary.reserved_cash_usd, Decimal::ZERO);
        assert_eq!(
            summary.pending_sell_qty,
            run.equity_curve.last().unwrap().position_qty
        );
    }

    #[test]
    fn gap_above_protection_cancels_buy_without_consuming_cash() {
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig::default());
        let mut cfg = BacktestConfig {
            buy_protection_bps: Decimal::ZERO,
            ..Default::default()
        };
        cfg.execution.extra_taker_slippage_bps = Decimal::from(10);
        let run = run_backtest(&events[..2], &cfg, &mut CompetingOrders).unwrap();
        assert!(run.report.fills.is_empty());
        assert_eq!(
            run.report.execution_summary.canceled_unfilled_qty,
            Decimal::new(6, 1)
        );
        assert_eq!(
            run.report.execution_summary.reserved_cash_usd,
            Decimal::ZERO
        );
    }
    use quantforge_market_data::{SyntheticFixtureConfig, generate_synthetic_btcusd_events};

    #[test]
    fn final_passive_fill_marks_equity_and_fees() {
        use quantforge_market_data::{TradeData, TradeOrderType, TradeSide};
        use rust_decimal_macros::dec;
        struct Passive;
        impl super::Strategy for Passive {
            fn name(&self) -> &str {
                "passive"
            }
            fn on_event(&mut self, v: &MarketView<'_>, _: &Portfolio) -> Vec<OrderRequest> {
                if v.seq != 1 {
                    return vec![];
                }
                vec![OrderRequest {
                    side: OrderSide::Buy,
                    order_type: OrderType::Limit,
                    qty: dec!(0.1),
                    limit_price: Some(dec!(99)),
                    time_in_force: TimeInForce::GTC,
                    tag: String::new(),
                }]
            }
        }
        use quantforge_orderbook::{PriceLevel, compute_kraken_checksum_from_levels};
        let bids = vec![PriceLevel::new(dec!(99), dec!(1))];
        let asks = vec![PriceLevel::new(dec!(101), dec!(1))];
        let checksum = Some(compute_kraken_checksum_from_levels(&bids, &asks));
        let mut events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 3,
            ..Default::default()
        });
        events.truncate(3);
        events[0].payload = EventPayload::BookSnapshot {
            depth: 10,
            bids,
            asks,
            checksum,
        };
        events[1].payload = EventPayload::BookUpdate {
            bids: vec![],
            asks: vec![],
            checksum,
        };
        events[2].payload = EventPayload::Trade(TradeData {
            trade_id: 1,
            side: TradeSide::Sell,
            price: dec!(99),
            qty: dec!(1.1),
            ord_type: TradeOrderType::Market,
        });
        let mut cfg = BacktestConfig::default();
        cfg.execution.latency_ns = 0;
        events[1].exchange_ts_ns = Some(200);
        events[2].exchange_ts_ns = Some(201);
        let result = run_backtest(&events, &cfg, &mut Passive).unwrap();
        assert_eq!(result.report.metrics.total_fees_paid_usd, dec!(0.01584));
        assert_eq!(result.report.metrics.net_pnl_usd, dec!(0.08416));

        // Received later, but executed before our simulated order joined the queue.
        events[2].exchange_ts_ns = Some(199);
        let late = run_backtest(&events, &cfg, &mut Passive).unwrap();
        assert!(late.report.fills.is_empty());
    }

    #[test]
    fn deterministic_replay_produces_identical_json_and_equity_curve() {
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            seed: 42,
            steps: 250,
            ..Default::default()
        });
        let cfg = BacktestConfig::default();

        let mut s1 = MovingAverageCrossoverStrategy::default();
        let out1 = run_backtest(&events, &cfg, &mut s1).unwrap();
        let mut s2 = MovingAverageCrossoverStrategy::default();
        let out2 = run_backtest(&events, &cfg, &mut s2).unwrap();

        let j1 = serde_json::to_string(&out1.report).unwrap();
        let j2 = serde_json::to_string(&out2.report).unwrap();
        assert_eq!(j1, j2);
        assert_eq!(out1.equity_curve, out2.equity_curve);
        assert!(out1.report.is_synthetic_data);
        assert_eq!(out1.report.execution_summary.fill_origin, "simulated_model");
    }

    #[test]
    fn buy_and_hold_executes_and_respects_fees() {
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            seed: 7,
            steps: 100,
            ..Default::default()
        });
        let cfg = BacktestConfig::default();
        let mut strat = BuyAndHoldStrategy::default();
        let out = run_backtest(&events, &cfg, &mut strat).unwrap();
        assert_eq!(out.report.execution_summary.orders_submitted, 1);
        assert!(out.report.execution_summary.total_fills >= 1);
        assert!(out.report.metrics.total_fees_paid_usd > Decimal::ZERO);
    }

    proptest! {
        #[test]
        fn prop_deterministic_replay_across_arbitrary_seeds(seed in 0u64..10_000u64) {
            let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
                seed,
                steps: 60,
                ..Default::default()
            });
            let cfg = BacktestConfig::default();
            let mut a = BuyAndHoldStrategy::default();
            let mut b = BuyAndHoldStrategy::default();
            let ra = run_backtest(&events, &cfg, &mut a).unwrap();
            let rb = run_backtest(&events, &cfg, &mut b).unwrap();
            prop_assert_eq!(ra.report, rb.report);
            prop_assert_eq!(ra.equity_curve, rb.equity_curve);
        }
    }
}
