export type Level = { price: string; qty: string };
export type Frame = {
  time: number;
  trade: string | null;
  qty?: string;
  bids: Level[];
  asks: Level[];
};
export type Candle = {
  v?: number;
  o: number;
  c: number;
  h: number;
  l: number;
  t: number;
};
export function bars(
  frames: Pick<Frame, "time" | "trade" | "qty">[],
  seconds: number,
) {
  const bins: Candle[] = [];
  // Sort only trades received so far. Stable ties keep receipt order.
  const trades = frames
    .filter((f) => f.trade !== null)
    .sort((a, b) => a.time - b.time);
  for (const f of trades) {
    const t = Math.floor(f.time / (seconds * 1000)) * seconds * 1000,
      p = Number(f.trade),
      b = bins.at(-1);
    if (!b || b.t !== t) bins.push({ t, o: p, h: p, l: p, c: p });
    else {
      b.c = p;
      b.h = Math.max(b.h, p);
      b.l = Math.min(b.l, p);
    }
    if (f.qty !== undefined) {
      const bin = bins[bins.length - 1];
      bin.v = (bin.v ?? 0) + Number(f.qty);
    }
  }
  if (bins.length <= 600) return bins;
  const stride = Math.ceil(bins.length / 600);
  const result: Candle[] = [];
  bins.forEach((b, i) => {
    if (i % stride === 0) result.push({ ...b });
    else {
      const current = result[result.length - 1];
      current.h = Math.max(current.h, b.h);
      current.l = Math.min(current.l, b.l);
      current.c = b.c;
      if (b.v !== undefined) current.v = (current.v ?? 0) + b.v;
    }
  });
  return result;
}
