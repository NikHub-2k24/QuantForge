import { useEffect, useState } from "react";
import { get, set } from "idb-keyval";
import type { Candle, Level, Frame } from "./bars";
import ticks from "../ticks.json";
import { bars } from "../engine.js";

export const pairs = ["BTC/USD", "ETH/USD", "SOL/USD"];
export const intervals = [1, 5, 15, 30, 60, 240, 1440];
export const keyFor = (pair: string, period: number) =>
  "kraken:" + pair + ":" + period;
export const endpoint = (pair: string, period: number) =>
  "https://api.kraken.com/0/public/OHLC?pair=" +
  pair.replace("/", "").replace("BTC", "XBT") +
  "&interval=" +
  period;
export const fixture = (step: number): Candle[] =>
  bars(ticks, step).map((b) => ({
    t: 1767225600000 + b.t * 1000,
    o: b.o / 10,
    c: b.c / 10,
    h: b.h / 10,
    l: b.l / 10,
    v: b.v / 1e6,
  }));

export function parseHistory(data: any, period: number, pair: string) {
  const symbol = Object.keys(data.result ?? {}).find((k) => k !== "last");
  const normalized =
    { XXBTZUSD: "BTCUSD", XETHZUSD: "ETHUSD", XBTUSD: "BTCUSD" }[symbol!] ??
    symbol;
  if (
    data.error?.length ||
    normalized !== pair.replace("/", "") ||
    !Array.isArray(data.result[symbol!])
  )
    throw Error("Unexpected Kraken symbol or response");
  const input = data.result[symbol!];
  // Kraken always includes an uncommitted final bucket.
  const rows: Candle[] = input
    .slice(0, -1)
    .map(([t, o, h, l, c, _w, v]) => ({
      t: t * 1000,
      o: +o,
      h: +h,
      l: +l,
      c: +c,
      v: +v,
    }));
  if (rows.length < 2 || rows.length > 720) throw Error("Invalid coverage");
  for (const [i, b] of rows.entries()) {
    if (
      !Number.isSafeInteger(b.t) ||
      b.t < 1e12 ||
      b.t + period * 60000 > Date.now() ||
      (i && b.t - rows[i - 1].t !== period * 60000) ||
      ![b.o, b.c, b.l, b.h].every(
        (x) =>
          x > 0 &&
          x <= 1e7 &&
          Number.isFinite(x) &&
          Math.abs(Math.round(x * 1e5) - x * 1e5) < 0.001,
      ) ||
      b.l > Math.min(b.o, b.c) ||
      b.h < Math.max(b.o, b.c) ||
      !Number.isFinite(b.v) ||
      (b.v ?? -1) < 0
    )
      throw Error("Invalid or non-contiguous Kraken candles");
  }
  return rows;
}
export function useHistory(
  pair: string,
  period: number,
  synthetic: boolean,
  step: number,
  imported: boolean,
) {
  const key = imported
    ? "import:" + keyFor(pair, period)
    : synthetic
      ? "fixture:" + step
      : keyFor(pair, period);
  const [data, put] = useState({ key: "", rows: [] as Candle[], message: "" });
  const [revision, reload] = useState(0);
  useEffect(() => {
    let active = true;
    const ctl = new AbortController();
    const update = (rows: Candle[], message: string) => {
      if (active) put({ key, rows, message });
    };
    if (synthetic) {
      update(fixture(step), "Synthetic BTC/USD · MIT test fixture");
      return;
    }
    if (imported) {
      update([], "Checking IndexedDB…");
      get<Candle[]>(key)
        .then((rows) =>
          update(
            rows ?? [],
            rows?.length
              ? "Local Kraken JSON · user supplied"
              : "No local import for this pair and timeframe",
          ),
        )
        .catch(() => update([], "IndexedDB unavailable"));
      return () => {
        active = false;
      };
    }
    update([], "Requesting closed Kraken candles…");
    const timeout = setTimeout(() => ctl.abort(), 12000);
    (async () => {
      try {
        const response = await fetch(endpoint(pair, period), {
          signal: ctl.signal,
          credentials: "omit",
          cache: "no-store",
        });
        if (!response.ok) throw Error();
        const rows = parseHistory(await response.json(), period, pair);
        if (!active) return;
        update(rows, "Kraken REST · closed candles");
        await set(key, rows).catch(() =>
          update(rows, "Kraken REST · session only"),
        );
      } catch {
        const cache = await get<Candle[]>(key).catch(() => null);
        update(
          cache ?? [],
          cache?.length
            ? "Cached Kraken · refresh failed"
            : "Kraken history unavailable · retry or choose a dataset in Data Management",
        );
      } finally {
        clearTimeout(timeout);
      }
    })();
    return () => {
      active = false;
      ctl.abort();
      clearTimeout(timeout);
    };
  }, [key, revision]);
  return {
    ...(key === data.key
      ? data
      : { key, rows: [] as Candle[], message: "Loading…" }),
    refresh: () => reload((v) => v + 1),
  };
}

