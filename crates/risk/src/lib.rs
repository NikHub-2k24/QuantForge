//! Pre-trade risk guardrails, quantitative performance metrics, walk-forward
//! window splitting, stress-test scenarios, and seeded Monte Carlo analysis.

use quantforge_execution_simulator::{OrderRequest, OrderSide};
use quantforge_portfolio::{EquityPoint, Portfolio};
use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};

/// Pre-trade risk limits enforced prior to submitting simulated orders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiskLimits {
    pub max_order_notional_usd: Decimal,
    pub max_position_base: Decimal,
    /// Circuit breaker: reject risk-increasing orders once drawdown exceeds this %.
    pub max_drawdown_pct: Decimal,
    pub allow_short: bool,
}

impl Default for RiskLimits {
    fn default() -> Self {
        Self {
            max_order_notional_usd: Decimal::new(250_000, 0),
            max_position_base: Decimal::new(5, 0),
            max_drawdown_pct: Decimal::new(25, 0),
            allow_short: false,
        }
    }
}

/// Decision returned by [`RiskManager::check_order`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskDecision {
    Approved,
    Rejected { reason: String },
}

/// Stateless pre-trade risk validator.
#[derive(Debug, Clone)]
pub struct RiskManager {
    limits: RiskLimits,
}

impl RiskManager {
    pub fn new(limits: RiskLimits) -> Self {
        Self { limits }
    }

    pub fn limits(&self) -> &RiskLimits {
        &self.limits
    }

    pub fn check_order(
        &self,
        req: &OrderRequest,
        reference_price: Decimal,
        portfolio: &Portfolio,
    ) -> RiskDecision {
        if req.qty <= Decimal::ZERO {
            return RiskDecision::Rejected {
                reason: "non-positive order quantity".to_string(),
            };
        }
        let price = req.limit_price.unwrap_or(reference_price);
        let notional = price * req.qty;
        if notional > self.limits.max_order_notional_usd {
            return RiskDecision::Rejected {
                reason: format!(
                    "order notional {} exceeds max {}",
                    notional, self.limits.max_order_notional_usd
                ),
            };
        }
        let current_pos = portfolio.position_qty();
        let projected_pos = match req.side {
            OrderSide::Buy => current_pos + req.qty,
            OrderSide::Sell => current_pos - req.qty,
        };
        if !self.limits.allow_short && projected_pos < Decimal::ZERO {
            return RiskDecision::Rejected {
                reason: format!("shorting disabled: projected position {projected_pos}"),
            };
        }
        if projected_pos.abs() > self.limits.max_position_base {
            return RiskDecision::Rejected {
                reason: format!(
                    "projected position {} exceeds max {}",
                    projected_pos, self.limits.max_position_base
                ),
            };
        }
        let risk_increasing = projected_pos.abs() > current_pos.abs();
        if risk_increasing && portfolio.max_drawdown_pct() >= self.limits.max_drawdown_pct {
            return RiskDecision::Rejected {
                reason: format!(
                    "drawdown circuit breaker active ({}% >= {}%)",
                    portfolio.max_drawdown_pct(),
                    self.limits.max_drawdown_pct
                ),
            };
        }
        RiskDecision::Approved
    }
}

/// Summary quantitative performance metrics computed from a finished backtest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerformanceMetrics {
    pub initial_equity_usd: Decimal,
    pub final_equity_usd: Decimal,
    pub total_return_pct: Decimal,
    pub gross_realized_pnl_usd: Decimal,
    pub unrealized_pnl_usd: Decimal,
    pub total_fees_paid_usd: Decimal,
    pub net_pnl_usd: Decimal,
    pub max_drawdown_abs_usd: Decimal,
    pub max_drawdown_pct: Decimal,
    pub gross_notional_traded_usd: Decimal,
    /// `gross_notional_traded_usd / initial_equity_usd`.
    pub turnover_ratio: Decimal,
    /// Fraction of equity observations with non-zero position (0.0 ..= 1.0).
    pub time_in_market_fraction: f64,
    pub avg_gross_exposure_pct: f64,
    pub max_gross_exposure_pct: f64,
    /// Annualized Sharpe ratio (zero risk-free rate), `None` if fewer than 2 returns or zero std dev.
    pub sharpe_ratio: Option<f64>,
    /// Annualized Sortino ratio (zero MAR), `None` if fewer than 2 returns or zero downside dev.
    pub sortino_ratio: Option<f64>,
    pub return_observations: usize,
    pub annualization_periods_per_year: f64,
}

