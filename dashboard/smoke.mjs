import assert from "node:assert/strict";
const api = "http://127.0.0.1:3000/api/";
const get = async (path) => (await fetch(api + path)).json();
assert.equal((await get("health")).trading_enabled, false);
const catalog = await get("datasets");
const fixture = catalog.datasets.find((d) => d.synthetic);
const query = "?dataset=" + fixture.digest;
const recording = await get("replay" + query);
assert.ok(recording.header.is_synthetic && recording.frames.length);
const run = (strategy, fast = 5) =>
  fetch(api + "backtest" + query, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      strategy,
      fast,
      slow: 16,
      allocation: 50,
      fee: 26,
      latency: 0,
      slippage: 1,
    }),
  });
assert.equal((await run("cross", 16)).status, 422);
for (const strategy of ["cross", "hold"]) {
  const { report, curve } = await (await run(strategy)).json();
  assert.equal(report.input_sha256, recording.digest);
  assert.ok(curve.length && report.fills.length);
  assert.ok(report.fills.every((f) => f.origin === "simulated_model"));
}
console.log("Verified replay, validation and both simulations through Next.js");

// A late trade belongs in its original UTC candle, only once received.
const { bars } = await import("./app/bars.ts");
const frames = [
  { time: 800, trade: "102" },
  { time: 1000, trade: "103" },
  { time: 300, trade: "99" },
  { time: 800, trade: "100" },
];
assert.equal(bars(frames.slice(0, 2), 1)[0].o, 102);
assert.deepEqual(bars(frames, 1), [
  { t: 0, o: 99, h: 102, l: 99, c: 100 },
  { t: 1000, o: 103, h: 103, l: 103, c: 103 },
]);

// Requests made by a browser advertise compression. Buffering SSE can hide
// the connection state for minutes even when the upstream is healthy.
const stream = await fetch(api + "live?symbol=ETH%2FUSD", {
  signal: AbortSignal.timeout(8000),
});
assert.equal(stream.status, 200);
const reader = stream.body.getReader();
let message = "";
const decoder = new TextDecoder();
while (!message.includes("\n\n")) {
  const part = await reader.read();
  assert.ok(!part.done);
  message += decoder.decode(part.value, { stream: true });
}
assert.ok(JSON.parse(message.split("\n")[0].slice(6)).status);
await reader.cancel();
const history = catalog.datasets.filter((d) => !d.synthetic);
if (!history.length) assert.equal((await fetch(api + "timeline")).status, 404);
for (const d of history) {
  const timeline = await get("timeline?dataset=" + d.digest);
  assert.equal(timeline.digest, d.digest);
  assert.equal(timeline.times.length, d.count);
  const query =
    "?dataset=" + d.digest + "&from=" + timeline.times[1] + "&to=" + d.last;
  const selected = await get("timeline" + query);
  assert.equal(selected.times[0], timeline.times[1]);
  const res = await fetch(api + "backtest" + query, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      strategy: "hold",
      fast: 5,
      slow: 16,
      allocation:
        d.symbol === "BTC/USD" ? 50 : d.symbol === "ETH/USD" ? 2 : 0.1,
      latency: 0,
      fee: 26,
      slippage: 0,
    }),
  });
  assert.equal(res.status, 200);
  const result = await res.json();
  assert.equal(result.window.start, selected.start);
  assert.equal(result.report.input_sha256, d.digest);
  assert.equal(result.report.symbol, d.symbol);
  assert.equal(result.report.is_synthetic_data, false);
}
console.log(
  "Verified unbuffered status and recording selection",
  history.length,
);
const long = bars(
  Array.from({ length: 1600 }, (_, i) => ({
    time: i * 1000,
    trade: String(i + 1),
  })),
  1,
);
assert.ok(long.length <= 600);
assert.equal(long[0].o, 1);
assert.equal(long.at(-1).c, 1600);
if (process.env.QF_HISTORY_TEST === "1") {
  const data = await get("history");
  assert.ok(data.datasets.length);
  for (const d of data.datasets) {
    const response = await fetch(api + "history", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        id: d.id,
        start: d.start,
        end: d.end,
        frame: d.frame === "1m" ? "1h" : d.frame,
        capital: 10000,
        fee: 10,
        slip: 2,
        fast: 10,
        slow: 30,
      }),
    });
    const report = await response.json();
    assert.ok(report.chart.length && report.chart.length <= 600);
    assert.ok(report.hold.trades === 1 && Number.isFinite(report.cross.pct));
  }
  console.log("Verified candle datasets", data.datasets.length);
}
const { studies, defaults } = await import("./app/indicators.ts");
const inputs = Array.from({ length: 60 }, (_, i) => ({
  t: i * 1000,
  o: i + 1,
  c: i + 1,
  h: i + 1,
  l: i + 1,
  v: 1,
}));
const config = {
  ...defaults,
  SMA: 3,
  EMA: 3,
  RSI: 14,
  MACD: 9,
  Bands: 20,
  VWAP: 1,
};
const lines = studies(inputs, config);
for (const [i, line] of studies(inputs.slice(0, 40), config).entries())
  assert.deepEqual(lines[i].values.slice(0, 40), line.values);
assert.ok(Number.isNaN(lines[0].values[1]));
assert.equal(lines[0].values[2], 2);
assert.equal(lines.find((l) => l.label.startsWith("RSI")).values[14], 100);
assert.equal(lines.find((l) => l.label.startsWith("VWAP")).values[59], 30.5);
const { start, units, fill } = await import("./app/wallet.ts");
const depth = {
  time: 2,
  bids: [{ price: "110", qty: "2" }],
  asks: [
    { price: "99", qty: "1" },
    { price: "101", qty: "1" },
  ],
};
const order = { buy: true, qty: units("2"), time: 1 };
const bought = fill(start, order, depth);
assert.equal(bought.cost, units("200.52"));
assert.equal(
  fill(start, { ...order, qty: units("3") }, depth).cash,
  start.cash,
);
const partial = fill(bought, { ...order, buy: false, qty: units("1") }, depth);
assert.equal(partial.realized, units("9.454"));
const sold = fill(partial, { ...order, buy: false, qty: units("1") }, depth);
assert.equal(sold.cost, BigInt(0));
assert.equal(sold.realized, sold.cash - start.cash);

const page = await fetch(new URL("/", api));
assert.equal(page.status, 200);
assert.equal(page.headers.get("x-frame-options"), "DENY");
assert.equal(page.headers.get("x-content-type-options"), "nosniff");
assert.equal(page.headers.get("referrer-policy"), "no-referrer");
const policy = page.headers.get("content-security-policy");
assert.match(policy, /frame-ancestors 'none'/);
const nonce = policy.match(/'nonce-([^']+)'/)[1];
assert.ok((await page.text()).includes('nonce="' + nonce + '"'));
assert.equal((await fetch(api + "health", { headers: { Origin: "https://example.invalid" } })).status, 403);
assert.equal((await fetch(api + "history", {
  method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify("a".repeat(65536)),
})).status, 413);
console.log("Verified browser protections and request limit");
