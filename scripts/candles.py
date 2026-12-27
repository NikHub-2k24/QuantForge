"""Single-pass spot comparison. All prices and accounting use decimal arithmetic."""

from collections import deque
from decimal import Decimal as D
import json, sys, time, math
from history import ROOT, DAY, FRAMES, catalog, db, digest, epoch, iso


def stream(con, base, start, end, step, unit):
    for left in range(start, end, 16 * DAY):
        paths = []
        for t in range(left, min(end, left + 16 * DAY), DAY):
            folder = base / ("date=" + iso(t))
            path = folder / "part.parquet"
            if (
                not path.exists()
                or digest(path)
                != json.loads((folder / "info.json").read_text())["sha256"]
            ):
                raise ValueError("Missing or damaged partition " + iso(t))
            paths.append(str(path))
        sql = f"""select (t//{step})*{step} bucket,arg_min(o,t),max(h),min(l),arg_max(c,t),sum(v),count(*)
          from read_parquet(?,hive_partitioning=false) group by bucket order by bucket"""
        expected = left
        cursor = con.execute(sql, [paths])
        while batch := cursor.fetchmany(512):
            for t, o, h, l, c, v, n in batch:
                if t != expected or n * unit != step:
                    raise ValueError("Incomplete interval on " + iso(expected))
                yield t, o, h, l, c, v
                expected += step
        if expected != min(end, left + 16 * DAY):
            raise ValueError("Incomplete day " + iso(expected))


class Account:
    def __init__(self, capital):
        self.cash = self.initial = self.peak = self.value = capital
        self.qty = self.fees = self.draw = D(0)
        self.trades = 0
        self.long = False

        self.turnover = self.slippage = self.gains = self.losses = D(0)
        self.wins = self.closed = self.exposed = self.n = 0
        self.mean = self.m2 = self.down = 0.0
        self.events = deque(maxlen=300)
        self.stopped = False

    def mark(self, t, o, c, fee, slip, allocation, limit):
        buy = self.long and not self.qty and not self.stopped
        sell = self.qty and (not self.long or self.stopped)
        if buy or sell:
            price = o * (1 + slip if buy else 1 - slip)
            if buy:
                self.budget = self.cash * allocation
                amount = self.budget / (1 + fee)
                size = self.qty = amount / price
                paid = self.budget - amount
                self.cash -= self.budget
            else:
                size = self.qty
                amount = size * price
                paid = amount * fee
                self.cash += amount - paid
                self.qty = D(0)
                net = amount - paid - self.budget
                self.closed += 1
                self.wins += int(net > 0)
                self.gains += max(net, D(0))
                self.losses += max(-net, D(0))
            self.slippage += size * abs(price - o)
            self.turnover += amount
            self.fees += paid
            self.trades += 1
            self.events.append(
                dict(
                    t=t * 1000,
                    buy=bool(buy),
                    price=float(price),
                    qty=float(size),
                    fee=float(paid),
                )
            )
        previous = self.value
        self.value = self.cash + self.qty * c
        self.peak = max(self.peak, self.value)
        self.dd = 100 * (1 - self.value / self.peak)
        self.draw = max(self.draw, self.dd)
        if limit and self.dd >= limit:
            self.stopped = True
        self.exposed += int(self.qty > 0)
        self.n += 1
        r = float(self.value / previous - 1)
        delta = r - self.mean
        self.mean += delta / self.n
        self.m2 += delta * (r - self.mean)
        self.down += min(r, 0) ** 2

    def report(self, annual):
        return dict(
            equity=float(self.value),
            pnl=float(self.value - self.initial),
            orders=self.trades,
            events=list(self.events),
            stopped=self.stopped,
            turnover=float(self.turnover),
            slippage=float(self.slippage),
            win=100 * self.wins / self.closed if self.closed else None,
            factor=float(self.gains / self.losses) if self.losses else None,
            exposure=100 * self.exposed / self.n,
            sharpe=(
                self.mean * math.sqrt(annual * (self.n - 1) / self.m2)
                if self.n > 1 and self.m2 > 0
                else None
            ),
            sortino=(
                self.mean * math.sqrt(annual * self.n / self.down)
                if self.down
                else None
            ),
            fees=float(self.fees),
            trades=self.trades,
            drawdown=float(self.draw),
            pct=float(100 * (self.value / self.initial - 1)),
        )


