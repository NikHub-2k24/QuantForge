import Execution from "./execution/Execution";
import "@fontsource-variable/inter/index.css";
import "./style.css";
import "./terminal.css";
import { createRoot } from "react-dom/client";
import { useState, useEffect, useMemo } from "react";
import { set } from "idb-keyval";
import { Shell } from "./shell";
import Lab from "./lab";
import { TerminalChart } from "./terminal-chart";
import { Save, Compare } from "./experiments";
import { Paper } from "./paper";
import { Ladder, Plot, fmt, clock, bars } from "./charts";
import type { Candle } from "./bars";
import {
  pairs,
  intervals,
  useHistory,
  useFeed,
  parseHistory,
  endpoint,
  keyFor,
} from "./market";
import { simulate } from "../engine.js";
import "./demo.css";

const iso = (ms: number) =>
  new Date(ms).toISOString().slice(0, 19).replace("T", " ");
const usd = (v: bigint) => Number(v) / 1e8;
const names = {
  trend: "SMA crossover",
  revert: "Mean reversion",
  hold: "Buy & hold",
};
const defaults = {
  capital: 10000,
  fast: 5,
  slow: 15,
  fee: 10,
  slip: 2,
  allocation: 90,
};
const fields = {
  capital: ["Capital · USD", 1, 10000000],
  fast: ["Fast SMA", 1, 99],
  slow: ["Slow SMA", 2, 100],
  fee: ["Fee · bp", 0, 500],
  slip: ["Slip · bp", 0, 500],
  allocation: ["Allocation %", 1, 100],
} as const;

