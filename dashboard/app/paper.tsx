import { useEffect, useState } from "react";
import { fmt, type Frame } from "./charts";
const scale = BigInt(100000000),
  zero = BigInt(0);
function units(s: string) {
  if (!/^\d{1,12}(\.\d{1,8})?$/.test(s)) return zero;
  const [a, b = ""] = s.split(".");
  return BigInt(a) * scale + BigInt(b.padEnd(8, "0"));
}
const start = {
  cash: units("10000"),
  qty: zero,
  fees: zero,
  message: "No orders yet",
};
function display(n: bigint, d = 2) {
  return fmt(Number(n) / Number(scale), d);
}
type Order = { buy: boolean; qty: bigint; time: number };
function fill(wallet: typeof start, order: Order, book: Frame) {
  let left = order.qty,
    raw = zero;
  for (const level of order.buy ? book.asks : book.bids) {
    const price = units(level.price),
      size = units(level.qty);
    if (price <= zero || size <= zero) break;
    const take = size < left ? size : left;
    raw += price * take;
    left -= take;
    if (!left) break;
  }
  const amount = (raw + (order.buy ? scale - BigInt(1) : zero)) / scale;
  const fee = (amount * BigInt(26) + BigInt(9999)) / BigInt(10000);
  const cash = wallet.cash + (order.buy ? -amount : amount) - fee,
    qty = wallet.qty + (order.buy ? order.qty : -order.qty);
  if (left || !amount || cash < zero || qty < zero)
    return {
      ...wallet,
      message: "Rejected · insufficient depth, cash or inventory",
    };
  return {
    cash,
    qty,
    fees: wallet.fees + fee,
    message:
      (order.buy ? "Bought " : "Sold ") +
      display(order.qty, 8) +
      " at " +
      display(raw / order.qty) +
      " USD · " +
      new Date(book.time).toISOString(),
  };
}
export function Paper({ book, pair }: { book?: Frame; pair: string }) {
  const [wallet, set] = useState(start),
    [order, submit] = useState<Order>(),
    [amount, input] = useState("0.001");
  useEffect(() => {
    if (!order) return;
    if (!book || book.time - order.time > 10000) {
      set((w) => ({ ...w, message: "Cancelled · feed interrupted" }));
      submit(undefined);
    } else if (book.time > order.time) {
      set((w) => fill(w, order, book));
      submit(undefined);
    }
  }, [order, book]);
  const bid = units(book?.bids[0]?.price ?? "");
  const equity = wallet.cash + (wallet.qty * bid) / scale;
  return (
    <section>
      <h2>
        Paper trading · {pair} <em>Simulation only</em>
      </h2>
      <div className="row">
        <span>Cash ${display(wallet.cash)}</span>
        <span>Position {display(wallet.qty, 8)}</span>
        <span>Fees ${display(wallet.fees)}</span>
        <strong>
          {bid
            ? "Equity $" +
              display(equity) +
              " · P&L $" +
              display(equity - start.cash)
            : "Mark unavailable"}
        </strong>
      </div>
      <div className="title">
        <input
          aria-label="Paper quantity"
          value={amount}
          onChange={(e) => input(e.target.value)}
        />
        {[true, false].map((buy) => (
          <button
            key={String(buy)}
            disabled={!book || !!order || !units(amount)}
            onClick={() =>
              book && submit({ buy, qty: units(amount), time: book.time })
            }
          >
            {buy ? "Paper buy" : "Paper sell"}
          </button>
        ))}
        {order ? "Waiting for next book…" : wallet.message}
      </div>
      <small>
        Next observed Kraken depth · Fill or kill · 26 bp fee · Bid mark ·
        $10,000 virtual cash resets on leaving this market
      </small>
    </section>
  );
}
export function SaveSession({ pair }: { pair: string }) {
  const [message, set] = useState(""),
    [busy, working] = useState(false);
  async function record() {
    working(true);
    set("Recording an independent Kraken stream…");
    try {
      const r = await fetch("/api/session", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(pair),
      });
      if (!r.ok) throw Error();
      const { digest } = await r.json();
      set(
        "Saved " +
          digest.slice(0, 8) +
          " · Open Historical Recorded Data and select this session",
      );
    } catch {
      set("Unable to save. Check the recorder and Kraken connection.");
    } finally {
      working(false);
    }
  }
  return (
    <div className="title">
      <button disabled={busy} onClick={record}>
        Save next 15 seconds
      </button>
      {message}
    </div>
  );
}
