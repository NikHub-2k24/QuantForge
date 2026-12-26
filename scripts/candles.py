"""Single-pass spot comparison. All prices and accounting use decimal arithmetic."""

from collections import deque
from decimal import Decimal as D
import json, sys, time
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

    def mark(self, o, c, fee, slip):
        if self.long and not self.qty:
            cost = self.cash / (1 + fee)
            self.qty = cost / (o * (1 + slip))
            self.fees += self.cash - cost
            self.cash = D(0)
            self.trades += 1
        elif not self.long and self.qty:
            proceeds = self.qty * o * (1 - slip)
            self.fees += proceeds * fee
            self.cash = proceeds * (1 - fee)
            self.qty = D(0)
            self.trades += 1
        self.value = self.cash + self.qty * c
        self.peak = max(self.peak, self.value)
        self.draw = max(self.draw, 100 * (1 - self.value / self.peak))

    def report(self):
        return dict(
            equity=float(self.value),
            fees=float(self.fees),
            trades=self.trades,
            drawdown=float(self.draw),
            pct=float(100 * (self.value / self.initial - 1)),
        )


def compare(rows, total, capital, fee, slip, fast, slow):
    cross, hold = Account(capital), Account(capital)
    window = deque()
    short = long = D(0)
    chart = []
    stride = (total + 599) // 600
    count = 0
    for t, o, h, l, c, v in rows:
        cross.mark(o, c, fee, slip)
        hold.mark(o, c, fee, slip)
        hold.long = True
        # Close t can only change the next bar's target.
        short += c
        long += c
        if len(window) >= fast:
            short -= window[-fast]
        if len(window) == slow:
            long -= window.popleft()
        window.append(c)
        if len(window) == slow:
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
        )
        count += 1
    if count != total:
        raise ValueError("Incomplete coverage")
    return dict(
        cross=cross.report(),
        hold=hold.report(),
        chart=chart,
        count=count,
        stride=stride,
    )


def run(p):
    started = time.perf_counter()
    d = next((d for d in catalog()["datasets"] if d["id"] == p["id"]), None)
    if not d:
        raise ValueError("Unavailable dataset")
    start, end = epoch(p["start"]), epoch(p["end"]) + DAY
    unit, step = FRAMES[d["frame"]], FRAMES[p["frame"]]
    capital, fee, slip = [D(str(p[k])) for k in ("capital", "fee", "slip")]
    fast, slow = p["fast"], p["slow"]
    if not (
        epoch(d["start"]) <= start < end <= epoch(d["end"]) + DAY
        and step % unit == 0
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
