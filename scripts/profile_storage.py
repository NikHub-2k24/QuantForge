"""Linux storage benchmark. Repeat a labeled synthetic session across UTC dates."""
import argparse
import hashlib
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

BIN = "target/release/quantforge"
FIXTURE = Path("fixtures/synthetic_btcusd.jsonl")
DAY = 86_400_000_000_000


def generate(path, sessions):
    """Repeat the same prices, assigning fresh timestamps, sequences and trade IDs."""
    digest = hashlib.sha256()
    seq = 0
    with path.open("xb") as output:
        def emit(value):
            line = (json.dumps(value, separators=(",", ":")) + "\n").encode()
            digest.update(line)
            output.write(line)

        for session in range(sessions):
            with FIXTURE.open(encoding="utf-8") as src:
                header = json.loads(next(src))
                if not header["is_synthetic"]:
                    raise ValueError("benchmark requires a synthetic source")
                if not session:
                    emit(header)
                offset = session // 16 * DAY + session % 16 * 120_000_000_000
                for row in src:
                    event = json.loads(row)
                    seq += 1
                    event["seq"] = seq
                    event["local_receipt_ts_ns"] += offset
                    if event["exchange_ts_ns"] is not None:
                        event["exchange_ts_ns"] += offset
                    if event["payload"]["kind"] == "trade":
                        event["payload"]["trade_id"] += session * 100000
                    emit(event)
    Path(str(path) + ".sha256").write_text(digest.hexdigest() + "\n", encoding="ascii")
    return seq


def measure(label, *command):
    start = time.perf_counter()
    peak = 0
    with subprocess.Popen(command, stdout=subprocess.DEVNULL) as proc:
        while proc.poll() is None:
            try:
                info = Path(f"/proc/{proc.pid}/status").read_text()
            except (FileNotFoundError, ProcessLookupError):
                break
            for line in info.splitlines():
                if line.startswith("VmHWM:"):
                    peak = max(peak, int(line.split()[1]))
            time.sleep(0.001)
        if proc.wait() or not peak:
            raise RuntimeError(f"failed command or unavailable Linux RSS: {command}")
    print(f"{label}: {time.perf_counter() - start:.3f} s, {peak} KiB sampled peak RSS", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sessions", type=int, default=128)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        source, lake = root / "synthetic.jsonl", root / "dataset"
        rows = generate(source, args.sessions)
        measure("pack", BIN, "pack", "--input", source, "--output", lake, "--batch-mib", "4")
        size = sum(p.stat().st_size for p in lake.rglob("*") if p.is_file())
        print(rows, "events,", source.stat().st_size, "JSONL bytes,", size, "dataset bytes,",
              len(list(lake.rglob("*.parquet"))), "parts")
        for path in [source, lake]:
            measure(path.name, BIN, "inspect", "--strict", "--input", path)
        for mode in ["summary", "candles"]:
            measure(mode, sys.executable, "scripts/query_dataset.py", lake, mode, "--memory-mib", "64")
        measure("one day", sys.executable, "scripts/query_dataset.py", lake, "summary",
                "--end", "2026-01-02", "--memory-mib", "64")
        measure("restore", BIN, "unpack", "--input", lake, "--output", root / "restored.jsonl")
