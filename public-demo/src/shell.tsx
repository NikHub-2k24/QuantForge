import { useEffect, useState } from "react";
import {
  CodeXml,
  Route,
  LayoutDashboard,
  ChartCandlestick,
  History,
  FlaskConical,
  Wallet,
  ChartNoAxesCombined,
  Database,
  Settings2,
  PanelLeft,
  ShieldCheck,
  Clock3,
  Activity,
} from "lucide-react";

export function usePref<T>(key: string, initial: T) {
  const [value, set] = useState(initial);
  useEffect(() => {
    try {
      const raw = localStorage.getItem("qf." + key);
      set(raw ? JSON.parse(raw) : initial);
    } catch {
      set(initial);
    }
  }, [key]);
  return [
    value,
    (next: T) => {
      set(next);
      try {
        localStorage.setItem("qf." + key, JSON.stringify(next));
      } catch {
        alert(
          "Browser storage unavailable. Changes will last only this session.",
        );
      }
    },
  ] as const;
}
const names = [
  "Overview",
  "Market Explorer",
  "Historical Replay",
  "Strategy Backtesting",
  "Paper Trading",
  "Strategy Comparison",
  "Data Management",
  "Settings",
  "Strategy Lab",
  "Execution Analytics",
];
const icons = [
  LayoutDashboard,
  ChartCandlestick,
  History,
  FlaskConical,
  Wallet,
  ChartNoAxesCombined,
  Database,
  Settings2,
  CodeXml,
  Route,
];
function Clock() {
  const [time, tick] = useState("");
  useEffect(() => {
    const id = setInterval(
      () => tick(new Date().toISOString().slice(11, 19)),
      1000,
    );
    return () => clearInterval(id);
  }, []);
  return (
    <small>
      <Clock3 />
      {time} UTC
    </small>
  );
}
export function Shell({
  page,
  go,
  children,
}: {
  page: number;
  go: (i: number) => void;
  children: React.ReactNode;
}) {
  const [mini, fold] = usePref("mini", false),
    [dense, compact] = usePref("dense", false),
    [drawer, open] = useState(false);
  return (
    <div
      className={[
        "workspace",
        mini ? "mini" : "",
        dense ? "dense" : "",
        drawer ? "opened" : "",
      ].join(" ")}
      onKeyDown={(e) => {
        if (e.key === "Escape") open(false);
      }}
    >
      <nav aria-label="Workspace">
        <div className="brand">
          <svg
            width="31"
            height="31"
            viewBox="0 0 32 32"
            fill="none"
            aria-hidden
          >
            <path d="M25 21a12 12 0 1 0-7 6" stroke="#a694ff" strokeWidth="4" />
            <path d="m8 18 6-6 15 16" stroke="#c1b6ff" strokeWidth="4" />
          </svg>
          <span>
            <a href="./index.html">QuantForge</a>
          </span>
        </div>
        {[0, 1, 2, 8, 3, 4, 5, 9, 6, 7].map((i) => {
          const name = names[i];
          const Icon = icons[i];
          return (
            <div key={name}>
              {[0, 8, 6].includes(i) && (
                <small>
                  {i === 0 ? "Workspace" : i === 8 ? "Research" : "System"}
                </small>
              )}
              <button
                aria-label={name}
                title={name}
                aria-pressed={page === i}
                onClick={() => {
                  go(i);
                  open(false);
                }}
              >
                <Icon />
                <span>{name}</span>
              </button>
            </div>
          );
        })}
        <div className="foot">
          <ShieldCheck />
          <span>Simulation only</span>
        </div>
      </nav>
      {drawer && (
        <button
          aria-label="Close navigation"
          className="veil"
          onClick={() => open(false)}
        />
      )}
      <main>
        <header>
          <button
            className="bare"
            aria-label="Toggle navigation"
            onClick={() =>
              matchMedia("(max-width: 900px)").matches
                ? open(!drawer)
                : fold(!mini)
            }
          >
            <PanelLeft />
          </button>
          <h1>{names[page]}</h1>
          <div className="health">
            <small className="buy">
              <Activity /> Browser only
            </small>
            <Clock />
          </div>
        </header>
        {page === 7 ? (
          <section>
            <h2>Workspace preferences</h2>
            <div className="row">
              Compact spacing
              <button onClick={() => compact(!dense)}>
                {dense ? "On" : "Off"}
              </button>
            </div>
            <div className="row">
              Desktop sidebar
              <button onClick={() => fold(!mini)}>
                {mini ? "Collapsed" : "Expanded"}
              </button>
            </div>
            <div className="row">
              Time zone<strong>UTC</strong>
            </div>
            <div className="row">
              Order routing<strong>Simulation only</strong>
            </div>
            <small>Settings and experiments are stored in this browser.</small>
          </section>
        ) : (
          children
        )}
      </main>
    </div>
  );
}
