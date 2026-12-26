//! Daily risk and flat-to-flat trade statistics.
use super::{EquityPoint, compute_sharpe_sortino};
use quantforge_execution_simulator::{Fill, OrderSide};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400_000_000_000;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyRisk {
    pub complete_days: usize,
    pub invalid_history: bool,
    pub annualized_return_pct: Option<f64>,
    pub annualized_volatility_pct: Option<f64>,
    pub sharpe: Option<f64>,
    pub sortino: Option<f64>,
    pub calmar: Option<f64>,
    pub historical_var_95_pct: Option<f64>,
    pub expected_shortfall_95_pct: Option<f64>,
}

impl DailyRisk {
    /// Sample the most recent available mark at each elapsed 24h boundary.
    pub fn from_curve(curve: &[EquityPoint]) -> Self {
        let Some(first) = curve.first() else {
            return Self::default();
        };
        let invalid = Self {
            invalid_history: true,
            ..Self::default()
        };
        if first.equity_usd <= Decimal::ZERO {
            return invalid;
        }
        let mut previous = first;
        let mut closes = vec![first.equity_usd];
        let mut boundary = i128::from(first.timestamp_ns) + i128::from(DAY);
        for point in &curve[1..] {
            if point.timestamp_ns < previous.timestamp_ns
                || point.timestamp_ns.abs_diff(previous.timestamp_ns) > DAY as u64
                || point.equity_usd <= Decimal::ZERO
            {
                return invalid;
            }
            let ts = i128::from(point.timestamp_ns);
            if ts >= boundary {
                closes.push(if ts == boundary {
                    point.equity_usd
                } else {
                    previous.equity_usd
                });
                boundary += i128::from(DAY);
            } else if ts == boundary - i128::from(DAY) && closes.len() > 1 {
                *closes.last_mut().unwrap() = point.equity_usd;
            }
            previous = point;
        }
        Self::from_closes(&closes)
    }

    /// Input must already be sampled at contiguous daily intervals.
    pub fn from_daily_closes(closes: &[Decimal]) -> Option<Self> {
        if closes.len() < 2 || closes.iter().any(|x| *x <= Decimal::ZERO) {
            return None;
        }
        Some(Self::from_closes(closes))
    }

