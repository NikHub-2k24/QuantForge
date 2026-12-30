import type { Book, Level } from "./engine";
import { seal } from "./storage";
export function fixture() {
  const rows = Array.from({ length: 602 }, (_, i) => {
    const venue = i % 2,
      t = Math.floor(i / 2),
      at = 1767225600000 + t * 100 + venue * 10;
    const mid =
      9000000 +
      Math.round(60 * Math.sin(t / 10) + 8 * Math.sin(t / 2)) * 10 +
      venue * 20;
    function side(d: number): Level[] {
      return Array.from({ length: 10 }, (_, j) => [
        BigInt(mid + d * (10 + j * (venue ? 120 : 150))),
        BigInt(
          (1 + ((t + j + venue * 3) % 6)) *
            (t % 15 < 5 && venue ? 50000 : 300000),
        ),
      ]);
    }
    const book: Book = { at, exchange: null, bids: side(-1), asks: side(1) };
    return {
      at,
      i,
      venue,
      kind: i < 2 ? ("snapshot" as const) : ("update" as const),
      book,
    };
  });
  return seal(rows, "fixture");
}