def compare(
    rows,
    total,
    capital,
    fee,
    slip,
    fast,
    slow,
    allocation=D(1),
    limit=D(0),
    step=3600,
    decide=None,
):
    cross, hold = Account(capital), Account(capital)
    if decide:
        cross.events = deque()
    fraction = D(1)
    window = deque()
    short = long = D(0)
    chart = []
    stride = (total + 599) // 600
    count = 0
    for t, o, h, l, c, v in rows:
        cross.mark(t, o, c, fee, slip, allocation * fraction, limit)
        hold.mark(t, o, c, fee, slip, D(1), D(0))
        hold.long = True
        # Close t can only change the next bar's target.
        short += c
        long += c
        if len(window) >= fast:
            short -= window[-fast]
        if len(window) == slow:
            long -= window.popleft()
        window.append(c)
        if decide:
            action = decide(
                dict(
                    time_ns=(t + step) * 10**9,
                    cash=cross.cash,
                    position=cross.qty,
                    equity=cross.value,
                    fees=cross.fees,
                    bar=dict(open=o, high=h, low=l, close=c, volume=v),
                )
            )
            if action is not None:
                cross.long = bool(action)
                if action:
                    fraction = action
        elif len(window) == slow:
            cross.long = short * slow > long * fast
        if count % stride == 0:
            chart.append(dict(t=t * 1000, o=float(o), h=float(h), l=float(l), v=0))
        bar = chart[-1]
        bar.update(
            h=max(bar["h"], float(h)),
            l=min(bar["l"], float(l)),
            c=float(c),
            v=bar["v"] + float(v),
            equity=float(cross.value),
            hold=float(hold.value),
            dd=float(cross.dd),
            holdDD=float(hold.dd),
            end=t * 1000,
        )
        if decide:
            bar["position"] = str(cross.qty)
        count += 1
    if count != total:
        raise ValueError("Incomplete coverage")
    return dict(
        cross=cross.report(365 * DAY / step),
        hold=hold.report(365 * DAY / step),
        chart=chart,
        count=count,
        stride=stride,
    )


def run(p, decide=None):
    started = time.perf_counter()
    d = next((d for d in catalog()["datasets"] if d["id"] == p["id"]), None)
    if not d:
        raise ValueError("Unavailable dataset")
    start, end = epoch(p["start"]), epoch(p["end"]) + DAY
    unit, step = FRAMES[d["frame"]], FRAMES[p["frame"]]
    capital, fee, slip = [D(str(p[k])) for k in ("capital", "fee", "slip")]
    allocation = D(str(p.get("allocation", 100)))
    limit = D(str(p.get("limit", 0)))
    fast, slow = p["fast"], p["slow"]
    if not (
        epoch(d["start"]) <= start < end <= epoch(d["end"]) + DAY
        and step % unit == 0
        and 0 < allocation <= 100
        and 0 <= limit <= 100
        and 0 < capital <= 10**12
        and 0 <= fee <= 500
        and 0 <= slip <= 500
        and type(fast) == type(slow) == int
        and 0 < fast < slow <= 10000
    ):
        raise ValueError("Check dates, interval, capital, costs and windows")
    with db() as con:
        result = compare(
            stream(con, ROOT / d["id"], start, end, step, unit),
            (end - start) // step,
            capital,
            fee / 10000,
            slip / 10000,
            fast,
            slow,
            allocation / 100,
            limit,
            step,
            decide,
        )
    result["seconds"] = time.perf_counter() - started
    if sys.platform.startswith("linux"):
        import resource

        result["peakMiB"] = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
    return result


if __name__ == "__main__":
    try:
        print(json.dumps(run(json.load(sys.stdin))))
    except ValueError as e:
        print(json.dumps({"error": str(e)}))
