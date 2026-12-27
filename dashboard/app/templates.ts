export const templates = {
  "MA crossover": `# Hold only while the fast average is higher.
# @param fast int 10 2 100
# @param slow int 30 3 300


def initialize(ctx):
    if ctx.params.fast >= ctx.params.slow:
        raise ValueError("Fast must be shorter than slow")
    ctx.log("Waiting for both windows")


def on_candle(ctx, bar):
    slow = ctx.sma(ctx.params.slow)
    if slow is None:
        return
    if ctx.sma(ctx.params.fast) > slow:
        ctx.buy()
    else:
        ctx.sell()


def finish(ctx):
    ctx.log(f"Closing equity: {ctx.equity:.2f}")
`,
  "Buy and hold": `# Signal once at the first close. Entry is at the next open.
# @param fraction decimal 1 0.01 1
# @param verbose bool true


def on_candle(ctx, bar):
    if not ctx.position:
        ctx.buy(ctx.params.fraction)
        if ctx.params.verbose:
            ctx.log("Submitted entry")
`,
  "EMA crossover": `# EMA starts with a simple average. Stay flat during warm-up.
# @param fast int 8 2 25
# @param slow int 26 26 100


def on_candle(ctx, bar):
    slow = ctx.ema(ctx.params.slow)
    if slow is not None:
        if ctx.ema(ctx.params.fast) > slow:
            ctx.buy()
        else:
            ctx.sell()
`,
  "RSI mean reversion": `# Oversold markets can keep falling. Use the drawdown stop.
# @param period int 14 2 100
# @param entry int 30 5 45


def on_candle(ctx, bar):
    value = ctx.rsi(ctx.params.period)
    if value is None:
        return
    if value < ctx.params.entry:
        ctx.buy()
    elif value > 55:
        ctx.sell()
`,
  "Bollinger breakout": `# Compare with yesterday's bands (one prior bar at any interval).
# @param window int 20 3 120


def on_candle(ctx, bar):
    bands = ctx.bands(ctx.params.window, ago=1)
    if bands:
        low, mid, high = bands
        if bar.close > high:
            ctx.buy()
        elif bar.close < mid:
            ctx.sell()
`,
  Momentum: `# A positive trailing move triggers a long position.
# @param lookback int 12 1 200
# @param basis enum close close average


def on_candle(ctx, bar):
    old = ctx.close(ctx.params.lookback)
    if old is None:
        return
    price = bar.close if ctx.params.basis == "close" else ctx.sma(2)
    if price > old:
        ctx.buy()
    else:
        ctx.sell()
`,
  "MACD crossover": `# Default EMA periods are 12 and 26.
# @param signal int 9 2 50


def on_candle(ctx, bar):
    pair = ctx.macd(signal=ctx.params.signal)
    if pair:
        line, signal = pair
        if line > signal:
            ctx.buy()
        else:
            ctx.sell()
`,
  "VWAP trend": `# Cumulative HLC3 weighted by volume from the selected start.
# @param warmup int 10 1 100


def on_candle(ctx, bar):
    level = ctx.vwap()
    if level and len(ctx.closes) >= ctx.params.warmup:
        if bar.close > level:
            ctx.buy()
        else:
            ctx.sell()
`,
  "Book imbalance": `# @mode book
# Top-level quantities only. A visible imbalance can disappear.
# @param ratio decimal 1.5 1 10
# @param size decimal 0.001 0.00001 1


def on_book(ctx, event):
    if not ctx.bids or not ctx.asks or ctx.open_orders:
        return
    bid, ask = ctx.bids[0][1], ctx.asks[0][1]
    if not ctx.position and bid > ctx.params.ratio * ask:
        ctx.order("buy", ctx.params.size)
    elif ctx.position and ask > bid:
        ctx.order("sell", ctx.position)


def on_trade(ctx, trade):
    ctx.log("Trade observed")
`,
  "Market maker": `# @mode book
# One long-only quote. Queue position and fills are simulated.
# @param size decimal 0.001 0.00001 1
# @param refresh int 20 2 200


def initialize(ctx):
    ctx.age = 0


def on_book(ctx, event):
    if not ctx.bids or not ctx.asks:
        return
    if ctx.open_orders:
        ctx.age += 1
        if ctx.age >= ctx.params.refresh:
            for order in ctx.open_orders:
                if order["cancel_at_ns"] is None:
                    ctx.cancel(order["id"])
        return
    ctx.age = 0
    if ctx.position:
        ctx.order("sell", ctx.position, ctx.asks[0][0])
    else:
        ctx.order("buy", ctx.params.size, ctx.bids[0][0])
`,
};
