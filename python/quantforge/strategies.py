"""Point-in-time Python strategies. Monetary inputs use Decimal or plain decimal text."""
from collections import deque
from dataclasses import dataclass
from decimal import Decimal, ROUND_DOWN


def positive(value):
    number = Decimal(str(value))
    if not number.is_finite() or number <= 0 or number.as_tuple().exponent < -28:
        raise ValueError("expected a positive decimal with at most 28 decimal places")
    return number


@dataclass(frozen=True)
class Order:
    side: str
    qty: Decimal
    limit: Decimal | None = None
    tag: str = ""
    ioc: bool = False

    def wire(self):
        if self.side not in ("buy", "sell"):
            raise ValueError("side must be buy or sell")
        market = self.limit is None
        return dict(side=self.side, qty=format(positive(self.qty), "f"),
                    order_type="market" if market else "limit",
                    limit_price=None if market else format(positive(self.limit), "f"),
                    time_in_force="IOC" if market or self.ioc else "GTC", tag=self.tag)


@dataclass(frozen=True)
class Decision:
    orders: tuple[Order, ...] = ()
    cancel: tuple[int, ...] = ()


class Strategy:
    """Subclass and supply a fresh instance per run via a zero-argument factory."""
    parameters = None

    def on_event(self, state: dict) -> Decision:
        raise NotImplementedError


class Momentum(Strategy):
    """Compare current mid to the oldest of the previous window book observations."""
    revert = False

    def __init__(self, window=12, threshold_bps="0.2", allocation="0.5"):
        if type(window) is not int or not 2 <= window <= 1_000_000:
            raise ValueError("window must be an integer in [2, 1000000]")
        self.threshold = positive(threshold_bps)
        self.allocation = positive(allocation)
        if self.allocation > 1:
            raise ValueError("allocation exceeds one")
        self.prices = deque(maxlen=window)
        self.parameters = dict(window=window, threshold_bps=self.threshold, allocation=self.allocation)

    def on_event(self, state):
        if state["event"]["kind"] not in ("book_snapshot", "book_update"):
            return Decision()
        if state["event"]["kind"] == "book_snapshot":
            self.prices.clear()
        ask = state["asks"][0]["price"]
        mid = (ask + state["bids"][0]["price"]) / 2
        ready = len(self.prices) == self.prices.maxlen
        if ready:
            base = sum(self.prices) / len(self.prices) if self.revert else self.prices[0]
        self.prices.append(mid)
        if not ready or state["open_orders"]:
            return Decision()
        signal = (mid / base - 1) * 10000
        if self.revert:
            signal = -signal
        if state["position"] == 0 and signal >= self.threshold:
            size = (state["cash"] * self.allocation / ask).quantize(Decimal("0.00000001"), ROUND_DOWN)
            if size > 0:
                return Decision((Order("buy", size),))
        if state["position"] > 0 and signal <= (0 if self.revert else -self.threshold):
            return Decision((Order("sell", state["position"]),))
        return Decision()


class MeanReversion(Momentum):
    """Buy below the previous window mean and exit on a return to that mean."""
    revert = True


class MarketMaker(Strategy):
    """Long-only top-of-book quotes with an inventory cap and cancel/replace."""
    def __init__(self, size="0.001", inventory_cap="0.005", refresh=10):
        self.size = positive(size)
        self.cap = positive(inventory_cap)
        if self.size > self.cap or type(refresh) is not int or refresh < 1:
            raise ValueError("invalid inventory cap or refresh period")
        self.refresh = refresh
        self.elapsed = 0
        self.parameters = dict(size=self.size, inventory_cap=self.cap, refresh=refresh)

    def on_event(self, state):
        if state["event"]["kind"] not in ("book_snapshot", "book_update"):
            return Decision()
        self.elapsed += 1
        if state["open_orders"]:
            if self.elapsed >= self.refresh:
                return Decision(cancel=tuple(o["id"] for o in state["open_orders"]
                                             if o["cancel_at_ns"] is None))
            return Decision()
        self.elapsed = 0
        orders = []
        if state["position"] + self.size <= self.cap:
            orders.append(Order("buy", self.size, state["bids"][0]["price"], "bid"))
        if state["position"] > 0:
            orders.append(Order("sell", min(self.size, state["position"]),
                                state["asks"][0]["price"], "ask"))
        return Decision(tuple(orders))
