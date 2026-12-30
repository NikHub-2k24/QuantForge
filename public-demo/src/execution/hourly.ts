import {
  type Pair,
  type Settings,
  type Level,
  models,
  depth,
  check,
  midpoint,
  plan,
  sweep,
  totals,
  usd,
} from "./engine.ts";
import { units } from "../wallet.ts";
type Raw = [number, number][];
export type Row = [number, Raw, Raw];
export type Match = [Row, Row];
export function pairOf(rows: Match): Pair {
  const levels = (xs: Raw): Level[] =>
    xs.map(([p, q]) => [BigInt(p), BigInt(q)]);
  return rows.map(([h, b, a]) => ({
    at: Date.UTC(2022, 0, 1, h),
    exchange: null,
    bids: levels(b),
    asks: levels(a),
  })) as Pair;
}
export function evaluate(rows: Match, c: Settings, all = true) {
  check(c);
  const pair = pairOf(rows),
    mid = midpoint(pair),
    q = units(c.qty),
    books = depth(pair, c);
  const runs = (all ? models : [models[2], models[4]]).map((model) => {
    const sizes = plan(books, q, c, model);
    const fills = sweep(books, sizes, c, pair[0].at);
    return { ...totals(fills, c, mid), fills };
  });
  const best = runs[all ? 2 : 0],
    route = runs.at(-1)!;
  const delta = best.cost - route.cost;
  const ok = best.filled === q && route.filled === q;
  return {
    runs,
    summary: {
      hour: rows[0][0],
      crossed: pair.some((b) => b.bids[0][0] * 10000n >= mid),
      single: best.filled === q ? usd(best.net) : null,
      routed: route.filled === q ? usd(route.net) : null,
      saving: ok ? usd(delta) : null,
      bp: ok ? (Number(delta) * 10000) / Number(mid * q) : null,
      costBp:
        route.filled === q
          ? (Number(route.cost) * 10000) / Number(mid * q)
          : null,
    },
  };
}
export type Summary = ReturnType<typeof evaluate>["summary"];
