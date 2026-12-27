import { useState } from "react";
import { usePref } from "./shell";
import { fmt } from "./charts";
export type Experiment = {
  name: string;
  market: string;
  dataset: string;
  period: string;
  strategy: string;
  parameters: string;
  capital: number;
  profit: number;
  returnPct: number;
  drawdown: number;
  fees: number;
  slip: number | null;
  lab?: {
    name: string;
    source: string;
    config: Record<string, string | number | boolean>;
    sourceHash: string;
    datasetHash: string;
    engine: string;
    image: string;
    sdkHash: string;
  };
  orders: number;
  fills: number;
  sharpe: number | null;
  sortino: number | null;
  benchmark: string;
  excess: number | null;
  curve: number[][];
};
function exportRuns(runs: Experiment[], csv: boolean) {
  const rows = runs.map(({ curve, lab, ...r }) => ({
    ...r,
    sourceHash: lab?.sourceHash ?? "",
    engine: lab?.engine ?? "",
  }));
  const quote = (v: unknown) => {
    const s = String(v ?? "");
    return (
      '"' +
      (typeof v === "string" && /^\s*[=+@-]/.test(s) ? "'" : "") +
      s.replaceAll('"', '""') +
      '"'
    );
  };
  const content = csv
    ? [
        Object.keys(rows[0]).join(","),
        ...rows.map((r) => Object.values(r).map(quote).join(",")),
      ].join("\r\n")
    : JSON.stringify(runs);
  const a = document.createElement("a");
  a.href = URL.createObjectURL(
    new Blob([content], { type: csv ? "text/csv" : "application/json" }),
  );
  a.download = "quantforge-runs." + (csv ? "csv" : "json");
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
export function Save({ run }: { run: Experiment }) {
  const [name, type] = useState(""),
    [message, set] = useState("");
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        try {
          const old: Experiment[] = JSON.parse(
            localStorage.getItem("qf.runs") || "[]",
          );
          if (!name.trim() || old.some((x) => x.name === name.trim())) {
            set("Enter a unique name");
            return;
          }
          localStorage.setItem(
            "qf.runs",
            JSON.stringify([{ ...run, name: name.trim() }, ...old]),
          );
          set("Saved to Strategy Comparison");
          type("");
        } catch {
          set("Storage unavailable or full. Export and remove old runs.");
        }
      }}
    >
      <label>
        Experiment name
        <input
          value={name}
          placeholder={run.strategy}
          maxLength={60}
          required
          onChange={(e) => {
            type(e.target.value);
            set("");
          }}
        />
      </label>
      <button className="primary">Save experiment</button>
      <button type="button" onClick={() => exportRuns([run], true)}>
        CSV
      </button>
      <button type="button" onClick={() => exportRuns([run], false)}>
        JSON
      </button>
      <small>{message}</small>
    </form>
  );
}
const colors = [
  "#ab95ff",
  "#3cd9b4",
  "#ffc96b",
  "#ff7487",
  "#61beff",
  "#e992fe",
];
function Overlay({ runs, k }: { runs: Experiment[]; k: number }) {
  const all = runs.flatMap((r) => r.curve.map((p) => p[k])),
    lo = Math.min(k === 1 ? 100 : 0, ...all),
    hi = Math.max(k === 1 ? 100 : 0, ...all);
  return (
    <section>
      <h2>{k === 1 ? "Normalized equity · 100" : "Drawdown · %"}</h2>
      <div className="plot">
        <svg
          viewBox="0 0 600 175"
          preserveAspectRatio="none"
          role="img"
          aria-label={k === 1 ? "Normalized equity" : "Compared drawdowns"}
        >
          {[5, 60, 115, 170].map((y) => (
            <path key={y} stroke="#2b303a" d={"M0 " + y + "h600"} />
          ))}
          {runs.map((r, i) => (
            <polyline
              key={r.name}
              stroke={colors[i]}
              fill="none"
              strokeWidth={1.6}
              points={r.curve
                .map((p) =>
                  [600 * p[0], 5 + (165 * (hi - p[k])) / (hi - lo || 1)].join(
                    ",",
                  ),
                )
                .join(" ")}
            />
          ))}
        </svg>
        <aside>
          {fmt(hi)}
          <span>{fmt(lo)}</span>
        </aside>
      </div>
      <div className="row">
        <small>Start</small>
        <small>Elapsed period</small>
        <small>End</small>
      </div>
    </section>
  );
}
export function Compare() {
  const [runs, save] = usePref<Experiment[]>("runs", []),
    [hidden, set] = useState<string[]>([]);
  const selected = runs.filter((r) => !hidden.includes(r.name)).slice(0, 6);
  const incompatible = selected.some(
    (r) =>
      r.dataset !== selected[0].dataset ||
      r.period !== selected[0].period ||
      r.market !== selected[0].market,
  );
  return (
    <>
      <section>
        <h2>
          Saved experiments{" "}
          <small>Local browser · select up to six overlays</small>
        </h2>
        {runs.length === 0 ? (
          <small>
            Name and save an experiment in Strategy Backtesting to compare runs.
          </small>
        ) : (
          runs.map((r) => (
            <div className="row" key={r.name}>
              <label style={{ color: colors[selected.indexOf(r)] }}>
                <input
                  style={{ display: "inline", width: "auto" }}
                  type="checkbox"
                  checked={selected.includes(r)}
                  onChange={() =>
                    set(
                      selected.includes(r)
                        ? [...hidden, r.name]
                        : hidden.filter((n) => n !== r.name),
                    )
                  }
                />{" "}
                {r.name}
              </label>
              <span>
                {r.market} · {r.strategy}
              </span>
              <small>{r.period}</small>
              <button
                onClick={() => {
                  if (confirm("Delete " + r.name + "?"))
                    save(runs.filter((v) => v !== r));
                }}
              >
                Delete
              </button>
            </div>
          ))
        )}
        {incompatible && (
          <p role="alert">
            Different datasets, markets, currencies or periods. Lines use
            relative elapsed time. Monetary totals may be incomparable.
          </p>
        )}
      </section>
      {!!selected.length && (
        <>
          <div className="pair">
            <Overlay runs={selected} k={1} />
            <Overlay runs={selected} k={2} />
          </div>
          <section>
            <h2>
              Performance and costs
              <button onClick={() => exportRuns(selected, true)}>CSV</button>
              <button onClick={() => exportRuns(selected, false)}>JSON</button>
            </h2>
            <table>
              <thead>
                <tr>
                  {[
                    "Run",
                    "Return",
                    "P&L",
                    "Max DD",
                    "Fees",
                    "Slip",
                    "Orders",
                    "Fills",
                    "Sharpe",
                    "Sortino",
                    "Benchmark",
                    "Excess pp",
                    "Capital",
                    "Parameters",
                  ].map((h) => (
                    <th key={h}>{h}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {selected.map((r, i) => (
                  <tr key={r.name}>
                    <td style={{ color: colors[i] }}>{r.name}</td>
                    <td>{fmt(r.returnPct)}%</td>
                    <td>{fmt(r.profit)}</td>
                    <td>{fmt(r.drawdown)}%</td>
                    <td>{fmt(r.fees)}</td>
                    <td>{fmt(r.slip)}</td>
                    <td>{r.orders}</td>
                    <td>{r.fills}</td>
                    <td>{fmt(r.sharpe)}</td>
                    <td>{fmt(r.sortino)}</td>
                    <td>{r.benchmark}</td>
                    <td>{fmt(r.excess)}</td>
                    <td>{fmt(r.capital)}</td>
                    <td>{r.parameters}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <small>
              — indicates no defined ratio or benchmark. Curves are sampled for
              display.
            </small>
          </section>
        </>
      )}
    </>
  );
}
