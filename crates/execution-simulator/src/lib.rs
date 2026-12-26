//! Conservative Level 2 execution simulator.
//!
//! Key honesty and realism guarantees:
//! - Every simulated [`Fill`] is tagged [`FillOrigin::SimulatedModel`] to distinguish
//!   modelled fills from observed exchange trades.
//! - Passive limit orders explicitly use [`QueueAssumption::ConservativeBackOfQueue`]:
//!   Level 2 data does NOT reveal individual queue priority, so resting orders are
//!   placed behind 100% of visible resting size at their price level on arrival.
//! - A [`LiquidityTracker`] prevents multiple orders or consecutive unchanged book
//!   snapshots from consuming the exact same historical liquidity repeatedly.
//! - Orders incur configurable submission latency and maker/taker fees.

mod venue;
use quantforge_market_data::{TradeData, TradeSide};
use quantforge_orderbook::{OrderBook, PriceLevel, Side};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use thiserror::Error;
pub use venue::{FeeTier, Venue};

/// Execution direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrderSide {
    Buy,
    Sell,
}

impl OrderSide {
    pub fn opposite_book_side(self) -> Side {
        match self {
            Self::Buy => Side::Ask,
            Self::Sell => Side::Bid,
        }
    }

    pub fn resting_book_side(self) -> Side {
        match self {
            Self::Buy => Side::Bid,
            Self::Sell => Side::Ask,
        }
    }
}

/// Supported simulated order types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    Market,
    Limit,
}

/// Time-in-force policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TimeInForce {
    /// Good-til-canceled (for limit orders).
    GTC,
    /// Immediate-or-cancel (fills available liquidity immediately and cancels remainder).
    IOC,
}

/// Liquidity role charged for a fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiquidityRole {
    Maker,
    Taker,
}

/// Explicit provenance tag differentiating simulated fills from observed exchange prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FillOrigin {
    SimulatedModel,
}

/// Explicit queue priority assumption documented on every resting limit order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueAssumption {
    /// Placed behind 100% of visible L2 resting quantity at arrival price.
    ConservativeBackOfQueue,
}

/// Order submission request emitted by a strategy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderRequest {
    pub side: OrderSide,
    pub order_type: OrderType,
    pub qty: Decimal,
    pub limit_price: Option<Decimal>,
    pub time_in_force: TimeInForce,
    pub tag: String,
}

/// Active simulated order state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub id: u64,
    pub side: OrderSide,
    pub order_type: OrderType,
    pub qty: Decimal,
    pub filled_qty: Decimal,
    pub limit_price: Option<Decimal>,
    pub time_in_force: TimeInForce,
    pub submitted_at_ns: i64,
    pub ready_at_ns: i64,
    #[serde(default)]
    pub cancel_at_ns: Option<i64>,
    pub queue_initialized: bool,
    /// Exchange time of the book event where this passive order first rested.
    #[serde(default)]
    pub resting_exchange_ts_ns: Option<i64>,
    pub queue_ahead_qty: Decimal,
    pub queue_assumption: QueueAssumption,
    pub tag: String,
}

impl Order {
    pub fn remaining_qty(&self) -> Decimal {
        self.qty - self.filled_qty
    }
}

/// Simulated execution fill record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fill {
    pub fill_id: u64,
    pub order_id: u64,
    pub timestamp_ns: i64,
    pub side: OrderSide,
    pub price: Decimal,
    pub qty: Decimal,
    pub fee_usd: Decimal,
    pub role: LiquidityRole,
    pub is_partial: bool,
    pub origin: FillOrigin,
    pub queue_assumption: QueueAssumption,
    pub tag: String,
}

