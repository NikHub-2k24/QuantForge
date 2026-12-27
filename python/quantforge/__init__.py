"""QuantForge research SDK. All execution is simulated."""
from dataclasses import dataclass
from decimal import Decimal
import json
from pathlib import Path

from . import _native
from .strategies import Decision, MarketMaker, MeanReversion, Momentum, Order, Strategy

__version__ = _native.__version__
_NATIVE = {
    "buy-and-hold": dict(allocation_fraction="0.90"),
    "ma-cross": dict(fast_window=8, slow_window=24, allocation_fraction="0.50", cooldown_events=10),
}
_PYTHON = {"momentum": Momentum, "mean-reversion": MeanReversion, "market-maker": MarketMaker}


def describe(path):
    """Verify the full input digest and return its header, event count and SHA-256."""
    return json.loads(_native.describe(Path(path)))


def defaults():
    cfg = json.loads(_native.defaults())
    cfg["strict_book_validation"] = True
    return cfg


def _merge(target, updates):
    for key, value in updates.items():
        if key not in target:
            raise ValueError(f"unknown configuration field {key}")
        if isinstance(target[key], dict) and isinstance(value, dict):
            _merge(target[key], value)
        else:
            target[key] = value


@dataclass
class Result:
    report: dict
    curve: list
    start: int
    end: int

    def equity(self):
        """Polars frame with exact source decimal strings and Int64 nanosecond time."""
        import polars as pl
        return pl.DataFrame(self.curve, infer_schema_length=None)

    def fills(self):
        import polars as pl
        return pl.DataFrame(self.report["fills"], infer_schema_length=None)

    def returns(self):
        """NumPy event returns, including the initial cash to first mark interval."""
        import numpy as np
        initial = Decimal(self.report["metrics"]["initial_equity_usd"])
        prices = [initial] + [Decimal(row["equity_usd"]) for row in self.curve]
        if min(prices) <= 0:
            raise ValueError("returns require positive equity")
        return np.asarray([float((b-a)/a) for a, b in zip(prices, prices[1:])])


def _money(row):
    for key in ("price", "qty", "cash", "position", "equity", "fees", "filled_qty",
                "limit_price", "queue_ahead_qty"):
        if row.get(key) is not None:
            row[key] = Decimal(row[key])
    return row


def backtest(path, strategy="ma-cross", *, params=None, config=None, start=0, end=None):
    """Evaluate a fresh strategy on zero-based [start, end) raw events."""
    cfg = defaults()
    _merge(cfg, config or {})
    if not cfg["strict_book_validation"]:
        raise ValueError("strict validation is required")
    params = dict(params or {})
    callback = None
    if isinstance(strategy, str) and strategy in _NATIVE:
        name = strategy
        settings = _NATIVE[name].copy()
        _merge(settings, params)
    else:
        factory = _PYTHON.get(strategy) if isinstance(strategy, str) else strategy
        if not callable(factory):
            raise ValueError("expected a built-in strategy name or factory")
        instance = factory(**params)
        if not isinstance(instance, Strategy):
            raise TypeError("factory must return a fresh Strategy instance")
        name = strategy if isinstance(strategy, str) else type(instance).__qualname__
        settings = instance.parameters or params

        def callback(raw):
            decision = instance.on_event(json.loads(raw, object_hook=_money))
            if not isinstance(decision, Decision):
                raise TypeError("on_event must return Decision")
            return json.dumps([decision.cancel, [o.wire() for o in decision.orders]])

    payload = _native.run(Path(path), json.dumps(cfg, default=str, allow_nan=False), name,
                          {k: str(v) for k, v in settings.items()}, start, end, callback)
    return Result(*json.loads(payload))

from .research import monte_carlo, walk_forward
