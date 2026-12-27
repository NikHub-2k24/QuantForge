import {
  Play,
  Square,
  ShieldCheck,
  SlidersHorizontal,
  ChartCandlestick,
} from "lucide-react";
import { useEffect, useState, useRef } from "react";
import { Save, type Experiment } from "./experiments";
import { Windowed } from "./windowed";
import { fmt, Plot } from "./charts";
import { TerminalChart } from "./terminal-chart";
import { historyRequest } from "./worker";
import type { Config } from "./lab";
import type { Data } from "./research";
import type { Candle } from "./bars";

type Book = {
  digest: string;
  symbol: string;
  first: number;
  last: number;
  count: number;
  synthetic: boolean;
};
type Input = { name: string; config: Config; source: string };
type Fill = {
  t: number;
  price: string | number;
  qty: string | number;
  fee: string | number;
  buy: boolean;
};
export type LabResult = {
  input: Input;
  sourceHash: string;
  dataset: string;
  pair: string;
  engine: string;
  sdkHash: string;
  guestImage: string;
  events: Fill[];
  curve: { equity: number; position: string; dd: number; t: number }[];
  chart: Candle[];
  pct: number;
  pnl: number;
  benchmark: number;
  benchmarkName: string;
  drawdown: number;
  fees: number;
  sharpe: number | null;
  sortino: number | null;
  orders: number;
  runtime: number;
  workerMiB: number;
  count: number;
  stride?: number;
  synthetic: boolean;
  params: Config;
  logs: string[];
  slippage?: number;
  stopped?: boolean;
};
const stamp = (t: number) => new Date(t).toISOString().slice(0, 23);
const post = (path: string, payload: unknown) =>
  fetch("/api/lab" + path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
const frames = ["1m", "5m", "15m", "30m", "1h", "4h", "1d"];
export function Controls({
  draft,
  update,
  report,
  receive,
  jump,
}: {
  draft: Input;
  update: (x: Config) => void;
  report: (s: string) => void;
  receive: (r: LabResult) => void;
  jump: (n: number) => void;
}) {
  const [enabled, enable] = useState<boolean>(),
    [candles, set] = useState<Data[]>([]),
    [books, list] = useState<Book[]>([]),
    [err, error] = useState(""),
    [busy, work] = useState(false),
    [line, point] = useState(0);
  const current = useRef("");
  useEffect(() => {
    const ctl = new AbortController(),
      signal = ctl.signal;
    Promise.all(
      [
        fetch("/api/lab", { signal }),
        historyRequest({ signal }),
        fetch("/api/datasets", { signal }),
      ].map(async (req) => {
        const r = await req;
        if (!r.ok) throw Error();
        return r.json();
      }),
    )
      .then(([status, h, d]) => {
        if (!signal.aborted) {
          enable(status.enabled);
          set(h.datasets);
          list(d.datasets);
        }
      })
      .catch(() => {
        if (!signal.aborted)
          error("Catalog or runner unavailable. Reload to retry.");
      });
    return () => {
      ctl.abort();
      if (current.current) {
        post("/cancel", current.current).catch(() => {});
        current.current = "";
      }
    };
  }, []);
  const book = /^# @mode book\s*$/m.test(draft.source);
  const { config: c } = draft;
  const mode = book ? "book" : "candle";
  const b = book
    ? c.book
      ? books.find((x) => x.digest === c.book)
      : books.find((x) => !x.synthetic)
    : undefined;
  const d = !book
    ? c.candle
      ? candles.find((x) => x.id === c.candle)
      : candles[0]
    : undefined;
  const dateStart = b ? stamp(b.first) : (d?.start ?? ""),
    dateEnd = b ? stamp(Math.min(b.last, b.first + 60000)) : (d?.end ?? "");
  const config: Config = {
    capital: 10000,
    fee: 10,
    slip: 2,
    limit: book ? 25 : 0,
    allocation: 100,
    latency: 50,
    cap: 5,
    ...c,
    [mode]: b?.digest ?? d?.id ?? "",
    [mode + "Start"]: c[mode + "Start"] ?? dateStart,
    [mode + "End"]: c[mode + "End"] ?? dateEnd,
    frame: c.frame ?? (d?.frame === "1m" ? "1h" : (d?.frame ?? "1d")),
  };
  const put = (key: string, value: string | number) =>
    update({ ...config, [key]: value });
  const setMarket = (value: string) => {
    const next = { ...c, [mode]: value };
    delete next[mode + "Start"];
    delete next[mode + "End"];
    if (!book) delete next.frame;
    update(next);
  };
  const start = String(config[mode + "Start"]),
    end = String(config[mode + "End"]);
  async function run() {
    if (current.current || !enabled || !config[mode]) return;
    const token = crypto.randomUUID().replaceAll("-", "");
    const payload = {
      ...config,
      id: config[mode],
      mode,
      source: draft.source,
      config,
      token,
      start,
      end,
      ...(book
        ? { from: Date.parse(start + "Z"), to: Date.parse(end + "Z") }
        : {}),
    };
    if (
      !start ||
      !end ||
      start > end ||
      (book && !Number.isFinite(payload.from! + payload.to!))
    ) {
      error("Check UTC range.");
      return;
    }
    work(true);
    current.current = token;
    point(0);
    error("");
    report("Starting disposable Python 3.12 guest…");
    try {
      const response = await post("", payload);
      if (!response.ok) throw Error((await response.text()).slice(0, 170));
      const r = await response.json();
      if (current.current !== token) return;
      if (r.error) throw Error(r.error);
      receive({
        ...r,
        input: { name: draft.name, source: draft.source, config },
      });
      report(
        [
          "Completed · " +
            r.count.toLocaleString() +
            " " +
            (book ? "events" : "candles") +
            " · " +
            r.events.length +
            " fills · " +
            fmt(r.runtime) +
            " s",
          ...r.logs,
        ].join("\n"),
      );
    } catch (e) {
      if (current.current === token) {
        const msg = String(e);
        error(msg);
        report(msg);
        point(Number(msg.match(/Line (\d+)/)?.[1] ?? 0));
      }
    } finally {
      if (current.current === token) {
        work(false);
        current.current = "";
      }
    }
  }
  return (
    <section className="runbox">
      <h2>
        <SlidersHorizontal />
        Backtest settings{" "}
        <em className={b?.synthetic ? "" : "real"}>
          {book ? (b?.synthetic ? "Synthetic" : "Recorded book") : "Candles"}
        </em>
      </h2>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          run();
        }}
      >
        <label>
          Market &amp; dataset
          <select
            value={String(config[mode])}
            onChange={(e) => setMarket(e.target.value)}
          >
            <option disabled value="">
              Select available data
            </option>
            {book
              ? books.map((x) => (
                  <option key={x.digest} value={x.digest}>
                    {x.synthetic ? "Fixture" : "Kraken"} · {x.symbol} ·{" "}
                    {x.count} events · {x.digest.slice(0, 6)}
                  </option>
                ))
              : candles.map((x) => (
                  <option key={x.id} value={x.id}>
                    {x.venue} · {x.pair} · {x.frame}
                  </option>
                ))}
          </select>
        </label>
        <div className="paramgrid">
          {["Start", "End"].map((k) => (
            <label key={k} style={{ gridColumn: book ? "1/-1" : undefined }}>
              {k} UTC
              <input
                type={book ? "datetime-local" : "date"}
                step={book ? ".001" : 1}
                required
                min={dateStart}
                max={b ? stamp(b.last) : dateEnd}
                value={String(config[mode + k])}
                onChange={(e) => put(mode + k, e.target.value)}
              />
            </label>
          ))}
          {d && (
            <label>
              Timeframe
              <select
                value={String(config.frame)}
                onChange={(e) => put("frame", e.target.value)}
              >
                {frames.slice(frames.indexOf(d.frame)).map((f) => (
                  <option key={f}>{f}</option>
                ))}
              </select>
            </label>
          )}
          {Object.entries({
            capital: "Initial capital",
            fee: "Fee · bp",
            slip: "Slip · bp",
            limit: "Max DD %",
            ...(book
              ? { latency: "Latency · ms", cap: "Max position" }
              : { allocation: "Max allocation %" }),
          }).map(([key, label]) => (
            <label key={key}>
              {label}
              <input
                type="number"
                step="any"
                min={
                  key === "capital"
                    ? 1
                    : key === "cap"
                      ? 0.00000001
                      : key === "allocation" || (key === "limit" && book)
                        ? 0.01
                        : 0
                }
                required
                value={String(config[key])}
                onChange={(e) => put(key, e.target.value)}
              />
            </label>
          ))}
        </div>
        {busy ? (
          <button
            type="button"
            onClick={async () => {
              if (current.current) {
                report("Cancellation requested…");
                const id = current.current;
                try {
                  for (let n = 0; n < 4 && current.current === id; n++) {
                    const response = await post("/cancel", id);
                    if (response.ok) return;
                    await new Promise((r) => setTimeout(r, 250));
                  }
                } catch {
                  if (id === current.current)
                    error(
                      "Cancellation could not be confirmed. The execution deadline still applies.",
                    );
                }
              }
            }}
          >
            <Square />
            Cancel run
          </button>
        ) : (
          <button
            className="primary"
            id="run-lab"
            disabled={!enabled || !config[mode]}
          >
            <Play />
            Run backtest <small>Ctrl ↵</small>
          </button>
        )}
      </form>
      {!config[mode] && enabled && (
        <p role="alert">
          Choose an available dataset. Use Data Management for imports.
        </p>
      )}
      <small className="inline">
        <ShieldCheck />
        {enabled === false
          ? "Custom execution disabled · use Strategy Backtesting for built-ins"
          : enabled
            ? "Isolated Python · 128 MiB · 6 CPU s"
            : "Checking runtime…"}
      </small>
      {err && (
        <p role="alert">
          {err}
          {!!line && (
            <button onClick={() => jump(line)}>Jump to line {line}</button>
          )}
        </p>
      )}
    </section>
  );
}

