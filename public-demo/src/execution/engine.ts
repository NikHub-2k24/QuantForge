import { units } from "../wallet.ts";
export const venues = ["Kraken", "Coinbase"] as const;
export const models = [
  "Kraken",
  "Coinbase",
  "Best single",
  "Equal split",
  "Fee-aware",
] as const;
export type Model = (typeof models)[number];
export type Level = [bigint, bigint];
export type Book = {
  at: number;
  exchange: number | null;
  bids: Level[];
  asks: Level[];
};
export type Pair = [Book, Book];
export type Settings = {
  buy: boolean;
  qty: string;
  fees: number[];
  cuts: number[];
  min: string[];
  floor: number[];
  skew: number;
  age: number;
  latency: number;
  slices: number;
  spacing: number;
  horizon: number;
};
export const defaults: Settings = {
  buy: true,
  qty: "0.05",
  fees: [26, 26],
  cuts: [0, 0],
  min: ["0.00006", "0.00000001"],
  floor: [50, 100],
  skew: 250,
  age: 2000,
  latency: 0,
  slices: 1,
  spacing: 500,
  horizon: 1000,
};
export const btc = (q: bigint) => Number(q) / 1e8;
export const usd = (x: bigint) => Number(x) / 1e14;
export const min = (a: bigint, b: bigint) => (a < b ? a : b);
export const max = (a: bigint, b: bigint) => (a > b ? a : b);
export function check(c: Settings) {
  const range = (x: number, a: number, b: number) =>
    Number.isSafeInteger(x) && x >= a && x <= b;
  if (
    typeof c.buy !== "boolean" ||
    !units(c.qty) ||
    units(c.qty) > 10000n * 100000000n ||
    ![c.min, c.floor, c.fees, c.cuts].every((x) => x.length === 2) ||
    !c.min.every((x) => units(x) > 0n) ||
    !c.floor.every((x) => range(x, 0, 1e8)) ||
    !c.fees.every((x) => range(x, 0, 1000)) ||
    !c.cuts.every((x) => range(x, 0, 100)) ||
    !range(c.skew, 0, 5000) ||
    !range(c.age, 1, 10000) ||
    !range(c.latency, 0, 60000) ||
    !range(c.slices, 1, 50) ||
    !range(c.spacing, 1, 60000) ||
    !range(c.horizon, 1, 60000) ||
    units(c.qty) < BigInt(c.slices)
  )
    throw Error("Check quantities, fees and timing limits");
}
export function midpoint(pair: Pair) {
  return (
    (max(pair[0].bids[0][0], pair[1].bids[0][0]) +
      min(pair[0].asks[0][0], pair[1].asks[0][0])) *
    5000n
  );
}
export type Fill = {
  venue: number;
  price: bigint;
  size: bigint;
  fee: bigint;
  time: number;
};
export type Ledger = Map<string, bigint>;
export function depth(pair: Pair, c: Settings, used: Ledger = new Map()) {
  return pair.map((book, i) =>
    (c.buy ? book.asks : book.bids).map(
      ([p, q]) =>
        [
          p,
          max(
            0n,
            (q * BigInt(100 - c.cuts[i])) / 100n -
              (used.get(i + ":" + p) ?? 0n),
          ),
        ] as Level,
    ),
  );
}
function limits(levels: Level[], i: number, c: Settings) {
  let total = 0n,
    left = BigInt(c.floor[i]) * 100000000n,
    minimum = 0n;
  for (const [p, q] of levels) {
    if (left > 0n) {
      const take = min(q, (left + p - 1n) / p);
      left -= take * p;
      minimum += take;
    }
    total += q;
  }
  minimum = max(minimum, units(c.min[i]));
  return { minimum, cap: left > 0n || total < minimum ? 0n : total };
}
const effective = (p: bigint, i: number, c: Settings) =>
  p * BigInt(10000 + (c.buy ? 1 : -1) * c.fees[i]);
export function sweep(
  books: Level[][],
  sizes: bigint[],
  c: Settings,
  time: number,
  used: Ledger = new Map(),
) {
  const fills: Fill[] = [];
  sizes.forEach((size, i) => {
    const b = limits(books[i], i, c);
    if (!size || !b.cap || size < b.minimum) return;
    for (const [price, q] of books[i]) {
      const take = min(size, q);
      if (take > 0n) {
        const key = i + ":" + price;
        used.set(key, (used.get(key) ?? 0n) + take);
        fills.push({
          venue: i,
          price,
          size: take,
          fee: price * take * BigInt(c.fees[i]),
          time,
        });
        size -= take;
      }
      if (!size) break;
    }
  });
  return fills;
}
export function totals(fills: Fill[], c: Settings, mid: bigint) {
  let filled = 0n,
    gross = 0n,
    fees = 0n;
  for (const f of fills) {
    filled += f.size;
    gross += f.price * f.size * 10000n;
    fees += f.fee;
  }
  const slip = (gross - mid * filled) * (c.buy ? 1n : -1n);
  return {
    filled,
    gross,
    fees,
    slip,
    cost: slip + fees,
    net: gross + (c.buy ? fees : -fees),
  };
}
// Enumerate active venue sets, reserve lower bounds, then merge remaining marginal ladders.
export function plan(books: Level[][], q: bigint, c: Settings, model: Model) {
  if (model === "Equal split")
    return [(q + 1n) / 2n, q / 2n].map((size, i) => {
      const b = limits(books[i], i, c);
      return b.cap && size >= b.minimum ? size : 0n;
    });
  const bounds = books.map((b, i) => limits(b, i, c));
  let best = [0n, 0n],
    amount = 0n,
    cost = 0n;
  const masks =
    model === "Kraken"
      ? [1]
      : model === "Coinbase"
        ? [2]
        : model === "Best single"
          ? [1, 2]
          : [1, 2, 3];
  for (const mask of masks) {
    const sizes = bounds.map((b, i) => (mask & (1 << i) ? b.minimum : 0n));
    let left = q - sizes[0] - sizes[1];
    if (left < 0n || sizes.some((s, i) => s > bounds[i].cap)) continue;
    const ladder = books
      .flatMap((levels, i) => {
        if (!(mask & (1 << i))) return [];
        let skip = sizes[i];
        return levels.map(([p, v]) => {
          const reserved = min(skip, v);
          skip -= reserved;
          return { i, v: v - reserved, p: effective(p, i, c) };
        });
      })
      .sort((a, b) => Number(a.p - b.p) * (c.buy ? 1 : -1));
    for (const x of ladder) {
      const t = min(left, x.v);
      sizes[x.i] += t;
      left -= t;
      if (!left) break;
    }
    const t = totals(sweep(books, sizes, c, 0), c, 0n);
    if (model === "Best single" && left) continue;
    if (t.filled > amount || (t.filled === amount && t.cost < cost)) {
      amount = t.filled;
      cost = t.cost;
      best = sizes;
    }
  }
  return best;
}