/// Simulator configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionConfig {
    #[serde(default)]
    pub venue: Option<Venue>,
    /// One-way simulated order arrival latency in nanoseconds.
    pub latency_ns: i64,
    /// Maker fee rate in basis points (e.g., 16 = 0.16%).
    pub maker_fee_bps: Decimal,
    /// Taker fee rate in basis points (e.g., 26 = 0.26%).
    pub taker_fee_bps: Decimal,
    /// Extra adverse slippage applied to taker fills in basis points (0 by default;
    /// useful for stress testing).
    pub extra_taker_slippage_bps: Decimal,
}

impl Default for ExecutionConfig {
    fn default() -> Self {
        Self {
            venue: None,
            latency_ns: 50_000_000, // 50 ms one-way simulated latency
            maker_fee_bps: Decimal::new(16, 0),
            taker_fee_bps: Decimal::new(26, 0),
            extra_taker_slippage_bps: Decimal::ZERO,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExecutionError {
    #[error("invalid venue configuration or order violates venue constraints")]
    VenueViolation,
    #[error("order quantity must be positive, got {0}")]
    NonPositiveQty(Decimal),
    #[error("limit order requires a positive limit_price")]
    MissingLimitPrice,
}

#[derive(Debug, Clone, Copy)]
struct LevelConsumption {
    observed_qty: Decimal,
    consumed_qty: Decimal,
}

/// Tracks historical L2 liquidity already consumed by simulated taker fills so it
/// cannot be filled against repeatedly across orders or unchanged snapshots.
#[derive(Debug, Default)]
pub struct LiquidityTracker {
    levels: BTreeMap<(Side, Decimal), LevelConsumption>,
    seen_trade_ids: HashSet<u64>,
}

impl LiquidityTracker {
    pub fn reset(&mut self) {
        self.levels.clear();
    }

    /// Updates observed quantities for visible levels. Existing consumption stays
    /// deducted until level size increases (fresh replenishment) or drops to zero.
    pub fn sync_book(&mut self, book: &OrderBook) {
        if !book.is_synchronized() {
            self.levels.clear();
            return;
        }
        let mut active_keys = HashSet::new();
        for lvl in book.top_bids(book.depth()) {
            let key = (Side::Bid, lvl.price);
            active_keys.insert(key);
            self.update_observed(key, lvl.qty);
        }
        for lvl in book.top_asks(book.depth()) {
            let key = (Side::Ask, lvl.price);
            active_keys.insert(key);
            self.update_observed(key, lvl.qty);
        }
        self.levels.retain(|k, _| active_keys.contains(k));
    }

    fn update_observed(&mut self, key: (Side, Decimal), new_qty: Decimal) {
        if new_qty <= Decimal::ZERO {
            self.levels.remove(&key);
            return;
        }
        self.levels
            .entry(key)
            .and_modify(|st| {
                if new_qty < st.consumed_qty {
                    // Book dropped below our consumed tally (cancelled/executed away); clamp to 0 avail.
                    st.consumed_qty = new_qty;
                }
                st.observed_qty = new_qty;
            })
            .or_insert(LevelConsumption {
                observed_qty: new_qty,
                consumed_qty: Decimal::ZERO,
            });
    }

    /// Returns remaining unconsumed liquidity at `(side, price)`.
    pub fn available_qty(&self, side: Side, level: &PriceLevel) -> Decimal {
        let consumed = self
            .levels
            .get(&(side, level.price))
            .map(|st| st.consumed_qty)
            .unwrap_or(Decimal::ZERO);
        (level.qty - consumed).max(Decimal::ZERO)
    }

    /// Deducts `fill_qty` from `(side, price)` so later orders cannot reuse it.
    pub fn consume(&mut self, side: Side, price: Decimal, level_qty: Decimal, fill_qty: Decimal) {
        let st = self
            .levels
            .entry((side, price))
            .or_insert(LevelConsumption {
                observed_qty: level_qty,
                consumed_qty: Decimal::ZERO,
            });
        st.observed_qty = level_qty;
        st.consumed_qty = (st.consumed_qty + fill_qty).min(level_qty);
    }

    /// Marks an observed trade ID as processed; returns `false` if already seen.
    pub fn mark_trade_seen(&mut self, trade_id: u64) -> bool {
        self.seen_trade_ids.insert(trade_id)
    }
}

/// Event-driven conservative L2 execution simulator.
#[derive(Debug)]
pub struct ExecutionSimulator {
    cfg: ExecutionConfig,
    next_order_id: u64,
    next_fill_id: u64,
    open_orders: Vec<Order>,
    volume: venue::Volume,
    liquidity: LiquidityTracker,
    canceled_unfilled_qty: Decimal,
    total_fills: usize,
    partial_fills: usize,
    maker_fills: usize,
    taker_fills: usize,
}

impl ExecutionSimulator {
    pub fn new(cfg: ExecutionConfig) -> Self {
        Self {
            cfg,
            next_order_id: 1,
            next_fill_id: 1,
            open_orders: Vec::new(),
            volume: venue::Volume::default(),
            liquidity: LiquidityTracker::default(),
            canceled_unfilled_qty: Decimal::ZERO,
            total_fills: 0,
            partial_fills: 0,
            maker_fills: 0,
            taker_fills: 0,
        }
    }

    pub fn config(&self) -> &ExecutionConfig {
        &self.cfg
    }

    pub fn open_orders(&self) -> &[Order] {
        &self.open_orders
    }

    pub fn total_fills(&self) -> usize {
        self.total_fills
    }

    pub fn partial_fills(&self) -> usize {
        self.partial_fills
    }

    pub fn maker_fills(&self) -> usize {
        self.maker_fills
    }

    pub fn taker_fills(&self) -> usize {
        self.taker_fills
    }

    pub fn canceled_unfilled_qty(&self) -> Decimal {
        self.canceled_unfilled_qty
    }

    /// Submits an order into the latency queue. It cannot match until `sim_time_ns >= submit_ts + latency_ns`.
    pub fn submit_order(
        &mut self,
        req: OrderRequest,
        submit_ts_ns: i64,
    ) -> Result<u64, ExecutionError> {
        self.submit_with_reference(req, submit_ts_ns, None)
    }

    /// Market orders under venue rules require a current contra quote.
    pub fn submit_with_reference(
        &mut self,
        req: OrderRequest,
        submit_ts_ns: i64,
        reference: Option<Decimal>,
    ) -> Result<u64, ExecutionError> {
        if let Some(venue) = &self.cfg.venue
            && (!venue.valid(&self.cfg) || !venue.accepts(&req, reference))
        {
            return Err(ExecutionError::VenueViolation);
        }
        if req.qty <= Decimal::ZERO {
            return Err(ExecutionError::NonPositiveQty(req.qty));
        }
        if matches!(req.order_type, OrderType::Limit) {
            match req.limit_price {
                Some(p) if p > Decimal::ZERO => {}
                _ => return Err(ExecutionError::MissingLimitPrice),
            }
        }

        let id = self.next_order_id;
        self.next_order_id += 1;
        self.open_orders.push(Order {
            id,
            side: req.side,
            order_type: req.order_type,
            qty: req.qty,
            filled_qty: Decimal::ZERO,
            limit_price: req.limit_price,
            time_in_force: req.time_in_force,
            submitted_at_ns: submit_ts_ns,
            cancel_at_ns: None,
            ready_at_ns: submit_ts_ns.saturating_add(self.cfg.latency_ns),
            queue_initialized: false,
            resting_exchange_ts_ns: None,
            queue_ahead_qty: Decimal::ZERO,
            queue_assumption: QueueAssumption::ConservativeBackOfQueue,
            tag: req.tag,
        });
        Ok(id)
    }

    /// A cancellation in flight leaves the order executable and reserved.
    pub fn request_cancel(&mut self, id: u64, now: i64, delay_ns: i64) -> bool {
        if delay_ns < 0 {
            return false;
        }
        let Some(order) = self.open_orders.iter_mut().find(|o| o.id == id) else {
            return false;
        };
        if order.cancel_at_ns.is_some() {
            return false;
        }
        order.cancel_at_ns = Some(now.saturating_add(delay_ns));
        if delay_ns == 0 {
            self.advance_time(now);
        }
        true
    }

    /// At equal timestamps cancellation takes precedence over matching.
    pub fn advance_time(&mut self, now: i64) {
        self.open_orders.retain(|order| {
            if order.cancel_at_ns.is_some_and(|deadline| deadline <= now) {
                self.canceled_unfilled_qty += order.remaining_qty();
                false
            } else {
                true
            }
        });
    }

    /// Immediate simulated cancellation, including orders still in flight.
    pub fn cancel_order(&mut self, id: u64) -> bool {
        let Some(index) = self.open_orders.iter().position(|o| o.id == id) else {
            return false;
        };
        self.canceled_unfilled_qty += self.open_orders.remove(index).remaining_qty();
        true
    }

    /// Queue position cannot be inferred across a feed gap.
    pub fn invalidate_book(&mut self) {
        for order in self.open_orders.drain(..) {
            self.canceled_unfilled_qty += order.remaining_qty();
        }
        self.liquidity.reset();
    }

    /// Processes a book update/snapshot against ready orders (never fills on unsynchronized books).
    pub fn on_book(&mut self, sim_time_ns: i64, book: &OrderBook) -> Vec<Fill> {
        self.advance_time(sim_time_ns);
        self.liquidity.sync_book(book);
        if !book.is_synchronized() {
            return Vec::new();
        }

        let mut fills = Vec::new();
        let mut remaining_orders = Vec::with_capacity(self.open_orders.len());

        let pending = std::mem::take(&mut self.open_orders);
        for mut order in pending {
            if sim_time_ns < order.ready_at_ns {
                remaining_orders.push(order);
                continue;
            }

            let book_side = order.side.opposite_book_side();
            let levels = match book_side {
                Side::Ask => book.top_asks(book.depth()),
                Side::Bid => book.top_bids(book.depth()),
            };

            let taker_fills =
                self.match_against_levels(&mut order, &levels, book_side, sim_time_ns);
            fills.extend(taker_fills);

            if order.remaining_qty() <= Decimal::ZERO {
                continue;
            }

            match order.order_type {
                OrderType::Market => {
                    // Unfilled market remainder (insufficient visible depth) is canceled rather
                    // than inventing phantom liquidity.
                    self.canceled_unfilled_qty += order.remaining_qty();
                }
                OrderType::Limit => {
                    if order.time_in_force == TimeInForce::IOC {
                        self.canceled_unfilled_qty += order.remaining_qty();
                    } else {
                        if !order.queue_initialized {
                            let limit_px = order.limit_price.expect("limit price validated");
                            let rest_side = order.side.resting_book_side();
                            let visible_ahead =
                                book.qty_at(rest_side, limit_px).unwrap_or(Decimal::ZERO);
                            order.queue_ahead_qty = visible_ahead;
                            order.queue_initialized = true;
                            order.resting_exchange_ts_ns = book.last_timestamp_ns();
                        }
                        remaining_orders.push(order);
                    }
                }
            }
        }

        self.open_orders = remaining_orders;
        fills
    }

    /// Processes an observed market trade against resting passive limit orders using
    /// conservative back-of-queue depletion. Deduplicates `trade_id`.
    pub fn on_trade(&mut self, sim_time_ns: i64, book: &OrderBook, trade: &TradeData) -> Vec<Fill> {
        self.on_timestamped_trade(sim_time_ns, book, trade, None)
    }

    /// Compare exchange timestamps only with each other. Receipt time still
    /// determines visibility. Untimed prints keep the receipt-order model.
    pub fn on_timestamped_trade(
        &mut self,
        sim_time_ns: i64,
        book: &OrderBook,
        trade: &TradeData,
        exchange_ts_ns: Option<i64>,
    ) -> Vec<Fill> {
        self.advance_time(sim_time_ns);
        if !book.is_synchronized() || !self.liquidity.mark_trade_seen(trade.trade_id) {
            return Vec::new();
        }
        let mut fills = Vec::new();
        let mut trade_remaining = trade.qty;
        // Same-price orders can share the external queue ahead of them.
        let mut external_depleted = Decimal::ZERO;
        let mut kept = Vec::with_capacity(self.open_orders.len());

        let mut pending = std::mem::take(&mut self.open_orders);
        // Only resting contra orders compete for this print. Restore submission
        // order afterwards so passive priority cannot reorder future takers.
        let contra = match trade.side {
            TradeSide::Buy => OrderSide::Sell,
            TradeSide::Sell => OrderSide::Buy,
        };
        pending.sort_by_key(|o| {
            let price = o.limit_price.unwrap_or_default();
            (
                o.side != contra,
                if contra == OrderSide::Buy {
                    -price
                } else {
                    price
                },
                o.ready_at_ns,
                o.id,
            )
        });
        for mut order in pending {
            if sim_time_ns < order.ready_at_ns
                || order.order_type != OrderType::Limit
                || !order.queue_initialized
                || exchange_ts_ns
                    .zip(order.resting_exchange_ts_ns)
                    .is_some_and(|(print, resting)| print < resting)
            {
                kept.push(order);
                continue;
            }
            let limit_px = order.limit_price.expect("limit price validated");
            let eligible = match (order.side, trade.side) {
                // Resting buy limit fills when an aggressive seller trades at or below limit_px.
                (OrderSide::Buy, TradeSide::Sell) => trade.price <= limit_px,
                // Resting sell limit fills when an aggressive buyer trades at or above limit_px.
                (OrderSide::Sell, TradeSide::Buy) => trade.price >= limit_px,
                _ => false,
            };
            if !eligible {
                kept.push(order);
                continue;
            }

            if trade.price == limit_px {
                // A print consumes each unit of displayed external size once.
                order.queue_ahead_qty =
                    (order.queue_ahead_qty - external_depleted).max(Decimal::ZERO);
                if order.queue_ahead_qty > Decimal::ZERO {
                    let depleted = order.queue_ahead_qty.min(trade_remaining);
                    order.queue_ahead_qty -= depleted;
                    trade_remaining -= depleted;
                    external_depleted += depleted;
                }
            } else {
                // Price traded strictly through our limit; queue ahead at our price is assumed cleared.
                order.queue_ahead_qty = Decimal::ZERO;
            }

            if order.queue_ahead_qty <= Decimal::ZERO && trade_remaining > Decimal::ZERO {
                let fill_qty = self.fill_size(order.remaining_qty().min(trade_remaining));
                if fill_qty.is_zero() {
                    kept.push(order);
                    continue;
                }
                trade_remaining -= fill_qty;
                order.filled_qty += fill_qty;
                let is_partial = order.remaining_qty() > Decimal::ZERO;
                fills.push(self.build_fill(
                    &order,
                    sim_time_ns,
                    limit_px,
                    fill_qty,
                    LiquidityRole::Maker,
                    is_partial,
                ));
            }

            if order.remaining_qty() > Decimal::ZERO {
                kept.push(order);
            }
        }
        kept.sort_by_key(|o| o.id);
        self.open_orders = kept;
        fills
    }

    fn fill_size(&self, qty: Decimal) -> Decimal {
        self.cfg
            .venue
            .as_ref()
            .map_or(qty, |v| qty - qty % v.qty_increment)
    }

    fn match_against_levels(
        &mut self,
        order: &mut Order,
        levels: &[PriceLevel],
        book_side: Side,
        sim_time_ns: i64,
    ) -> Vec<Fill> {
        let mut fills = Vec::new();
        for level in levels {
            if order.remaining_qty() <= Decimal::ZERO {
                break;
            }
            let avail = self.liquidity.available_qty(book_side, level);
            if avail <= Decimal::ZERO {
                continue;
            }
            let fill_qty = self.fill_size(order.remaining_qty().min(avail));
            if fill_qty.is_zero() {
                continue;
            }
            // Average marginal impact across this slice of the observed level.
            let impact = self.cfg.venue.as_ref().map_or(Decimal::ZERO, |venue| {
                venue.impact_bps * ((level.qty - avail) + fill_qty / Decimal::TWO) / level.qty
            });
            let exec_px = self.apply_adverse_slippage(order.side, level.price, impact);
            if exec_px <= Decimal::ZERO {
                break;
            }
            if order.order_type == OrderType::Limit {
                let limit_px = order.limit_price.expect("limit price validated");
                let crosses = match order.side {
                    OrderSide::Buy => exec_px <= limit_px,
                    OrderSide::Sell => exec_px >= limit_px,
                };
                if !crosses {
                    break;
                }
            }
            self.liquidity
                .consume(book_side, level.price, level.qty, fill_qty);
            order.filled_qty += fill_qty;

            let is_partial = order.remaining_qty() > Decimal::ZERO;
            fills.push(self.build_fill(
                order,
                sim_time_ns,
                exec_px,
                fill_qty,
                LiquidityRole::Taker,
                is_partial,
            ));
        }
        fills
    }

    fn apply_adverse_slippage(&self, side: OrderSide, price: Decimal, impact: Decimal) -> Decimal {
        let rate = (self.cfg.extra_taker_slippage_bps + impact) / Decimal::from(10000);
        let px = match side {
            OrderSide::Buy => price * (Decimal::ONE + rate),
            OrderSide::Sell => price * (Decimal::ONE - rate),
        };
        let Some(v) = &self.cfg.venue else {
            return px;
        };
        let floor = v.floor_price(px);
        if side == OrderSide::Buy && floor < px {
            floor + v.price_increment
        } else {
            floor
        }
    }

    fn build_fill(
        &mut self,
        order: &Order,
        timestamp_ns: i64,
        price: Decimal,
        qty: Decimal,
        role: LiquidityRole,
        is_partial: bool,
    ) -> Fill {
        let tier = self
            .cfg
            .venue
            .as_ref()
            .filter(|v| !v.tiers.is_empty())
            .and_then(|v| {
                let prior = self.volume.before_fill(timestamp_ns, price * qty);
                v.tiers.iter().rev().find(|t| prior >= t.from_usd)
            });
        let bps = match role {
            LiquidityRole::Maker => tier.map_or(self.cfg.maker_fee_bps, |t| t.maker_bps),
            LiquidityRole::Taker => tier.map_or(self.cfg.taker_fee_bps, |t| t.taker_bps),
        };
        let fee_usd = price * qty * bps / Decimal::new(10_000, 0);
        let fill_id = self.next_fill_id;
        self.next_fill_id += 1;
        self.total_fills += 1;
        if is_partial {
            self.partial_fills += 1;
        }
        match role {
            LiquidityRole::Maker => self.maker_fills += 1,
            LiquidityRole::Taker => self.taker_fills += 1,
        }
        Fill {
            fill_id,
            order_id: order.id,
            timestamp_ns,
            side: order.side,
            price,
            qty,
            fee_usd,
            role,
            is_partial,
            origin: FillOrigin::SimulatedModel,
            queue_assumption: order.queue_assumption,
            tag: order.tag.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quantforge_market_data::TradeOrderType;
    use rust_decimal_macros::dec;

    #[test]
    fn slippage_respects_limit_and_cancel_preserves_remaining_qty() {
        let book = sample_book();
        let mut sim = ExecutionSimulator::new(ExecutionConfig {
            latency_ns: 0,
            extra_taker_slippage_bps: dec!(10),
            ..Default::default()
        });
        let id = sim
            .submit_order(
                OrderRequest {
                    side: OrderSide::Buy,
                    order_type: OrderType::Limit,
                    qty: dec!(1),
                    limit_price: Some(dec!(100)),
                    time_in_force: TimeInForce::GTC,
                    tag: String::new(),
                },
                0,
            )
            .unwrap();
        assert!(sim.on_book(0, &book).is_empty());
        assert!(sim.cancel_order(id));
        assert!(!sim.cancel_order(id));
        assert_eq!(sim.canceled_unfilled_qty(), dec!(1));
    }

    #[test]
    fn cancel_race_and_price_priority() {
        let book = sample_book();
        let mut sim = ExecutionSimulator::new(ExecutionConfig {
            latency_ns: 0,
            ..Default::default()
        });
        let order = |price| OrderRequest {
            side: OrderSide::Buy,
            order_type: OrderType::Limit,
            qty: dec!(1),
            limit_price: Some(price),
            time_in_force: TimeInForce::GTC,
            tag: String::new(),
        };
        let low = sim.submit_order(order(dec!(98)), 0).unwrap();
        let high = sim.submit_order(order(dec!(99)), 0).unwrap();
        sim.on_book(0, &book);
        assert!(sim.request_cancel(high, 1, 10));
        assert!(!sim.request_cancel(high, 2, 20));
        let mut trade = TradeData {
            trade_id: 1,
            side: TradeSide::Sell,
            price: dec!(97),
            qty: dec!(0.4),
            ord_type: TradeOrderType::Market,
        };
        assert_eq!(sim.on_trade(10, &book, &trade)[0].order_id, high);
        trade.trade_id = 2;
        assert_eq!(sim.on_trade(11, &book, &trade)[0].order_id, low);
        assert_eq!(sim.canceled_unfilled_qty(), dec!(0.6));
        assert!(sim.request_cancel(low, 12, 0));
        assert!(sim.open_orders().is_empty());
        assert_eq!(sim.canceled_unfilled_qty(), dec!(1.2));
    }

    #[test]
    fn shared_external_queue_is_depleted_once_and_fills_are_fifo() {
        let book = sample_book();
        let mut sim = ExecutionSimulator::new(ExecutionConfig {
            latency_ns: 0,
            ..Default::default()
        });
        for _ in 0..2 {
            sim.submit_order(
                OrderRequest {
                    side: OrderSide::Buy,
                    order_type: OrderType::Limit,
                    qty: dec!(0.5),
                    limit_price: Some(dec!(99)),
                    time_in_force: TimeInForce::GTC,
                    tag: String::new(),
                },
                0,
            )
            .unwrap();
        }
        sim.on_book(0, &book);
        let mut print = TradeData {
            trade_id: 1,
            side: TradeSide::Sell,
            price: dec!(99),
            qty: dec!(1),
            ord_type: TradeOrderType::Market,
        };
        assert!(sim.on_trade(1, &book, &print).is_empty());
        print.trade_id = 2;
        print.qty = dec!(0.7);
        let fills = sim.on_trade(2, &book, &print);
        assert_eq!(
            fills
                .iter()
                .map(|f| (f.order_id, f.qty))
                .collect::<Vec<_>>(),
            vec![(1, dec!(0.5)), (2, dec!(0.2))]
        );
    }

    fn sample_book() -> OrderBook {
        let mut book = OrderBook::new("BTC/USD", 10).unwrap();
        book.apply_snapshot(
            &[
                PriceLevel::new(dec!(99.0), dec!(1.0)),
                PriceLevel::new(dec!(98.0), dec!(2.0)),
            ],
            &[
                PriceLevel::new(dec!(100.0), dec!(0.6)),
                PriceLevel::new(dec!(101.0), dec!(0.8)),
            ],
            None,
            Some(0),
        )
        .unwrap();
        book
    }

    #[test]
    fn enforces_latency_and_sweeps_levels_without_double_consuming_liquidity() {
        let book = sample_book();
        let mut sim = ExecutionSimulator::new(ExecutionConfig {
            venue: None,
            latency_ns: 100,
            maker_fee_bps: dec!(10),
            taker_fee_bps: dec!(20),
            extra_taker_slippage_bps: dec!(0),
        });

        sim.submit_order(
            OrderRequest {
                side: OrderSide::Buy,
                order_type: OrderType::Market,
                qty: dec!(1.0),
                limit_price: None,
                time_in_force: TimeInForce::IOC,
                tag: "first".into(),
            },
            0,
        )
        .unwrap();

        // Before latency expires -> no fill.
        assert!(sim.on_book(50, &book).is_empty());

        // At latency -> sweeps 0.6 @ 100.0 (partial) + 0.4 @ 101.0.
        let fills = sim.on_book(100, &book);
        assert_eq!(fills.len(), 2);
        assert!(fills[0].is_partial);
        assert!(!fills[1].is_partial);
        assert_eq!(fills[0].origin, FillOrigin::SimulatedModel);
        assert_eq!(fills[0].qty, dec!(0.6));
        assert_eq!(fills[1].qty, dec!(0.4));

        // Second market buy on the exact same unchanged book may only consume the remaining 0.4 @ 101.0.
        sim.submit_order(
            OrderRequest {
                side: OrderSide::Buy,
                order_type: OrderType::Market,
                qty: dec!(1.0),
                limit_price: None,
                time_in_force: TimeInForce::IOC,
                tag: "second".into(),
            },
            100,
        )
        .unwrap();
        let fills2 = sim.on_book(200, &book);
        assert_eq!(fills2.len(), 1);
        assert_eq!(fills2[0].price, dec!(101.0));
        assert_eq!(fills2[0].qty, dec!(0.4));
        assert_eq!(sim.canceled_unfilled_qty(), dec!(0.6));
    }

    #[test]
    fn passive_limit_order_respects_conservative_back_of_queue() {
        let book = sample_book();
        let mut sim = ExecutionSimulator::new(ExecutionConfig {
            latency_ns: 0,
            ..Default::default()
        });
        sim.submit_order(
            OrderRequest {
                side: OrderSide::Buy,
                order_type: OrderType::Limit,
                qty: dec!(0.5),
                limit_price: Some(dec!(99.0)),
                time_in_force: TimeInForce::GTC,
                tag: "passive".into(),
            },
            0,
        )
        .unwrap();

        // Arrives behind 1.0 BTC visible at 99.0.
        assert!(sim.on_book(0, &book).is_empty());
        assert_eq!(sim.open_orders()[0].queue_ahead_qty, dec!(1.0));

        // First sell trade of 0.7 only clears part of queue ahead.
        let t1 = TradeData {
            trade_id: 1,
            side: TradeSide::Sell,
            price: dec!(99.0),
            qty: dec!(0.7),
            ord_type: TradeOrderType::Market,
        };
        assert!(sim.on_trade(10, &book, &t1).is_empty());
        assert_eq!(sim.open_orders()[0].queue_ahead_qty, dec!(0.3));

        // Replaying the same trade_id must NOT deplete queue again.
        assert!(sim.on_trade(11, &book, &t1).is_empty());
        assert_eq!(sim.open_orders()[0].queue_ahead_qty, dec!(0.3));

        // Next sell trade of 0.5 clears remaining 0.3 queue and partially fills 0.2.
        let t2 = TradeData {
            trade_id: 2,
            side: TradeSide::Sell,
            price: dec!(99.0),
            qty: dec!(0.5),
            ord_type: TradeOrderType::Market,
        };
        let fills = sim.on_trade(20, &book, &t2);
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].role, LiquidityRole::Maker);
        assert_eq!(fills[0].qty, dec!(0.2));
        assert!(fills[0].is_partial);
    }
}