/// Computes portfolio metrics honestly: returns `None` rather than fabricated `0`/`Inf`/`NaN`
/// when variance or sample count is insufficient.
pub fn compute_metrics(portfolio: &Portfolio) -> PerformanceMetrics {
    let curve = portfolio.equity_curve();
    let initial = portfolio.initial_cash_usd();
    let final_eq = curve
        .last()
        .map(|p| p.equity_usd)
        .unwrap_or(portfolio.current_equity());
    let unrealized = curve
        .last()
        .map(|p| p.unrealized_pnl_usd)
        .unwrap_or(Decimal::ZERO);
    let gross_realized = portfolio.gross_realized_pnl_usd();
    let fees = portfolio.total_fees_paid_usd();
    let net_pnl = final_eq - initial;
    let total_return_pct = (net_pnl / initial) * Decimal::new(100, 0);
    let turnover_ratio = portfolio.gross_notional_traded_usd() / initial;

    let (time_in_market, avg_exp_pct, max_exp_pct) = compute_exposure_stats(curve);
    let ann_factor = estimate_periods_per_year(curve);
    let returns = period_returns(curve);
    let (sharpe_ratio, sortino_ratio) = compute_sharpe_sortino(&returns, ann_factor);

    PerformanceMetrics {
        initial_equity_usd: initial,
        final_equity_usd: final_eq,
        total_return_pct,
        gross_realized_pnl_usd: gross_realized,
        unrealized_pnl_usd: unrealized,
        total_fees_paid_usd: fees,
        net_pnl_usd: net_pnl,
        max_drawdown_abs_usd: portfolio.max_drawdown_abs_usd(),
        max_drawdown_pct: portfolio.max_drawdown_pct(),
        gross_notional_traded_usd: portfolio.gross_notional_traded_usd(),
        turnover_ratio,
        time_in_market_fraction: time_in_market,
        avg_gross_exposure_pct: avg_exp_pct,
        max_gross_exposure_pct: max_exp_pct,
        sharpe_ratio,
        sortino_ratio,
        return_observations: returns.len(),
        annualization_periods_per_year: ann_factor,
    }
}

fn compute_exposure_stats(curve: &[EquityPoint]) -> (f64, f64, f64) {
    if curve.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut in_market = 0usize;
    let mut sum_pct = 0.0f64;
    let mut max_pct = 0.0f64;
    for pt in curve {
        if !pt.position_qty.is_zero() {
            in_market += 1;
        }
        let eq = pt.equity_usd.to_f64().unwrap_or(0.0);
        let exp = pt.gross_exposure_usd.to_f64().unwrap_or(0.0);
        let pct = if eq > 0.0 { (exp / eq) * 100.0 } else { 0.0 };
        sum_pct += pct;
        if pct > max_pct {
            max_pct = pct;
        }
    }
    (
        in_market as f64 / curve.len() as f64,
        sum_pct / curve.len() as f64,
        max_pct,
    )
}

fn estimate_periods_per_year(curve: &[EquityPoint]) -> f64 {
    const SECONDS_PER_YEAR: f64 = 365.25 * 24.0 * 3600.0;
    if curve.len() < 2 {
        return 0.0;
    }
    let elapsed_ns =
        (curve.last().unwrap().timestamp_ns - curve.first().unwrap().timestamp_ns) as f64;
    if elapsed_ns <= 0.0 {
        return 0.0;
    }
    let avg_dt_secs = (elapsed_ns / 1e9) / ((curve.len() - 1) as f64);
    if avg_dt_secs <= 0.0 {
        0.0
    } else {
        SECONDS_PER_YEAR / avg_dt_secs
    }
}

fn period_returns(curve: &[EquityPoint]) -> Vec<f64> {
    let mut rets = Vec::with_capacity(curve.len().saturating_sub(1));
    for w in curve.windows(2) {
        let prev = w[0].equity_usd.to_f64().unwrap_or(0.0);
        let curr = w[1].equity_usd.to_f64().unwrap_or(0.0);
        if prev > 0.0 {
            rets.push((curr - prev) / prev);
        }
    }
    rets
}

fn compute_sharpe_sortino(returns: &[f64], periods_per_year: f64) -> (Option<f64>, Option<f64>) {
    if returns.len() < 2 || periods_per_year <= 0.0 {
        return (None, None);
    }
    let n = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / n;
    let var = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1.0);
    let sqrt_ann = periods_per_year.sqrt();

    let sharpe = if var > 1e-24 {
        Some((mean / var.sqrt()) * sqrt_ann)
    } else {
        None
    };

    let downside_sq_sum: f64 = returns.iter().filter(|&&r| r < 0.0).map(|r| r * r).sum();
    let downside_var = downside_sq_sum / n;
    let sortino = if downside_var > 1e-24 {
        Some((mean / downside_var.sqrt()) * sqrt_ann)
    } else {
        None
    };

    (sharpe, sortino)
}

/// Configurable stress scenario parameters for sensitivity testing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StressScenario {
    pub name: String,
    pub fee_multiplier: Decimal,
    pub extra_latency_ns: i64,
    pub extra_taker_slippage_bps: Decimal,
}

