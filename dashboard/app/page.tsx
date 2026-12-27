"use client";
import dynamic from "next/dynamic";
const Lab = dynamic(() => import("./lab"), {
  ssr: false,
  loading: () => <section>Opening Strategy Lab…</section>,
});
import { Windowed } from "./windowed";
import { Storage } from "./data";
import { useState, useEffect, memo } from "react";
import { Frame, Plot, Ladder, clock, fmt, bars } from "./charts";
import { Research } from "./research";
import { Paper, SaveSession } from "./paper";
const defaults = {
  capital: 100000,
  strategy: "cross",
  fast: 5,
  slow: 16,
  allocation: 50,
  fee: 26,
  slippage: 0,
  latency: 0,
};
const controls = {
  capital: "Initial USD",
  fast: "Fast window",
  slow: "Slow window",
  allocation: "Allocation %",
  fee: "Taker fee · bp",
  slippage: "Extra slip · bp",
  latency: "Latency · ms",
};
type Result = {
  raw: Blob;
  window: { start: number; end: number };
  marks: number;
  fractions?: number[];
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
  a.href = URL.createObjectURL(r.raw);
  a.download = "quantforge-" + r.params.strategy + ".json";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
const name = (p: typeof defaults) =>
  p.strategy === "cross" ? "MA " + p.fast + "/" + p.slow : "Buy & hold";
type Dataset = {
  symbol: string;
  digest: string;
  first: number;
  last: number;
  count: number;
  synthetic: boolean;
  source: string;
};
type Trade = { time: number; trade: string; qty?: string; side?: string };
type Timeline = {
  start: number;
  times: number[];
  trades: (Trade & { index: number })[];
  digest: string;
};
type Feed = { status: string; book?: Frame; trades: Trade[]; retries?: number };
const utc = (t: number) => new Date(t).toISOString().slice(0, 23);
const stamp = (t: number) => utc(t).replace("T", " ");
function duration(ms: number) {
  const s = Math.floor(ms / 1000);
  return [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60]
    .map((n) => String(n).padStart(2, "0"))
    .join(":");
}
async function get<T>(path: string, signal: AbortSignal): Promise<T> {
  const res = await fetch("/api/" + path, { cache: "no-store", signal });
  if (!res.ok) throw Error((await res.text()).slice(0, 150));
  return res.json();
}
import { TerminalChart, type Mark } from "./terminal-chart";
import { Compare, Save } from "./experiments";
import { Shell, usePref } from "./shell";
export default function Page() {
  const [explore, source] = useState(false),
    [page, go] = useState(0),
    [sim, choose] = usePref("simulation", 3),
    [fixture, test] = useState(false),
    [pair, pick] = useState("BTC/USD"),
    [id, setId] = useState("");
  const mode =
    page === 1
      ? explore
        ? 3
        : 1
      : page === 4
        ? 4
        : page === 2
          ? fixture
            ? 2
            : 0
          : page === 3
            ? sim
            : 3;
  const [catalog, setCatalog] = useState<{
      datasets: Dataset[];
      pairs: string[];
    }>(),
    [error, fail] = useState("");
  useEffect(() => {
    const c = new AbortController();
    get<{ datasets: Dataset[]; pairs: string[] }>("datasets", c.signal)
      .then((data) => {
        setCatalog(data);
        const first = data.datasets.find((d) => !d.synthetic);
        if (first && !data.pairs.includes(pair)) pick(first.symbol);
      })
      .catch(() => {
        if (!c.signal.aborted)
          fail("Dataset catalog unavailable. Check the API and reload.");
      });
    return () => c.abort();
  }, [page]);
  const options =
    catalog?.datasets.filter(
      (d) => d.symbol === pair && d.synthetic === (mode === 2),
    ) ?? [];
  const selected = options.find((d) => d.digest === id) ?? options[0];
  return (
    <Shell page={page} go={go}>
      {page === 1 && (
        <div className="tabs">
          <button aria-pressed={!explore} onClick={() => source(false)}>
            Live Kraken
          </button>
          <button aria-pressed={explore} onClick={() => source(true)}>
            Historical markets
          </button>
        </div>
      )}
      {page === 3 && (
        <div className="tabs">
          {["Candles", "Order book"].map((label, i) => (
            <button
              key={label}
              aria-pressed={mode === (i ? 0 : 3)}
              onClick={() => choose(i ? 0 : 3)}
            >
              {label}
            </button>
          ))}
        </div>
      )}
      {page === 2 && (
        <div className="tabs">
          <button aria-pressed={!fixture} onClick={() => test(false)}>
            Recorded Kraken
          </button>
          <button
            aria-pressed={fixture}
            onClick={() => {
              test(true);
              pick("BTC/USD");
            }}
          >
            Synthetic Test Data
          </button>
        </div>
      )}
      {page === 8 ? (
        <Lab />
      ) : page === 6 ? (
        <Storage />
      ) : page === 5 ? (
        <Compare />
      ) : mode === 3 ? (
        <Research page={page} go={go} />
      ) : !catalog ? (
        <p>{error || "Checking dataset availability…"}</p>
      ) : (
        <>
          <div className="title">
            <select
              aria-label="Market"
              value={pair}
              onChange={(e) => {
                pick(e.target.value);
                setId("");
              }}
            >
              {catalog.pairs.map((p) => (
                <option key={p} disabled={mode === 2 && p !== "BTC/USD"}>
                  {p}
                </option>
              ))}
            </select>
            {mode !== 1 && mode !== 4 && (
              <>
                <em className={mode === 0 ? "real" : ""}>
                  {mode === 0 ? "Kraken · order book" : "Synthetic fixture"}
                </em>
                <span>{options.length} available</span>
                {selected && (
                  <select
                    aria-label="Dataset"
                    value={selected.digest}
                    onChange={(e) => setId(e.target.value)}
                  >
                    {options.map((d) => (
                      <option key={d.digest} value={d.digest}>
                        {stamp(d.first).slice(0, 19)} UTC ·{" "}
                        {d.count.toLocaleString("en-US")} events ·{" "}
                        {d.digest.slice(0, 8)}
                      </option>
                    ))}
                  </select>
                )}
              </>
            )}
          </div>
          {mode === 1 || mode === 4 ? (
            <Live key={mode + pair} paper={mode === 4} pair={pair} />
          ) : selected ? (
            <>
              <small>
                Order book backtest · Recorded depth, limited liquidity and
                simulated latency. No exchange queue guarantees.
              </small>
              <History key={selected.digest} dataset={selected} />
            </>
          ) : (
            <section>
              <h2>No verified recording for {pair}</h2>Choose another market or
              Market Explorer. Select Synthetic Test Data for fixtures.
            </section>
          )}
        </>
      )}
    </Shell>
  );
}

function History({ dataset: d }: { dataset: Dataset }) {
  const [range, apply] = usePref("range." + d.digest, [d.first, d.last]),
    [warning, warn] = useState("");
  const query = new URLSearchParams({
    dataset: d.digest,
    from: String(range[0]),
    to: String(range[1]),
  }).toString();
  return (
    <>
      <section key={range.join()} className="range">
        <div className="row">
          <span>
            Recorded {stamp(d.first)} — {stamp(d.last)} UTC
          </span>
          <span>Duration {duration(d.last - d.first)}</span>
        </div>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const form = new FormData(e.currentTarget);
            const a = Date.parse(form.get("from") + "Z"),
              b = Date.parse(form.get("to") + "Z");
            if (!Number.isFinite(a + b) || a > b || a < d.first || b > d.last) {
              warn("Choose an ordered range within the recording.");
              return;
            }
            warn("");
            apply([a, b]);
          }}
        >
          {["from", "to"].map((key, i) => (
            <label key={key}>
              {i ? "End" : "Start"} · UTC
              <input
                type="datetime-local"
                name={key}
                step="0.001"
                required
                defaultValue={utc(range[i])}
              />
            </label>
          ))}
          <button className="primary">Apply range</button>
          <button
            type="reset"
            onClick={() => {
              warn("");
              apply([d.first, d.last]);
            }}
          >
            Full recording
          </button>
        </form>
        {warning && <p role="alert">{warning}</p>}
      </section>
      <Playback key={query} query={query} dataset={d} />
    </>
  );
}
function Playback({ query, dataset }: { query: string; dataset: Dataset }) {
  const [data, load] = useState<Timeline>(),
    [error, fail] = useState(""),
    [pos, seek] = useState(0),
    [playing, play] = useState(false),
    [speed, rate] = useState(10);
  const [marks, setMarks] = useState<Mark[]>([]),
    [overlay, show] = useState(false);
  const [depth, setDepth] = useState<{ pos: number; frame: Frame }>();
  const [depthError, depthFail] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    get<Timeline>("timeline?" + query, c.signal)
      .then((r) => {
        if (r.digest !== dataset.digest)
          throw Error("Dataset changed. Reload.");
        seek(r.times.length - 1);
        load(r);
      })
      .catch((e) => {
        if (!c.signal.aborted) fail(String(e));
      });
    return () => c.abort();
  }, [query, dataset]);
  const last = (data?.times.length ?? 0) - 1;
  useEffect(() => {
    if (!data) return;
    const c = new AbortController();
    get<Frame>(
      "depth?dataset=" + dataset.digest + "&index=" + (data.start + pos),
      c.signal,
    )
      .then((frame) => {
        if (!c.signal.aborted) {
          setDepth({ frame, pos });
          depthFail(false);
        }
      })
      .catch(() => {
        if (!c.signal.aborted) {
          play(false);
          depthFail(true);
        }
      });
    return () => c.abort();
  }, [data, pos, dataset]);
  useEffect(() => {
    if (!playing || !data || depth?.pos !== pos) return;
    if (pos >= last) {
      play(false);
      return;
    }
    const delay = Math.max(
      100,
      (data.times[pos + 1] - data.times[pos]) / speed,
    );
    const id = setTimeout(() => {
      let next = pos + 1;
      while (
        next < last &&
        data.times[next + 1] <= data.times[pos] + speed * delay
      )
        next++;
      seek(next);
    }, delay);
    return () => clearTimeout(id);
  }, [playing, data, depth, pos, last, speed]);
  if (!data) return <p>{error || "Loading verified timeline…"}</p>;
  const visible = data.trades.filter((t) => t.index <= pos);
  return (
    <>
      <div className="row">
        Selected {stamp(data.times[0])} — {stamp(data.times[last])} UTC{" "}
        <span>{data.times.length.toLocaleString("en-US")} events</span>
      </div>
      <Market
        pair={dataset.symbol}
        trades={visible}
        marks={overlay ? marks.filter((m) => m.t <= data.times[pos]) : []}
        book={depth?.pos === pos ? depth.frame : null}
        time={data.times[pos]}
        live={false}
      >
        <div className="toolbar">
          <button
            onClick={() => {
              if (pos === last) seek(0);
              play(!playing);
            }}
          >
            {playing ? "Pause" : "▶ Replay"}
          </button>
          <select
            aria-label="Replay speed"
            value={speed}
            onChange={(e) => rate(+e.target.value)}
          >
            {[1, 5, 10, 30, 60].map((n) => (
              <option key={n} value={n}>
                {n}×
              </option>
            ))}
          </select>
          <input
            aria-label="Replay event"
            type="range"
            min={0}
            max={last}
            value={pos}
            onChange={(e) => {
              play(false);
              seek(+e.target.value);
            }}
          />
          <button aria-pressed={overlay} onClick={() => show(!overlay)}>
            Fills
          </button>
          <span>
            {pos + 1} / {last + 1}
          </span>
        </div>
        <div className="inline">
          <button
            disabled={!pos}
            onClick={() => {
              play(false);
              seek(pos - 1);
            }}
          >
            ← Step
          </button>
          <button
            disabled={pos === last}
            onClick={() => {
              play(false);
              seek(pos + 1);
            }}
          >
            Step →
          </button>
          <input
            type="datetime-local"
            aria-label="Jump to UTC"
            step=".001"
            min={utc(data.times[0])}
            max={utc(data.times[last])}
            onChange={(e) => {
              const t = Date.parse(e.target.value + "Z");
              if (t >= data.times[0] && t <= data.times[last]) {
                play(false);
                seek(data.times.findLastIndex((v) => v <= t));
              }
            }}
          />
          <small>
            {duration(data.times[last] - data.times[pos])} remaining
          </small>
        </div>
        {depthError && <p>Depth unavailable. Reload the recording.</p>}
      </Market>
      <Results
        onMarks={setMarks}
        query={query}
        dataset={dataset}
        start={data.start}
        count={data.times.length}
      />
    </>
  );
}

