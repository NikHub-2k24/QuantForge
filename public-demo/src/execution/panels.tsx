import { useState } from "react";
import {
  btc,
  usd,
  venues,
  type Pair,
  type Settings,
  type Model,
  depth,
} from "./engine";
import { bp, type Result } from "./replay";
import { encode } from "./storage";
import { units } from "../wallet";
export const time = (x: number) => new Date(x).toISOString().slice(11, 23);
export const num = (v: number, d = 2) =>
  v.toLocaleString("en-US", {
    minimumFractionDigits: d,
    maximumFractionDigits: d,
  });
export function download(data: unknown, name: string, csv = false) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(
    new Blob([csv ? String(data) : encode(data)], {
      type: csv ? "text/csv" : "application/json",
    }),
  );
  a.download = name + (csv ? ".csv" : ".json");
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
export function Books({
  pair,
  c,
  names = venues,
  quote = "USD",
}: {
  pair: Pair;
  c: Settings;
  names?: readonly string[];
  quote?: string;
}) {
  const levels = depth(pair, c),
    merged = new Map<bigint, bigint>();
  for (const [p, q] of levels.flat()) merged.set(p, q + (merged.get(p) ?? 0n));
  const all = [
    ...levels,
    [...merged].sort((a, b) => Number(a[0] - b[0]) * (c.buy ? 1 : -1)),
  ];
  const peak = Math.max(
    1,
    ...all.map((x) => Number(x.reduce((s, l) => s + l[1], 0n))),
  );
  return (
    <div className="ex-books">
      {all.map((book, i) => {
        let sum = 0n;
        return (
          <section key={i}>
            <h2>
              {names[i] ?? "Consolidated"}{" "}
              <small>{c.buy ? "Asks" : "Bids"}</small>
            </h2>
            <div className="row">
              <small>{quote}</small>
              <small>BTC</small>
              <small>Σ BTC</small>
            </div>
            <div className="ex-scroll">
              {book.map(([p, q]) => {
                sum += q;
                return (
                  <div
                    key={String(p)}
                    className="row level"
                    style={{
                      backgroundSize: (Number(sum) * 100) / peak + "% 100%",
                    }}
                  >
                    <span className={c.buy ? "sell" : "buy"}>
                      {num(Number(p) / 100)}
                    </span>
                    <span>{num(btc(q), 8)}</span>
                    <span>{num(btc(sum), 6)}</span>
                  </div>
                );
              })}
            </div>
          </section>
        );
      })}
    </div>
  );
}
export function controls(c: Settings, change: (c: Settings) => void) {
  const input = (key: string, title: string, i?: number) => {
    const x = c[key],
      value = i == null ? x : x[i];
    return (
      <label key={key + String(i)}>
        {title}
        <input
          aria-label={(i == null ? "" : venues[i] + " ") + title}
          type="number"
          step={typeof value === "string" ? "0.00000001" : "1"}
          min="0"
          value={Number.isNaN(value) ? "" : value}
          onChange={(e) => {
            const n =
              typeof value === "string"
                ? e.target.value
                : e.target.valueAsNumber;
            change({
              ...c,
              [key]: i == null ? n : x.map((v, j) => (j === i ? n : v)),
            });
          }}
        />
      </label>
    );
  };
  return (
    <section>
      <h2>
        Hypothetical BTC/USD execution{" "}
        <small>Pre-funded · taker orders · assumptions, not fee quotes</small>
      </h2>
      <div className="ex-controls">
        <label>
          Side
          <select
            aria-label="Side"
            value={c.buy ? "Buy" : "Sell"}
            onChange={(e) => change({ ...c, buy: e.target.value === "Buy" })}
          >
            <option>Buy</option>
            <option>Sell</option>
          </select>
        </label>
        {input("qty", "Order BTC")}
        {input("latency", "Latency ms")}
        {input("slices", "TWAP slices")}
        {input("spacing", "Spacing ms")}
        {input("horizon", "Markout ms")}
        {input("skew", "Max skew ms")}
        {input("age", "Max age ms")}
      </div>
      <div className="twins">
        {venues.map((v, i) => (
          <div className="ex-controls" key={v}>
            <strong>{v}</strong>
            {input("fees", "Fee bp", i)}
            {input("cuts", "Haircut %", i)}
            {input("min", "Min BTC", i)}
            {input("floor", "Min US¢", i)}
          </div>
        ))}
      </div>
    </section>
  );
}
export function Results({ runs, c }: { runs: Result[]; c: Settings }) {
  const [model, select] = useState<Model>("Fee-aware");
  const best = runs[2],
    r = runs.find((x) => x.model === model)!,
    q = units(c.qty);
  const saving = (x: Result) =>
    best.complete && x.complete ? best.cost - x.cost : null;
  const csv = [
    "strategy,requested_sats,filled_sats,gross_usd_e14,fees_usd_e14,shortfall_usd_e14,saving_usd_e14",
    ...runs.map((x) =>
      [x.model, q, x.filled, x.gross, x.fees, x.cost, saving(x)].join(","),
    ),
  ].join("\n");
  return (
    <section>
      <h2>
        Execution comparison
        <button onClick={() => download(csv, "routing", true)}>CSV</button>
      </h2>
      <p>
        Decision midpoint USD {num(Number(r.mid) / 1e6, 3)} · shortfall on
        filled quantity only · savings against best complete single. Select a
        route to inspect its fills.
      </p>
      <div className="ex-table">
        <table>
          <thead>
            <tr>
              {[
                "Route",
                "Fill",
                "Unfilled BTC",
                "VWAP $",
                "Slip $",
                "Fee $",
                "Shortfall $",
                "Saved $",
                "Saved bp",
                "OTC $/BTC",
                "Markout $",
              ].map((h) => (
                <th key={h}>{h}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {runs.map((x) => {
              const s = saving(x),
                has = !!x.filled;
              return (
                <tr key={x.model}>
                  <td>
                    <button
                      aria-pressed={model === x.model}
                      onClick={() => select(x.model)}
                    >
                      {x.model}
                    </button>
                  </td>
                  <td className={x.complete ? "buy" : "sell"}>
                    {x.complete
                      ? "Full"
                      : has
                        ? "Partial " +
                          num((100 * Number(x.filled)) / Number(q), 3) +
                          "%"
                        : "Unfilled"}
                  </td>
                  <td>{num(btc(q - x.filled), 8)}</td>
                  <td>{has ? num(usd(x.gross) / btc(x.filled)) : "—"}</td>
                  {[x.slip, x.fees, x.cost].map((v, i) => (
                    <td key={i}>{has ? num(usd(v), 4) : "—"}</td>
                  ))}
                  <td>{s === null ? "—" : num(usd(s), 4)}</td>
                  <td>{s === null ? "—" : num(bp(s, x), 3)}</td>
                  <td>{x.complete ? num(usd(x.net) / btc(q), 4) : "—"}</td>
                  <td>{x.markout === null ? "—" : num(usd(x.markout), 4)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <p>
        OTC is a hypothetical all-in break-even threshold per BTC, never an
        executable offer. Markout uses a later consolidated mid, net of fees.
      </p>
      <h2>{model} · allocation</h2>
      {venues.map((v, i) => {
        const amount = r.fills
          .filter((f) => f.venue === i)
          .reduce((s, f) => s + f.size, 0n);
        return (
          <div className="row" key={v}>
            <span>{v}</span>
            <progress max={Number(q)} value={Number(amount)} />
            <strong>{num(btc(amount), 8)} BTC</strong>
          </div>
        );
      })}
      <details>
        <summary>Inspect {r.fills.length} fills</summary>
        <div className="ex-table">
          <table>
            <thead>
              <tr>
                {[
                  "Arrival UTC",
                  "Venue",
                  "Price",
                  "Quantity BTC",
                  "Fee USD",
                ].map((x) => (
                  <th key={x}>{x}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {r.fills.map((f, i) => (
                <tr key={i}>
                  <td>{time(f.time)}</td>
                  <td>{venues[f.venue]}</td>
                  <td>{num(Number(f.price) / 100)}</td>
                  <td>{num(btc(f.size), 8)}</td>
                  <td>{num(usd(f.fee), 8)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>
    </section>
  );
}
