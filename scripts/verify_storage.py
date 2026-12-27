"""Cross-check native Parquet replay, exact restoration, and DuckDB projections."""
import argparse
import csv
import datetime as dt
import hashlib
import io
import json
import subprocess
import tempfile
from collections import defaultdict
from decimal import Decimal
from pathlib import Path

from query_dataset import query


def analytics(dataset, mode, start=None, end=None):
    text = io.StringIO()
    query(dataset, mode, start, end, 64, text)
    return list(csv.DictReader(io.StringIO(text.getvalue())))


def check(source, work, binary, depth):
    def run(*args, reject=None):
        result = subprocess.run([binary, *args], text=True, capture_output=True)
        if reject:
            if not result.returncode or reject not in result.stderr:
                raise AssertionError(result)
        elif result.returncode:
            raise RuntimeError(result.stderr)

    dataset = work / "lake"
    restored = work / "restored.jsonl"
    run("pack", "--input", source, "--output", dataset, "--depth", depth, "--batch-mib", "1")
    run("unpack", "--input", dataset, "--output", restored)
    with source.open("rb") as original, restored.open("rb") as copy:
        digest = hashlib.sha256()
        while block := original.read(65536):
            assert copy.read(len(block)) == block
            digest.update(block)
        assert not copy.read(1)
    run("inspect", "--input", dataset, "--depth", depth, "--strict")
    run("replay", "--input", dataset, "--depth", depth, "--max-events", "1",
        "--output-dir", work / "limited", reject="event budget exceeded")
    assert not (work / "limited").exists()
    for strategy in ("ma-cross", "buy-and-hold"):
        for name, path in (("original", source), ("parquet", dataset)):
            run("replay", "--input", path, "--depth", depth, "--strategy", strategy,
                "--output-dir", work / name, "--verify-determinism")
    reports = list((work / "original").iterdir())
    assert len(reports) == 4
    for path in reports:
        assert path.read_bytes() == (work / "parquet" / path.name).read_bytes()
        if path.suffix == ".json":
            assert json.loads(path.read_bytes())["input_sha256"] == digest.hexdigest()

    counts = defaultdict(int)
    trades = defaultdict(list)
    with source.open(encoding="utf-8") as stream:
        header = json.loads(next(stream))
        for line in stream:
            event = json.loads(line)
            ts = dt.datetime.fromtimestamp(event["local_receipt_ts_ns"] // 10**9, dt.timezone.utc)
            counts[ts.date().isoformat()] += 1
            payload = event["payload"]
            if payload["kind"] == "trade":
                trades[ts.strftime("%Y-%m-%d %H:%M:00")].append(payload)
    summary = analytics(dataset, "summary")
    assert {r["receipt_date"]: int(r["events"]) for r in summary} == counts
    first = dt.date.fromisoformat(min(counts))
    assert analytics(dataset, "summary", first, first + dt.timedelta(days=1)) == summary[:1]
    candles = analytics(dataset, "candles")
    assert len(candles) == len(trades)
    for row in candles:
        assert row["source"] == header["source"] and row["input_sha256"] == digest.hexdigest()
        prints = trades[row["minute_utc"]]
        prices = [Decimal(p["price"]) for p in prints]
        assert len(prices) == int(row["trades"])
        assert [Decimal(row[k]) for k in ("open", "high", "low", "close")] == [
            prices[0], max(prices), min(prices), prices[-1]]
        assert Decimal(row["volume"]) == sum(Decimal(p["qty"]) for p in prints)
        assert Decimal(row["taker_buy_volume"]) == sum(
            Decimal(p["qty"]) for p in prints if p["side"] == "buy")
    parts = list(dataset.rglob("*.parquet"))
    with parts[0].open("r+b") as f:
        f.write(b"FAIL")
    run("inspect", "--input", dataset, "--depth", depth, "--strict", reject="digest mismatch")
    try:
        analytics(dataset, "summary")
    except ValueError as error:
        assert "digest mismatch" in str(error)
    else:
        raise AssertionError("corrupt partition accepted by analytics")
    print(source.name, sum(counts.values()), "events,", len(parts), "parts,", len(candles),
          "candles, replay and corruption checks passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sources", type=Path, nargs="+")
    parser.add_argument("--depth", default="10")
    parser.add_argument("--binary", default="target/release/quantforge")
    args = parser.parse_args()
    for source in args.sources:
        with tempfile.TemporaryDirectory() as tmp:
            check(source, Path(tmp), args.binary, args.depth)