function Live({ pair, paper }: { pair: string; paper: boolean }) {
  const [amount, input] = useState("0.001");
  const [feed, update] = useState<Feed>({ status: "Connecting", trades: [] });
  useEffect(() => {
    const source = new EventSource(
      "/api/live?symbol=" + encodeURIComponent(pair),
    );
    let timer: number;
    const offline = () => update({ status: "Reconnecting", trades: [] });
    source.onmessage = (e) => {
      update(JSON.parse(e.data));
      clearTimeout(timer);
      timer = window.setTimeout(offline, 5000);
    };
    source.onerror = offline;
    return () => {
      source.close();
      clearTimeout(timer);
    };
  }, [pair]);
  return (
    <>
      <div className="row">
        <strong
          role="status"
          className={feed.status === "Connected" ? "buy" : "sell"}
        >
          ● Kraken WebSocket · {feed.status}
        </strong>
        <span>
          {feed.retries ?? 0} recovery attempts · {feed.trades.length} recent
          trades
        </span>
      </div>
      {paper ? (
        <Paper
          amount={amount}
          input={input}
          pair={pair}
          book={feed.status === "Connected" ? feed.book : undefined}
        />
      ) : (
        <SaveSession pair={pair} />
      )}
      <Market
        size={paper ? input : undefined}
        live
        pair={pair}
        trades={feed.trades}
        book={feed.book}
        time={feed.book?.time}
      />
      <small>
        Public Spot v2 · latest 500 trades since synchronization. Select
        Historical Replay for reproducible simulations.
      </small>
    </>
  );
}
function Market({
  size,
  pair,
  trades,
  book,
  time,
  live,
  children,
  marks,
}: {
  marks?: Mark[];
  size?: (s: string) => void;
  pair: string;
  trades: Trade[];
  book?: Frame | null;
  time?: number;
  live: boolean;
  children?: React.ReactNode;
}) {
  const [seconds, interval] = useState(live ? 5 : 30);
  const candles = bars(trades, seconds);
  return (
    <div className="grid">
      <section className="market">
        <h2>
          Trade candles <small>USD · {live ? "live" : "replay"} · UTC</small>
          <select
            aria-label="Candle interval"
            value={seconds}
            onChange={(e) => interval(+e.target.value)}
          >
            {[1, 2, 5, 10, 30, 60, 300].map((s) => (
              <option key={s} value={s}>
                {s}s
              </option>
            ))}
          </select>
        </h2>
        {trades.length > 600 && (
          <small>
            Overview groups up to 600 display bars across the selected range.
          </small>
        )}
        <strong>{candles.length ? "$" + fmt(candles.at(-1)?.c) : "—"}</strong>
        <TerminalChart data={candles} marks={marks} />
        <div className="row">
          {candles.length ? clock(candles[0].t) : "No prints yet"}
          <span>{time ? stamp(time) : "Awaiting market data"}</span>
        </div>
        {children}
      </section>
      <section>
        <h2>
          Order book <small>{pair}</small>
        </h2>
        <Ladder size={size} book={book} asset={pair.split("/")[0]} />
        {book && (
          <small>
            Visible bids / asks ·{" "}
            {fmt(
              book.bids.reduce((v, l) => v + Number(l.qty), 0),
              4,
            )}{" "}
            /{" "}
            {fmt(
              book.asks.reduce((v, l) => v + Number(l.qty), 0),
              4,
            )}{" "}
            {pair.split("/")[0]}
          </small>
        )}
        <h2 style={{ marginTop: 18 }}>Recent trades</h2>
        {trades
          .slice(-5)
          .reverse()
          .map((t, i) => (
            <div className="row" key={i}>
              <small>{clock(t.time)}</small>
              <span className={t.side}>{fmt(t.trade)}</span>
              {fmt(t.qty, 5)}
            </div>
          ))}
      </section>
    </div>
  );
}

