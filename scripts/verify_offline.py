"""End-to-end synthetic checks against a built QuantForge CLI, using stdlib only."""
import csv
import json
import subprocess
import sys
import tempfile
from decimal import Decimal as D
from pathlib import Path

BIN = sys.argv[1] if len(sys.argv) > 1 else "target/release/quantforge"


def run(*args, failure=None):
    result = subprocess.run([BIN, *args], capture_output=True, text=True)
    if failure:
        assert result.returncode and failure in result.stderr.lower(), result
    else:
        result.check_returncode()
        print(result.stdout.strip())


def reconcile(path):
    report = json.loads(path.read_text(encoding="utf-8"))
    assert report["is_synthetic_data"] and report["fills"]
    cash, qty, fees = D(100000), D(0), D(0)
    for fill in report["fills"]:
        size, price = D(fill["qty"]), D(fill["price"])
        signed = size if fill["side"] == "buy" else -size
        fee = price * size * (16 if fill["role"] == "maker" else 26) / 10000
        assert fee == D(fill["fee_usd"])
        cash -= price * signed + fee
        qty += signed
        fees += fee
        assert cash >= 0 and qty >= 0
    curve = path.with_name(path.name.replace("_report.json", "_equity_curve.csv"))
    with curve.open(encoding="utf-8") as stream:
        rows = list(csv.DictReader(stream))
    times = [int(r["timestamp_ns"]) for r in rows]
    assert times == sorted(times)
    last = rows[-1]
    metrics = report["metrics"]
    equity = cash + qty * D(last["mark_price"])
    assert cash == D(last["cash_usd"]) and qty == D(last["position_qty"])
    assert equity == D(last["equity_usd"]) == D(metrics["final_equity_usd"])
    assert fees == D(metrics["total_fees_paid_usd"])
    assert equity - 100000 == D(metrics["net_pnl_usd"])
    print(path.name, "ledger reconciled")


with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    log = root / "synthetic.jsonl"
    run("generate-fixture", "--output", log, "--steps", "400", "--seed", "42")
    run("inspect", "--input", log, "--strict")
    for strategy in ("ma-cross", "buy-and-hold"):
        for speed in ("0", "1000"):
            run("replay", "--input", log, "--strategy", strategy, "--speed", speed,
                "--output-dir", root / speed, "--verify-determinism")
    for path in (root / "0").iterdir():
        assert path.read_bytes() == (root / "1000" / path.name).read_bytes()
        if path.suffix == ".json":
            reconcile(path)
    assert len(list((root / "0").iterdir())) == 4
    with log.open("ab") as stream:
        stream.write(b" ")
    run("inspect", "--input", log, "--strict", failure="integrity mismatch")
    run("generate-fixture", "--output", log, "--inject-bad-checksum-at", "5")
    run("inspect", "--input", log, "--strict", failure="checksum")
    run("inspect", "--input", log)
    print("Verified SHA-256 and CRC32 rejection, accounting and byte equality")
