import { historyRequest } from "./worker";
import { useState, useEffect } from "react";
import { Star, Search, Database, ChartNoAxesCombined } from "lucide-react";
import { fmt } from "./charts";
import { usePref } from "./shell";
import type { Data, Run } from "./research";
import type { Candle } from "./bars";
export function Coin({ pair }: { pair: string }) {
  const base = pair.split("/")[0];
  return (
    <span className={"coin " + base}>
      {base === "BTC" ? "₿" : base === "ETH" ? "♦" : "≋"}
    </span>
  );
}
function Spark({ data }: { data: Candle[] }) {
  const xs = data.map((b) => b.c),
    lo = Math.min(...xs),
    span = Math.max(...xs) - lo || 1;
  return (
    <svg width="68" height="30" viewBox="0 0 68 30" preserveAspectRatio="none">
      <polyline
        points={xs
          .map((x, i) =>
            [(i * 68) / (xs.length - 1 || 1), 28 - (26 * (x - lo)) / span].join(
              ",",
            ),
          )
          .join(" ")}
        fill="none"
        stroke={xs[xs.length - 1] >= data[0].o ? "#2dd9ad" : "#ff6b81"}
        strokeWidth="1.4"
      />
    </svg>
  );
}
export function Watch({
  d,
  items,
  pick,
  result,
}: {
  d: Data;
  items: Data[];
  pick: (id: string) => void;
  result?: Run;
}) {
  const [search, type] = useState(""),
    [star, save] = usePref<string[]>("favorites", ["BTC", "ETH", "SOL"]),
    [only, filter] = useState(false);
  const [rows, add] = useState<Record<string, Candle[]>>({});
  const list = items.filter((x) => x.venue === d.venue && x.frame === d.frame);
  useEffect(() => {
    const c = new AbortController();
    async function load() {
      for (const x of list) {
        if (c.signal.aborted) return;
        try {
          const r = await historyRequest({
            method: "POST",
            signal: c.signal,
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({
              id: x.id,
              start: x.start,
              end: x.end,
              frame: "1d",
              capital: 10000,
              fee: 0,
              slip: 0,
              fast: 5,
              slow: 20,
            }),
          });
          if (r.ok) {
            const v = await r.json();
            if (v.chart) add((old) => ({ ...old, [x.id]: v.chart }));
          }
        } catch {
          if (c.signal.aborted) return;
        }
      }
    }
    const timer = setTimeout(load, 600);
    return () => {
      clearTimeout(timer);
      c.abort();
    };
  }, [d.venue, d.frame, items.map((x) => x.last).join()]);
  const visible = list.filter(
    (x) =>
      x.pair.includes(search.toUpperCase()) &&
      (!only || star.includes(x.pair.split("/")[0])),
  );
  return (
    <div>
      <section className="watch">
        <h2>
          <ChartNoAxesCombined />
          Watchlist
          <button
            className="bare"
            title="Favorites only"
            aria-pressed={only}
            onClick={() => filter(!only)}
          >
            <Star />
          </button>
        </h2>
        <div className="inline search">
          <Search />
          <input
            type="search"
            placeholder="Search pairs"
            value={search}
            onChange={(e) => type(e.target.value)}
          />
        </div>
        <div className="row">
          <small>{d.venue}</small>
          <small>Full archive change</small>
        </div>
        {!visible.length && <small>No matching markets</small>}
        {visible.map((x) => {
          const a = rows[x.id],
            b = a?.at(-1),
            base = x.pair.split("/")[0],
            fav = star.includes(base);
          return (
            <div
              key={x.id}
              className={"instrument " + (x.id === d.id ? "chosen" : "")}
            >
              <button
                className="bare"
                aria-label={"Favorite " + base}
                onClick={() =>
                  save(fav ? star.filter((s) => s !== base) : [...star, base])
                }
              >
                <Star
                  size={13}
                  fill={fav ? "#f2be60" : "none"}
                  color={fav ? "#f2be60" : "#8892a7"}
                />
              </button>
              <button onClick={() => pick(x.id)}>
                <div>
                  {base}
                  <small>{x.pair.split("/")[1]}</small>
                </div>
                {b && <Spark data={a} />}
                <div>
                  {b ? fmt(b.c) : "—"}
                  {b && (
                    <small className={b.c >= a[0].o ? "buy" : "sell"}>
                      {fmt(100 * (b.c / a[0].o - 1))}%
                    </small>
                  )}
                </div>
              </button>
            </div>
          );
        })}
      </section>
      <section>
        <h2>
          <Database />
          Dataset
        </h2>
        {Object.entries({
          Source: d.venue + " Spot",
          Coverage: d.start + " – " + d.end,
          "Native interval": d.frame,
          Candles: fmt(d.count, 0),
          Size: fmt(d.size / 1048576) + " MiB",
          "Missing intervals": d.missing,
          "Selected range": result ? "Verified" : "Unverified",
        }).map(([k, v]) => (
          <div key={k} className="row">
            <small>{k}</small>
            <span className={v === "Verified" ? "buy" : ""}>{v}</span>
          </div>
        ))}
      </section>
    </div>
  );
}
