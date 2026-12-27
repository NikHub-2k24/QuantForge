import type { Frame } from "./bars";
export const scale = BigInt(100000000),
  zero = BigInt(0);
export function units(s: string) {
  if (!/^\d{1,12}(\.\d{1,8})?$/.test(s)) return zero;
  const [a, b = ""] = s.split(".");
  return BigInt(a) * scale + BigInt(b.padEnd(8, "0"));
}
export const start = {
  cash: units("10000"),
  qty: zero,
  fees: zero,
  cost: zero,
  realized: zero,
  history: [] as (Order & {
    status: string;
    price?: bigint;
    fee?: bigint;
    at?: number;
  })[],
  message: "No orders yet",
};
export function display(n: bigint, d = 2) {
  return (Number(n) / Number(scale)).toLocaleString("en-US", {
    minimumFractionDigits: d,
    maximumFractionDigits: d,
  });
}
export type Order = { buy: boolean; qty: bigint; time: number };
export function fill(wallet: typeof start, order: Order, book: Frame) {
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
      history: [{ ...order, status: "Rejected" }, ...wallet.history].slice(
        0,
        200,
      ),
      message: "Rejected · insufficient depth, cash or inventory",
    };
  const basis = order.buy ? zero : (wallet.cost * order.qty) / wallet.qty;
  return {
    history: [
      {
        ...order,
        status: "Filled",
        price: raw / order.qty,
        at: book.time,
        fee,
      },
      ...wallet.history,
    ].slice(0, 200),
    cost: order.buy ? wallet.cost + amount + fee : wallet.cost - basis,
    realized: order.buy
      ? wallet.realized
      : wallet.realized + amount - fee - basis,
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
