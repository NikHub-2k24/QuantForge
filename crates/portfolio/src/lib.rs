//! Exact-decimal spot portfolio accounting with strict invariants.
//!
//! Fundamental identity maintained across every fill and mark:
//! `equity == cash + position_qty * mark_price == initial_cash + gross_realized_pnl + unrealized_pnl - total_fees_paid`

use quantforge_execution_simulator::{Fill, OrderSide};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Portfolio configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortfolioConfig {
    pub initial_cash_usd: Decimal,
    pub allow_short: bool,
    pub allow_negative_cash: bool,
}

impl Default for PortfolioConfig {
    fn default() -> Self {
        Self {
            initial_cash_usd: Decimal::new(100_000, 0),
            allow_short: false,
            allow_negative_cash: false,
        }
    }
}

/// Time-series point exported to the equity curve CSV and metrics calculator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquityPoint {
    pub timestamp_ns: i64,
    pub mark_price: Decimal,
    pub cash_usd: Decimal,
    pub position_qty: Decimal,
    pub gross_exposure_usd: Decimal,
    pub equity_usd: Decimal,
    pub gross_realized_pnl_usd: Decimal,
    pub unrealized_pnl_usd: Decimal,
    pub fees_paid_usd: Decimal,
    pub drawdown_abs_usd: Decimal,
    pub drawdown_pct: Decimal,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PortfolioError {
    #[error("initial cash must be positive, got {0}")]
    InvalidInitialCash(Decimal),
    #[error("fill rejected: short selling disabled (position={position}, sell_qty={qty})")]
    ShortNotAllowed { position: Decimal, qty: Decimal },
    #[error("fill rejected: insufficient cash (cash={cash}, required={required})")]
    InsufficientCash { cash: Decimal, required: Decimal },
    #[error("accounting invariant violated: cash+pos={lhs}, pnl_identity={rhs}")]
    InvariantViolated { lhs: Decimal, rhs: Decimal },
}

/// Exact-decimal portfolio state.
#[derive(Debug, Clone)]
pub struct Portfolio {
    cfg: PortfolioConfig,
    cash_usd: Decimal,
    position_qty: Decimal,
    avg_entry_price: Decimal,
    gross_realized_pnl_usd: Decimal,
    total_fees_paid_usd: Decimal,
    gross_notional_traded_usd: Decimal,
    last_mark_price: Option<Decimal>,
    peak_equity_usd: Decimal,
    max_drawdown_abs_usd: Decimal,
    max_drawdown_pct: Decimal,
    equity_curve: Vec<EquityPoint>,
    fills: Vec<Fill>,
}

impl Portfolio {
    pub fn new(cfg: PortfolioConfig) -> Result<Self, PortfolioError> {
        if cfg.initial_cash_usd <= Decimal::ZERO {
            return Err(PortfolioError::InvalidInitialCash(cfg.initial_cash_usd));
        }
        let init = cfg.initial_cash_usd;
        Ok(Self {
            cfg,
            cash_usd: init,
            position_qty: Decimal::ZERO,
            avg_entry_price: Decimal::ZERO,
            gross_realized_pnl_usd: Decimal::ZERO,
            total_fees_paid_usd: Decimal::ZERO,
            gross_notional_traded_usd: Decimal::ZERO,
            last_mark_price: None,
            peak_equity_usd: init,
            max_drawdown_abs_usd: Decimal::ZERO,
            max_drawdown_pct: Decimal::ZERO,
            equity_curve: Vec::new(),
            fills: Vec::new(),
        })
    }

    pub fn initial_cash_usd(&self) -> Decimal {
        self.cfg.initial_cash_usd
    }

    pub fn cash_usd(&self) -> Decimal {
        self.cash_usd
    }

    pub fn position_qty(&self) -> Decimal {
        self.position_qty
    }

    pub fn avg_entry_price(&self) -> Decimal {
        self.avg_entry_price
    }

    pub fn gross_realized_pnl_usd(&self) -> Decimal {
        self.gross_realized_pnl_usd
    }

    pub fn net_realized_pnl_usd(&self) -> Decimal {
        self.gross_realized_pnl_usd - self.total_fees_paid_usd
    }

