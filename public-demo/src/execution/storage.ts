import { createStore, get, set } from "idb-keyval";
import type { EventRow } from "./feed";
import { reconstruct } from "./replay";
export const version = "execution-1";
export type Tape = {
  id: string;
  source: "session" | "import" | "fixture";
  rows: EventRow[];
};
export const encode = (data: unknown) =>
  JSON.stringify(data, (_, x) => (typeof x === "bigint" ? String(x) : x));
export async function seal(
  rows: EventRow[],
  source: Tape["source"],
): Promise<Tape> {
  reconstruct(rows);
  const bytes = new TextEncoder().encode(encode(rows));
  if (bytes.length > 16000000) throw Error("16 MB recording limit");
  const hash = await crypto.subtle.digest("SHA-256", bytes);
  return {
    id: Array.from(new Uint8Array(hash), (x) =>
      x.toString(16).padStart(2, "0"),
    ).join(""),
    rows,
    source,
  };
}
export function portable(t: Tape) {
  return {
    version,
    pair: "BTC/USD",
    venues: ["Kraken", "Coinbase"],
    depth: 10,
    clock: "receipt-ms",
    price: "USD cents",
    size: "satoshis",
    ...t,
  };
}
export async function parse(text: string) {
  if (text.length > 16500000) throw Error("File too large");
  const x = JSON.parse(text);
  if (
    x.version !== version ||
    x.pair !== "BTC/USD" ||
    x.depth !== 10 ||
    x.clock !== "receipt-ms" ||
    x.price !== "USD cents" ||
    x.size !== "satoshis" ||
    JSON.stringify(x.venues) !== '["Kraken","Coinbase"]' ||
    !Array.isArray(x.rows) ||
    x.rows.length > 12000
  )
    throw Error("Unsupported recording");
  const level = (l: string[]) => {
    if (
      !Array.isArray(l) ||
      l.length !== 2 ||
      !l.every((y) => typeof y === "string" && /^[1-9]\d{0,15}$/.test(y))
    )
      throw Error("Invalid units");
    return l.map(BigInt);
  };
  for (const r of x.rows)
    if (r.book)
      for (const side of ["bids", "asks"]) {
        if (!Array.isArray(r.book[side]) || r.book[side].length > 10)
          throw Error("Invalid depth");
        r.book[side] = r.book[side].map(level);
      }
  const t = await seal(x.rows, x.source === "fixture" ? "fixture" : "import");
  if (t.id !== x.id) throw Error("Recording digest mismatch");
  return t;
}
let db: ReturnType<typeof createStore>;
function store() {
  return (db ??= createStore("quantforge-execution-v1", "sessions"));
}
export const read = async <T>(key: string): Promise<T[]> =>
  (await get(key, store())) ?? [];
export async function persist(key: string, items: unknown[]) {
  if (
    items.length > (key === "tapes" ? 5 : 20) ||
    encode(items).length > (key === "tapes" ? 32000000 : 2000000)
  )
    throw Error("Storage limit reached. Delete older entries.");
  await set(key, items, store());
}
