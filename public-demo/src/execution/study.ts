import { run, bp, locate, type State } from "./replay";
import { type Settings, midpoint } from "./engine";
import { units } from "../wallet";
import { eligible } from "./feed";
export function percentile(x: number[], p: number) {
  return x.length
    ? [...x].sort((a, b) => a - b)[Math.max(0, Math.ceil(p * x.length) - 1)]
    : null;
}
export function study(states: State[], c: Settings) {
  const first = states[0].at,
    last = states.at(-1)!.at;
  const stride = Math.max(250, Math.ceil((last - first + 1) / 60));
  const samples: number[] = [];
  for (let t = first; t <= last; t += stride) {
    const i = locate(states, t);
    if (i >= 0 && samples.at(-1) !== i) samples.push(i);
  }
  const q = units(c.qty);
  const cases: { axis: string; x: number; cfg: Settings }[] = [];
  function add(axis: string, x: number, opts: Partial<Settings> = {}) {
    cases.push({ axis, x, cfg: { ...c, ...opts } });
  }
  add("Baseline", 0);
  for (const ms of [0, 25, 50, 100, 250, 500, 1000])
    add("Latency ms", ms, { latency: ms });
  for (const fee of [0, 5, 10, 15, 20, 25, 30, 40, 50, 75, 100])
    add("Coinbase fee bp", fee, { fees: [c.fees[0], fee] });
  for (const cut of [0, 10, 25, 50, 75, 90])
    add("Both haircut %", cut, { cuts: [cut, cut] });
  for (const factor of [25, 50, 100, 150, 200, 400]) {
    const size = (q * BigInt(factor)) / 100n;
    if (size >= BigInt(c.slices) && size <= 1000000000000n)
      add("Size %", factor, { qty: (Number(size) / 1e8).toFixed(8) });
  }
  // Observed trailing movement measured before decision, never future returns.
  const regimes = samples.map((i) => {
    const j = locate(states, states[i].at - 1000),
      a = states[i],
      b = states[j];
    if (
      !b ||
      b.epoch !== a.epoch ||
      !eligible(a.books, a.at, c) ||
      !eligible(b.books, a.at - 1000, c)
    )
      return null;
    return Math.abs(
      (Number(midpoint(a.books) - midpoint(b.books)) * 10000) /
        Number(midpoint(b.books)),
    );
  });
  // Root sum of squared returns on a fixed 250 ms grid over the preceding second.
  const realized = samples.map((i) => {
    let prev = 0n,
      ss = 0;
    for (let step = 4; step >= 0; step--) {
      const at = states[i].at - step * 250;
      const s = states[locate(states, at)];
      if (!s || s.epoch !== states[i].epoch || !eligible(s.books, at, c))
        return null;
      const price = midpoint(s.books);
      if (prev)
        ss += Math.pow((Number(price - prev) / Number(prev)) * 10000, 2);
      prev = price;
    }
    return Math.sqrt(ss);
  });
  const rows = cases.map(({ axis, x, cfg }) => {
    const costs: number[] = [],
      savings: number[] = [],
      single: number[] = [],
      observations: any[] = [];
    let valid = 0;
    samples.forEach((i, k) => {
      const r = run(states, i, cfg, "Fee-aware");
      if (!r) return;
      valid++;
      const b = run(states, i, cfg, "Best single")!;
      if (r.complete) costs.push(bp(r.cost, r));
      if (b.complete) single.push(bp(b.cost, b));
      const saving = b.complete && r.complete ? bp(b.cost - r.cost, r) : null;
      if (saving !== null) savings.push(saving);
      if (axis === "Baseline")
        observations.push({
          i,
          at: states[i].at,
          move: regimes[k],
          volatility: realized[k],
          saving,
          cost: r.complete ? bp(r.cost, r) : null,
        });
    });
    return {
      axis,
      x,
      valid,
      full: costs.length,
      paired: savings.length,
      cost: percentile(costs, 0.5),
      p95: percentile(costs, 0.95),
      single: percentile(single, 0.5),
      saving: percentile(savings, 0.5),
      observations,
    };
  });
  return { first, last, stride, count: samples.length, rows };
}
