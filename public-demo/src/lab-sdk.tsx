import type { Config } from "./lab";
export function fields(source: string) {
  return source
    .split("\n")
    .filter((x) => x.trim().startsWith("# @param "))
    .map((x) => {
      const [, , name, kind, initial, ...args] = x.trim().split(/\s+/);
      return { name, kind, initial, args, key: "param." + name };
    });
}
export function Params({
  source,
  config,
  update,
}: {
  source: string;
  config: Config;
  update: (c: Config) => void;
}) {
  return (
    <section>
      <h2>Strategy parameters</h2>
      <div className="paramgrid">
        {fields(source).map(({ name, kind, initial, args, key }, i) => {
          const value = String(config[key] ?? initial);
          return (
            <label key={i}>
              {name}
              {kind === "bool" || kind === "enum" ? (
                <select
                  value={value}
                  onChange={(e) => update({ ...config, [key]: e.target.value })}
                >
                  {(kind === "bool" ? ["true", "false"] : args).map((o) => (
                    <option key={o}>{o}</option>
                  ))}
                </select>
              ) : (
                <input
                  type="number"
                  min={args[0]}
                  max={args[1]}
                  step={kind === "int" ? 1 : "any"}
                  value={value}
                  onChange={(e) => update({ ...config, [key]: e.target.value })}
                />
              )}
            </label>
          );
        })}
      </div>
      {!fields(source).length && (
        <small>Add a # @param declaration to generate controls.</small>
      )}
    </section>
  );
}
export function Reference() {
  return (
    <section className="reference">
      <details>
        <summary>Strategy SDK · First run</summary>
        <h3>Write your first strategy</h3>
        <p>
          Open Buy and hold and set fraction to 0.5. Export the file. In the
          full isolated application, choose a recorded candle dataset. Click Run
          to invest half the permitted allocation on the second open. Change the
          condition to enter only above a moving average. Save each version and
          compare against holding the full balance.
        </p>
        <pre>{`# @param period int 20 2 100

def on_candle(ctx, bar):
    avg = ctx.sma(ctx.params.period)
    if avg is None:
        return
    if bar.close > avg:
        ctx.buy()
    else:
        ctx.sell()`}</pre>
        <h3>Lifecycle</h3>
        <p>
          Optional initialize(ctx) runs once before data. Each callback sees
          ctx.cash, position, fees, equity and time_ns. Use ctx.log(value) for
          bounded messages. Optional finish(ctx) runs after the final mark.
          Define handlers in one .py file. The runtime preloads math and
          decimal. Files are independent.
        </p>
        <h3>Candle mode</h3>
        <p>
          on_candle(ctx, bar) gets Decimal open, high, low, close and volume.
          ctx.buy(fraction) enters from flat, ctx.sell() closes entirely. One
          decision per close, filled at the next open with adverse slip and
          fees. No shorts, scaling in, leverage or liquidity model. A final
          signal has no future fill.
        </p>
        <h3>History and warm-up</h3>
        <p>
          ctx.close(ago), sma(period), ema(period), rsi(period), bands(period,
          width), macd(fast, slow, signal) and vwap() use candle closes through
          now. All accept ago=0 or older offsets. Check for None. Bands return
          lower, mean and upper using population deviation. MACD returns line
          and signal. RSI uses Wilder smoothing. VWAP weights HLC3 since start.
        </p>
        <h3>Recorded depth</h3>
        <p>
          Use # @mode book. on_book(ctx, event) receives snapshots and updates.
          on_trade(ctx, trade) gets the native trade payload. ctx.bids and
          ctx.asks contain (price, quantity) Decimal pairs. Check for missing
          levels. ctx.order("buy", qty) uses IOC market execution. Add a limit
          price for GTC. Use ctx.cancel(id) on ctx.open_orders. Book callbacks
          also include ctx.seq, ctx.receipt_ns and ctx.exchange_ns. Latency,
          rejections, queue estimates and partial fills apply. No candle
          studies.
        </p>
        <h3>Inputs and errors</h3>
        <pre>{`# @param n int 10 1 100
# @param size decimal 0.5 0.1 1
# @param enabled bool true
# @param side enum bid bid ask`}</pre>
        <p>
          Access ctx.params.n by name. Both bounds are inclusive. Use
          Decimal-compatible numbers in calculations. Click a diagnostic to jump
          to its line. Ctrl+Space suggests methods, Ctrl+Shift+F formats and
          Ctrl+S checkpoints. Keep logic deterministic. No external packages or
          host access.
        </p>
      </details>
    </section>
  );
}
