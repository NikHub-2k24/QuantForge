import type { Candle } from "./bars";
export const defaults = {
  SMA: 20,
  EMA: 50,
  RSI: 0,
  MACD: 0,
  Bands: 0,
  VWAP: 0,
  Volume: 1,
};
type Output = { label: string; color: string; values: number[]; pane: number };
function ema(xs: number[], n: number) {
  let value = 0,
    count = 0;
  return xs.map((x) => {
    if (!Number.isFinite(x)) return NaN;
    count++;
    if (count <= n) value += x / n;
    else value += ((x - value) * 2) / (n + 1);
    return count < n ? NaN : value;
  });
}
export function studies(data: Candle[], config: typeof defaults) {
  const xs = data.map((b) => b.c),
    lines: Output[] = [];
  function add(label: string, color: string, values: number[], pane = 0) {
    lines.push({ label, color, values, pane });
  }
  for (const n of new Set([config.SMA, config.Bands])) {
    if (!n) continue;
    const mean = xs.map((_, i) =>
      i < n - 1
        ? NaN
        : xs.slice(i - n + 1, i + 1).reduce((a, b) => a + b, 0) / n,
    );
    if (n === config.SMA) add("SMA " + n, "#f7b955", mean);
    if (n === config.Bands) {
      const spread = mean.map(
        (m, i) =>
          2 *
          Math.sqrt(
            xs.slice(i - n + 1, i + 1).reduce((s, x) => s + (x - m) ** 2, 0) /
              n,
          ),
      );
      add(
        "BB +2σ",
        "#6ba1ff",
        mean.map((m, i) => m + spread[i]),
      );
      add(
        "BB −2σ",
        "#6ba1ff",
        mean.map((m, i) => m - spread[i]),
      );
    }
  }
  if (config.EMA) add("EMA " + config.EMA, "#ae93ff", ema(xs, config.EMA));
  if (config.VWAP) {
    let pv = 0,
      v = 0;
    add(
      "VWAP · HLC3",
      "#67ceff",
      data.map((b) => {
        const weight = b.v ?? 0;
        pv += (weight * (b.h + b.l + b.c)) / 3;
        v += weight;
        return v ? pv / v : NaN;
      }),
    );
  }
  if (config.RSI) {
    const n = config.RSI;
    let up = 0,
      down = 0;
    add(
      "RSI " + n,
      "#d3a3ff",
      xs.map((x, i) => {
        if (!i) return NaN;
        const d = x - xs[i - 1],
          k = i <= n ? 1 : (n - 1) / n;
        up = k * up + Math.max(0, d) / n;
        down = k * down + Math.max(0, -d) / n;
        return i < n || !(up + down) ? NaN : (100 * up) / (up + down);
      }),
      1,
    );
  }
  if (config.MACD) {
    const slow = ema(xs, 26),
      diff = ema(xs, 12).map((x, i) => x - slow[i]),
      pane = config.RSI ? 2 : 1;
    add("MACD 12/26", "#74afff", diff, pane);
    add("Signal " + config.MACD, "#f5b052", ema(diff, config.MACD), pane);
  }
  return lines;
}