    pub fn total_fees_paid_usd(&self) -> Decimal {
        self.total_fees_paid_usd
    }

    pub fn gross_notional_traded_usd(&self) -> Decimal {
        self.gross_notional_traded_usd
    }

    pub fn last_mark_price(&self) -> Option<Decimal> {
        self.last_mark_price
    }

    pub fn peak_equity_usd(&self) -> Decimal {
        self.peak_equity_usd
    }

    pub fn max_drawdown_abs_usd(&self) -> Decimal {
        self.max_drawdown_abs_usd
    }

    pub fn max_drawdown_pct(&self) -> Decimal {
        self.max_drawdown_pct
    }

    /// Transfer finished histories without copying every fill and equity point.
    pub fn into_history(self) -> (Vec<Fill>, Vec<EquityPoint>) {
        (self.fills, self.equity_curve)
    }

    pub fn equity_curve(&self) -> &[EquityPoint] {
        &self.equity_curve
    }

    pub fn fills(&self) -> &[Fill] {
        &self.fills
    }

    /// Computes unrealized PnL at `mark_price`.
    pub fn unrealized_pnl_at(&self, mark_price: Decimal) -> Decimal {
        if self.position_qty.is_zero() {
            Decimal::ZERO
        } else {
            (mark_price - self.avg_entry_price) * self.position_qty
        }
    }

    /// Computes total mark-to-market equity at `mark_price`.
    pub fn equity_at(&self, mark_price: Decimal) -> Decimal {
        self.cash_usd + self.position_qty * mark_price
    }

    /// Latest equity using `last_mark_price`, or cash if no mark has occurred yet.
    pub fn current_equity(&self) -> Decimal {
        let mark = self.last_mark_price.unwrap_or(Decimal::ZERO);
        if self.position_qty.is_zero() {
            self.cash_usd
        } else {
            self.equity_at(mark)
        }
    }

    /// Applies a simulated fill using weighted-average cost basis accounting.
    pub fn apply_fill(&mut self, fill: &Fill) -> Result<(), PortfolioError> {
        let notional = fill.price * fill.qty;
        match fill.side {
            OrderSide::Buy => {
                let required = notional + fill.fee_usd;
                if !self.cfg.allow_negative_cash && self.cash_usd < required {
                    return Err(PortfolioError::InsufficientCash {
                        cash: self.cash_usd,
                        required,
                    });
                }
                self.cash_usd -= required;
                let signed_qty = fill.qty;
                let prev_pos = self.position_qty;
                let next_pos = prev_pos + signed_qty;

                if prev_pos >= Decimal::ZERO {
                    // Increasing long position
                    let total_cost = self.avg_entry_price * prev_pos + notional;
                    self.avg_entry_price = total_cost / next_pos;
                } else {
                    // Covering short (realize PnL on covered portion)
                    let covered = (-prev_pos).min(signed_qty);
                    self.gross_realized_pnl_usd += (self.avg_entry_price - fill.price) * covered;
                    if next_pos > Decimal::ZERO {
                        self.avg_entry_price = fill.price;
                    } else if next_pos.is_zero() {
                        self.avg_entry_price = Decimal::ZERO;
                    }
                }
                self.position_qty = next_pos;
            }
            OrderSide::Sell => {
                if !self.cfg.allow_short && fill.qty > self.position_qty {
                    return Err(PortfolioError::ShortNotAllowed {
                        position: self.position_qty,
                        qty: fill.qty,
                    });
                }
                self.cash_usd += notional - fill.fee_usd;
                let prev_pos = self.position_qty;
                let next_pos = prev_pos - fill.qty;

                if prev_pos <= Decimal::ZERO {
                    // Increasing short position
                    let abs_prev = -prev_pos;
                    let total_proceeds = self.avg_entry_price * abs_prev + notional;
                    self.avg_entry_price = total_proceeds / (-next_pos);
                } else {
                    // Closing long (realize PnL on closed portion)
                    let closed = prev_pos.min(fill.qty);
                    self.gross_realized_pnl_usd += (fill.price - self.avg_entry_price) * closed;
                    if next_pos < Decimal::ZERO {
                        self.avg_entry_price = fill.price;
                    } else if next_pos.is_zero() {
                        self.avg_entry_price = Decimal::ZERO;
                    }
                }
                self.position_qty = next_pos;
            }
        }

        self.total_fees_paid_usd += fill.fee_usd;
        self.gross_notional_traded_usd += notional;
        self.last_mark_price = Some(fill.price);
        self.fills.push(fill.clone());
        self.assert_invariant_at(fill.price)
    }

