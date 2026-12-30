import assert from "node:assert/strict";
import { coinbase, eligible, normal, validate } from "./src/execution/feed";
import { defaults } from "./src/execution/engine";
const at = 1767225600000;
const snapshot = {
  type: "snapshot",
  product_id: "BTC-USD",
  bids: [["99.10", "1"]],
  asks: [
    ["102", "1"],
    ["101", "2"],
  ],
};
const update = {
  type: "l2update",
  product_id: "BTC-USD",
  changes: [
    ["sell", "101", "0"],
    ["buy", "99.1", "2"],
  ],
};
const apply = coinbase();
assert.throws(() => apply(update, at));
const b = apply(snapshot, at),
  b2 = apply(update, at + 200);
assert.equal(b2.asks[0][0], 10200n);
assert.equal(b2.bids[0][1], 200000000n);
assert(eligible([b, b2], at + 200, defaults));
assert(!eligible([b, b2], at + 200, { ...defaults, skew: 100 }));
assert(!eligible([b, b2], at + 3000, defaults));
assert(!eligible([b, undefined], at, defaults));
assert.throws(() => normal("1.01", "1", 0));
assert.throws(() => validate({ ...b, bids: b.asks }, 1));
console.log("Feed normalization and quality gates passed");
import { reconstruct, run } from "./src/execution/replay";
import { seal, parse, portable, encode } from "./src/execution/storage";
const rows = [b, b, b2, b2].map((book, i) => ({
  i,
  venue: i % 2,
  at: book.at,
  kind: i < 2 ? "snapshot" : "update",
  book,
})) as any;
const states = reconstruct(rows);
const cfg = { ...defaults, qty: "1", horizon: 200 };
const instant = run(states, 1, cfg, "Kraken")!;
assert.equal(instant.fills[0].price, 10100n);
assert.equal(
  run(states, 1, { ...cfg, latency: 200 }, "Kraken")!.fills[0].price,
  10200n,
);
assert.equal(run(states, 1, { ...cfg, latency: 201 }, "Kraken"), undefined);
assert.equal(instant.markout !== null, true);
assert.throws(() => reconstruct(rows.slice(1)));
const gap = reconstruct([
  ...rows.slice(0, 2),
  { at: at + 100, venue: 0, i: 2, kind: "gap" },
  { ...rows[2], kind: "snapshot", i: 3 },
]);
assert(!run(gap, 1, { ...cfg, latency: 200 }, "Kraken"));
const same = reconstruct(
  rows.map((r: any) => ({ ...r, book: { ...b, at: r.at } })),
);
assert.equal(
  run(same, 1, { ...cfg, slices: 2, qty: "5", spacing: 200 }, "Kraken")!.filled,
  300000000n,
);
const file = encode(portable(await seal(rows, "fixture")));
assert.deepEqual(reconstruct((await parse(file)).rows), states);
await assert.rejects(parse(file.replace("10100", "10110")));
await assert.rejects(parse("{}"));
console.log("Replay, TWAP, integrity and chronological checks passed");
import { study, percentile } from "./src/execution/study";
import { fixture } from "./src/execution/fixture";
const timeline = reconstruct((await fixture()).rows);
const batch = study(timeline, defaults);
assert(batch.count <= 60 && batch.rows.length === 31);
assert.deepEqual(batch, study(timeline, defaults));
assert.equal(percentile([], 0.5), null);
assert.equal(percentile([9, 5, 6], 0.5), 6);
console.log("Deterministic batch and percentiles passed");
const tied = reconstruct([
  ...rows.slice(0, 2),
  { ...rows[2], at, book: { ...b2, at } },
]);
assert.equal(run(tied, 1, cfg, "Kraken")!.fills[0].price, 10100n);
assert.equal(run(tied, 2, cfg, "Kraken")!.fills[0].price, 10200n);
assert.equal(run(tied, 1, cfg, "Kraken")!.markout, null);
assert.throws(() => reconstruct([rows[0], rows[2]]));
assert.equal(
  run(states, 1, { ...cfg, floor: [200000, 100] }, "Kraken")!.filled,
  0n,
);
assert.equal(
  run(states, 1, { ...cfg, fees: [1, 0] }, "Kraken")!.fees,
  10100n * 100000000n,
);
assert.equal(
  run(states, 1, { ...cfg, buy: false }, "Kraken")!.fills[0].price,
  9910n,
);
const thin = {
  ...cfg,
  qty: "0.000001",
  min: ["0.000001", "0.000001"],
  floor: [0, 0],
};
assert.equal(run(states, 1, thin, "Equal split")!.filled, 0n);
assert.equal(run(states, 1, thin, "Fee-aware")!.filled, 100n);
assert.equal(
  run(states, 1, { ...cfg, cuts: [100, 100] }, "Fee-aware")!.filled,
  0n,
);
