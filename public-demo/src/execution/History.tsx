import { useEffect, useState } from "react";
import index from "../../zenodo/index.json";
import { defaults, models, btc, usd, midpoint, type Settings } from "./engine";
import { units } from "../wallet";
import { Books, download, num } from "./panels";
import { Distribution } from "./StudyPanel";
import { evaluate, pairOf, type Match, type Row, type Summary } from "./hourly";
const venues = Object.keys(index);
const source = "https://doi.org/10.5281/zenodo.10600374";
const license = "https://creativecommons.org/licenses/by/4.0/";
const credit =
  "Henker, Atzberger, Vollmer, Scheibel & Döllner (2024) · Order Book Data from Six Crypto-Exchanges · adapted top ten · CC BY 4.0";
const stamp = (h: number) =>
  new Date(Date.UTC(2022, 0, 1, h))
    .toISOString()
    .slice(0, 16)
    .replace("T", " ");
const manifest = index as Record<string, (string | number)[]>;
async function load(v: string, signal: AbortSignal): Promise<Row[]> {
  const response = await fetch("./" + v + ".gz.bin", { signal });
  if (!response.ok) throw Error();
  const bytes = await response.arrayBuffer();
  const digest = Array.from(
    new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
    (x) => x.toString(16).padStart(2, "0"),
  ).join("");
  if (digest !== manifest[v][1]) throw Error();
  return new Response(
    new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip")),
  ).json();
}
export default function History({ back }: { back: () => void }) {
  const [names, set] = useState(["Binance", "Kraken"]);
  const [matches, show] = useState<Match[]>(),
    [failed, fail] = useState(false);
  const [c, change] = useState({
    ...defaults,
    qty: "0.1",
    fees: [10, 10],
    floor: [0, 0],
    min: ["0.00000001", "0.00000001"],
  });
  useEffect(() => {
    const controller = new AbortController();
    Promise.all(names.map((n) => load(n, controller.signal)))
      .then(([a, b]) => {
        const map = new Map(b.map((x) => [x[0], x]));
        const rows: Match[] = a
          .filter((x) => map.has(x[0]))
          .map((x) => [x, map.get(x[0])!]);
        if (!rows.length) throw Error();
        if (!controller.signal.aborted) show(rows);
      })
      .catch(() => {
        if (!controller.signal.aborted) fail(true);
      });
    return () => controller.abort();
  }, [names]);
  return (
    <div className="execution">
      <section>
        <div className="row">
          <h2>
            BTC/USDT · Historical depth <small>2022 · hourly snapshots</small>
          </h2>
          <button onClick={back}>Back to BTC/USD sessions</button>
        </div>
        <div className="ex-controls">
          {names.map((n, i) => (
            <label key={i}>
              Venue {i + 1}
              <select
                value={n}
                onChange={(e) => {
                  show(undefined);
                  fail(false);
                  set(names.map((x, j) => (i === j ? e.target.value : x)));
                }}
              >
                {venues.map((v) => (
                  <option key={v} value={v} disabled={names[1 - i] === v}>
                    {v} · {manifest[v][0]} hours
                  </option>
                ))}
              </select>
            </label>
          ))}
          <label>
            Side
            <select
              aria-label="Side"
              value={+c.buy}
              onChange={(e) => change({ ...c, buy: e.target.value === "1" })}
            >
              <option value="1">Buy</option>
              <option value="0">Sell</option>
            </select>
          </label>
          <label>
            Order BTC
            <input
              value={c.qty}
              onChange={(e) => change({ ...c, qty: e.target.value })}
            />
          </label>
        </div>
        <div className="ex-controls">
          {names.map((n, i) =>
            (["fees", "cuts"] as const).map((k) => (
              <label key={n + k}>
                {n} {k === "fees" ? "fee bp" : "haircut %"}
                <input
                  type="number"
                  min="0"
                  max={k === "fees" ? 1000 : 100}
                  value={Number.isNaN(c[k][i]) ? "" : c[k][i]}
                  onChange={(e) =>
                    change({
                      ...c,
                      [k]: c[k].map((x, j) =>
                        i === j ? e.target.valueAsNumber : x,
                      ),
                    })
                  }
                />
              </label>
            )),
          )}
        </div>
        <small>
          Scenario assumptions stay with each slot. Hour labels match exactly,
          but capture skew and timezone are unknown. Latency, TWAP and markouts
          unavailable.
        </small>
      </section>
      {matches ? (
        <Research {...{ names, c, matches }} />
      ) : (
        <section>
          {failed
            ? "Archive unavailable or integrity check failed. Reopen to retry."
            : "Verifying historical books…"}
        </section>
      )}
      <section>
        <a href={source}>Zenodo</a> · {credit} · <a href={license}>Licence</a> ·{" "}
        <a href="https://doi.org/10.1002/nem.2266">Athena paper</a>
      </section>
    </div>
  );
}
function Research({
  names,
  c,
  matches,
}: {
  names: string[];
  c: Settings;
  matches: Match[];
}) {
  const [i, seek] = useState(0);
  const m = matches[i],
    pair = pairOf(m),
    h = m[0][0];
  let result;
  try {
    result = evaluate(m, c);
  } catch {
    return (
      <section>
        Enter positive BTC (up to eight decimals), integer fees 0–1000 bp and
        haircuts 0–100%.
      </section>
    );
  }
  const { runs, summary } = result,
    q = units(c.qty);
  const labels = [...names, ...models.slice(2)];
  const fmt = (x: number | null) => (x === null ? "—" : num(x, 5));
  return (
    <>
      <section>
        <h2>
          {stamp(h)}{" "}
          <small>
            Source time · {i + 1} / {matches.length} matched hours ·{" "}
            {8760 - matches.length} excluded
          </small>
        </h2>
        <div className="ex-controls">
          <button disabled={!i} onClick={() => seek(i - 1)}>
            Previous snapshot
          </button>
          <input
            style={{ flex: 1, minWidth: 90 }}
            aria-label="Snapshot"
            type="range"
            min={0}
            max={matches.length - 1}
            value={i}
            onChange={(e) => seek(+e.target.value)}
          />
          <button
            disabled={i === matches.length - 1}
            onClick={() => seek(i + 1)}
          >
            Next snapshot
          </button>
          <input
            aria-label="Jump to date"
            type="date"
            min="2022-01-01"
            max="2022-12-31"
            value={stamp(h).slice(0, 10)}
            onChange={(e) => {
              const j = matches.findIndex(
                ([a]) =>
                  a[0] >=
                  (e.target.valueAsNumber - Date.UTC(2022, 0, 1)) / 3600000,
              );
              if (j >= 0) seek(j);
            }}
          />
        </div>
        {summary.crossed && (
          <p className="sell">
            Locked or crossed composite · books may be asynchronous.
          </p>
        )}
        <h2>
          Routing savings · {fmt(summary.saving)} USDT{" "}
          <small>
            {fmt(summary.bp)} bp vs best complete single · mid{" "}
            {num(Number(midpoint(pair)) / 1e6, 3)}
          </small>
        </h2>
        <div className="ex-table">
          <table>
            <thead>
              <tr>
                {[
                  "Simulation",
                  "Filled BTC",
                  "VWAP",
                  "Slippage",
                  "Fee",
                  "OTC break-even",
                  ...names.map((n) => n + " BTC"),
                ].map((x) => (
                  <th key={x}>{x}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {runs.map((r, j) => (
                <tr key={j}>
                  <td>{labels[j]}</td>
                  <td>
                    {num(btc(r.filled), 8)}
                    {r.filled !== q ? " · incomplete" : ""}
                  </td>
                  <td>{r.filled ? fmt(usd(r.gross) / btc(r.filled)) : "—"}</td>
                  <td>{r.filled ? fmt(usd(r.slip)) : "—"}</td>
                  <td>{fmt(usd(r.fees))}</td>
                  <td>{r.filled === q ? fmt(usd(r.net) / btc(q)) : "—"}</td>
                  {names.map((n, v) => (
                    <td key={n}>
                      {num(
                        btc(
                          r.fills.reduce(
                            (s, f) => s + (f.venue === v ? f.size : 0n),
                            0n,
                          ),
                        ),
                        8,
                      )}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <small>
          USDT amounts · VWAP and all-in OTC threshold per BTC. Hypothetical
          only. Signed slippage uses consolidated midpoint. Savings require two
          complete strategies.
        </small>
        <div className="inline">
          <button
            onClick={() =>
              download(
                {
                  source,
                  credit,
                  license,
                  names,
                  market: "BTC/USDT",
                  time: stamp(h),
                  settings: settings(c),
                  summary,
                  strategies: runs.map((r, j) => ({ ...r, name: labels[j] })),
                  units:
                    "integer sats, price in hundredths, monetary totals in 1e-14 USDT",
                },
                "snapshot",
              )
            }
          >
            Snapshot JSON
          </button>
        </div>
      </section>
      <Aggregate key={JSON.stringify(settings(c))} {...{ c, matches, names }} />
      <Books pair={pair} c={c} names={names} quote="USDT" />
    </>
  );
}
const settings = ({ qty, buy, fees, cuts }: Settings) => ({
  qty,
  buy,
  fees,
  cuts,
});
function Aggregate({
  c,
  matches,
  names,
}: {
  c: Settings;
  matches: Match[];
  names: string[];
}) {
  const [rows, set] = useState<Summary[]>(),
    [busy, wait] = useState(false),
    [error, fail] = useState(false);
  useEffect(() => {
    if (!busy) return;
    const w = new Worker("./hourly.js");
    w.onmessage = (e) => {
      set(e.data);
      wait(false);
    };
    w.onerror = () => {
      fail(true);
      wait(false);
    };
    w.postMessage({ matches, c });
    return () => w.terminate();
  }, [busy]);
  const [includeCrossed, include] = useState(false);
  const sample = rows?.filter((r) => includeCrossed || !r.crossed) ?? [];
  const values = sample.flatMap((r) => (r.bp === null ? [] : [r.bp]));
  const csv = () =>
    [
      "source,credit,license,market,venueA,venueB,buy,btc,feeA,feeB,cutA,cutB,time,crossed,inSample,singleUSDT,routedUSDT,savingUSDT,savingBp,costBp",
      ...rows!.map((r) =>
        [
          source,
          '"' + credit + '"',
          license,
          "BTC/USDT",
          ...names,
          c.buy,
          c.qty,
          ...c.fees,
          ...c.cuts,
          stamp(r.hour),
          r.crossed,
          includeCrossed || !r.crossed,
          r.single,
          r.routed,
          r.saving,
          r.bp,
          r.costBp,
        ].join(","),
      ),
    ].join("\n");
  return (
    <section>
      <h2>
        Full-year comparison{" "}
        <small>
          {stamp(matches[0][0][0])} – {stamp(matches.at(-1)![0][0])}
        </small>
      </h2>
      {rows ? (
        <>
          <label>
            <input
              type="checkbox"
              checked={includeCrossed}
              onChange={(e) => include(e.target.checked)}
            />{" "}
            Include locked or crossed hours
          </label>
          <div className="twins">
            <Distribution name="Routing savings" values={values} />
            <Distribution
              name="Fee-aware cost"
              values={sample.flatMap((r) =>
                r.costBp === null ? [] : [r.costBp],
              )}
            />
          </div>
          <p>
            Mean saving{" "}
            {values.length
              ? num(values.reduce((sum, x) => sum + x, 0) / values.length, 5) +
                " bp"
              : "—"}{" "}
            · {values.filter((x) => x > 0).length} positive · {values.length}{" "}
            comparable / {rows.length} matched ·{" "}
            {rows.filter((x) => x.crossed).length} locked or crossed{" "}
            {includeCrossed ? "included" : "excluded"}
          </p>
          <div className="inline">
            <button onClick={() => download(csv(), "hourly", true)}>
              Hourly CSV
            </button>
            <button
              onClick={() =>
                download(
                  {
                    source,
                    credit,
                    license,
                    market: "BTC/USDT",
                    venues: names,
                    hashes: names.map((n) => manifest[n][1]),
                    settings: settings(c),
                    includeCrossed,
                    epoch: "2022-01-01 00:00 source time",
                    rows,
                  },
                  "hourly",
                )
              }
            >
              Hourly JSON
            </button>
          </div>
        </>
      ) : (
        <button disabled={busy} onClick={() => wait(true)}>
          {busy ? "Calculating…" : "Compare matched hours"}
        </button>
      )}
      {error && <p>Calculation failed. Retry.</p>}
      <p>
        Exports contain all matched hours with quality flags. One independent
        simulation per matched hour. Observations may be correlated. Change fees
        or depth haircuts to stress the comparison.
      </p>
    </section>
  );
}
