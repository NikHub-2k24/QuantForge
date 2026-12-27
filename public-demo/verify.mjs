import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";
import { bars, simulate } from "./engine.js";
const ticks = JSON.parse(readFileSync("ticks.json"));
const original = readFileSync("../fixtures/synthetic_btcusd.jsonl", "utf8")
  .trim()
  .split("\n")
  .slice(1)
  .map((x) => JSON.parse(x))
  .filter((e) => e.payload.kind === "trade")
  .map((e) => [
    Math.round((e.exchange_ts_ns - 1767225600000000000) / 1e6),
    Math.round(+e.payload.price * 10),
    Math.round(+e.payload.qty * 1e6),
  ]);
assert.deepEqual(ticks, original);
let checks = 0;
const cases = [1, 2, 5].map((step) => [10, bars(ticks, step)]);
cases.push([
  100000,
  bars(ticks, 1).map((b) => ({ o: b.o + 123, c: b.c + 123 })),
]);
for (const file of process.argv.slice(2)) {
  const result = JSON.parse(readFileSync(file)).result;
  const rows = result[Object.keys(result).find((k) => k !== "last")].slice(
    0,
    -1,
  );
  cases.push([
    100000,
    rows.map((r) => ({
      o: Math.round(+r[1] * 1e5),
      c: Math.round(+r[4] * 1e5),
    })),
  ]);
}
for (const [scale, rows] of cases) {
  for (const [kind, id] of [
    ["trend", 1],
    ["revert", -1],
    ["hold", 0],
  ]) {
    for (const [capital, allocation, fast, slow, fee, slip] of [
      [10000, 90, 5, 15, 10, 2],
      [1, 1, 1, 3, 500, 500],
      [10000000, 100, 3, 8, 0, 0],
    ]) {
      const cfg = { capital, allocation, fast, slow, fee, slip };
      const input = [
        ...Object.values(cfg),
        id,
        scale,
        ...rows.flatMap((r) => [r.o, r.c]),
      ].join(" ");
      const expected = execFileSync("./reference-bin", {
        input,
        encoding: "utf8",
      })
        .trim()
        .split("\n");
      const r = simulate(rows, cfg, kind, scale);
      const actual = r.curve.map((eq, i) => {
        const fills = r.fills.filter((f) => f.i <= i);
        return [
          eq,
          r.drawdown[i],
          fills.reduce((s, f) => s + f.charge, 0n),
          fills.length,
        ].join(" ");
      });
      assert.deepEqual(actual, expected);
      checks += actual.length;
    }
  }
}
console.log("Rust parity verified for", checks, "portfolio marks");
