import { historyRequest } from "./worker";
import { useEffect, useState } from "react";
import { SaveSession } from "./paper";
import { fmt } from "./charts";
import type { Data } from "./research";
type Recording = {
  symbol: string;
  digest: string;
  first: number;
  last: number;
  count: number;
  synthetic: boolean;
};
const stamp = (t: number) =>
  new Date(t).toISOString().slice(0, 19).replace("T", " ");
export function Storage() {
  const [venue, choose] = useState("binance"),
    [asset, pick] = useState("BTC"),
    [items, store] = useState<Data[]>([]),
    [book, load] = useState<Recording[]>([]),
    [version, refresh] = useState(0),
    [busy, set] = useState(false),
    [message, status] = useState(""),
    [progress, note] = useState("Reading local partitions…"),
    [checks, check] = useState<Record<string, string>>({});
  const reload = () => refresh((v) => v + 1);
  useEffect(() => {
    const c = new AbortController();
    Promise.all(
      ["history", "datasets"].map(async (path) => {
        const r = await (path === "history"
          ? historyRequest({ signal: c.signal })
          : fetch("/api/" + path, { signal: c.signal }));
        if (!r.ok) throw Error();
        return r.json();
      }),
    )
      .then(([h, d]) => {
        store(h.datasets);
        load(d.datasets);
        note(h.progress || "Idle");
      })
      .catch(() => {
        if (!c.signal.aborted) note("Catalog unavailable. Refresh to retry.");
      });
    return () => c.abort();
  }, [version]);
  async function verify(d: Data) {
    set(true);
    check({ ...checks, [d.id]: "Checking…" });
    try {
      const r = await historyRequest({
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          id: d.id,
          start: d.start,
          end: d.end,
          frame: "1d",
          fast: 2,
          slow: 3,
          capital: 10000,
          fee: 0,
          slip: 0,
        }),
      });
      const result = await r.json();
      check({
        ...checks,
        [d.id]: result.error || (result.count ? "Verified" : "Unavailable"),
      });
    } catch {
      check({ ...checks, [d.id]: "Check failed" });
    } finally {
      set(false);
    }
  }
  return (
    <>
      <div className="pair">
        <section>
          <h2>Import candles</h2>
          <form
            onSubmit={async (e) => {
              e.preventDefault();
              const period = new FormData(e.currentTarget).get("period");
              set(true);
              status("Importing " + asset + "…");
              try {
                const r = await fetch("/api/import", {
                  method: "POST",
                  headers: { "content-type": "application/json" },
                  body: JSON.stringify({ asset, provider: venue, period }),
                });
                if (!r.ok) throw Error();
                status("Import complete");
                check({});
              } catch {
                status(
                  "Import failed. Check availability, network and worker logs.",
                );
              } finally {
                set(false);
                reload();
              }
            }}
          >
            <label>
              Source
              <select value={venue} onChange={(e) => choose(e.target.value)}>
                <option value="binance">Binance · USDT</option>
                <option value="kraken">Kraken · USD</option>
              </select>
            </label>
            <label>
              Asset
              <select value={asset} onChange={(e) => pick(e.target.value)}>
                {["BTC", "ETH", "SOL"].map((x) => (
                  <option key={x}>{x}</option>
                ))}
              </select>
            </label>
            {venue === "binance" ? (
              <label>
                Closed month
                <input
                  required
                  type="month"
                  name="period"
                  defaultValue="2025-01"
                />
              </label>
            ) : (
              <label>
                Rolling interval
                <select name="period">
                  <option>4h</option>
                  <option>1d</option>
                </select>
              </label>
            )}
            <button className="primary" disabled={busy}>
              Import
            </button>
          </form>
          <p role="status">{message}</p>
          <small>Last ingestion · {progress}</small>
        </section>
        <section>
          <h2>Kraken recorder</h2>
          <div className="inline">
            <select
              aria-label="Recording pair"
              value={asset}
              onChange={(e) => pick(e.target.value)}
            >
              {["BTC", "ETH", "SOL"].map((x) => (
                <option key={x} value={x}>
                  {x}/USD
                </option>
              ))}
            </select>
            <SaveSession pair={asset + "/USD"} done={reload} />
          </div>
          <small>
            Public spot depth and trades · New independent session · No account
            connection
          </small>
        </section>
      </div>
      <section>
        <h2>
          Candle library{" "}
          <small>Complete UTC days · {items.length} datasets</small>
          <button onClick={reload}>Refresh</button>
        </h2>
        <table>
          <thead>
            <tr>
              {[
                "Source",
                "Market",
                "Frame",
                "Start",
                "End",
                "Rows",
                "MiB",
                "Missing",
                "Integrity",
              ].map((h) => (
                <th key={h}>{h}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {items.map((d) => (
              <tr key={d.id}>
                <td title={d.source}>{d.venue}</td>
                <td>{d.pair}</td>
                <td>{d.frame}</td>
                <td>{d.start}</td>
                <td>{d.end}</td>
                <td>{fmt(d.count, 0)}</td>
                <td>{fmt(d.size / 1048576)}</td>
                <td>{d.missing}</td>
                <td>
                  <button disabled={busy} onClick={() => verify(d)}>
                    {checks[d.id] || "Verify"}
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        <small>
          Verify checks Parquet digests and interval continuity for complete
          days.
        </small>
      </section>
      <section>
        <h2>Depth recordings · {book.length}</h2>
        <div className="scroll">
          <table>
            <thead>
              <tr>
                {[
                  "Source",
                  "Market",
                  "Start UTC",
                  "End UTC",
                  "Events",
                  "SHA-256 prefix",
                ].map((h) => (
                  <th key={h}>{h}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {book.map((d) => (
                <tr key={d.digest}>
                  <td>{d.synthetic ? "Synthetic fixture" : "Kraken"}</td>
                  <td>{d.symbol}</td>
                  <td>{stamp(d.first)}</td>
                  <td>{stamp(d.last)}</td>
                  <td>{fmt(d.count, 0)}</td>
                  <td title={d.digest}>{d.digest.slice(0, 12)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <small>
          Strict validation runs when opening a recording. Gaps between sessions
          are possible.
        </small>
      </section>
    </>
  );
}
