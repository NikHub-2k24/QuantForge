import { useEffect, useState } from "react";
import { usePref } from "./shell";
import { TerminalChart } from "./terminal-chart";
import { Watch, Coin } from "./watch";
import { fmt } from "./charts";
import type { Candle } from "./bars";
export type Data = {
  id: string;
  venue: string;
  pair: string;
  frame: string;
  start: string;
  end: string;
  source: string;
  size: number;
  missing: number;
  count: number;
  last: number;
};
type Metrics = {
  pct: number;
  fees: number;
  trades: number;
  drawdown: number;
  equity: number;
};
export type Run = {
  chart: (Candle & { equity: number })[];
  count: number;
  stride: number;
  seconds: number;
  peakMiB?: number;
  cross: Metrics;
  hold: Metrics;
};
const intervals = [1, 5, 15, 30, 60, 240, 1440];
const frames = ["1m", "5m", "15m", "30m", "1h", "4h", "1d"];
const unique = (items: string[]) => Array.from(new Set(items));
export function Research({
  page,
  go,
}: {
  page: number;
  go: (n: number) => void;
}) {
  const [items, set] = useState<Data[]>([]),
    [id, pick] = usePref("dataset", ""),
    [progress, status] = useState("Checking local archives…");
  useEffect(() => {
    const c = new AbortController();
    async function refresh() {
      try {
        const r = await fetch("/api/history", {
          signal: c.signal,
          cache: "no-store",
        });
        if (!r.ok) throw Error();
        const d = await r.json();
        set(d.datasets);
        status(d.progress || "No downloads active");
      } catch {
        if (!c.signal.aborted)
          status("Catalog unavailable. Check the storage worker.");
      }
    }
    refresh();
    const timer = setInterval(refresh, 30000);
    return () => {
      clearInterval(timer);
      c.abort();
    };
  }, []);
  const d = items.find((x) => x.id === id) ?? items[0];
  if (!d)
    return (
      <section>
        <h2>Candle backtest</h2>
        {progress} · No candle dataset loaded.
      </section>
    );
  return (
    <>
      <div className="title">
        <em className="real">Historical</em>
        <select
          aria-label="Exchange"
          value={d.venue}
          onChange={(e) =>
            pick(items.find((x) => x.venue === e.target.value)!.id)
          }
        >
          {unique(items.map((x) => x.venue)).map((v) => (
            <option key={v}>{v}</option>
          ))}
        </select>
        <select
          aria-label="Pair"
          value={d.pair}
          onChange={(e) =>
            pick(
              items.find(
                (x) => x.venue === d.venue && x.pair === e.target.value,
              )!.id,
            )
          }
        >
          {unique(
            items.filter((x) => x.venue === d.venue).map((x) => x.pair),
          ).map((v) => (
            <option key={v}>{v}</option>
          ))}
        </select>
        <select
          aria-label="Candle dataset"
          value={d.id}
          onChange={(e) => pick(e.target.value)}
        >
          {items
            .filter((x) => x.venue === d.venue && x.pair === d.pair)
            .map((x) => (
              <option key={x.id} value={x.id}>
                {x.frame} · {x.start} — {x.end}
              </option>
            ))}
        </select>
        <small>{d.source} · UTC</small>
        {page === 0 && (
          <button
            style={{ marginLeft: "auto" }}
            className="primary"
            onClick={() => go(3)}
          >
            Configure backtest →
          </button>
        )}
      </div>
      <Study key={d.id + d.count} d={d} page={page} items={items} pick={pick} />
    </>
  );
}
const labels = {
  capital: "Initial capital",
  fast: "Fast MA",
  slow: "Slow MA",
  fee: "Fee · bp",
  slip: "Slip · bp",
};
function Study({
  d,
  page,
  items,
  pick,
}: {
  d: Data;
  page: number;
  items: Data[];
  pick: (id: string) => void;
}) {
  const [p, set] = usePref("study." + d.id, {
    start: d.start,
    end: d.end,
    capital: 10000,
    fee: 10,
    slip: 2,
    fast: 10,
    slow: 30,
    frame: d.frame === "1m" ? "4h" : d.frame,
  });
  const [result, show] = useState<Run>(),
    [error, fail] = useState(""),
    [pos, seek] = useState(0),
    [playing, play] = useState(false);
  const quote = d.pair.split("/")[1];
  useEffect(() => {
    const c = new AbortController();
    show(undefined);
    fail("");
    play(false);
    const timer = setTimeout(async () => {
      try {
        const r = await fetch("/api/history", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ ...p, id: d.id }),
          signal: c.signal,
        });
        if (!r.ok) throw Error(await r.text());
        const value = await r.json();
        if (value.error) throw Error(value.error);
        if (!c.signal.aborted) {
          show(value);
          seek(value.chart.length);
        }
      } catch (e) {
        if (!c.signal.aborted) fail(String(e));
      }
    }, 250);
    return () => {
      clearTimeout(timer);
      c.abort();
    };
  }, [p, d.id]);
  useEffect(() => {
    if (!playing || !result) return;
    if (pos >= result.chart.length) {
      play(false);
      return;
    }
    const timer = setTimeout(() => seek(pos + 1), 100);
    return () => clearTimeout(timer);
  }, [playing, pos, result]);
  const chart = result?.chart.slice(0, pos) ?? [];
  const last = chart.at(-1),
    change = last ? 100 * (last.c / chart[0].o - 1) : 0;
  const available = frames.filter(
    (_, i) => intervals[i] % intervals[frames.indexOf(d.frame)] === 0,
  );
  return (
    <>
      {page === 3 && (
        <section>
          <h2>Simulation parameters</h2>{" "}
          <form onSubmit={(e) => e.preventDefault()}>
            {(["start", "end"] as const).map((k) => (
              <label key={k}>
                {k === "start" ? "Start UTC" : "End UTC"}
                <input
                  type="date"
                  min={d.start}
                  max={d.end}
                  value={p[k]}
                  onChange={(e) => set({ ...p, [k]: e.target.value })}
                />
              </label>
            ))}
            <label>
              Timeframe
              <select
                value={p.frame}
                onChange={(e) => set({ ...p, frame: e.target.value })}
              >
                {frames
                  .filter(
                    (_, i) =>
                      intervals[i] % intervals[frames.indexOf(d.frame)] === 0,
                  )
                  .map((f) => (
                    <option key={f}>{f}</option>
                  ))}
              </select>
            </label>
            {(Object.keys(labels) as (keyof typeof labels)[]).map((k) => (
              <label key={k}>
                {labels[k]}
                <input
                  type="number"
                  value={p[k]}
                  onChange={(e) => set({ ...p, [k]: Number(e.target.value) })}
                />
              </label>
            ))}
          </form>
        </section>
      )}
      <div className="overview">
        <section className="chartpanel">
          <div className="inline symbol">
            <Coin pair={d.pair} />
            <h2>{d.pair}</h2>
            <strong>{fmt(last?.c)}</strong>
            {last && (
              <span className={change >= 0 ? "buy" : "sell"}>
                {change > 0 ? "+" : ""}
                {fmt(change)}%
              </span>
            )}
            <small>Since {p.start}</small>
          </div>
          {last && (
            <div className="ticker stats">
              <span>
                High <strong>{fmt(Math.max(...chart.map((x) => x.h)))}</strong>
              </span>
              <span>
                Low <strong>{fmt(Math.min(...chart.map((x) => x.l)))}</strong>
              </span>
              <span>
                Volume{" "}
                <strong>
                  {fmt(
                    chart.reduce((a, b) => a + (b.v ?? 0), 0),
                    1,
                  )}{" "}
                  {d.pair.split("/")[0]}
                </strong>
              </span>
            </div>
          )}
          {result ? (
            <>
              <TerminalChart data={chart}>
                {available.map((f) => (
                  <button
                    key={f}
                    aria-pressed={p.frame === f}
                    onClick={() => set({ ...p, frame: f })}
                  >
                    {f}
                  </button>
                ))}
              </TerminalChart>
              <div className="toolbar">
                <button
                  onClick={() => {
                    if (pos === result.chart.length) seek(1);
                    play(!playing);
                  }}
                >
                  {playing ? "Pause" : "Replay chart"}
                </button>
                <input
                  aria-label="Chart replay"
                  type="range"
                  min={1}
                  max={result.chart.length}
                  value={pos}
                  onChange={(e) => {
                    play(false);
                    seek(+e.target.value);
                  }}
                />
                <small>
                  {fmt(result.count, 0)} bars · {result.stride} per displayed
                  candle · Last close {fmt(chart.at(-1)?.c)} {quote}
                </small>
              </div>
            </>
          ) : (
            <p>{error || "Reading verified partitions…"}</p>
          )}
        </section>
        <Watch d={d} items={items} pick={pick} result={result} />
      </div>
      <section>
        <h2>
          Strategy performance · Full period · {quote}
          <small>
            {result &&
              [
                fmt(result.seconds, 3) + " s",
                result.peakMiB && fmt(result.peakMiB, 1) + " MiB peak",
              ]
                .filter(Boolean)
                .join(" · ")}
          </small>
        </h2>
        {result && (
          <table>
            <thead>
              <tr>
                {[
                  "Strategy",
                  "Equity",
                  "Return",
                  "Fees",
                  "Max drawdown",
                  "Fills",
                ].map((h) => (
                  <th key={h}>{h}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {(
                [
                  ["MA crossover", result.cross],
                  ["Buy & hold", result.hold],
                ] as const
              ).map(([name, m]) => (
                <tr key={name}>
                  <td>{name}</td>
                  <td>{fmt(m.equity)}</td>
                  <td className={m.pct >= 0 ? "buy" : "sell"}>{fmt(m.pct)}%</td>
                  <td>{fmt(m.fees)}</td>
                  <td>{fmt(m.drawdown)}%</td>
                  <td>{m.trades}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <p>
          Long only · Full allocation · Signals at close, fills at next open.
          Hold enters at the second open. Positions marked at close. No depth,
          latency or liquidity constraints.
        </p>
        {result && result.count <= p.slow && (
          <em>Too few bars for a crossover fill</em>
        )}
      </section>
    </>
  );
}
