"use client";
import { useState, useEffect } from "react";
import { Frame, Plot, Ladder, clock, fmt, bars } from "./charts";
const defaults = {
  strategy: "cross",
  fast: 5,
  slow: 16,
  allocation: 50,
  fee: 26,
  slippage: 0,
  latency: 0,
};
const controls = {
  fast: "Fast window",
  slow: "Slow window",
  allocation: "Allocation %",
  fee: "Taker fee · bp",
  slippage: "Extra slip · bp",
  latency: "Latency · ms",
};
type Result = {
  raw: string;
  params: typeof defaults;
  curve: { equity_usd: string; drawdown_pct: string; timestamp_ns: number }[];
  report: {
    input_sha256: string;
    metrics: Record<string, string | null>;
    execution_summary: Record<string, number>;
    fills: {
      timestamp_ns: number;
      side: string;
      role: string;
      qty: string;
      price: string;
      fee_usd: string;
      fill_id: number;
    }[];
  };
};
type Recording = {
  frames: Frame[];
  header: { is_synthetic: boolean; source: string };
  digest: string;
};
// Reverse the engine’s unrounded adverse price adjustment for the default venue.
function slippage(r: Result) {
  const bp = r.params.slippage;
  return r.report.fills.reduce(
    (sum, f) =>
      f.role === "taker"
        ? sum +
          (Number(f.qty) * Number(f.price) * bp) /
            (10000 + (f.side === "buy" ? bp : -bp))
        : sum,
    0,
  );
}
function download(r: Result) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([r.raw], { type: "application/json" }));
  a.download = "quantforge-" + r.params.strategy + ".json";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
const name = (p: typeof defaults) =>
  p.strategy === "cross" ? "MA " + p.fast + "/" + p.slow : "Buy & hold";
