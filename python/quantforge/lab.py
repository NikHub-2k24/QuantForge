"""Point-in-time callback context, also bundled into the disposable guest."""

from decimal import Decimal as D
from types import SimpleNamespace


class Context:
    def __init__(self, params, mode):
        self.params = SimpleNamespace(**params)
        self.mode = mode
        self.cash = self.equity = self.fees = self.position = D(0)
        self.bids, self.asks, self.open_orders = [], [], []
        self.closes, self._pv, self._volume = [], [], []
        self._cache = {}
        self.reset()

    def reset(self):
        self.actions, self.logs = [], []

    def observe(self, state):
        for key in ("cash", "position", "equity", "fees"):
            setattr(self, key, D(str(state[key])))
        self.time_ns = state["time_ns"]
        self.receipt_ns = state.get("receipt_ns")
        self.exchange_ns = state.get("exchange_ns")
        self.seq = state.get("seq")
        if self.mode == "candle":
            b = SimpleNamespace(**{k: D(str(v)) for k, v in state["bar"].items()})
            self.closes.append(b.close)
            self._pv.append(
                (self._pv[-1] if self._pv else 0)
                + (b.high + b.low + b.close) * b.volume / 3
            )
            self._volume.append((self._volume[-1] if self._volume else 0) + b.volume)
            return "on_candle", b
        self.bids, self.asks = [
            [(D(l["price"]), D(l["qty"])) for l in state[side]]
            for side in ("bids", "asks")
        ]
        self.open_orders = state["open_orders"]
        event = state["event"]
        if event["kind"] == "trade":
            return "on_trade", event
        if event["kind"] in ("book_update", "book_snapshot"):
            return "on_book", event
        return None, None

    def log(self, message):
        if len(self.logs) < 4:
            self.logs.append(str(message)[:200])

    def buy(self, fraction=1):
        self.actions.append(["buy", str(fraction)])

    def sell(self):
        self.actions.append(["sell"])

    def order(self, side, qty, limit=None):
        self.actions.append(
            [
                "order",
                side,
                format(D(str(qty)), "f"),
                None if limit is None else format(D(str(limit)), "f"),
            ]
        )

    def cancel(self, order_id):
        self.actions.append(["cancel", order_id])

    def _index(self, ago):
        if type(ago) is not int or ago < 0:
            raise ValueError("ago must be a nonnegative integer")
        return len(self.closes) - 1 - ago

    def close(self, ago=0):
        i = self._index(ago)
        return self.closes[i] if i >= 0 else None

    def _window(self, n, ago):
        if type(n) is not int or n < 1:
            raise ValueError("positive integer period required")
        end = self._index(ago) + 1
        return self.closes[end - n : end] if end >= n else []

    def sma(self, period, ago=0):
        values = self._window(period, ago)
        return sum(values) / period if values else None

    def bands(self, period=20, width=2, ago=0):
        xs = self._window(period, ago)
        if not xs:
            return None
        m = sum(xs) / period
        spread = (sum((x - m) ** 2 for x in xs) / period).sqrt() * D(str(width))
        return m - spread, m, m + spread

    def vwap(self, ago=0):
        i = self._index(ago)
        return self._pv[i] / self._volume[i] if i >= 0 and self._volume[i] else None

    def _smooth(self, key, xs, n, wilder=False):
        if type(n) is not int or n < 1:
            raise ValueError("positive integer period required")
        out = self._cache.setdefault((key, n), [])
        while len(out) < len(xs):
            i = len(out)
            if i + 1 < n:
                out.append(None)
            elif i + 1 == n:
                out.append(sum(xs[:n]) / n)
            else:
                out.append(
                    out[-1]
                    + (xs[i] - out[-1])
                    * (1 if wilder else 2)
                    / (n if wilder else n + 1)
                )
        return out

    def ema(self, period, ago=0):
        i = self._index(ago)
        return self._smooth("ema", self.closes, period)[i] if i >= 0 else None

    def rsi(self, period=14, ago=0):
        i = self._index(ago)
        if i < period:
            return None
        up, down = self._cache.setdefault("changes", ([], []))
        while len(up) + 1 < len(self.closes):
            j = len(up)
            d = self.closes[j + 1] - self.closes[j]
            up.append(max(D(0), d))
            down.append(max(D(0), -d))
        gain = self._smooth("gain", up, period, True)[i - 1]
        loss = self._smooth("loss", down, period, True)[i - 1]
        return 100 * gain / (gain + loss) if gain + loss else None

    def macd(self, fast=12, slow=26, signal=9, ago=0):
        if not 0 < fast < slow:
            raise ValueError("MACD needs fast < slow")
        i = self._index(ago)
        if i < slow + signal - 2:
            return None
        a, b = (self._smooth("ema", self.closes, n) for n in (fast, slow))
        diff = self._cache.setdefault(("diff", fast, slow), [])
        while len(diff) + slow <= len(a):
            j = len(diff) + slow - 1
            diff.append(a[j] - b[j])
        j = i - slow + 1
        return diff[j], self._smooth(("signal", fast, slow), diff, signal)[j]
