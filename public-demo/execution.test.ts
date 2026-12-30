import assert from "node:assert/strict";
import {
  plan,
  defaults,
  sweep,
  totals,
  depth,
  check,
} from "./src/execution/engine.ts";
for (const buy of [true, false])
  for (const cut of [0, 50, 100])
    for (const fee of [0, 100])
      for (const n of [1, 3]) {
        const c = {
          ...defaults,
          buy,
          cuts: [cut, 0],
          min: ["0.0000000" + n, "0.00000002"],
          floor: [0, 0],
          fees: [fee, 5],
        };
        check(c);
        const side = buy ? "asks" : "bids";
        const b = depth(
          [100n, 101n].map((p) => ({
            [side]: [
              [p, 3n],
              [p + (buy ? 4n : -4n), 5n],
            ],
          })) as any,
          c,
        );
        for (let q = 1n; q <= 18n; q++) {
          const calc = (sizes: bigint[]) =>
            totals(sweep(b, sizes, c, 0), c, 0n);
          const r = calc(plan(b, q, c, "Fee-aware"));
          let top = 0n,
            score = 0n;
          for (let a = 0n; a <= q; a++)
            for (let z = 0n; z <= q - a; z++) {
              if (
                (a && a < BigInt(n)) ||
                (z && z < 2n) ||
                a > b[0][0][1] + b[0][1][1] ||
                z > 8n
              )
                continue;
              const value = [a, z].reduce(
                (s, x, i) =>
                  s +
                  (x * b[i][0][0] +
                    (x > b[i][0][1] ? x - b[i][0][1] : 0n) * (buy ? 4n : -4n)) *
                    BigInt((buy ? 10000 : -10000) + c.fees[i]),
                0n,
              );
              if (a + z > top || (a + z === top && value < score)) {
                top = a + z;
                score = value;
              }
            }
          assert.deepEqual([r.filled, r.cost], [top, score]);
          assert.equal(
            calc(plan(b, q, c, "Best single")).filled,
            (q <= 8n && q >= 2n) || (q === 1n && n === 1 && cut < 100) ? q : 0n,
          );
        }
      }
console.log("432 exhaustive two-venue comparisons passed");
