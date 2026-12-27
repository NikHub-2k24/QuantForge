"""Trusted adapter between a bounded guest and the existing simulation engines."""

import hashlib, json, sys, time, resource, re
from pathlib import Path
from decimal import Decimal as D
from lab_runner import isolated, parameters, IMAGE, GUEST
from history import catalog, ROOT, epoch, iso, FRAMES, DAY
import candles


def number(v, minimum=0, maximum=10**10):
    if (
        not re.fullmatch(r"[0-9]{1,12}(?:\.[0-9]{1,12})?", str(v))
        or not minimum <= D(str(v)) <= maximum
    ):
        raise ValueError("Invalid number or risk limit")
    return D(str(v))


def book_decision(actions):
    from quantforge import Order, Decision

    orders, cancel = [], []
    for action in actions:
        if not isinstance(action, list) or not action:
            raise ValueError("Invalid book action")
        if (
            action[0] == "cancel"
            and len(action) == 2
            and type(action[1]) is int
            and 0 < action[1] < 2**64
        ):
            cancel.append(action[1])
        elif action[0] == "order" and len(action) == 4 and action[1] in ("buy", "sell"):
            orders.append(
                Order(
                    action[1],
                    number(action[2], D("0.00000001"), 5),
                    (
                        None
                        if action[3] is None
                        else number(action[3], D("0.00000001"), 10**7)
                    ),
                )
            )
        else:
            raise ValueError("Use ctx.order or ctx.cancel in book mode")
    return Decision(tuple(orders), tuple(cancel))


def book(p, g):
    import quantforge as q

    start, end = p["window"]
    if end - start > 100000:
        raise ValueError("Select at most 100000 events")
    path = Path(p["path"])
    cfg = dict(
        portfolio=dict(initial_cash_usd=str(p["capital"])),
        execution=dict(
            latency_ns=int(number(p["latency"], 0, 60000) * 1000000),
            taker_fee_bps=str(p["fee"]),
            maker_fee_bps=str(p["fee"]),
            extra_taker_slippage_bps=str(p["slip"]),
        ),
        risk=dict(
            max_position_base=str(number(p["cap"], D(".00000001"), 5)),
            max_drawdown_pct=str(number(p["limit"], D(".01"), 100)),
        ),
        monte_carlo=None,
    )
    bars = {}

    class Remote(q.Strategy):
        def on_event(self, state):
            ev = state["event"]
            if ev["kind"] == "trade":
                t = state["time_ns"] // 1000000000 * 1000
                price = float(ev["price"])
                b = bars.setdefault(
                    t, dict(t=t, o=price, h=price, l=price, c=price, v=0)
                )
                b.update(
                    h=max(b["h"], price),
                    l=min(b["l"], price),
                    c=price,
                    v=b["v"] + float(ev["qty"]),
                )
            return book_decision(g.send(state))

    r = q.backtest(path, Remote, start=start, end=end, config=cfg)
    report = r.report
    if report["input_sha256"] != p["id"]:
        raise ValueError("Recording changed")
    if not r.curve:
        raise ValueError("No book marks for selected window")
    if len(report["fills"]) > 10000:
        raise ValueError("More than 10000 fills. Shorten the window.")
    m = report["metrics"]
    fills = [
        dict(
            t=f["timestamp_ns"] // 1000000,
            buy=f["side"] == "buy",
            price=f["price"],
            qty=f["qty"],
            fee=f["fee_usd"],
        )
        for f in report["fills"]
    ]
    curve = [
        dict(
            t=v["timestamp_ns"] // 1000000,
            equity=float(v["equity_usd"]),
            dd=float(v["drawdown_pct"]),
            position=v["position_qty"],
        )
        for v in r.curve
    ]
    return dict(
        pair=report["symbol"],
        synthetic=report["is_synthetic_data"],
        dataset=p["id"],
        chart=list(bars.values()),
        curve=sample(curve),
        events=fills,
        orders=report["execution_summary"]["orders_submitted"],
        pnl=float(m["net_pnl_usd"]),
        pct=float(m["total_return_pct"]),
        fees=float(m["total_fees_paid_usd"]),
        drawdown=float(m["max_drawdown_pct"]),
        sharpe=m["sharpe_ratio"],
        sortino=m["sortino_ratio"],
        benchmark=0,
        benchmarkName="Cash",
        count=end - start,
        engine=q.__version__,
        window=[start, end],
    )


