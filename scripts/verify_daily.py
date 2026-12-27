"""Cross-check daily-risk on an authorized time,PriceUSD CSV. No network access."""
import argparse
import csv
import json
import math
import statistics
import subprocess
import tempfile
from decimal import Decimal as D
from pathlib import Path


def reference(values):
    prices = [D(v) for _, v in values]
    returns = [b / a - 1 for a, b in zip(prices, prices[1:])]
    n = len(returns)
    mean = statistics.mean(returns)
    vol = statistics.stdev(returns)
    downside = statistics.mean(min(r, 0) ** 2 for r in returns).sqrt()
    peak = prices[0]
    drawdown = D(0)
    for price in prices:
        peak = max(price, peak)
        drawdown = max(drawdown, 1 - price / peak)
    growth = (prices[-1] / prices[0]) ** (D(365) / n) - 1
    losses = sorted([-100 * r for r in returns], reverse=True)
    mass = D(n) / 20
    tail = sum(loss * min(1, mass - i) for i, loss in enumerate(losses) if i < mass)
    return {
        "annualized_return_pct": growth * 100,
        "annualized_volatility_pct": vol * D(365).sqrt() * 100,
        "sharpe": mean / vol * D(365).sqrt() if vol else None,
        "sortino": mean / downside * D(365).sqrt() if downside else None,
        "calmar": growth / drawdown if drawdown else None,
        "historical_var_95_pct": losses[math.ceil(mass) - 1],
        "expected_shortfall_95_pct": tail / mass,
    }


def check(binary, rows):
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "input.json"
        path.write_text(json.dumps(rows), encoding="utf-8")
        result = json.loads(subprocess.check_output([binary, "daily-risk", "--input", path]))
    if result["complete_days"] != len(rows) - 1 or result["invalid_history"]:
        raise ValueError("invalid history")
    for name, expected in reference(rows).items():
        actual = result[name]
        if expected is None and actual is None:
            continue
        if actual is None or expected is None or not math.isclose(
                actual, float(expected), rel_tol=1e-10, abs_tol=1e-10):
            raise ValueError(f"{name} mismatch: {actual} vs {expected}")
    print(rows[0][0], rows[-1][0], len(rows), "observations, seven metrics verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path)
    parser.add_argument("--binary", default="target/release/quantforge")
    args = parser.parse_args()
    with args.csv.open(encoding="utf-8") as stream:
        data = [(r["time"], r["PriceUSD"]) for r in csv.DictReader(stream)
                if "2020-01-01" <= r["time"] <= "2025-12-31"]
    if len(data) != 2192:
        raise ValueError("expected all daily observations for 2020–2025")
    check(args.binary, data)
    for start, end in ((0, 731), (731, 1461), (1461, 2192)):
        check(args.binary, data[start:end])
