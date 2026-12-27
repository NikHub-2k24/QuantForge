import { useEffect, useMemo, useRef, useState } from "react";
import CodeMirror from "@uiw/react-codemirror";
import { python } from "@codemirror/lang-python";
import { EditorView, hoverTooltip } from "@codemirror/view";
import { linter } from "@codemirror/lint";
import { completeFromList } from "@codemirror/autocomplete";
import init, {
  Workspace,
  PositionEncoding,
  type Diagnostic,
} from "@astral-sh/ruff-wasm-web";
import { get, set } from "idb-keyval";
import {
  FileCode2,
  Copy,
  Download,
  Upload,
  Terminal,
  Save as Disk,
  History,
  Braces,
} from "lucide-react";
import "./lab.css";

import { Controls, LabResults, type LabResult } from "./lab-run";
import type { Experiment } from "./experiments";
import { templates } from "./templates";
import { Params, Reference } from "./lab-sdk";
const starter = templates["MA crossover"];
const hints: Record<string, string> = {
  buy: "buy(fraction=1.0) · Enter long at next candle open",
  sell: "sell() · Exit at next candle open",
  log: "log(message) · Write to console",
  sma: "sma(period, ago=0)",
  ema: "ema(period, ago=0)",
  rsi: "rsi(period=14, ago=0)",
  bands: "bands(period=20, width=2, ago=0)",
  macd: "macd(fast=12, slow=26, signal=9, ago=0)",
  vwap: "vwap(ago=0)",
  order: "order(side, qty, limit=None) · Book only",
  cancel: "cancel(order_id) · Book only",
  on_trade: "on_trade(ctx, trade)",
  on_book: "on_book(ctx, event)",
  on_candle: "on_candle(ctx, bar)",
  initialize: "initialize(ctx)",
  close: "close(ago=0) · Historical candle close",
  finish: "finish(ctx)",
};
export type Config = Record<string, number | string | boolean>;
type Version = { source: string; config: Config; when: string };
type Draft = Omit<Version, "when"> & { name: string; versions: Version[] };
type Project = { files: Draft[]; active: number };
const key = "qf.lab.v1";
const fresh = (name: string, source: string): Draft => ({
  name,
  source,
  versions: [],
  config: {},
});
const initial = () => ({
  files: [fresh("ma_crossover.py", starter)],
  active: 0,
});
const tools = init().then(() =>
  Workspace.fromToml('target-version = "py312"', PositionEncoding.Utf16),
);
export default function Lab() {
  const [result, receive] = useState<LabResult>(),
    [saved, refresh] = useState<Experiment[]>([]);
  const [project, load] = useState<Project>(),
    [status, note] = useState("Opening IndexedDB…"),
    [message, report] = useState(
      "Ready · Ctrl+Space for suggestions · Ctrl+S to checkpoint",
    ),
    [errors, issues] = useState<Diagnostic[]>([]),
    [ruff, ready] = useState<Workspace>();
  const view = useRef<EditorView | null>(null),
    file = useRef<HTMLInputElement>(null),
    latest = useRef<Project | null>(null);
  useEffect(() => {
    let live = true;
    get<Project>(key)
      .then((x) => {
        if (live) {
          const v = x ?? initial();
          latest.current = v;
          load(v);
          note("Local draft");
        }
      })
      .catch(() => {
        latest.current = initial();
        load(latest.current);
        note("Storage unavailable · export a copy");
      });
    tools
      .then((w) => ready(w))
      .catch(() => report("Ruff unavailable. Reload to validate or format."));
    return () => {
      live = false;
    };
  }, []);
  function commit(next: Project) {
    latest.current = next;
    load(next);
    note("Saving…");
    set(key, next)
      .then(() => {
        if (latest.current === next) note("Saved locally");
      })
      .catch(() => note("Storage full or unavailable · export a copy"));
  }
  const extensions = useMemo(
    () => [
      python(),
      python().language.data.of({
        autocomplete: completeFromList(
          Object.entries(hints).map(([label, detail]) => ({
            label,
            detail,
            type: "function",
          })),
        ),
      }),
      hoverTooltip((v, pos) => {
        const range = v.state.wordAt(pos);
        if (!range) return null;
        const text = hints[v.state.sliceDoc(range.from, range.to)];
        if (!text) return null;
        return {
          ...range,
          pos: range.from,
          end: range.to,
          create: () => {
            const dom = document.createElement("div");
            dom.textContent = text;
            return { dom };
          },
        };
      }),
      linter(
        (v) => {
          if (!ruff) return [];
          const doc = v.state.doc;
          const results: Diagnostic[] = ruff.check(doc.toString());
          issues(results);
          return results.slice(0, 60).map((d) => {
            const l = doc.line(Math.min(doc.lines, d.start_location.row)),
              from = Math.min(l.to, l.from + d.start_location.column - 1);
            return {
              from,
              to: Math.min(
                l.to,
                from +
                  Math.max(1, d.end_location.column - d.start_location.column),
              ),
              severity:
                d.code === "invalid-syntax"
                  ? ("error" as const)
                  : ("warning" as const),
              message: d.message,
            };
          });
        },
        { delay: 300 },
      ),
    ],
    [ruff],
  );
  if (!project) return <section>{status}</section>;
  const { active, files } = project,
    draft = files[active];
  function change(patch: Partial<Draft>) {
    const now = latest.current!;
    if (now.active !== active) return;
    commit({
      ...now,
      files: now.files.map((f, i) => (i === active ? { ...f, ...patch } : f)),
    });
  }
  function jump(n: number) {
    const v = view.current;
    if (!v) return;
    v.focus();
    v.dispatch({
      selection: {
        anchor: v.state.doc.line(Math.max(1, Math.min(v.state.doc.lines, n)))
          .from,
      },
      scrollIntoView: true,
    });
  }
  function save() {
    const { source, config } = draft;
    change({
      versions: [
        { source, config, when: new Date().toISOString() },
        ...draft.versions,
      ].slice(0, 30),
    });
    report("Checkpoint saved · " + draft.name);
  }
  function nameFor(n: string) {
    const raw = prompt("Python filename", n)?.trim();
    if (!raw) return;
    const name = raw.endsWith(".py") ? raw : raw + ".py";
    if (
      !/^[\w .-]{1,70}\.py$/.test(name) ||
      files.some((f) => f.name === name)
    ) {
      report(
        "Use a unique filename with letters, digits, spaces, dots or dashes.",
      );
      return;
    }
    return name;
  }
  function create(source: string, suggestion: string, config: Config = {}) {
    const name = nameFor(suggestion);
    if (name) {
      commit({
        active: files.length,
        files: [...files, { ...fresh(name, source), config }],
      });
      report("Opened " + name);
    }
  }
  function format() {
    try {
      if (ruff) change({ source: ruff.format(draft.source) });
    } catch {
      report("Fix syntax errors before formatting.");
    }
  }
  function download() {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(
      new Blob([draft.source], { type: "text/x-python" }),
    );
    a.download = draft.name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  }
  return (
    <div
      className="lab"
      onKeyDownCapture={(e) => {
        if (e.ctrlKey || e.metaKey) {
          if (e.key === "Enter") {
            e.preventDefault();
            document.getElementById("run-lab")?.click();
          }
          if (e.key === "s") {
            e.preventDefault();
            save();
          }
          if (e.shiftKey && e.key.toLowerCase() === "f") {
            e.preventDefault();
            format();
          }
        }
      }}
    >
      <div className="inline labbar">
        <select
          aria-label="Open example"
          value=""
          onChange={(e) => {
            const n = e.target.value;
            const source = templates[n as keyof typeof templates];
            if (source)
              create(
                source,
                n.toLowerCase().replaceAll(" ", "_") +
                  "_" +
                  files.length +
                  ".py",
              );
          }}
        >
          <option value="">Open example…</option>
          {Object.keys(templates).map((t) => (
            <option key={t}>{t}</option>
          ))}
        </select>
        <select
          aria-label="Restore experiment"
          value=""
          onFocus={() => {
            try {
              refresh(
                JSON.parse(localStorage.getItem("qf.runs") || "[]").filter(
                  (r: Experiment) => r.lab,
                ),
              );
            } catch {
              report("Experiments unavailable");
            }
          }}
          onChange={(e) => {
            const a = saved[+e.target.value]?.lab;
            if (a)
              create(a.source, "restored_" + files.length + ".py", {
                ...a.config,
                priorDataset: a.datasetHash,
                priorEngine: a.engine,
                priorSDK: a.sdkHash,
                priorSource: a.sourceHash,
              });
          }}
        >
          <option value="">Restore experiment…</option>
          {saved.map((r, i) => (
            <option value={i} key={r.name}>
              {r.name}
            </option>
          ))}
        </select>
        <button onClick={() => create(starter, "strategy.py")}>
          + New file
        </button>
        <button onClick={() => file.current?.click()}>
          <Upload />
          Import .py
        </button>
        <input
          hidden
          ref={file}
          type="file"
          accept=".py"
          onChange={async (e) => {
            const f = e.target.files?.[0];
            e.target.value = "";
            if (!f) return;
            if (f.size > 32768 || !f.name.endsWith(".py"))
              return report("Choose a Python file up to 32 KiB.");
            create(await f.text(), f.name);
          }}
        />
        <button onClick={download}>
          <Download />
          Export
        </button>
        <small>{status}</small>
      </div>
      <div className="labgrid">
        <div className="codepane">
          <div className="tabs">
            {files.map((f, i) => (
              <button
                key={f.name}
                aria-pressed={i === active}
                onClick={() => {
                  issues([]);
                  commit({ files, active: i });
                  report("Opened " + f.name);
                }}
              >
                <FileCode2 />
                {f.name}
              </button>
            ))}
          </div>
          <div className="inline edittools">
            <button
              onClick={() => {
                const name = nameFor(draft.name);
                if (name) change({ name });
              }}
            >
              Rename
            </button>
            <button
              onClick={() =>
                create(
                  draft.source,
                  draft.name.replace(".py", "_copy.py"),
                  draft.config,
                )
              }
            >
              <Copy />
              Duplicate
            </button>
            <button disabled={!ruff} onClick={format} title="Ctrl+Shift+F">
              <Braces />
              Format
            </button>
            <button onClick={save} title="Ctrl+S">
              <Disk />
              Save version
            </button>
          </div>
          <div className="editor">
            <CodeMirror
              key={active}
              theme="dark"
              height="100%"
              value={draft.source}
              extensions={extensions}
              onCreateEditor={(v) => (view.current = v)}
              onChange={(source) => change({ source })}
            />
          </div>
          <details open className="log">
            <summary>
              <Terminal /> Console · {errors.length} diagnostics
            </summary>
            <pre>{message}</pre>
            {result && (
              <button
                onClick={() =>
                  document.querySelector(".labresults")?.scrollIntoView()
                }
              >
                ↓ View last results
              </button>
            )}
            {errors.slice(0, 60).map((e, i) => (
              <button key={i} onClick={() => jump(e.start_location.row)}>
                L{e.start_location.row} · {e.message}
              </button>
            ))}
          </details>
        </div>
        <div className="labside">
          <Controls
            key={active}
            draft={draft}
            update={(config) => change({ config })}
            receive={receive}
            report={report}
            jump={jump}
          />
          <Params
            source={draft.source}
            config={draft.config}
            update={(config) => change({ config })}
          />
          <Reference />
          <section>
            <h2>
              <History />
              Versions
            </h2>
            {!draft.versions.length && (
              <small>
                Save a checkpoint to restore code and settings later.
              </small>
            )}
            {draft.versions.map((v, i) => (
              <button
                key={i}
                onClick={() => {
                  if (confirm("Replace this draft with the saved version?"))
                    change({ source: v.source, config: v.config });
                }}
              >
                Restore · {v.when.slice(0, 19).replace("T", " ")}
              </button>
            ))}
          </section>
        </div>
      </div>
      {result && <LabResults key={result.runtime} r={result} />}
    </div>
  );
}