def sample(rows):
    stride = max(1, (len(rows) + 999) // 1000)
    return rows[stride - 1 : -1 : stride] + rows[-1:]


def candle(p, g):
    d = next((d for d in catalog()["datasets"] if d["id"] == p["id"]), None)
    if not d:
        raise ValueError("Select a local candle archive")
    step, unit = FRAMES[p["frame"]], FRAMES[d["frame"]]
    start, end = epoch(p["start"]), epoch(p["end"]) + DAY
    total = (end - start) // step
    if (
        not 0 < total <= 20000
        or step % unit
        or start < epoch(d["start"])
        or end > epoch(d["end"]) + DAY
    ):
        raise ValueError(
            "Use complete days within coverage, up to 20000 candles. Shorten the range or increase the timeframe."
        )
    digest = hashlib.sha256()
    for t in range(start, end, DAY):
        meta = json.loads(
            (ROOT / d["id"] / ("date=" + iso(t)) / "info.json").read_text()
        )
        digest.update(meta["sha256"].encode())

    def decide(state):
        actions = g.send(state)
        if not actions:
            return None
        if len(actions) == 1:
            a = actions[0]
            if a == ["sell"]:
                return D(0)
            if isinstance(a, list) and len(a) == 2 and a[0] == "buy":
                return number(a[1], D(".000001"), 1)
        raise ValueError("One ctx.buy(fraction) or ctx.sell() allowed per candle")

    result = candles.run(dict(p, fast=2, slow=3), decide)
    metrics = result["cross"]
    return dict(
        **metrics,
        pair=d["pair"],
        synthetic=False,
        dataset=digest.hexdigest(),
        engine="candles-v10-"
        + hashlib.sha256(Path("scripts/candles.py").read_bytes()).hexdigest()[:12],
        chart=result["chart"],
        curve=result["chart"],
        count=total,
        stride=result["stride"],
        benchmark=result["hold"]["pct"],
        benchmarkName="Buy & hold",
    )


def run(p):
    start = time.monotonic()
    source = p["source"]
    if not isinstance(source, str) or not 0 < len(source.encode()) <= 32768:
        raise ValueError("Source must be 1–32768 bytes")
    params, decimals = parameters(source, p["config"])
    mode = "book" if re.search(r"^# @mode book\s*$", source, re.M) else "candle"
    if p["mode"] != mode:
        raise ValueError("Use # @mode book for depth strategies only")
    for k, low, high in [
        ("capital", 1, 10**9),
        ("fee", 0, 500),
        ("slip", 0, 500),
        ("allocation", D(".01"), 100),
        ("limit", 0, 100),
    ]:
        p[k] = number(p[k], low, high)
    if not re.fullmatch("[a-f0-9]{32}", p["token"]):
        raise ValueError("Invalid job identifier")
    cancel = Path("data/lab") / p["token"]
    with isolated(cancel) as g:
        if g.send(
            dict(
                source=source,
                params=params,
                mode=mode,
                decimals=decimals,
                capital=str(p["capital"]),
            )
        ):
            raise ValueError("No orders during initialization")
        result = (book if mode == "book" else candle)(p, g)
        if g.send(None):
            raise ValueError("No orders during finish")
    result.update(
        params=params,
        logs=g.logs,
        sourceHash=hashlib.sha256(source.encode()).hexdigest(),
        runtime=time.monotonic() - start,
        workerMiB=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024,
        guestImage=IMAGE,
        sdkHash=hashlib.sha256(GUEST.encode()).hexdigest(),
    )
    return result


if __name__ == "__main__":
    try:
        print(json.dumps(run(json.load(sys.stdin)), allow_nan=False))
    except (ValueError, ArithmeticError, KeyError, TypeError) as exc:
        print(json.dumps(dict(error=str(exc)[:500])))
    except Exception as exc:
        print(
            json.dumps(
                dict(error="Runner unavailable or interrupted: " + type(exc).__name__)
            )
        )
