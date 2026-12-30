import { useState, useEffect, useRef } from "react";
import { num, download } from "./panels";
import { version, type Tape } from "./storage";
import { type Settings } from "./engine";
import { percentile, type study } from "./study";
const show = (v: number | null) => (v === null ? "—" : num(v, 4));
export function Distribution({ name, values }: { name: string; values: number[] }) {
  if (!values.length) return <p>{name} · no eligible observations</p>;
  const low = Math.min(...values),
    hi = Math.max(...values);
  const bins = Array(12).fill(0);
  for (const v of values)
    bins[Math.min(11, Math.floor(((v - low) / (hi - low || 1)) * 12))]++;
  return (
    <div>
      <h2>
        {name}{" "}
        <small>
          n={values.length} · median {show(percentile(values, 0.5))} · p95{" "}
          {show(percentile(values, 0.95))}
        </small>
      </h2>
      <div className="histogram">
        {bins.map((n, i) => (
          <div
            key={i}
            title={n + " observations"}
            style={{ height: (n * 80) / Math.max(...bins) + 1 }}
          />
        ))}
      </div>
      <div className="row">
        <small>{show(low)} bp</small>
        <small>{show(hi)} bp</small>
      </div>
    </div>
  );
}
export default function StudyPanel({ tape, c }: { tape: Tape; c: Settings }) {
  const [result, set] = useState<ReturnType<typeof study>>(),
    [status, note] = useState("");
  const worker = useRef<Worker | null>(null);
  useEffect(() => () => worker.current?.terminate(), []);
  function launch() {
    worker.current?.terminate();
    const w = (worker.current = new Worker("./study.js"));
    note("Computing…");
    w.onmessage = (e) => {
      set(e.data);
      note("");
      w.terminate();
    };
    w.onerror = () => {
      note("Worker unavailable");
      w.terminate();
    };
    w.postMessage({ rows: tape.rows, c });
  }
  const base = result?.rows[0],
    obs = base?.observations ?? [];
  return (
    <section>
      <h2>
        Routing sensitivity{" "}
        <small>
          {tape.source === "fixture"
            ? "SYNTHETIC TEST"
            : tape.source.toUpperCase()}{" "}
          · Whole dataset · deterministic scenarios
        </small>
        <button
          disabled={status === "Computing…" || c.slices > 10}
          onClick={launch}
        >
          Run study
        </button>
      </h2>
      <p>
        {status} Up to 60 distinct receipt events, 10 slices and 31 scenarios.
        Overlapping samples are correlated. Empirical fill rates describe this
        window only.
      </p>
      {result && base && (
        <>
          <p>
            {new Date(result.first).toISOString()} –{" "}
            {new Date(result.last).toISOString()} · {result.stride} ms grid ·{" "}
            {result.count} candidates · {result.count - base.valid} excluded.
            Last event at or before each grid point, deduplicated.
          </p>
          <div className="twins">
            <Distribution
              name="Routed shortfall"
              values={obs.map((o) => o.cost).filter((x) => x !== null)}
            />
            <Distribution
              name="Matched savings"
              values={obs.map((o) => o.saving).filter((x) => x !== null)}
            />
          </div>
          <p>
            Median savings by trailing one-second realized volatility{" "}
            {["under 1 bp", "1 bp or more"].map((label, j) => {
              const values = obs
                .filter(
                  (o) =>
                    o.volatility !== null &&
                    Number(o.volatility >= 1) === j &&
                    o.saving !== null,
                )
                .map((o) => o.saving);
              return (
                <strong key={label}>
                  {" "}
                  · {label}: {show(percentile(values, 0.5))} bp (n=
                  {values.length})
                </strong>
              );
            })}
          </p>
          <div className="ex-table heat">
            <table>
              <thead>
                <tr>
                  {[
                    "Scenario",
                    "Value",
                    "Usable",
                    "Full rate",
                    "Routed p50",
                    "Routed p95",
                    "Single p50",
                    "Paired",
                    "Savings p50",
                  ].map((h) => (
                    <th key={h}>{h}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {result.rows.map((r, i) => (
                  <tr key={i}>
                    <td>{r.axis}</td>
                    <td>{r.axis === "Baseline" ? "—" : r.x}</td>
                    <td>{r.valid}</td>
                    <td>
                      {r.valid ? num((100 * r.full) / r.valid, 1) + "%" : "—"}
                    </td>
                    {[r.cost, r.p95, r.single].map((x, j) => (
                      <td
                        key={j}
                        style={{
                          background:
                            x === null
                              ? ""
                              : "rgba(172,154,255," +
                                Math.min(0.5, Math.abs(x) / 100) +
                                ")",
                        }}
                      >
                        {show(x)}
                      </td>
                    ))}
                    <td>{r.paired}</td>
                    <td
                      className={
                        r.saving === null ? "" : r.saving > 0 ? "buy" : "sell"
                      }
                    >
                      {show(r.saving)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {["Latency ms", "Coinbase fee bp"].map((axis) => {
            const rows = result.rows.filter((r) => r.axis === axis);
            const k = rows.findIndex(
              (r, i) =>
                i > 0 &&
                r.saving !== null &&
                r.saving <= 0 &&
                rows[i - 1].saving! > 0,
            );
            return (
              <p key={axis}>
                {axis} · first sampled loss of positive median savings:{" "}
                {k < 0
                  ? "no supported crossing"
                  : rows[k - 1].x + " → " + rows[k].x}
              </p>
            );
          })}
          <p>
            Costs in bp on complete orders only. Savings use matched complete
            orders. Denominators can vary. Grid crossings are descriptive, not
            interpolated thresholds or causal estimates.
          </p>
          <button
            onClick={() =>
              download(
                {
                  version,
                  created: new Date().toISOString(),
                  dataset: tape.id,
                  source: tape.source,
                  settings: c,
                  result,
                },
                "sensitivity",
              )
            }
          >
            Study JSON
          </button>
        </>
      )}
    </section>
  );
}
