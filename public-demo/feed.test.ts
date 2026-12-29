import assert from 'node:assert/strict'
import {coinbase,eligible,normal,validate} from './src/execution/feed'
import {defaults} from './src/execution/engine'
const at=1767225600000
const snapshot={type:"snapshot",product_id:"BTC-USD",bids:[["99.10","1"]],asks:[["102","1"],["101","2"]]}
const update={type:"l2update",product_id:"BTC-USD",changes:[["sell","101","0"],["buy","99.1","2"]]}
const apply=coinbase()
assert.throws(()=>apply(update,at))
const b=apply(snapshot,at),b2=apply(update,at+200)
assert.equal(b2.asks[0][0],10200n)
assert.equal(b2.bids[0][1],200000000n)
assert(eligible([b,b2],at+200,defaults))
assert(!eligible([b,b2],at+200,{...defaults,skew:100}))
assert(!eligible([b,b2],at+3000,defaults))
assert(!eligible([b,undefined],at,defaults))
assert.throws(()=>normal("1.01","1",0))
assert.throws(()=>validate({...b,bids:b.asks},1))
console.log("Feed normalization and quality gates passed")
