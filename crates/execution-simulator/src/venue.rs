//! Optional, versionable spot constraints and rolling simulated fee volume.
use super::{Decimal, ExecutionConfig, OrderRequest, OrderType};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Venue {
    pub symbol: String,
    pub price_increment: Decimal,
    pub qty_increment: Decimal,
    pub qty_min: Decimal,
    pub cost_min: Decimal,
    #[serde(default)]
    pub impact_bps: Decimal,
    #[serde(default)]
    pub tiers: Vec<FeeTier>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeeTier {
    pub from_usd: Decimal,
    pub maker_bps: Decimal,
    pub taker_bps: Decimal,
}

impl Venue {
    pub fn valid(&self, cfg: &ExecutionConfig) -> bool {
        let mut previous = Decimal::ZERO;
        !self.symbol.is_empty()
            && self.price_increment > Decimal::ZERO
            && self.qty_increment > Decimal::ZERO
            && self.qty_min >= Decimal::ZERO
            && self.cost_min >= Decimal::ZERO
            && self.impact_bps >= Decimal::ZERO
            && self.impact_bps < Decimal::from(10000) - cfg.extra_taker_slippage_bps
            && self.tiers.iter().all(|tier| {
                let valid = tier.from_usd > previous
                    && [tier.maker_bps, tier.taker_bps]
                        .into_iter()
                        .all(|rate| rate >= Decimal::ZERO && rate < Decimal::from(10000));
                previous = tier.from_usd;
                valid
            })
    }
    pub fn floor_price(&self, px: Decimal) -> Decimal {
        px - px % self.price_increment
    }
    pub(super) fn accepts(&self, req: &OrderRequest, reference: Option<Decimal>) -> bool {
        let price = match req.order_type {
            OrderType::Limit => req
                .limit_price
                .filter(|p| *p % self.price_increment == Decimal::ZERO),
            OrderType::Market => reference,
        };
        req.qty >= self.qty_min
            && req.qty % self.qty_increment == Decimal::ZERO
            && price.is_some_and(|p| {
                p > Decimal::ZERO
                    && p.checked_mul(req.qty)
                        .is_some_and(|cost| cost >= self.cost_min)
            })
    }
}

#[derive(Debug, Default)]
pub(super) struct Volume {
    history: VecDeque<(i64, Decimal)>,
    total: Decimal,
}

impl Volume {
    /// Prior volume in (t - 30 days, t], with equal timestamps ordered by fill ID.
    pub fn before_fill(&mut self, now: i64, notional: Decimal) -> Decimal {
        const WINDOW: i64 = 30 * 86_400_000_000_000;
        while let Some(&(ts, amount)) = self.history.front() {
            if now.saturating_sub(ts) < WINDOW {
                break;
            }
            self.total -= amount;
            self.history.pop_front();
        }
        let before = self.total;
        self.history.push_back((now, notional));
        self.total += notional;
        before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExecutionSimulator, OrderBook, OrderSide, PriceLevel, TimeInForce};
    use rust_decimal_macros::dec;
    fn model() -> ExecutionConfig {
        ExecutionConfig {
            latency_ns: 0,
            venue: Some(Venue {
                symbol: "BTC/USD".into(),
                price_increment: dec!(0.1),
                qty_increment: dec!(0.01),
                qty_min: dec!(0.02),
                cost_min: dec!(5),
                impact_bps: Decimal::ZERO,
                tiers: vec![FeeTier {
                    from_usd: dec!(50),
                    maker_bps: dec!(5),
                    taker_bps: dec!(10),
                }],
            }),
            ..Default::default()
        }
    }
    fn order(price: Decimal, qty: Decimal) -> OrderRequest {
        OrderRequest {
            side: OrderSide::Buy,
            qty,
            limit_price: Some(price),
            order_type: OrderType::Limit,
            time_in_force: TimeInForce::IOC,
            tag: String::new(),
        }
    }
    fn book() -> OrderBook {
        let mut b = OrderBook::new("BTC/USD", 10).unwrap();
        b.apply_snapshot(
            &[PriceLevel::new(dec!(99), dec!(2))],
            &[PriceLevel::new(dec!(100), dec!(2))],
            None,
            None,
        )
        .unwrap();
        b
    }
    #[test]
    fn rejects_invalid_ticks_lots_minimums_and_duplicate_tiers() {
        let mut cfg = model();
        let v = cfg.venue.as_mut().unwrap();
        for (p, q) in [
            (dec!(100.01), dec!(1)),
            (dec!(100), dec!(0.051)),
            (dec!(1000), dec!(0.01)),
            (dec!(100), dec!(0.04)),
        ] {
            assert!(!v.accepts(&order(p, q), None));
        }
        assert!(v.accepts(&order(dec!(100), dec!(0.05)), None));
        v.tiers.push(v.tiers[0].clone());
        assert!(!cfg.venue.as_ref().unwrap().valid(&cfg));
    }
    #[test]
    fn partial_fills_never_round_up_to_the_next_lot() {
        let sim = ExecutionSimulator::new(model());
        assert_eq!(sim.fill_size(dec!(0.009)), Decimal::ZERO);
        assert_eq!(sim.fill_size(dec!(0.219)), dec!(0.21));
    }

    #[test]
    fn fees_use_only_prior_fills_and_expire_exactly_at_thirty_days() {
        let mut sim = ExecutionSimulator::new(model());
        let b = book();
        for (ts, fee) in [
            (0, dec!(0.13)),
            (0, dec!(0.05)),
            (2_592_000_000_000_000, dec!(0.13)),
        ] {
            sim.submit_order(order(dec!(100), dec!(0.5)), ts).unwrap();
            assert_eq!(sim.on_book(ts, &b)[0].fee_usd, fee);
        }
    }
    #[test]
    fn impact_rounds_adversely_and_respects_limit_and_consumption() {
        let mut cfg = model();
        cfg.venue.as_mut().unwrap().impact_bps = dec!(100);
        let mut sim = ExecutionSimulator::new(cfg);
        let b = book();
        for (limit, expected) in [
            (dec!(100.2), None),
            (dec!(101), Some(dec!(100.3))),
            (dec!(101), Some(dec!(100.8))),
        ] {
            sim.submit_order(order(limit, dec!(1)), 0).unwrap();
            assert_eq!(sim.on_book(0, &b).first().map(|f| f.price), expected);
        }
        assert_eq!(
            sim.apply_adverse_slippage(OrderSide::Sell, dec!(100), dec!(25)),
            dec!(99.7)
        );
    }
}
