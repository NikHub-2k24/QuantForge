import { useMemo, useEffect, useRef, useState } from "react";
import {
  createChart,
  CandlestickSeries,
  HistogramSeries,
  LineSeries,
  createSeriesMarkers,
  ColorType,
  CrosshairMode,
  type UTCTimestamp,
  type IChartApi,
} from "lightweight-charts";
import { Maximize, RotateCcw, ChartSpline, Scan } from "lucide-react";
import type { Candle } from "./bars";
import { studies, defaults } from "./indicators";
import { fmt } from "./charts";
import { usePref } from "./shell";
export type Mark = { t: number; buy: boolean; price: number };
const time = (ms: number) => Math.floor(ms / 1000) as UTCTimestamp;
const up = "#29cfaa",
  down = "#fa657b";
const fallback = {
  SMA: 20,
  EMA: 50,
  RSI: 14,
  MACD: 9,
  Bands: 20,
  VWAP: 1,
  Volume: 1,
};
function init(
  node: HTMLDivElement,
  config: typeof defaults,
  hover: (t?: number) => void,
) {
  const chart = createChart(node, {
    autoSize: true,
    layout: {
      background: { type: ColorType.Solid, color: "#12151c" },
      textColor: "#99a5ba",
      fontSize: 11,
      attributionLogo: true,
    },
    grid: { vertLines: { color: "#1e222c" }, horzLines: { color: "#222631" } },
    crosshair: { mode: CrosshairMode.Normal },
    rightPriceScale: { borderVisible: false },
    timeScale: {
      timeVisible: true,
      secondsVisible: true,
      borderColor: "#282d39",
      minBarSpacing: 0.1,
    },
    handleScroll: { vertTouchDrag: false },
  });
  const series = chart.addSeries(CandlestickSeries, {
    upColor: up,
    downColor: down,
    wickUpColor: up,
    wickDownColor: down,
    borderVisible: false,
    priceLineWidth: 1,
  });
  const markers = createSeriesMarkers(series, [], { autoScale: true });
  const volume = config.Volume
    ? chart.addSeries(HistogramSeries, {
        priceScaleId: "vol",
        priceFormat: { type: "volume" },
        priceLineVisible: false,
        lastValueVisible: false,
      })
    : null;
  volume?.priceScale().applyOptions({ scaleMargins: { top: 0.82, bottom: 0 } });
  series.priceScale().applyOptions({
    scaleMargins: { top: 0.09, bottom: volume ? 0.22 : 0.09 },
  });
  const lines = studies([], config).map((l) =>
    chart.addSeries(
      LineSeries,
      {
        color: l.color,
        lineWidth: 1,
        priceLineVisible: false,
        lastValueVisible: false,
        crosshairMarkerRadius: 3,
      },
      l.pane,
    ),
  );
  chart.panes()[0].setStretchFactor(4);
  chart.subscribeCrosshairMove((e) =>
    hover(e.time ? Number(e.time) * 1000 : undefined),
  );
  let prev: Candle[] = [];
  return {
    chart,
    render(data: Candle[], marks: Mark[]) {
      const incremental =
        prev.length > 1 &&
        data.length >= prev.length &&
        data.length <= prev.length + 1 &&
        prev
          .slice(0, -1)
          .every(
            (b, i) =>
              b.t === data[i].t &&
              b.o === data[i].o &&
              b.h === data[i].h &&
              b.l === data[i].l &&
              b.c === data[i].c &&
              b.v === data[i].v,
          );
      const candles = (incremental ? data.slice(prev.length - 1) : data).map(
        (b) => ({
          time: time(b.t),
          open: b.o,
          high: b.h,
          low: b.l,
          close: b.c,
        }),
      );
      const hist = (incremental ? data.slice(prev.length - 1) : data).map(
        (b) => ({
          time: time(b.t),
          value: b.v ?? 0,
          color: b.c >= b.o ? "#205c55" : "#713746",
        }),
      );
      if (incremental) {
        candles.forEach((x) => series.update(x));
        hist.forEach((x) => volume?.update(x));
      } else {
        series.setData(candles);
        volume?.setData(hist);
      }
      studies(data, config).forEach((l, i) =>
        lines[i].setData(
          l.values.flatMap((v, j) =>
            Number.isFinite(v) ? [{ time: time(data[j].t), value: v }] : [],
          ),
        ),
      );
      markers.setMarkers(
        marks.flatMap((m) => {
          const b = data.findLast((b) => b.t <= m.t);
          return b
            ? [
                {
                  time: time(b.t),
                  position: m.buy
                    ? ("belowBar" as const)
                    : ("aboveBar" as const),
                  shape: m.buy ? ("arrowUp" as const) : ("arrowDown" as const),
                  color: m.buy ? up : down,
                  size: 0.65,
                },
              ]
            : [];
        }),
      );
      if (!prev.length && data.length) chart.timeScale().fitContent();
      prev = data;
    },
  };
}
const empty: Mark[] = [];
export function TerminalChart({
  data,
  marks = empty,
  children,
}: {
  data: Candle[];
  marks?: Mark[];
  children?: React.ReactNode;
}) {
  const node = useRef<HTMLDivElement>(null),
    instance = useRef<ReturnType<typeof init> | null>(null);
  const [config, set] = usePref("indicators", defaults),
    [point, hover] = useState<number>(),
    [panel, toggle] = useState(false);
  useEffect(() => {
    const i = init(node.current!, config, hover);
    instance.current = i;
    return () => {
      instance.current = null;
      i.chart.remove();
    };
  }, [config]);
  useEffect(() => {
    instance.current?.render(data, marks);
  }, [data, config, marks]);
  const legend = useMemo(() => studies(data, config), [data, config]);
  const index = data.findIndex((b) => b.t === point),
    i = index < 0 ? data.length - 1 : index,
    b = data[i];
  const fit = (reset = false) => {
    const c = instance.current?.chart;
    if (reset) {
      c?.timeScale().resetTimeScale();
      c?.priceScale("right").applyOptions({ autoScale: true });
    }
    c?.timeScale().fitContent();
  };
  return (
    <div className="terminal">
      <div className="inline tools">
        {children}
        <button
          onClick={() => toggle(!panel)}
          aria-pressed={panel}
          className="inline"
        >
          <ChartSpline />
          Indicators
        </button>
        <button className="bare" title="Fit range" onClick={() => fit()}>
          <Scan />
        </button>
        <button title="Reset chart" className="bare" onClick={() => fit(true)}>
          <RotateCcw />
        </button>
        <button
          title="Fullscreen"
          className="bare"
          onClick={(e) =>
            document.fullscreenElement
              ? document.exitFullscreen()
              : e.currentTarget.closest(".terminal")?.requestFullscreen()
          }
        >
          <Maximize />
        </button>
      </div>
      {panel && (
        <div className="inline indicators">
          {(Object.keys(config) as (keyof typeof config)[]).map((k) => (
            <div key={k}>
              <button
                aria-pressed={!!config[k]}
                onClick={() =>
                  set({ ...config, [k]: config[k] ? 0 : fallback[k] })
                }
              >
                {k}
              </button>
              {config[k] > 0 && fallback[k] > 1 && (
                <input
                  aria-label={k + " period"}
                  type="number"
                  min={2}
                  max={300}
                  value={config[k]}
                  onChange={(e) =>
                    set({
                      ...config,
                      [k]: Math.min(
                        300,
                        Math.max(2, Math.round(+e.target.value)),
                      ),
                    })
                  }
                />
              )}
            </div>
          ))}
          <small>
            Periods use displayed bars. MACD adjusts signal. VWAP accumulates
            typical price × volume from the first visible dataset bar.
          </small>
        </div>
      )}
      {b ? (
        <>
          <div className="ticker">
            <span>
              {new Date(b.t).toISOString().slice(0, 19).replace("T", " ")} UTC
            </span>
            {(["o", "h", "l", "c", "v"] as const).map((k) => (
              <span key={k}>
                {k.toUpperCase()}{" "}
                <strong className={b.c >= b.o ? "buy" : "sell"}>
                  {fmt(b[k])}
                </strong>
              </span>
            ))}
          </div>
          <div className="ticker">
            {legend.map((l) => (
              <span key={l.label} style={{ color: l.color }}>
                {l.label}{" "}
                {Number.isFinite(l.values[i]) ? fmt(l.values[i]) : "warming up"}
              </span>
            ))}
          </div>
        </>
      ) : (
        <p>Waiting for trades in this interval…</p>
      )}
      <div
        className="canvas"
        tabIndex={0}
        onKeyDown={(e) => {
          const axis = instance.current?.chart.timeScale();
          const range = axis?.getVisibleLogicalRange();
          if (!axis || !range) return;
          const width = range.to - range.from;
          const delta =
            e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
          if (delta)
            axis.setVisibleLogicalRange({
              from: range.from + delta,
              to: range.to + delta,
            });
          else if (["+", "=", "-"].includes(e.key))
            axis.setVisibleLogicalRange({
              from: range.to - width * (e.key === "-" ? 1.2 : 0.8),
              to: range.to,
            });
          else if (e.key === "Home") fit(true);
          else return;
          e.preventDefault();
        }}
        role="img"
        aria-label="Interactive candlesticks"
        ref={node}
      />
      <a
        className="credit"
        target="_blank"
        rel="noreferrer"
        href="https://www.tradingview.com/"
      >
        TradingView Lightweight Charts™ Copyright (с) 2025 TradingView, Inc.
      </a>
    </div>
  );
}
