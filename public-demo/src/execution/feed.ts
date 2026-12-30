import { applyBook, decode } from "../market";
import type { Frame } from "../bars";
import { units } from "../wallet";
import type { Book, Level, Pair, Settings } from "./engine.ts";

export type EventRow = {
  i: number;
  venue: number;
  at: number;
  kind: "snapshot" | "update" | "gap";
  book?: Book;
};
export function normal(price: string, qty: string, i: number): Level {
  if (
    typeof price !== "string" ||
    typeof qty !== "string" ||
    !/^\d+(\.\d{1,8})?$/.test(qty)
  )
    throw Error("Invalid precision");
  const p = units(price),
    q = units(qty);
  if (
    !p ||
    p % BigInt(i ? 1000000 : 10000000) ||
    p > 10000000n * 100000000n ||
    q > 21000000n * 100000000n
  )
    throw Error("Invalid tick or size");
  return [p / 1000000n, q];
}
export function validate(b: Book, i: number) {
  if (
    !Number.isSafeInteger(b.at) ||
    b.at < 1e12 ||
    b.at > 9e12 ||
    (b.exchange !== null &&
      (!Number.isSafeInteger(b.exchange) ||
        b.exchange < 1e12 ||
        b.exchange > 9e12))
  )
    throw Error("Invalid timestamp");
  for (const side of [b.asks, b.bids]) {
    if (!Array.isArray(side) || !side.length || side.length > 10)
      throw Error("Invalid depth");
    side.forEach(([p, q], j) => {
      if (
        typeof p !== "bigint" ||
        typeof q !== "bigint" ||
        p <= 0n ||
        p > 1000000000n ||
        (!i && p % 10n) ||
        q <= 0n ||
        q > 21000000n * 100000000n ||
        (j && (side === b.asks ? p <= side[j - 1][0] : p >= side[j - 1][0]))
      )
        throw Error("Invalid level");
    });
  }
  if (b.asks[0][0] <= b.bids[0][0]) throw Error("Crossed venue");
}
export function eligible(
  pair: (Book | undefined)[],
  now: number,
  c: Settings,
): pair is Pair {
  return !!(
    pair[0] &&
    pair[1] &&
    pair.every((b) => b && now >= b.at && now - b.at <= c.age) &&
    Math.abs(pair[0].at - pair[1].at) <= c.skew
  );
}
export function coinbase() {
  const maps = [new Map<bigint, bigint>(), new Map<bigint, bigint>()];
  let ready = false;
  return (m: any, at: number) => {
    if (m.product_id !== "BTC-USD") throw Error("Product mismatch");
    function change(i: number, p: string, q: string) {
      const [x, y] = normal(p, q, 1);
      if (y) maps[i].set(x, y);
      else maps[i].delete(x);
      if (maps[i].size > 150000) throw Error("Book limit");
    }
    if (m.type === "snapshot") {
      maps.forEach((v, i) => {
        v.clear();
        for (const [p, q] of i ? m.asks : m.bids) change(i, p, q);
      });
      ready = true;
    } else {
      if (!ready || m.type !== "l2update") throw Error("Snapshot required");
      for (const [side, p, q] of m.changes) {
        if (!["buy", "sell"].includes(side)) throw Error("Side");
        change(side === "buy" ? 0 : 1, p, q);
      }
    }
    const [bids, asks] = maps.map((v, i) => {
      const out: Level[] = [];
      for (const row of v) {
        if (
          out.length === 10 &&
          (i ? row[0] >= out[9][0] : row[0] <= out[9][0])
        )
          continue;
        let j = 0;
        while (j < out.length && (i ? out[j][0] < row[0] : out[j][0] > row[0]))
          j++;
        out.splice(j, 0, row);
        if (out.length > 10) out.pop();
      }
      return out;
    });
    const book = {
      at,
      bids,
      asks,
      exchange: m.time ? Date.parse(m.time) : null,
    };
    validate(book, 1);
    return book;
  };
}
export function connect(
  venue: number,
  emit: (
    v: number,
    b: Book | undefined,
    status: string,
    snapshot: boolean,
  ) => void,
) {
  let ended = false,
    socket: WebSocket,
    delay = 2000,
    retry: number,
    last = 0;
  function open() {
    let frame: Frame | undefined,
      ready = false;
    const update = coinbase();
    last = Date.now();
    const ws = (socket = new WebSocket(
      venue ? "wss://ws-feed.exchange.coinbase.com" : "wss://ws.kraken.com/v2",
    ));
    ws.onopen = () =>
      ws.send(
        JSON.stringify(
          venue
            ? {
                type: "subscribe",
                product_ids: ["BTC-USD"],
                channels: ["level2_batch"],
              }
            : {
                method: "subscribe",
                params: {
                  channel: "book",
                  symbol: ["BTC/USD"],
                  depth: 10,
                  snapshot: true,
                },
              },
        ),
      );
    ws.onmessage = (e) => {
      if (ended || ws.readyState !== 1) return;
      const at = Date.now();
      try {
        if (e.data.length > 16000000) throw Error();
        const m = venue ? JSON.parse(e.data) : decode(e.data);
        if (m.type === "error" || m.success === false) throw Error();
        let b: Book;
        if (venue) {
          if (m.type === "subscriptions") return;
          b = update(m, at);
        } else {
          if (m.channel !== "book") return;
          const d = m.data[0];
          if (
            d.symbol !== "BTC/USD" ||
            !["snapshot", "update"].includes(m.type)
          )
            throw Error();
          frame = applyBook(frame, m);
          const side = (rows: Frame["asks"]) =>
            rows.map((r) => normal(r.price, r.qty, 0));
          b = {
            at,
            bids: side(frame.bids),
            asks: side(frame.asks),
            exchange: d.timestamp ? Date.parse(d.timestamp) : null,
          };
          validate(b, 0);
        }
        if (ready && m.type === "snapshot")
          emit(venue, undefined, "Resync", false);
        last = at;
        ready = true;
        delay = 2000;
        emit(
          venue,
          b,
          venue ? "Batch · no CRC" : "CRC verified",
          m.type === "snapshot",
        );
      } catch {
        emit(venue, undefined, "Integrity failure", false);
        ws.close();
      }
    };
    ws.onclose = () => {
      if (ended) return;
      emit(venue, undefined, "Unavailable · retrying", false);
      retry = window.setTimeout(open, delay);
      delay = Math.min(60000, delay * 2);
    };
  }
  open();
  const watch = setInterval(() => {
    if (Date.now() - last > 10000 && socket.readyState < 2) {
      emit(venue, undefined, "Stale", false);
      socket.close();
    }
  }, 500);
  return () => {
    ended = true;
    clearTimeout(retry);
    clearInterval(watch);
    socket.close();
  };
}