export default function Page() {
  const [record, setRecord] = useState<Recording>(),
    [pos, seek] = useState(0),
    [playing, play] = useState(false),
    [seconds, interval] = useState(2);
  const [live, toggle] = useState(false),
    [book, setBook] = useState<Frame | null>(null);
  const [params, configure] = useState(defaults),
    [runs, save] = useState<Result[]>([]),
    [index, select] = useState(0),
    [error, fail] = useState(""),
    [busy, setBusy] = useState(false);
  async function run(p: typeof defaults, digest: string) {
    setBusy(true);
    fail("");
    try {
      const res = await fetch("/api/backtest", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(p),
      });
      const raw = await res.text();
      if (!res.ok) throw Error(raw.slice(0, 180));
      const result: Result = { ...JSON.parse(raw), raw, params: p };
      if (result.report.input_sha256 !== digest)
        throw Error("Recording changed. Reload to compare.");
      save((old) => [result, ...old.slice(0, 7)]);
      select(0);
    } catch (e) {
      fail(String(e));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    const controller = new AbortController();
    fetch("/api/replay", { signal: controller.signal, cache: "no-store" })
      .then((res) => {
        if (!res.ok) throw Error();
        return res.json();
      })
      .then((r: Recording) => {
        setRecord(r);
        seek(r.frames.length - 1);
        run(defaults, r.digest);
      })
      .catch(() => {
        if (!controller.signal.aborted)
          fail("Replay unavailable. Start the API and reload.");
      });
    return () => controller.abort();
  }, []);
  useEffect(() => {
    if (!live) return;
    let active = true,
      timer: number;
    async function poll() {
      const b = await fetch("/api/book", {
        cache: "no-store",
        signal: AbortSignal.timeout(3000),
      })
        .then((res) => (res.ok ? res.json() : null))
        .catch(() => null);
      if (active) {
        setBook(b);
        timer = window.setTimeout(poll, 1000);
      }
    }
    poll();
    return () => {
      active = false;
      clearTimeout(timer);
      setBook(null);
    };
  }, [live]);
  const frames = record?.frames ?? [],
    last = frames.length - 1;
  useEffect(() => {
    if (!playing) return;
    if (pos >= last) {
      play(false);
      return;
    }
    const id = setTimeout(() => seek(pos + 1), 50);
    return () => clearTimeout(id);
  }, [playing, pos, last]);
  if (!record) return <main>{error || "Loading verified recording…"}</main>;
  const frame = frames[pos],
    candles = bars(frames.slice(0, pos + 1), seconds),
    r = runs[index],
    m = r?.report.metrics;
  return (
    <main>
      <header>
        <b>◩ QuantForge</b>
        <span>Research workspace</span>
        <small>Simulation only</small>
      </header>
      <div className="title">
        <h1>BTC / USD</h1>
        <em>
          {record.header.is_synthetic
            ? "Synthetic fixture"
            : record.header.source}
        </em>
        <span>{new Date(frame.time).toISOString().slice(0, 10)} · UTC</span>
      </div>
      <div className="grid">
        <section className="market">
          <h2>
            Trade candles <small>USD · replay</small>
            <select
              aria-label="Candle interval"
              value={seconds}
              onChange={(e) => interval(+e.target.value)}
            >
              {[1, 2, 5, 10, 30, 60].map((s) => (
                <option key={s} value={s}>
                  {s}s
                </option>
              ))}
            </select>
          </h2>
          <strong>{candles.length ? "$" + fmt(candles.at(-1)?.c) : "—"}</strong>
          <Plot data={candles} />
          <div className="row">
            {candles.length ? clock(candles[0].t) : "—"}
            <span>{clock(frame.time)}</span>
          </div>
          <div className="toolbar">
            <button
              onClick={() => {
                if (pos === last) seek(0);
                play(!playing);
              }}
            >
              {playing ? "Pause" : "▶ Replay"}
            </button>
            <input
              aria-label="Replay event"
              type="range"
              value={pos}
              min="0"
              max={last}
              onChange={(e) => {
                play(false);
                seek(+e.target.value);
              }}
            />
            {pos + 1} / {frames.length}
          </div>
        </section>
        <section>
          <h2>
            Order book
            <select
              aria-label="Book source"
              value={live ? "live" : "replay"}
              onChange={(e) => toggle(e.target.value === "live")}
            >
              <option value="replay">Replay</option>
              <option value="live">Kraken live</option>
            </select>
          </h2>
          <Ladder book={live ? book : frame} />
          {live && book && <small>Kraken · {clock(book.time)} UTC</small>}
        </section>
      </div>
      <section>
        <h2>
          Backtest <small>Full recording · simulated</small>
        </h2>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            run(params, record.digest);
          }}
        >
          <label>
            Strategy
            <select
              value={params.strategy}
              onChange={(e) =>
                configure({ ...params, strategy: e.target.value })
              }
            >
              <option value="cross">MA crossover</option>
              <option value="hold">Buy & hold</option>
            </select>
          </label>
          {(Object.keys(controls) as Array<keyof typeof controls>).map((k) => (
            <label key={k}>
              {controls[k]}
              <input
                type="number"
                required
                disabled={
                  params.strategy === "hold" && ["fast", "slow"].includes(k)
                }
                min={["fast", "slow", "allocation"].includes(k) ? 1 : 0}
                max={
                  k === "allocation"
                    ? 100
                    : k === "latency"
                      ? 60000
                      : ["fast", "slow"].includes(k)
                        ? 10000
                        : 500
                }
                value={params[k]}
                onChange={(e) => configure({ ...params, [k]: +e.target.value })}
              />
            </label>
          ))}
          <button className="primary" disabled={busy}>
            {busy ? "Running…" : "Run backtest"}
          </button>
        </form>
        {error && <p role="alert">{error}</p>}
      </section>
      {r && (
        <>
          <section>
            <h2>
              Run comparison <small>Latest eight · select to inspect</small>
              <button onClick={() => download(r)}>↓ Export JSON</button>
            </h2>
            <table>
              <thead>
                <tr>
                  {[
                    "Strategy",
                    "Size",
                    "Fee / slip bp",
                    "Latency",
                    "Fills",
                    "Net P&L USD",
                    "Max DD",
                    "",
                  ].map((h) => (
                    <th key={h}>{h}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {runs.map(({ params: p, report: a }, i) => (
                  <tr key={i} className={index === i ? "active" : ""}>
                    <td>{name(p)}</td>
                    <td>{p.allocation}%</td>
                    <td>
                      {p.fee} / {p.slippage}
                    </td>
                    <td>{p.latency} ms</td>
                    <td>{a.fills.length}</td>
                    <td
                      className={
                        Number(a.metrics.net_pnl_usd) < 0 ? "sell" : "buy"
                      }
                    >
                      {fmt(a.metrics.net_pnl_usd)}
                    </td>
                    <td>{fmt(a.metrics.max_drawdown_pct, 3)}%</td>
                    <td>
                      <button
                        onClick={() => {
                          select(i);
                          configure(p);
                        }}
                      >
                        {i === index ? "Selected" : "Inspect"}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
          <div className="pair">
            {[false, true].map((d) => (
              <section key={String(d)}>
                <h2>
                  {d ? "Drawdown · %" : "Portfolio equity · USD"}
                  <small>{name(r.params)}</small>
                </h2>
                <Plot
                  down={d}
                  data={r.curve.map((v) =>
                    d ? -Number(v.drawdown_pct) : Number(v.equity_usd),
                  )}
                />
                <div className="row">
                  Event 1<span>{r.curve.length}</span>
                </div>
              </section>
            ))}
          </div>
          <div className="pair">
            <section>
              <h2>Risk</h2>
              {Object.entries({
                max_drawdown_abs_usd: "Peak loss · USD",
                max_gross_exposure_pct: "Max exposure · %",
                sharpe_ratio: "Sharpe",
                sortino_ratio: "Sortino",
              }).map(([k, label]) => (
                <div key={k} className="row">
                  {label}
                  <strong>{fmt(m[k])}</strong>
                </div>
              ))}
            </section>
            <section>
              <h2>Execution · USD</h2>
              {[
                ["Realized gross", m.gross_realized_pnl_usd],
                ["Unrealized", m.unrealized_pnl_usd],
                ["Fees paid", m.total_fees_paid_usd],
                ["Embedded extra slippage", String(slippage(r))],
                ["Net P&L", m.net_pnl_usd],
              ].map(([label, v]) => (
                <div key={label} className="row">
                  {label}
                  <strong>{fmt(v)}</strong>
                </div>
              ))}
              <small>Spread and slippage are included in fill prices.</small>
            </section>
          </div>
          <section>
            <h2>
              Simulated fills <small>{r.report.fills.length} trades</small>
            </h2>
            <table>
              <thead>
                <tr>
                  {["UTC", "Side", "BTC", "Price USD", "Fee USD"].map((h) => (
                    <th key={h}>{h}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {r.report.fills.map((f) => (
                  <tr key={f.fill_id}>
                    <td>{clock(f.timestamp_ns / 1e6)}</td>
                    <td className={f.side}>{f.side}</td>
                    <td>{f.qty}</td>
                    <td>{fmt(f.price)}</td>
                    <td>{fmt(f.fee_usd, 4)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
        </>
      )}
    </main>
  );
}
