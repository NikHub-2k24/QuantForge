import { units } from "../wallet";
import {
  type Pair,
  type Settings,
  type Fill,
  type Model,
  type Book,
  plan,
  depth,
  sweep,
  midpoint,
  totals,
  check,
} from "./engine";
import { type EventRow, eligible, validate } from "./feed";
export type State = { at: number; books: (Book | undefined)[]; epoch: number };
export function reconstruct(rows: EventRow[]) {
  if (!rows.length || rows.length > 12000) throw Error("Need 1–12000 events");
  let books: (Book | undefined)[] = [undefined, undefined],
    at = 0,
    epoch = 0;
  return rows.map((r, i) => {
    const v = r.venue;
    if (
      r.i !== i ||
      ![0, 1].includes(v) ||
      !Number.isSafeInteger(r.at) ||
      r.at < Math.max(at, 1e12) ||
      r.at > 9e12 ||
      !["snapshot", "update", "gap"].includes(r.kind)
    )
      throw Error("Sequence or receipt error");
    if (r.kind === "gap") {
      if (r.book) throw Error("Unexpected gap payload");
      epoch++;
      books[v] = undefined;
    } else {
      if (!r.book || r.at !== r.book.at || (!books[v] && r.kind !== "snapshot"))
        throw Error("Missing snapshot");
      validate(r.book, v);
      if (books[v] && r.kind === "snapshot") epoch++;
      books[v] = r.book;
    }
    at = r.at;
    return { at, epoch, books: [...books] };
  });
}
export function locate(states: State[], time: number) {
  let lo = -1,
    hi = states.length;
  while (hi - lo > 1) {
    const m = (lo + hi) >> 1;
    if (states[m].at <= time) lo = m;
    else hi = m;
  }
  return lo;
}
export function run(states: State[], start: number, c: Settings, model: Model) {
  check(c);
  const t0 = states[start].at;
  const q = units(c.qty),
    ledger = new Map<string, bigint>(),
    fills: Fill[] = [];
  let mid = 0n,
    previous = start,
    marked = 0n,
    hasMark = true;
  function at(t: number, from: number) {
    if (t > states.at(-1)!.at) return;
    const end = t === t0 ? start : locate(states, t),
      s = states[end];
    if (
      end < from ||
      s.epoch !== states[from].epoch ||
      !eligible(s.books, t, c)
    )
      return;
    for (let i = from + 1; i <= end; i++) {
      const prev = states[i - 1];
      if (prev.books.some((b) => !b || states[i].at - b.at > c.age)) return;
    }
    return { books: s.books, index: end };
  }
  if (c.slices > 1 && c.spacing < c.latency) return;
  for (let j = 0; j < c.slices; j++) {
    const decision = t0 + j * c.spacing;
    const d = at(decision, previous);
    if (!d) return;
    if (!j) mid = midpoint(d.books);
    const slice =
      q / BigInt(c.slices) + (BigInt(j) < q % BigInt(c.slices) ? 1n : 0n);
    const route = plan(depth(d.books, c, ledger), slice, c, model);
    const time = decision + c.latency;
    const arrival = at(time, d.index);
    if (!arrival) return;
    const legs = sweep(depth(arrival.books, c, ledger), route, c, time, ledger);
    previous = arrival.index;
    fills.push(...legs);
    const mark = at(time + c.horizon, previous);
    if (!mark) hasMark = false;
    else
      for (const f of legs)
        marked +=
          (midpoint(mark.books) - f.price * 10000n) *
            f.size *
            (c.buy ? 1n : -1n) -
          f.fee;
  }
  const summary = totals(fills, c, mid);
  return {
    ...summary,
    mid,
    model,
    fills,
    complete: summary.filled === q,
    markout: hasMark && summary.filled ? marked : null,
  };
}
export type Result = NonNullable<ReturnType<typeof run>>;
export const bp = (v: bigint, r: Result) =>
  (Number(v) * 10000) / Number(r.mid * r.filled);
