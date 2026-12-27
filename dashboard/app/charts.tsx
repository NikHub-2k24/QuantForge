import type { Candle, Frame, Level } from "./bars";
export { bars, type Frame } from "./bars";
export const fmt = (n: unknown, d = 2) =>
  n == null
    ? "—"
    : Number(n).toLocaleString("en-US", {
        minimumFractionDigits: d,
        maximumFractionDigits: d,
      });
export const clock = (t: number) => new Date(t).toISOString().slice(11, 23);
export function Plot({
  data,
  quote = "USD",
  fractions,
  down = false,
}: {
  data: Candle[] | number[];
  quote?: string;
  fractions?: number[];
  down?: boolean;
}) {
  if (!data.length) return <p>Waiting for observations</p>;
  const values = data.flatMap((v) =>
    typeof v === "number" ? [v] : [v.l, v.h],
  );
  const max = Math.max(...values),
    min = Math.min(...values),
    y = (p: number) => 10 + (160 * (max - p)) / (max - min || 1);
  const step = 800 / data.length;
  return (
    <div className="plot">
      <svg
        viewBox="0 0 800 180"
        preserveAspectRatio="none"
        role="img"
        aria-label={
          typeof data[0] === "number"
            ? down
              ? "Drawdown percentage"
              : "Equity USD"
            : "Trade candles " + quote
        }
      >
        {[10, 50, 90, 130, 170].map((i) => (
          <path key={i} d={"M0 " + i + "H800"} stroke="#26313b" />
        ))}
        {typeof data[0] === "number" ? (
          <polyline
            stroke={down ? "#ff827d" : "#47dab2"}
            fill="none"
            strokeWidth="2"
            points={(data as number[])
              .map((v, i) =>
                [
                  800 * (fractions?.[i] ?? i / (data.length - 1 || 1)),
                  y(v),
                ].join(","),
              )
              .join(" ")}
          />
        ) : (
          (data as Candle[]).map((b, i) => {
            const x = (i + 0.5) * step,
              color = b.c >= b.o ? "#47dab2" : "#ff827d";
            return (
              <g key={i} stroke={color}>
                <title>
                  {new Date(b.t).toISOString().slice(0, 19)} UTC · O {b.o} H{" "}
                  {b.h} L {b.l} C {b.c}
                </title>
                <line x1={x} x2={x} y1={y(b.h)} y2={y(b.l)} />
                <rect
                  x={x - step * 0.31}
                  width={step * 0.62}
                  y={y(Math.max(b.o, b.c))}
                  height={Math.max(1, Math.abs(y(b.c) - y(b.o)))}
                  fill={color}
                />
              </g>
            );
          })
        )}
      </svg>
      <aside>
        {[max, (max + min) / 2, min].map((n, i) => (
          <span key={i}>{fmt(n, down ? 3 : 2)}</span>
        ))}
      </aside>
    </div>
  );
}
export function Ladder({
  size,
  book,
  asset,
}: {
  book?: Frame | null;
  asset: string;
  size?: (s: string) => void;
}) {
  if (!book?.asks.length || !book.bids.length)
    return <p>Waiting for verified depth…</p>;
  const peak = Math.max(...book.asks.concat(book.bids).map((l) => +l.qty));
  const rows = (levels: Level[], side: string) =>
    levels.slice(0, 6).map((l) => (
      <div
        className={"row " + side}
        key={l.price}
        style={{ backgroundSize: (100 * +l.qty) / peak + "% 100%" }}
      >
        <span>{fmt(l.price)}</span>
        {size ? (
          <button
            className="level"
            title="Use displayed quantity"
            onClick={() => size(l.qty)}
          >
            {fmt(l.qty, 8)}
          </button>
        ) : (
          fmt(l.qty, 6)
        )}
      </div>
    ));
  return (
    <>
      <div className="row">
        Price USD <span>Size {asset}</span>
      </div>
      {rows(book.asks.slice(0, 6).reverse(), "sell")}
      <div className="row spread">
        Spread{" "}
        <strong>${fmt(+book.asks[0].price - +book.bids[0].price)}</strong>
      </div>
      {rows(book.bids, "buy")}
    </>
  );
}