    /// Marks the portfolio to market and appends an [`EquityPoint`] to the equity curve.
    pub fn mark_to_market(
        &mut self,
        timestamp_ns: i64,
        mark_price: Decimal,
    ) -> Result<EquityPoint, PortfolioError> {
        self.last_mark_price = Some(mark_price);
        self.assert_invariant_at(mark_price)?;
        let equity = self.equity_at(mark_price);
        let unrealized = self.unrealized_pnl_at(mark_price);
        if equity > self.peak_equity_usd {
            self.peak_equity_usd = equity;
        }
        let dd_abs = self.peak_equity_usd - equity;
        let dd_pct = if self.peak_equity_usd > Decimal::ZERO {
            (dd_abs / self.peak_equity_usd) * Decimal::new(100, 0)
        } else {
            Decimal::ZERO
        };
        if dd_abs > self.max_drawdown_abs_usd {
            self.max_drawdown_abs_usd = dd_abs;
        }
        if dd_pct > self.max_drawdown_pct {
            self.max_drawdown_pct = dd_pct;
        }
        let point = EquityPoint {
            timestamp_ns,
            mark_price,
            cash_usd: self.cash_usd,
            position_qty: self.position_qty,
            gross_exposure_usd: (self.position_qty * mark_price).abs(),
            equity_usd: equity,
            gross_realized_pnl_usd: self.gross_realized_pnl_usd,
            unrealized_pnl_usd: unrealized,
            fees_paid_usd: self.total_fees_paid_usd,
            drawdown_abs_usd: dd_abs,
            drawdown_pct: dd_pct,
        };
        self.equity_curve.push(point.clone());
        Ok(point)
    }

    /// Verifies exact accounting conservation within Decimal precision tolerance (1e-18).
    pub fn assert_invariant_at(&self, mark_price: Decimal) -> Result<(), PortfolioError> {
        let lhs = self.equity_at(mark_price);
        let rhs = self.cfg.initial_cash_usd
            + self.gross_realized_pnl_usd
            + self.unrealized_pnl_at(mark_price)
            - self.total_fees_paid_usd;
        // Tolerance only accommodates repeating Decimal division in weighted-average entry cost basis.
        let diff = (lhs - rhs).abs();
        if diff > Decimal::new(1, 18) {
            return Err(PortfolioError::InvariantViolated { lhs, rhs });
        }
        Ok(())
    }