    fn from_closes(closes: &[Decimal]) -> Self {
        let n = closes.len() - 1;
        let mut metrics = Self {
            complete_days: n,
            ..Self::default()
        };
        if n < 30 {
            return metrics;
        }
        let mut returns: Vec<f64> = closes
            .windows(2)
            .map(|w| {
                let prev = w[0].to_f64().unwrap();
                (w[1] - w[0]).to_f64().unwrap() / prev
            })
            .collect();
        let mean = returns.iter().sum::<f64>() / n as f64;
        let variance = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
        metrics.annualized_volatility_pct = Some(100.0 * (365.0 * variance).sqrt());
        (metrics.sharpe, metrics.sortino) = compute_sharpe_sortino(&returns, 365.0);
        if n >= 100 {
            returns.sort_by(f64::total_cmp);
            let tail = n as f64 * 0.05;
            let whole = n / 20;
            let fraction = (n % 20) as f64 / 20.0;
            metrics.historical_var_95_pct = Some(-100.0 * returns[n.div_ceil(20) - 1]);
            metrics.expected_shortfall_95_pct = Some(
                -100.0 * (returns[..whole].iter().sum::<f64>() + fraction * returns[whole]) / tail,
            );
        }
        if n >= 365 {
            let mut peak = closes[0];
            let mut dd = 0.0_f64;
            for &eq in closes {
                peak = peak.max(eq);
                dd = dd.max((peak - eq).to_f64().unwrap() / peak.to_f64().unwrap());
            }
            let growth = closes[n].to_f64().unwrap() / closes[0].to_f64().unwrap();
            let annual = growth.powf(365.0 / n as f64) - 1.0;
            metrics.annualized_return_pct = Some(100.0 * annual);
            if dd > 0.0 {
                metrics.calmar = Some(annual / dd);
            }
        }
        metrics
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundTrips {
    pub closed: usize,
    pub wins: usize,
    pub net_winners_usd: Decimal,
    pub net_losers_abs_usd: Decimal,
    pub win_rate_pct: Option<f64>,
    pub profit_factor: Option<f64>,
}

impl RoundTrips {
    pub fn from_fills(fills: &[Fill]) -> Self {
        let mut result = Self::default();
        let mut position = Decimal::ZERO;
        let mut cash = Decimal::ZERO;
        for f in fills {
            let signed = if f.side == OrderSide::Buy {
                f.qty
            } else {
                -f.qty
            };
            let next = position + signed;
            let reversal = !position.is_zero()
                && !next.is_zero()
                && position.is_sign_negative() != next.is_sign_negative();
            if reversal || next.is_zero() {
                let closing_fee = if reversal {
                    f.fee_usd * position.abs() / f.qty
                } else {
                    f.fee_usd
                };
                let pnl = cash + position * f.price - closing_fee;
                result.closed += 1;
                if pnl > Decimal::ZERO {
                    result.wins += 1;
                    result.net_winners_usd += pnl;
                } else {
                    result.net_losers_abs_usd -= pnl;
                }
                cash = -next * f.price - (f.fee_usd - closing_fee);
            } else {
                cash -= signed * f.price + f.fee_usd;
            }
            position = next;
        }
        if result.closed > 0 {
            result.win_rate_pct = Some(100.0 * result.wins as f64 / result.closed as f64);
        }
        if result.net_losers_abs_usd > Decimal::ZERO {
            result.profit_factor = Some(
                result.net_winners_usd.to_f64().unwrap()
                    / result.net_losers_abs_usd.to_f64().unwrap(),
            );
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quantforge_execution_simulator::{FillOrigin, LiquidityRole, QueueAssumption};
    use rust_decimal_macros::dec;

    #[test]
    fn daily_thresholds_and_tail_losses() {
        let mut closes = vec![dec!(100); 366];
        closes[1] = dec!(80);
        closes[3] = dec!(90);
        closes[365] = dec!(110);
        assert_eq!(DailyRisk::from_closes(&closes[..30]).sharpe, None);
        let risk = DailyRisk::from_closes(&closes[..101]);
        assert_eq!(risk.historical_var_95_pct, Some(0.0));
        assert!((risk.expected_shortfall_95_pct.unwrap() - 6.0).abs() < 1e-10);
        assert_eq!(risk.calmar, None);
        let risk = DailyRisk::from_closes(&closes);
        assert!((risk.annualized_return_pct.unwrap() - 10.0).abs() < 1e-10);
        assert!((risk.calmar.unwrap() - 0.5).abs() < 1e-10);
        let flat = DailyRisk::from_closes(&[dec!(100); 366]);
        assert_eq!(flat.annualized_volatility_pct, Some(0.0));
        assert_eq!((flat.sharpe, flat.sortino, flat.calmar), (None, None, None));
    }

    #[test]
    fn stale_marks_invalidate_daily_series() {
        use quantforge_portfolio::{Portfolio, PortfolioConfig};
        let mut p = Portfolio::new(PortfolioConfig::default()).unwrap();
        p.mark_to_market(0, dec!(1)).unwrap();
        p.mark_to_market(DAY, dec!(1)).unwrap();
        assert_eq!(DailyRisk::from_curve(p.equity_curve()).complete_days, 1);
        p.mark_to_market(2 * DAY + 1, dec!(1)).unwrap();
        assert!(DailyRisk::from_curve(p.equity_curve()).invalid_history);
    }

    #[test]
    fn partial_exit_reversal_and_unclosed_trade() {
        use OrderSide::*;
        let fill = |side, price, qty| Fill {
            fill_id: 1,
            order_id: 1,
            timestamp_ns: 1,
            side,
            price,
            qty,
            fee_usd: qty,
            role: LiquidityRole::Taker,
            is_partial: false,
            origin: FillOrigin::SimulatedModel,
            queue_assumption: QueueAssumption::ConservativeBackOfQueue,
            tag: String::new(),
        };
        let trades = RoundTrips::from_fills(&[
            fill(Buy, dec!(100), dec!(2)),
            fill(Sell, dec!(105), dec!(1)),
            fill(Sell, dec!(110), dec!(2)),
            fill(Buy, dec!(113), dec!(1)),
            fill(Buy, dec!(200), dec!(1)),
        ]);
        assert_eq!((trades.closed, trades.wins), (2, 1));
        assert_eq!(trades.net_winners_usd, dec!(11));
        assert_eq!(trades.net_losers_abs_usd, dec!(5));
        assert_eq!(trades.win_rate_pct, Some(50.0));
        assert_eq!(trades.profit_factor, Some(2.2));
    }
}