// Preserve decimal spelling from the wire, including trailing zeroes for CRC32.
export function decode(raw: string) {
  return JSON.parse(
    raw.replace(
      /("(?:price|qty)"\s*:\s*)(\d+(?:\.\d+)?)(?=\s*[,}])/g,
      '$1"$2"',
    ),
  );
}
const table = Array.from({ length: 256 }, (_, i) => {
  for (let n = 0; n < 8; n++) i = i & 1 ? 0xedb88320 ^ (i >>> 1) : i >>> 1;
  return i;
});
export function checksum(levels: Level[]) {
  const str = levels
    .flatMap((x) => [x.price, x.qty])
    .map((d) => d.replace(".", "").replace(/^0+/, ""))
    .join("");
  let crc = -1;
  for (const c of str) crc = table[(crc ^ c.charCodeAt(0)) & 255] ^ (crc >>> 8);
  return ~crc >>> 0;
}
export function applyBook(old: Frame | undefined, msg: any) {
  const d = msg.data[0];
  if (!old && msg.type !== "snapshot") throw Error("Missing snapshot");
  const side = (name: "asks" | "bids") => {
    const levels = new Map<number, Level>();
    if (msg.type !== "snapshot")
      for (const l of old![name]) levels.set(+l.price, l);
    for (const { price, qty } of d[name] ?? []) {
      if (
        !/^\d+(\.\d+)?$/.test(price) ||
        !/^\d+(\.\d+)?$/.test(qty) ||
        !(+price > 0)
      )
        throw Error("Invalid level");
      if (+qty === 0) levels.delete(+price);
      else levels.set(+price, { price, qty });
    }
    return [...levels.values()]
      .sort((a, b) => (+a.price - +b.price) * (name === "asks" ? 1 : -1))
      .slice(0, 10);
  };
  const asks = side("asks"),
    bids = side("bids");
  if (
    !asks.length ||
    !bids.length ||
    +asks[0].price <= +bids[0].price ||
    checksum([...asks, ...bids]) !== d.checksum
  )
    throw Error("Checksum or depth failure");
  return { asks, bids, time: Date.now(), trade: null };
}
type Feed = { pair: string; status: string; book?: Frame; trades: Frame[] };
export function useFeed(pair: string, enabled: boolean) {
  const [view, show] = useState<Feed>({
    pair: "",
    status: "Offline",
    trades: [],
  });
  useEffect(() => {
    if (!enabled) return;
    let stop = false,
      ws: WebSocket,
      retry: number,
      last = 0,
      delay = 1500;
    function start() {
      let book: Frame | undefined,
        trades: Frame[] = [];
      show({ pair, status: "Connecting to Kraken…", trades });
      last = Date.now();
      ws = new WebSocket("wss://ws.kraken.com/v2");
      ws.onopen = () => {
        for (const channel of ["book", "trade"])
          ws.send(
            JSON.stringify({
              method: "subscribe",
              params: {
                channel,
                symbol: [pair],
                snapshot: true,
                ...(channel === "book" ? { depth: 10 } : {}),
              },
            }),
          );
      };
      ws.onmessage = (e) => {
        if (stop || ws.readyState !== 1) return;
        try {
          const msg = decode(e.data);
          if (msg.success === false) throw Error();
          if (!["trade", "book"].includes(msg.channel)) return;
          if (msg.data.some((d: any) => d.symbol !== pair)) throw Error();
          if (msg.channel === "trade") {
            trades = [
              ...trades,
              ...msg.data.map((d: any) => ({
                time: Date.parse(d.timestamp),
                trade: d.price,
                qty: d.qty,
                bids: [],
                asks: [],
              })),
            ].slice(-300);
          } else {
            book = applyBook(book, msg);
            last = book.time;
            delay = 1500;
          }
          show({
            pair,
            status: book ? "Live Kraken · CRC verified" : "Waiting for depth",
            book,
            trades,
          });
        } catch {
          show({ pair, status: "Feed invalid · resynchronizing", trades: [] });
          ws.close();
        }
      };
      ws.onclose = () => {
        if (stop) return;
        show({ pair, status: "Disconnected · retrying", trades: [] });
        retry = window.setTimeout(start, delay);
        delay = Math.min(30000, delay * 2);
      };
    }
    start();
    const watchdog = setInterval(() => {
      if (Date.now() - last > 10000 && ws.readyState < 2) {
        show({ pair, status: "Stale · reconnecting", trades: [] });
        ws.close();
      }
    }, 1000);
    return () => {
      stop = true;
      clearInterval(watchdog);
      clearTimeout(retry);
      ws.close();
    };
  }, [pair, enabled]);
  return enabled && view.pair === pair
    ? view
    : { pair, status: "Offline", trades: [], book: undefined };
}