const Results = memo(function Results({
  onMarks,
  query,
  dataset,
  start,
  count,
}: {
  query: string;
  dataset: Dataset;
  start: number;
  count: number;
  onMarks: (m: Mark[]) => void;
}) {
  const asset = dataset.symbol.split("/")[0];
  const initial = {
    ...defaults,
    allocation: asset === "BTC" ? 50 : asset === "ETH" ? 2 : 0.1,
  };
  const [params, configure] = usePref("book." + dataset.symbol, initial),
    [runs, save] = useState<Result[]>([]),
    [index, select] = useState(0),
    [error, fail] = useState(""),
    [busy, setBusy] = useState(false);
  async function run(p: typeof defaults, signal?: AbortSignal) {
    setBusy(true);
    fail("");
    try {
      const res = await fetch("/api/backtest?" + query, {
        signal,
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(p),
      });
      const raw = await res.text();
      if (!res.ok) throw Error(raw.slice(0, 180));
      const result: Result = {
        ...JSON.parse(raw),
        raw: new Blob([raw], { type: "application/json" }),
        params: p,
      };
      if (
        result.report.input_sha256 !== dataset.digest ||
        result.window.start !== start ||
        result.window.end !== start + count
      )
        throw Error("Recording changed. Reload to compare.");
      result.marks = result.curve.length;
      // Keep both extremes per bucket for plotting and preserve the full response for export.
      if (result.marks > 2400) {
        const stride = Math.ceil(result.marks / 1200);
        const points = new Set([0, result.marks - 1]);
        for (let i = 0; i < result.marks; i += stride) {
          let lo = i,
            hi = i,
            dd = i;
          for (let j = i + 1; j < Math.min(result.marks, i + stride); j++) {
            if (+result.curve[j].equity_usd < +result.curve[lo].equity_usd)
              lo = j;
            if (+result.curve[j].equity_usd > +result.curve[hi].equity_usd)
              hi = j;
            if (+result.curve[j].drawdown_pct > +result.curve[dd].drawdown_pct)
              dd = j;
          }
          points.add(lo);
          points.add(hi);
          points.add(dd);
        }
        const indices = Array.from(points).sort((a, b) => a - b);
        result.fractions = indices.map((i) => i / (result.marks - 1));
        result.curve = indices.map((i) => result.curve[i]);
      }
      save((old) => [result, ...old.slice(0, 7)]);
      select(0);
    } catch (e) {
      if (!signal?.aborted) fail(String(e));
    } finally {
      if (!signal?.aborted) setBusy(false);
    }
  }

  useEffect(() => {
    const c = new AbortController();
    let saved = params;
    try {
      const raw = localStorage.getItem("qf.book." + dataset.symbol);
      if (raw) saved = JSON.parse(raw);
    } catch {
      fail("Cannot restore settings from this browser.");
    }
    run(saved, c.signal);
    return () => c.abort();
  }, [query]);
  const r = runs[index],
    m = r?.report.metrics;
  useEffect(() => {
    if (r)
      onMarks(
        r.report.fills.slice(-300).map((f) => ({
          buy: f.side === "buy",
          price: +f.price,
          t: Math.floor(f.timestamp_ns / 1000000),
        })),
      );
  }, [r, onMarks]);
  return (
    <>
      <section>
        <h2>
          Backtest{" "}
          <small>Selected range · simulated · 5 {asset} position limit</small>
        </h2>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            run(params);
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
                min={
                  k === "allocation"
                    ? 0.01
                    : ["fast", "slow"].includes(k)
                      ? 1
                      : 0
                }
                step={k === "allocation" ? 0.01 : 1}
                max={
                  k === "capital"
                    ? 1000000000
                    : k === "allocation"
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
          <section>
            <h2>
              Book experiment · {r.report.execution_summary.orders_submitted}{" "}
              orders · {r.report.fills.length} fills
            </h2>
            <Save
              run={{
                name: "",
                market: dataset.symbol,
                dataset: dataset.digest,
                period: query
                  .split("&")
                  .slice(1)
                  .map((x) => stamp(+x.split("=")[1]))
                  .join(" – "),
                strategy: name(r.params),
                capital: r.params.capital,
                parameters:
                  r.params.allocation +
                  "% · fee/slip " +
                  r.params.fee +
                  "/" +
                  r.params.slippage +
                  " bp · " +
                  r.params.latency +
                  " ms",
                profit: Number(m.net_pnl_usd),
                returnPct: (100 * Number(m.net_pnl_usd)) / r.params.capital,
                drawdown: Number(m.max_drawdown_pct),
                fees: Number(m.total_fees_paid_usd),
                slip: slippage(r),
                orders: r.report.execution_summary.orders_submitted,
                fills: r.report.fills.length,
                sharpe: m.sharpe_ratio == null ? null : Number(m.sharpe_ratio),
                sortino:
                  m.sortino_ratio == null ? null : Number(m.sortino_ratio),
                benchmark: "Cash",
                excess: (100 * Number(m.net_pnl_usd)) / r.params.capital,
                curve: r.curve.map((x, i) => [
                  (x.timestamp_ns - r.curve[0].timestamp_ns) /
                    (r.curve.at(-1)!.timestamp_ns - r.curve[0].timestamp_ns ||
                      1),
                  (100 * Number(x.equity_usd)) / r.params.capital,
                  -Number(x.drawdown_pct),
                ]),
              }}
            />
          </section>
          <div className="pair">
            {[false, true].map((d) => (
              <section key={String(d)}>
                <h2>
                  {d ? "Drawdown · %" : "Portfolio equity · USD"}
                  <small>{name(r.params)}</small>
                </h2>
                <Plot
                  fractions={r.fractions}
                  down={d}
                  data={r.curve.map((v) =>
                    d ? -Number(v.drawdown_pct) : Number(v.equity_usd),
                  )}
                />
                <div className="row">
                  Mark 1<span>{r.marks}</span>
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
              <small>
                {r.report.execution_summary.risk_rejected_orders} orders blocked
                by risk checks. Spread and slippage are included in fill prices.
              </small>
            </section>
          </div>
          <section>
            <h2>
              Simulated fills <small>{r.report.fills.length} trades</small>
            </h2>
            <Windowed
              headers={["UTC", "Side", asset, "Price USD", "Fee USD"]}
              rows={r.report.fills}
              render={(f) => (
                <tr key={f.fill_id}>
                  <td>{clock(f.timestamp_ns / 1e6)}</td>
                  <td className={f.side}>{f.side}</td>
                  <td>{f.qty}</td>
                  <td>{fmt(f.price)}</td>
                  <td>{fmt(f.fee_usd, 4)}</td>
                </tr>
              )}
            />
          </section>
        </>
      )}
    </>
  );
});
