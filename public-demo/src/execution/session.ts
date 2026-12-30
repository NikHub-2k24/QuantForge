import { useState, useEffect, useRef } from "react";
import { connect, type EventRow } from "./feed";
import { type Book } from "./engine";
import { seal, type Tape } from "./storage";

export function useSession(
  save: (t: Tape) => Promise<void>,
  note: (s: string) => void,
) {
  const books = useRef<(Book | undefined)[]>([undefined, undefined]),
    status = useRef(["Offline", "Offline"]);
  const dirty = useRef(false);
  const rows = useRef<EventRow[]>([]),
    active = useRef(false),
    [online, toggle] = useState(false);
  const [now, tick] = useState(Date.now);
  const delays = useRef<number[][]>([[], []]);
  function add(venue: number, at: number, kind: EventRow["kind"], book?: Book) {
    const log = rows.current;
    if (!active.current) return;
    if (log.length >= 12000 || at < (log.at(-1)?.at ?? 0)) {
      active.current = false;
      note("Recording paused at limit or clock reversal. Save the buffer.");
      return;
    }
    dirty.current = true;
    log.push({ i: log.length, venue, at, kind, book });
  }
  function clear() {
    status.current = ["Offline", "Offline"];
    books.current.forEach((b, v) => {
      if (b) add(v, Date.now(), "gap");
    });
    books.current = [undefined, undefined];
  }
  useEffect(() => {
    if (!online) return;
    const stop = [0, 1].map((i) =>
      connect(i, (v, b, s, snapshot) => {
        const prev = books.current[v];
        if (b?.exchange)
          delays.current[v] = [
            ...delays.current[v].slice(-31),
            b.at - b.exchange,
          ];
        if (!b) delays.current[v] = [];
        status.current[v] = s;
        books.current[v] = b;
        if (b) add(v, b.at, snapshot || !prev ? "snapshot" : "update", b);
        else if (prev) add(v, Date.now(), "gap");
      }),
    );
    const timer = setInterval(() => tick(Date.now()), 200);
    function hidden() {
      if (document.hidden) {
        clear();
        toggle(false);
        active.current = false;
        note("Tab hidden · feeds stopped. Save any pending buffer.");
      }
    }
    function before(e: BeforeUnloadEvent) {
      if (rows.current.length) {
        e.preventDefault();
        e.returnValue = true;
      }
    }
    window.addEventListener("beforeunload", before);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      window.removeEventListener("beforeunload", before);
      stop.forEach((fn) => fn());
      clearInterval(timer);
      document.removeEventListener("visibilitychange", hidden);
      clear();
    };
  }, [online]);
  useEffect(() => {
    const guard = (e: MouseEvent) => {
      if (
        dirty.current &&
        e.target instanceof Element &&
        e.target.closest("nav button[aria-pressed=false],nav a") &&
        !confirm("Leave and discard unsaved execution recording?")
      ) {
        e.preventDefault();
        e.stopPropagation();
      }
    };
    document.addEventListener("click", guard, true);
    return () => document.removeEventListener("click", guard, true);
  }, []);
  function begin() {
    if (rows.current.length) return;
    active.current = true;
    // Start at a common local boundary. Retain each venue's true receipt time.
    books.current
      .map((b, i) => ({ b, i }))
      .filter((x) => x.b)
      .sort((a, b) => a.b!.at - b.b!.at)
      .forEach(({ b, i }) => add(i, b!.at, "snapshot", b));
  }
  async function finish() {
    active.current = false;
    try {
      const tape = await seal(rows.current, "session");
      await save(tape);
      dirty.current = false;
      rows.current = [];
      tick(Date.now());
    } catch {
      note("Save failed. Delete older recordings and retry.");
    }
  }
  return {
    online,
    toggle,
    now,
    status: status.current,
    books: books.current,
    recording: active.current,
    buffer: rows.current,
    begin,
    finish,
    delays: delays.current,
    discard: () => {
      active.current = false;
      dirty.current = false;
      rows.current = [];
      tick(Date.now());
    },
  };
}
