import {bars,means,simulate} from "./engine.js";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
const ticks=JSON.parse(readFileSync("ticks.json"));
assert.equal(ticks.length,286);
assert.deepEqual(means([{c:2},{c:4}],2),[null,3]);
const cfg={capital:10000,fast:5,slow:15,allocation:90,fee:10,slip:2};
const gap=bars([[0,100,1],[3000,200,1],[3100,210,1]],1);
assert.equal(gap.length,2);
assert.equal(simulate(gap,{...cfg,fee:0,slip:0},"hold").final,1045000000000n);
for(const step of [1,2,5]){
  const rows=bars(ticks,step);
  for(const kind of ["trend","hold","revert"]){
    const r=simulate(rows,cfg,kind);
    assert.deepEqual(simulate(rows.slice(0,19),cfg,kind).curve,r.curve.slice(0,19));
    assert.ok(r.fills.every(x=>x.cash>=0n&&x.i>0));
  }
}