export function LabResults({ r }: { r: LabResult }) {
  const c = r.input.config,
    book = /^# @mode book\s*$/m.test(r.input.source),
    mode = book ? "book" : "candle",
    period = c[mode + "Start"] + " – " + c[mode + "End"];
  const [tab, show] = useState("Market");
  const cap = Number(c.capital);
  const run: Experiment = {
    name: "",
    dataset: String(c[mode]) + "@" + r.dataset,
    market: r.pair,
    period,
    strategy: r.input.name + " · " + r.sourceHash.slice(0, 8),
    parameters:
      JSON.stringify(r.params) +
      " · " +
      (book ? "depth" : c.frame) +
      " · " +
      c.fee +
      "/" +
      c.slip +
      " bp",
    capital: cap,
    profit: r.pnl,
    returnPct: r.pct,
    drawdown: r.drawdown,
    fees: r.fees,
    slip: r.slippage ?? null,
    orders: r.orders,
    fills: r.events.length,
    sharpe: r.sharpe,
    sortino: r.sortino,
    benchmark: r.benchmarkName,
    excess: r.pct - r.benchmark,
    curve: [
      [0, 100, 0],
      ...r.curve.map((x, i) => [
        (i + 1) / r.curve.length,
        (100 * x.equity) / cap,
        -x.dd,
      ]),
    ],
    lab: {
      ...r.input,
      datasetHash: r.dataset,
      engine: r.engine,
      sdkHash: r.sdkHash,
      sourceHash: r.sourceHash,
      image: r.guestImage,
    },
  };
  const trades = r.events;
  function exportFull(csv: boolean) {
    const rows = trades.map((x) =>
      [stamp(x.t), x.buy ? "buy" : "sell", x.price, x.qty, x.fee].join(","),
    );
    const a = document.createElement("a");
    a.download = "quantforge-lab." + (csv ? "csv" : "json");
    a.href = URL.createObjectURL(
      new Blob([
        csv
          ? ["utc,side,price,quantity,fee", ...rows].join("\n")
          : JSON.stringify(r),
      ]),
    );
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  }
  return (
    <section className="labresults">
      <h2>
        <ChartCandlestick />
        Last completed run · {run.strategy}{" "}
        <em className={r.synthetic ? "" : "real"}>
          {r.synthetic ? "Synthetic" : r.pair}
        </em>
        <small>{period} UTC</small>
      </h2>
      {c.priorDataset && (
        <p role="status">
          {c.priorDataset !== r.dataset ||
          c.priorEngine !== r.engine ||
          c.priorSDK !== r.sdkHash ||
          c.priorSource !== r.sourceHash
            ? "Source, data or runtime differs from the saved experiment."
            : "Source, data and runtime match the saved experiment. Check parameter changes separately."}
        </p>
      )}
      <div className="facts">
        {Object.entries({
          "Net P&L": r.pnl,
          "Return %": r.pct,
          [r.benchmarkName + " %"]: r.benchmark,
          "Excess pp": run.excess,
          "Max DD %": r.drawdown,
          Sharpe: r.sharpe,
          Sortino: r.sortino,
          Fees: r.fees,
          Orders: r.orders,
          Fills: trades.length,
          "Wall time · s": r.runtime,
          "Host peak MiB": r.workerMiB,
        }).map(([k, v]) => (
          <div key={k}>
            <small>{k}</small>
            <strong>{fmt(v, ["Orders", "Fills"].includes(k) ? 0 : 2)}</strong>
          </div>
        ))}
      </div>
      <div className="tabs">
        {["Market", "Performance", "Positions", "Fills"].map((t) => (
          <button key={t} aria-pressed={tab === t} onClick={() => show(t)}>
            {t}
          </button>
        ))}
        <button onClick={() => exportFull(true)}>Fills CSV</button>
        <button onClick={() => exportFull(false)}>Full JSON</button>
      </div>
      <div className="labplot">
        {tab === "Market" ? (
          r.chart.length ? (
            <TerminalChart
              data={r.chart}
              marks={trades.slice(-300).map((x) => ({ ...x, price: +x.price }))}
            >
              <small>
                {book ? "1s observed prints" : r.stride + " × " + c.frame} ·
                Last 300 fills
              </small>
            </TerminalChart>
          ) : (
            <p>No prints in this replay.</p>
          )
        ) : tab === "Performance" ? (
          <div className="pair">
            {["Equity", "Drawdown %"].map((k, i) => (
              <div key={k}>
                <h2>{k}</h2>
                <Plot
                  down={!!i}
                  data={r.curve.map((x) => (i ? -x.dd : x.equity))}
                />
              </div>
            ))}
          </div>
        ) : tab === "Positions" ? (
          <Windowed
            headers={["Sample UTC", "Position", "Equity", "DD %"]}
            rows={r.curve}
            render={(x) => (
              <tr key={x.t + "-" + r.curve.indexOf(x)}>
                <td>{stamp(x.t)}</td>
                <td>{fmt(x.position, 8)}</td>
                <td>{fmt(x.equity)}</td>
                <td>{fmt(x.dd)}</td>
              </tr>
            )}
          />
        ) : (
          <Windowed
            headers={["UTC", "Side", "Price", "Quantity", "Fee"]}
            rows={trades}
            render={(x) => (
              <tr key={trades.indexOf(x)}>
                <td>{stamp(x.t)}</td>
                <td className={x.buy ? "buy" : "sell"}>
                  {x.buy ? "Buy" : "Sell"}
                </td>
                <td>{fmt(x.price)}</td>
                <td>{fmt(x.qty, 8)}</td>
                <td>{fmt(x.fee, 6)}</td>
              </tr>
            )}
          />
        )}
      </div>
      <small>
        {r.stopped ? "Stop triggered · " : ""}
        {r.count} observations · {r.engine} · {r.dataset.slice(0, 12)} · Sampled
        curves · Ratios require sufficient valid returns
      </small>
      <Save run={run} />
    </section>
  );
}
