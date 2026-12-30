import History from "./History";
import StudyPanel from "./StudyPanel";
import { useState, useEffect, useMemo } from "react";
import { check, defaults, models, venues } from "./engine";
import { run, reconstruct, type Result } from "./replay";
import {
  type Tape,
  version,
  parse,
  portable,
  read,
  persist,
  seal,
} from "./storage";
import { eligible } from "./feed";
import { useSession } from "./session";
import { fixture } from "./fixture";
import { Results, Books, controls, num, time, download } from "./panels";
import "./execution.css";
declare const LICENSED_FEEDS: boolean;
const labels = {
  session: "Recorded session",
  fixture: "Synthetic · test only",
  import: "Imported · unverified",
};
export default function Execution() {
  const [history, historical] = useState(location.hash === "#zenodo");
  const [tapes, list] = useState<Tape[]>([]),
    [saved, store] = useState<any[]>([]),
    [tape, pick] = useState<Tape>(),
    [index, seek] = useState(1),
    [c, change] = useState(defaults),
    [message, note] = useState(""),
    [rights, allow] = useState(false);
  const open = (t: Tape, i?: number) => {
    const first =
      i ?? reconstruct(t.rows).findIndex((st) => eligible(st.books, st.at, c));
    pick(t);
    seek(first < 0 ? 0 : Math.min(first, t.rows.length - 1));
  };
  async function add(t: Tape) {
    const next = [t, ...tapes.filter((x) => x.id !== t.id)];
    await persist("tapes", next);
    list(next);
    open(t);
    note("Saved locally");
  }
  const s = useSession(add, note);
  useEffect(() => {
    Promise.all([read<Tape>("tapes"), read("runs")])
      .then(([t, r]) => {
        list(t);
        store(r);
      })
      .catch(() => note("Storage unavailable"));
  }, []);
  const states = useMemo(() => (tape ? reconstruct(tape.rows) : []), [tape]);
  const state = states[index],
    pair = state?.books;
  let valid = true;
  try {
    check(c);
  } catch {
    valid = false;
  }
  const ready = valid && eligible(s.books, Date.now(), c);
  const runs = useMemo(
    () => (state && valid ? models.map((m) => run(states, index, c, m)) : []),
    [states, index, c, valid],
  );
  const complete = runs.length > 0 && runs.every(Boolean);
  const report = () => ({
    version,
    id: tape!.id,
    source: tape!.source,
    index,
    at: state.at,
    created: new Date().toISOString(),
    settings: c,
    runs,
  });
  const update = async (key: string, arr: any[]) => {
    try {
      await persist(key, arr);
      if (key === "runs") store(arr);
      else list(arr);
      note("Updated local storage");
    } catch {
      note("Storage unavailable or full · delete older entries");
    }
  };
  const info = (rows: Tape["rows"]) =>
    rows.length +
    " events · " +
    num(((rows.at(-1)?.at ?? 0) - (rows[0]?.at ?? 0)) / 1000, 2) +
    "s · " +
    rows.filter((r) => r.kind === "gap").length +
    " gaps";
  if (history) return <History back={() => historical(false)} />;
  return (
    <div className="execution">
      <button
        disabled={s.online || s.recording || !!s.buffer.length}
        onClick={() => historical(true)}
      >
        Historical BTC/USDT · Zenodo 2022
      </button>
      <section>
        <h2>
          BTC/USD · venue monitor <small>Public feeds · no order routing</small>
        </h2>
        <div className="twins">
          {venues.map((name, v) => {
            const b = s.books[v],
              lags = s.delays[v];
            return (
              <div key={name} className="row">
                <strong>{name}</strong>
                <span className={b && s.now - b.at <= c.age ? "buy" : "sell"}>
                  {s.online ? s.status[v] : "Off"}
                </span>
                <small>
                  {b
                    ? "Receipt age " +
                      Math.max(0, s.now - b.at) +
                      " ms · exchange " +
                      (b.exchange ? time(b.exchange) : "n/a")
                    : "Awaiting depth"}
                </small>
                {b && (
                  <small>
                    Bid {num(Number(b.bids[0][0]) / 100)} · Ask{" "}
                    {num(Number(b.asks[0][0]) / 100)} · timing spread{" "}
                    {lags.length < 2
                      ? "unknown"
                      : Math.max(...lags) - Math.min(...lags) + " ms"}
                  </small>
                )}
              </div>
            );
          })}
        </div>
        <p>
          Receipt skew{" "}
          {s.books.every(Boolean)
            ? Math.abs(s.books[0]!.at - s.books[1]!.at) + " ms"
            : "—"}{" "}
          · {ready ? "Comparable" : "No synchronized live pair"} · Coinbase
          batches ≈50 ms. Clock offset and one-way delay unknown.
        </p>
        {!LICENSED_FEEDS && (
          <p>
            Live pairing requires separate authorization under{" "}
            <a href="https://www.coinbase.com/legal/market_data">
              Coinbase terms
            </a>
            . This build accepts permitted recordings and synthetic tests. Do
            not import restricted exchange data.
          </p>
        )}
        <label>
          <input
            type="checkbox"
            checked={rights}
            disabled={s.online}
            onChange={(e) => allow(e.target.checked)}
          />{" "}
          I have permission to access and use these feeds for this research.
        </label>
        <div className="inline">
          <button
            disabled={!LICENSED_FEEDS || !rights || s.recording}
            onClick={() => s.toggle(!s.online)}
          >
            {s.online ? "Disconnect" : "Connect venues"}
          </button>
          <button
            disabled={!ready}
            onClick={async () => {
              if (!eligible(s.books, Date.now(), c)) return;
              const rows = s.books
                .map((book, venue) => ({
                  book,
                  at: book!.at,
                  venue,
                  i: 0,
                  kind: "snapshot" as const,
                }))
                .sort((a, b) => a.at - b.at)
                .map((e, i) => ({ ...e, i }));
              open(await seal(rows, "session"));
              note("Frozen observation · set latency to zero");
            }}
          >
            Freeze snapshot
          </button>
          <button
            disabled={!rights || !s.online || !!s.buffer.length || s.recording}
            onClick={s.begin}
          >
            Start recording
          </button>
          <button disabled={!s.buffer.length} onClick={s.finish}>
            Stop &amp; save
          </button>
          {s.buffer.length > 0 && (
            <>
              <small>
                {s.recording ? "Recording" : "Paused"} · {info(s.buffer)}
              </small>
              <button
                onClick={() => {
                  if (confirm("Discard unsaved events?")) s.discard();
                }}
              >
                Discard
              </button>
            </>
          )}
        </div>
        <small>
          Only while this tab and workspace are active. Save before navigating
          away. Timing spread is the range of recent receipt minus exchange
          offsets, not a clock bound. Coinbase access depends on region and
          channel availability.
        </small>
      </section>
      <section>
        <h2>
          Research dataset{" "}
          <small>
            Separate IndexedDB · 5 tapes / 32 MB · 12,000 events per tape
          </small>
        </h2>
        <div className="inline">
          <button onClick={async () => open(await fixture())}>
            Load synthetic test
          </button>
          <label>
            Import permitted tape
            <input
              type="file"
              accept=".json"
              onChange={async (e) => {
                try {
                  const f = e.target.files?.[0];
                  if (!f) return;
                  if (!rights) {
                    note("Confirm recording permissions before importing");
                    return;
                  }
                  if (f.size > 16500000) throw Error();
                  await add(await parse(await f.text()));
                } catch {
                  note("Import rejected · check schema, digest or quota");
                }
              }}
            />
          </label>
          {tape && (
            <button
              disabled={!rights && tape.source !== "fixture"}
              onClick={() => download(portable(tape), "execution-tape")}
            >
              Export tape JSON
            </button>
          )}
        </div>
        {tapes.map((t) => (
          <div className="row" key={t.id}>
            <button onClick={() => open(t)}>
              {labels[t.source]} · {t.id.slice(0, 10)}
            </button>
            <small>{info(t.rows)}</small>
            <button
              onClick={() =>
                update(
                  "tapes",
                  tapes.filter((x) => x !== t),
                )
              }
            >
              Delete tape
            </button>
          </div>
        ))}
        <p role="status">{message}</p>
        {tape && (
          <>
            <h2>
              {labels[tape.source]} · {tape.id.slice(0, 10)}{" "}
              <small>{info(tape.rows)}</small>
            </h2>
            <div className="inline">
              <input
                className="seek"
                type="range"
                aria-label="Decision event"
                min="0"
                max={states.length - 1}
                value={index}
                onChange={(e) => seek(+e.target.value)}
              />
              <span>
                #{index} · {new Date(state.at).toISOString()}
              </span>
            </div>
          </>
        )}
      </section>
      {controls(c, change)}
      {state && pair[0] && pair[1] && (
        <p>
          Decision receipt skew {Math.abs(pair[0].at - pair[1].at)} ms · venue
          ages {state.at - pair[0].at} / {state.at - pair[1].at} ms · depth
          after haircut
        </p>
      )}
      {!valid && (
        <p role="alert">
          Invalid order or timing inputs. Use positive BTC, fees 0–1000 bp,
          haircut 0–100%, 1–50 slices and age ≤10,000 ms.
        </p>
      )}
      {state &&
        valid &&
        (!eligible(pair, state.at, c) ? (
          <section>
            Comparison unavailable · missing, stale or asynchronous venue.
          </section>
        ) : (
          <>
            <Books pair={pair} c={c} />
            {complete ? (
              <>
                <Results runs={runs as Result[]} c={c} />
                <section className="inline">
                  <button onClick={() => update("runs", [report(), ...saved])}>
                    Save execution
                  </button>
                  <button onClick={() => download(report(), "execution")}>
                    Export results JSON
                  </button>
                </section>
              </>
            ) : (
              <section>
                Insufficient continuous coverage for this arrival or TWAP. Check
                gaps, skew and slice spacing.
              </section>
            )}
          </>
        ))}
      {tape && valid && (
        <StudyPanel key={tape.id + JSON.stringify(c)} tape={tape} c={c} />
      )}
      <section>
        <h2>
          Saved executions <small>20 local reports maximum</small>
        </h2>
        {saved.map((r, i) => (
          <div key={i} className="row">
            <small>
              {r.created} · {r.source} · {r.id.slice(0, 10)}
            </small>
            <button
              onClick={async () => {
                const t =
                  tapes.find((x) => x.id === r.id) ??
                  (tape?.id === r.id
                    ? tape
                    : r.source === "fixture"
                      ? await fixture()
                      : null);
                if (!t || t.id !== r.id) {
                  note("Import the original tape first");
                  return;
                }
                open(t, r.index);
                change(r.settings);
              }}
            >
              Restore
            </button>
            <button onClick={() => download(r, "saved-execution")}>JSON</button>
            <button
              onClick={() =>
                update(
                  "runs",
                  saved.filter((x) => x !== r),
                )
              }
            >
              Delete
            </button>
          </div>
        ))}
      </section>
    </div>
  );
}
