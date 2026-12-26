export type Level = { price: string; qty: string };
export type Frame = {
  time: number;
  trade: string | null;
  bids: Level[];
  asks: Level[];
};
export type Candle = { o: number; c: number; h: number; l: number; t: number };
export function bars(frames: Pick<Frame, "time" | "trade">[], seconds: number) {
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
  }
  return bins.slice(-100);
}