/// Walk-forward train/test index split (strictly chronological, zero leakage).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalkForwardSplit {
    pub fold: usize,
    pub train_start: usize,
    pub train_end: usize,
    pub test_start: usize,
    pub test_end: usize,
}

/// Generates non-overlapping chronological walk-forward folds over `total_events`.
pub fn generate_walk_forward_splits(
    total_events: usize,
    train_size: usize,
    test_size: usize,
) -> Vec<WalkForwardSplit> {
    if train_size == 0 || test_size == 0 || total_events < train_size + test_size {
        return Vec::new();
    }
    let mut splits = Vec::new();
    let mut start = 0usize;
    let mut fold = 0usize;
    while start + train_size + test_size <= total_events {
        splits.push(WalkForwardSplit {
            fold,
            train_start: start,
            train_end: start + train_size,
            test_start: start + train_size,
            test_end: start + train_size + test_size,
        });
        start += test_size;
        fold += 1;
    }
    splits
}

/// Seeded bootstrap Monte Carlo configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonteCarloConfig {
    pub seed: u64,
    pub iterations: usize,
}

/// Summary percentiles from a seeded Monte Carlo equity-path bootstrap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonteCarloResult {
    pub seed: u64,
    pub iterations: usize,
    pub p05_final_equity_usd: f64,
    pub p50_final_equity_usd: f64,
    pub p95_final_equity_usd: f64,
    pub p95_max_drawdown_pct: f64,
}

/// Runs a deterministic seeded bootstrap over observed period returns from the equity curve.
pub fn run_seeded_monte_carlo(
    curve: &[EquityPoint],
    cfg: &MonteCarloConfig,
) -> Option<MonteCarloResult> {
    let rets = period_returns(curve);
    if rets.is_empty() || cfg.iterations == 0 {
        return None;
    }
    let start_eq = curve[0].equity_usd.to_f64()?;
    let mut rng = ChaCha8Rng::seed_from_u64(cfg.seed);
    let mut finals = Vec::with_capacity(cfg.iterations);
    let mut dds = Vec::with_capacity(cfg.iterations);

    for _ in 0..cfg.iterations {
        let mut eq = start_eq;
        let mut peak = start_eq;
        let mut max_dd = 0.0f64;
        for _ in 0..rets.len() {
            let r = rets[rng.random_range(0..rets.len())];
            eq *= 1.0 + r;
            if eq > peak {
                peak = eq;
            }
            if peak > 0.0 {
                let dd = ((peak - eq) / peak) * 100.0;
                if dd > max_dd {
                    max_dd = dd;
                }
            }
        }
        finals.push(eq);
        dds.push(max_dd);
    }

    finals.sort_by(|a, b| a.total_cmp(b));
    dds.sort_by(|a, b| a.total_cmp(b));
    let pct = |sorted: &[f64], p: f64| -> f64 {
        let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
        sorted[idx]
    };

    Some(MonteCarloResult {
        seed: cfg.seed,
        iterations: cfg.iterations,
        p05_final_equity_usd: pct(&finals, 0.05),
        p50_final_equity_usd: pct(&finals, 0.50),
        p95_final_equity_usd: pct(&finals, 0.95),
        p95_max_drawdown_pct: pct(&dds, 0.95),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_forward_splits_are_strictly_chronological() {
        let splits = generate_walk_forward_splits(100, 40, 20);
        assert_eq!(splits.len(), 3);
        for s in splits {
            assert!(s.train_start < s.train_end);
            assert_eq!(s.train_end, s.test_start);
            assert!(s.test_start < s.test_end);
        }
    }

    #[test]
    fn seeded_monte_carlo_is_deterministic() {
        let mk_pt = |i: i64, eq: i64| EquityPoint {
            timestamp_ns: i * 1_000_000_000,
            mark_price: Decimal::new(100, 0),
            cash_usd: Decimal::new(eq, 0),
            position_qty: Decimal::ZERO,
            gross_exposure_usd: Decimal::ZERO,
            equity_usd: Decimal::new(eq, 0),
            gross_realized_pnl_usd: Decimal::ZERO,
            unrealized_pnl_usd: Decimal::ZERO,
            fees_paid_usd: Decimal::ZERO,
            drawdown_abs_usd: Decimal::ZERO,
            drawdown_pct: Decimal::ZERO,
        };
        let curve = vec![mk_pt(0, 100), mk_pt(1, 102), mk_pt(2, 99), mk_pt(3, 103)];
        let cfg = MonteCarloConfig {
            seed: 99,
            iterations: 200,
        };
        assert_eq!(
            run_seeded_monte_carlo(&curve, &cfg),
            run_seeded_monte_carlo(&curve, &cfg)
        );
    }
}