function download(name: string, data: object[], csv = false) {
  if (!data.length) return;
  const payload = csv
    ? [
        Object.keys(data[0]).join(","),
        ...data.map((r) => Object.values(r).join(",")),
      ].join("\n")
    : JSON.stringify(data, null, 2);
  const a = document.createElement("a");
  a.href = URL.createObjectURL(
    new Blob([payload], { type: csv ? "text/csv" : "application/json" }),
  );
  a.download = name + (csv ? ".csv" : ".json");
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
function Metrics({ items }: { items: Record<string, string | number> }) {
  return (
    <div className="facts">
      {Object.entries(items).map(([k, v]) => (
        <div key={k}>
          <small>{k}</small>
          <strong>{v}</strong>
        </div>
      ))}
    </div>
  );
}
function Replay({ rows }: { rows: Candle[] }) {
  const [end, seek] = useState(rows.length),
    [speed, rate] = useState(4),
    [playing, play] = useState(false);
  useEffect(() => {
    if (!playing) return;
    if (end >= rows.length) {
      play(false);
      return;
    }
    const id = setTimeout(() => seek(end + 1), 1000 / speed);
    return () => clearTimeout(id);
  }, [playing, end, speed, rows.length]);
  const shown = rows.slice(0, end);
  return (
    <section className="chartpanel">
      <div className="inline">
        <button
          onClick={() => {
            seek(1);
            play(false);
          }}
        >
          Restart
        </button>
        <button
          className="primary"
          onClick={() => {
            if (end === rows.length) seek(1);
            play(!playing);
          }}
        >
          {playing ? "Pause" : "Play"}
        </button>
        <input
          className="seek"
          type="range"
          aria-label="Replay position"
          min="1"
          max={rows.length}
          value={end}
          onChange={(e) => {
            play(false);
            seek(+e.target.value);
          }}
        />
        <select
          aria-label="Replay speed"
          value={speed}
          onChange={(e) => rate(+e.target.value)}
        >
          {[1, 4, 10, 30].map((x) => (
            <option value={x} key={x}>
              {x} bars/s
            </option>
          ))}
        </select>
        <small>
          {end} / {rows.length} · {iso(shown.at(-1)!.t)} UTC
        </small>
      </div>
      <TerminalChart data={shown} />
    </section>
  );
}
function Research({
  rows,
  market,
  dataset,
}: {
  rows: Candle[];
  market: string;
  dataset: string;
}) {
  const [params, apply] = useState(defaults),
    [strategy, choose] = useState<keyof typeof names>("trend"),
    [range, clip] = useState([0, rows.length - 1]),
    [error, warn] = useState("");
  const data = useMemo(() => rows.slice(range[0], range[1] + 1), [rows, range]);
  const runs = useMemo(() => {
    const prices = data.map((b) => ({
      o: Math.round(b.o * 1e5),
      c: Math.round(b.c * 1e5),
    }));
    return Object.keys(names).map((k) => simulate(prices, params, k, 100000));
  }, [data, params]);
  const r = runs.find((a) => a.kind === strategy)!;
  const ret = (a: typeof r) => 100 * (usd(a.final) / params.capital - 1);
  const history = r.fills.map((f) => ({
    UTC: iso(data[f.i].t),
    side: f.buy ? "Buy" : "Sell",
    quantity: usd(f.size),
    price: f.price,
    fee: usd(f.charge),
    cash: usd(f.cash),
  }));
  const period = iso(data[0].t) + " – " + iso(data.at(-1)!.t);
  return (
    <>
      <section>
        <h2>Execution assumptions</h2>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const f = new FormData(e.currentTarget);
            const cfg = { ...defaults };
            for (const k of Object.keys(cfg)) cfg[k] = Number(f.get(k));
            if (
              cfg.fast >= cfg.slow ||
              Number(f.get("from")) >= Number(f.get("to"))
            ) {
              warn("Check window lengths and date order.");
              return;
            }
            clip([Number(f.get("from")), Number(f.get("to"))]);
            choose(f.get("model") as keyof typeof names);
            apply(cfg);
            warn("");
          }}
        >
          <label>
            Strategy
            <select name="model">
              {Object.entries(names).map(([k, n]) => (
                <option key={k} value={k}>
                  {n}
                </option>
              ))}
            </select>
          </label>
          {["from", "to"].map((k, i) => (
            <label key={k}>
              {i ? "End UTC" : "Start UTC"}
              <select name={k} defaultValue={i ? rows.length - 1 : 0}>
                {rows.map((b, j) => (
                  <option key={b.t} value={j}>
                    {iso(b.t)}
                  </option>
                ))}
              </select>
            </label>
          ))}
          {Object.entries(fields).map(([k, [title, min, max]]) => (
            <label key={k}>
              {title}
              <input
                type="number"
                required
                name={k}
                min={min}
                max={max}
                defaultValue={defaults[k]}
              />
            </label>
          ))}
          <button className="primary">Run backtest</button>
        </form>
        {error && <p role="alert">{error}</p>}
        <p>
          Long only · Signals at close, trades at next open with adverse
          slippage. Crossover buys above the slow average, reversion below it.
          Final positions marked at close. Candle fills assume sufficient
          liquidity.
        </p>
      </section>
      <section className="chartpanel">
        <h2>
          {names[strategy]} · {market}
          <small>
            {data.length} bars · {period}
          </small>
        </h2>
        <Metrics
          items={{
            "Equity USD": fmt(usd(r.final)),
            Return: fmt(ret(r), 4) + "%",
            "Max drawdown": fmt(Number(r.dd) / 1e6, 4) + "%",
            "Fees USD": fmt(usd(r.fees), 4),
            Fills: r.fills.length,
            "vs hold": fmt(ret(r) - ret(runs[2]), 4) + " pp",
          }}
        />
        <TerminalChart
          key={period}
          data={data}
          marks={r.fills.map((f) => ({
            t: data[f.i].t,
            buy: f.buy,
            price: f.price,
          }))}
        />
        <Save
          run={{
            name: "",
            market,
            dataset,
            period,
            strategy: names[strategy],
            parameters: JSON.stringify(params),
            capital: params.capital,
            profit: usd(r.final) - params.capital,
            returnPct: ret(r),
            drawdown: Number(r.dd) / 1e6,
            fees: usd(r.fees),
            slip: r.fills.reduce(
              (s, f) => s + Math.abs(data[f.i].o - f.price) * usd(f.size),
              0,
            ),
            orders: history.length,
            fills: history.length,
            sharpe: null,
            sortino: null,
            benchmark: "Buy & hold",
            excess: ret(r) - ret(runs[2]),
            curve: [
              [0, 100, 0],
              ...r.curve.map((v, i) => [
                (i + 1) / data.length,
                (100 * usd(v)) / params.capital,
                -Number(r.drawdown[i]) / 1e6,
              ]),
            ],
          }}
        />
      </section>
      <div className="twins">
        <section>
          <h2>Portfolio equity</h2>
          <Plot data={r.curve.map(usd)} />
        </section>
        <section>
          <h2>Drawdown</h2>
          <Plot down quote="%" data={r.drawdown.map((v) => -Number(v) / 1e6)} />
        </section>
      </div>
      <section>
        <h2>Same-window comparison</h2>
        {runs.map((a) => (
          <div className="row" key={a.kind}>
            <span>{names[a.kind]}</span>
            <strong>{fmt(ret(a), 4)}%</strong>
            <small>{a.fills.length} fills</small>
          </div>
        ))}
      </section>
      <section>
        <h2>
          Execution history{" "}
          <button
            disabled={!history.length}
            onClick={() => download("fills", history, true)}
          >
            Fills CSV
          </button>
        </h2>
        {history.length ? (
          <table>
            <thead>
              <tr>
                {Object.keys(history[0]).map((k) => (
                  <th key={k}>{k}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {history.map((x, i) => (
                <tr key={i}>
                  {Object.values(x).map((v, j) => (
                    <td key={j}>{v}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <p>No orders filled in this range.</p>
        )}
      </section>
    </>
  );
}
function Explore({
  pair,
  live,
  paper,
}: {
  pair: string;
  live: ReturnType<typeof useFeed>;
  paper: boolean;
}) {
  const [amount, input] = useState("0.01");
  const trades = live.trades,
    price = trades.at(-1)?.trade;
  const candles = useMemo(() => bars(trades, 1), [trades]);
  return (
    <>
      <section>
        <h2>
          {pair} · {live.status}
        </h2>
        <Metrics
          items={{
            "Last trade": fmt(price, 4),
            "Best bid": fmt(live.book?.bids[0]?.price, 4),
            "Best ask": fmt(live.book?.asks[0]?.price, 4),
            "Trades in view": trades.length,
          }}
        />
      </section>
      <div className="overview">
        <div>
          {paper && (
            <Paper
              key={pair}
              pair={pair}
              amount={amount}
              input={input}
              book={live.book}
            />
          )}
          <section className="chartpanel">
            <h2>Kraken trades · 1s</h2>
            {candles.length ? (
              <TerminalChart data={candles} />
            ) : (
              <p>Waiting for public trade prints…</p>
            )}
          </section>
        </div>
        <div>
          <section>
            <h2>Order book</h2>
            <Ladder
              asset={pair.split("/")[0]}
              book={live.book}
              size={paper ? input : undefined}
            />
          </section>
          <section>
            <h2>Recent trades</h2>
            {trades
              .slice(-12)
              .reverse()
              .map((t, i) => (
                <div className="row" key={i}>
                  <small>{clock(t.time)}</small>
                  <span>{t.trade}</span>
                  <small>{t.qty}</small>
                </div>
              ))}
          </section>
        </div>
      </div>
    </>
  );
}
function App() {
  const [page, go] = useState(location.hash === "#zenodo" ? 9 : 0),
    [pair, select] = useState(pairs[0]),
    [period, interval] = useState(60),
    [sourceMode, mode] = useState("kraken"),
    [step, resample] = useState(1),
    [notice, note] = useState("");
  const synthetic = sourceMode === "fixture",
    imported = sourceMode === "import";
  const history = useHistory(pair, period, synthetic, step, imported);
  const rows = history.rows,
    last = rows.at(-1);
  const realTime = page === 1 || page === 4;
  const live = useFeed(pair, realTime);
  const market = synthetic ? "BTC/USD" : pair;
  const duration = synthetic ? step + "s" : period + "m";
  const id = history.key + ":" + rows[0]?.t + ":" + last?.t;
  const source = (
    <section>
      <div className="inline">
        {!realTime && (
          <select
            aria-label="Data source"
            value={sourceMode}
            onChange={(e) => {
              mode(e.target.value);
              note("");
            }}
          >
            <option value="kraken">Kraken · history</option>
            <option value="import">Imported Kraken JSON</option>
            <option value="fixture">Synthetic test fixture</option>
          </select>
        )}
        {(realTime || !synthetic) && (
          <select
            aria-label="Trading pair"
            value={pair}
            onChange={(e) => select(e.target.value)}
          >
            {pairs.map((p) => (
              <option key={p}>{p}</option>
            ))}
          </select>
        )}
        {!realTime && (
          <>
            <select
              aria-label="Timeframe"
              value={synthetic ? step : period}
              onChange={(e) =>
                (synthetic ? resample : interval)(+e.target.value)
              }
            >
              {(synthetic ? [1, 2, 5] : intervals).map((i) => (
                <option key={i} value={i}>
                  {i}
                  {synthetic ? "s" : "m"}
                </option>
              ))}
            </select>
            {!synthetic && <button onClick={history.refresh}>Refresh</button>}
            <small>{history.message}</small>
          </>
        )}
        {realTime && <small>Kraken WebSocket v2 · live public data only</small>}
      </div>
      {!realTime && last && (
        <p>
          {market} · {rows.length} bars · {iso(rows[0].t)} — {iso(last.t)} UTC
        </p>
      )}
    </section>
  );
  return (
    <Shell page={page} go={go}>
      {[0, 1, 2, 3, 4, 6].includes(page) && source}
      {page === 0 && (
        <>
          <section className="chartpanel">
            <h2>
              {market} · {duration}
              <small>
                {synthetic
                  ? "Synthetic · software testing only"
                  : "Kraken · historical"}
              </small>
            </h2>
            {last ? (
              <>
                <Metrics
                  items={{
                    "Last close": fmt(last.c, 4),
                    "Period change":
                      fmt((last.c / rows[0].o - 1) * 100, 4) + "%",
                    High: fmt(Math.max(...rows.map((b) => b.h)), 4),
                    Low: fmt(Math.min(...rows.map((b) => b.l)), 4),
                    Volume: fmt(rows.reduce((s, b) => s + b.v!, 0)),
                  }}
                />
                <TerminalChart key={id} data={rows} />
              </>
            ) : (
              <p>
                No prices loaded. Use Data Management to import Kraken candles
                or select the synthetic test fixture explicitly.
              </p>
            )}
          </section>
          <section>
            <h2>Research workspace</h2>
            <div className="inline">
              {[
                "Market Explorer",
                "Historical Replay",
                "Strategy Backtesting",
                "Paper Trading",
              ].map((x, i) => (
                <button key={x} onClick={() => go(i + 1)}>
                  {x} →
                </button>
              ))}
            </div>
          </section>
        </>
      )}
      {realTime && (
        <Explore key={pair} pair={pair} live={live} paper={page === 4} />
      )}
      {page === 2 && last && <Replay key={id} rows={rows} />}
      {page === 3 && last && (
        <Research key={id} rows={rows} market={market} dataset={history.key} />
      )}
      {(page === 2 || page === 3) && !last && (
        <section>
          No history available.{" "}
          <button onClick={() => go(6)}>Data Management</button>
        </section>
      )}
      {page === 5 && <Compare />}
      {page === 6 && (
        <section>
          <h2>Local datasets</h2>
          <p>
            Kraken public OHLC · up to 720 completed bars per request. Each
            successful request replaces the cached window for this pair and
            timeframe. The open bucket is excluded. Check coverage before use.
          </p>
          {!synthetic && (
            <>
              <a target="_blank" rel="noreferrer" href={endpoint(pair, period)}>
                Open Kraken source JSON ↗
              </a>
              <p>
                Where direct access is restricted, save that JSON and import it
                here. Only import unchanged data you have permission to use.
              </p>
              <label>
                Import Kraken JSON
                <input
                  type="file"
                  accept=".json"
                  onChange={async (e) => {
                    const f = e.target.files?.[0];
                    if (!f) return;
                    try {
                      if (f.size > 2e6) throw Error();
                      const data = parseHistory(
                        JSON.parse(await f.text()),
                        period,
                        pair,
                      );
                      await set("import:" + keyFor(pair, period), data);
                      mode("import");
                      history.refresh();
                      note(
                        "Imported " +
                          data.length +
                          " closed bars into a separate local dataset.",
                      );
                    } catch {
                      note(
                        "Import rejected. Check size, coverage, pair and timeframe.",
                      );
                    }
                  }}
                />
              </label>
            </>
          )}
          <div className="inline">
            <button
              disabled={!last}
              onClick={() => download("candles", rows, true)}
            >
              CSV
            </button>
            <button disabled={!last} onClick={() => download("candles", rows)}>
              JSON
            </button>
          </div>
          <p>{notice}</p>
          <p>
            Bundled synthetic BTC/USD · 286 simulated trade prints from the MIT
            QuantForge test fixture. No historical order book is inferred from
            candles.
          </p>
        </section>
      )}
      {page === 8 && <Lab />}
      {page === 9 && <Execution />}
      <footer className="attribution">
        <a href="./index.html">QuantForge demo</a> ·{" "}
        <a href="./licenses.txt">MIT &amp; third-party licenses</a> · Simulation
        only
      </footer>
    </Shell>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
