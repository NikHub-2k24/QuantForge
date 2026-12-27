import { useEffect, useState } from "react";
import { fmt, type Frame } from "./charts";
import { start, units, display, fill, scale, type Order } from "./wallet";
export function Paper({
  book,
  pair,
  amount,
  input,
}: {
  amount: string;
  input: (s: string) => void;
  book?: Frame;
  pair: string;
}) {
  const [wallet, set] = useState(start),
    [order, submit] = useState<Order>(),
    [fills, filter] = useState(false);
  useEffect(() => {
    if (!order) return;
    if (!book || book.time - order.time > 10000) {
      set((w) => ({
        ...w,
        history: [{ ...order, status: "Cancelled" }, ...w.history].slice(
          0,
          200,
        ),
        message: "Cancelled · feed interrupted",
      }));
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
      <div className="row">
        <span>Realized ${display(wallet.realized)}</span>
        <span>
          Unrealized{" "}
          {bid ? "$" + display(equity - wallet.cash - wallet.cost) : "—"}
        </span>
        <span>Cost basis ${display(wallet.cost)}</span>
        <button
          disabled={!!order}
          onClick={() => {
            if (confirm("Reset virtual cash, position and history?"))
              set(start);
          }}
        >
          Reset portfolio
        </button>
      </div>
      <div className="inline">
        <label>
          Market · fill or kill · {pair.split("/")[0]} quantity
          <input
            aria-label="Paper quantity"
            value={amount}
            onChange={(e) => input(e.target.value)}
          />
        </label>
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
      <div className="tabs">
        <button aria-pressed={!fills} onClick={() => filter(false)}>
          Order history
        </button>
        <button aria-pressed={fills} onClick={() => filter(true)}>
          Execution history
        </button>
      </div>
      {wallet.history.length > 0 && (
        <div className="scroll">
          <table>
            <thead>
              <tr>
                {[
                  "Order UTC",
                  "Side",
                  "Quantity",
                  "State",
                  "Fill UTC",
                  "Avg price",
                  "Fee",
                ].map((h) => (
                  <th key={h}>{h}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {wallet.history
                .filter((x) => !fills || x.at)
                .map((x, i) => (
                  <tr key={i}>
                    <td>{new Date(x.time).toISOString()}</td>
                    <td className={x.buy ? "buy" : "sell"}>
                      {x.buy ? "Buy" : "Sell"}
                    </td>
                    <td>{display(x.qty, 8)}</td>
                    <td>{x.status}</td>
                    <td>{x.at ? new Date(x.at).toISOString() : "—"}</td>
                    <td>{x.price ? display(x.price) : "—"}</td>
                    <td>{x.fee ? display(x.fee, 6) : "—"}</td>
                  </tr>
                ))}
            </tbody>
          </table>
        </div>
      )}
      <small>
        Latest 200 orders · Click a depth quantity to prefill size. Next
        observed Kraken depth · Fill or kill · 26 bp fee · Bid mark · $10,000
        virtual cash resets on leaving this market
      </small>
    </section>
  );
}
export function SaveSession({
  pair,
  done,
}: {
  pair: string;
  done?: () => void;
}) {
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
      done?.();
      set(
        "Saved " +
          digest.slice(0, 8) +
          " · Open Historical Replay and select this session",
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