    /// Formats the recorded equity curve as CSV with explicit synthetic provenance column.
    pub fn equity_curve_to_csv(&self, is_synthetic: bool) -> String {
        let mut out = String::from(
            "timestamp_ns,mark_price,cash_usd,position_qty,gross_exposure_usd,equity_usd,gross_realized_pnl_usd,unrealized_pnl_usd,fees_paid_usd,drawdown_abs_usd,drawdown_pct,source_is_synthetic\n",
        );
        for p in &self.equity_curve {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use quantforge_execution_simulator::{FillOrigin, LiquidityRole, QueueAssumption};
    use rust_decimal_macros::dec;

    fn mk_fill(id: u64, side: OrderSide, price: Decimal, qty: Decimal, fee: Decimal) -> Fill {
        Fill {
            fill_id: id,
            order_id: id,
            timestamp_ns: id as i64 * 1_000,
            side,
            price,
            qty,
            fee_usd: fee,
            role: LiquidityRole::Taker,
            is_partial: false,
            origin: FillOrigin::SimulatedModel,
            queue_assumption: QueueAssumption::ConservativeBackOfQueue,
            tag: "test".into(),
        }
    }

    #[test]
    fn partial_close_and_reversals_reconcile_at_each_mark() {
        use OrderSide::{Buy, Sell};
        let mut pf = Portfolio::new(PortfolioConfig {
            initial_cash_usd: dec!(1000),
            allow_short: true,
            allow_negative_cash: false,
        })
        .unwrap();
        // Each row specifies side, price, size, post-fill cash, inventory, basis, realized PnL.
        let rows = [
            (Buy, 100, 3, 699, 3, 100, 0),
            (Sell, 110, 1, 808, 2, 100, 10),
            (Sell, 105, 4, 1227, -2, 105, 20),
            (Buy, 95, 3, 941, 1, 95, 40),
            (Sell, 90, 1, 1030, 0, 0, 35),
        ];
        for (i, (side, px, qty, cash, pos, basis, pnl)) in rows.into_iter().enumerate() {
            pf.apply_fill(&mk_fill(
                i as u64,
                side,
                px.into(),
                qty.into(),
                Decimal::ONE,
            ))
            .unwrap();
            let point = pf.mark_to_market(i as i64, dec!(101)).unwrap();
            assert_eq!(
                (
                    pf.cash_usd(),
                    pf.position_qty(),
                    pf.avg_entry_price(),
                    pf.gross_realized_pnl_usd()
                ),
                (cash.into(), pos.into(), basis.into(), pnl.into())
            );
            assert_eq!(point.equity_usd, Decimal::from(cash + 101 * pos));
            assert_eq!(point.unrealized_pnl_usd, Decimal::from((101 - basis) * pos));
        }
        assert_eq!(pf.net_realized_pnl_usd(), dec!(30));
    }

    #[test]
    fn exact_pnl_roundtrip_accounting() {
        let mut pf = Portfolio::new(PortfolioConfig {
            initial_cash_usd: dec!(10000),
            allow_short: false,
            allow_negative_cash: false,
        })
        .unwrap();

        pf.apply_fill(&mk_fill(1, OrderSide::Buy, dec!(100), dec!(10), dec!(2.5)))
            .unwrap();
        let pt1 = pf.mark_to_market(1, dec!(110)).unwrap();
        assert_eq!(pt1.equity_usd, dec!(10097.5));
        assert_eq!(pt1.unrealized_pnl_usd, dec!(100));

        pf.apply_fill(&mk_fill(
            2,
            OrderSide::Sell,
            dec!(110),
            dec!(10),
            dec!(2.75),
        ))
        .unwrap();
        let pt2 = pf.mark_to_market(2, dec!(110)).unwrap();
        assert_eq!(pt2.position_qty, dec!(0));
        assert_eq!(pt2.gross_realized_pnl_usd, dec!(100));
        assert_eq!(pt2.fees_paid_usd, dec!(5.25));
        assert_eq!(pt2.equity_usd, dec!(10094.75));
        assert_eq!(pf.net_realized_pnl_usd(), dec!(94.75));
    }

    proptest! {
        #[test]
        fn prop_accounting_conservation_holds(
            trades in prop::collection::vec(
                (any::<bool>(), 50_000i64..=120_000i64, 1i64..=200i64, 0i64..=50i64),
                1..40,
            ),
            mark_price_cents in 50_000i64..=120_000i64,
        ) {
            let mut pf = Portfolio::new(PortfolioConfig {
                initial_cash_usd: dec!(1000000),
                allow_short: true,
                allow_negative_cash: true,
            }).unwrap();
            for (idx, (is_buy, px_cents, qty_milli, fee_bps)) in trades.into_iter().enumerate() {
                let side = if is_buy { OrderSide::Buy } else { OrderSide::Sell };
                let price = Decimal::new(px_cents, 2);
                let qty = Decimal::new(qty_milli, 3);
                let fee = price * qty * Decimal::new(fee_bps, 0) / dec!(10000);
                pf.apply_fill(&mk_fill(idx as u64 + 1, side, price, qty, fee)).unwrap();
            }
            let mark = Decimal::new(mark_price_cents, 2);
            pf.assert_invariant_at(mark).unwrap();
        }
    }
}
