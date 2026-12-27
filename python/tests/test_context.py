from decimal import Decimal
import unittest

from quantforge.lab import Context


class ContextTests(unittest.TestCase):
    def test_history_only_and_warmup(self):
        ctx = Context({}, "candle")
        for n in range(1, 51):
            ctx.observe(
                dict(
                    time_ns=n,
                    cash=1,
                    position=0,
                    equity=1,
                    fees=0,
                    bar=dict(open=n, low=n, high=n, close=n, volume=1),
                )
            )
            if n == 2:
                self.assertIsNone(ctx.sma(3))
                self.assertIsNone(ctx.macd())
                self.assertIsNone(ctx.ema(3))
                self.assertIsNone(ctx.rsi())
            if n == 35:
                prefix = ctx.macd(), ctx.vwap(), ctx.rsi(), ctx.ema(3)
        self.assertEqual(
            prefix, (ctx.macd(ago=15), ctx.vwap(15), ctx.rsi(ago=15), ctx.ema(3, 15))
        )
        self.assertEqual(ctx.macd(), (7, 7))
        self.assertEqual(ctx.vwap(), Decimal("25.5"))
        self.assertEqual(ctx.sma(3, 1), 48)
        self.assertEqual(ctx.bands(3)[1], 49)
        self.assertEqual(ctx.rsi(), 100)
        with self.assertRaises(ValueError):
            ctx.close(-1)
