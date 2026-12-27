"""Compare fixed baseline strategies under predeclared fee and latency scenarios."""
import argparse
import csv
import json
import subprocess
from pathlib import Path


def compare(binary, source, output, depth):
    output.mkdir(parents=True, exist_ok=False)
    digest = None
    rows = []
    for scenario, maker, taker, latency in (
        ("baseline", 16, 26, 50),
        ("double_fees", 32, 52, 50),
        ("slow_arrival", 16, 26, 500),
    ):
        for strategy in ("buy-and-hold", "ma-cross"):
            directory = output / scenario / strategy
            result = subprocess.run([
                binary, "replay", "--input", source, "--output-dir", directory,
                "--strategy", strategy, "--depth", str(depth),
                "--maker-fee-bps", str(maker), "--taker-fee-bps", str(taker),
                "--latency-ms", str(latency), "--verify-determinism",
            ], check=True, text=True, stdout=subprocess.PIPE)
            actual = next(line.split(":", 1)[1].strip() for line in result.stdout.splitlines()
                          if line.startswith("Input SHA256:"))
            if digest is not None and actual != digest:
                raise ValueError("Input changed between runs. Discard this comparison.")
            digest = actual
            report_path, = directory.glob("*_report.json")
            report = json.loads(report_path.read_text(encoding="utf-8"))
            metrics = report["metrics"]
            rows.append(dict(
                scenario=scenario, strategy=strategy, synthetic=report["is_synthetic_data"],
                sha256=digest, maker_bps=maker, taker_bps=taker, latency_ms=latency,
                fills=len(report["fills"]), net_pnl_usd=metrics["net_pnl_usd"],
                fees_usd=metrics["total_fees_paid_usd"],
                max_drawdown_pct=metrics["max_drawdown_pct"],
                closed_trips=metrics["round_trips"]["closed"],
            ))
    with (output / "comparison.csv").open("x", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path, help="New directory for reports and comparison.csv")
    parser.add_argument("--binary", default="target/release/quantforge")
    parser.add_argument("--depth", type=int, default=10)
    args = parser.parse_args()
    compare(args.binary, args.source, args.output, args.depth)
