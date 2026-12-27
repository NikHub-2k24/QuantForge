"""Validate a fresh or previously recorded public Kraken BTC/USD capture."""
import json
import subprocess
import sys
import tempfile
from pathlib import Path


def run(*args):
    subprocess.run(["target/release/quantforge", *args], check=True)


def validate(path):
    run("inspect", "--input", path, "--strict")
    updates = trades = 0
    with path.open(encoding="utf-8") as stream:
        header = json.loads(next(stream))
        if header["source"] != "kraken_spot_ws_v2" or header["symbol"] != "BTC/USD":
            raise ValueError("expected an observed Kraken BTC/USD log")
        for line in stream:
            event = json.loads(line)
            payload = event["payload"]
            kind = payload["kind"]
            if kind == "book_invalidated" or (
                kind == "connection_status" and payload["state"] != "connected"
            ):
                raise ValueError(f"interrupted feed at sequence {event['seq']}")
            if event["local_receipt_ts_ns"] <= 0:
                raise ValueError("missing receipt time")
            if kind in ("book_update", "trade"):
                if not event["exchange_ts_ns"]:
                    raise ValueError("missing exchange time")
                updates += kind == "book_update"
                trades += kind == "trade"
    if not updates or not trades:
        raise ValueError("inconclusive capture, need both book updates and trades")


def main():
    if len(sys.argv) > 2:
        sys.exit("usage: python3 scripts/verify_live.py [capture.jsonl]")
    Path("data").mkdir(exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="kraken-", dir="data"))
    print("Run directory", output, flush=True)
    if len(sys.argv) == 2:
        path = Path(sys.argv[1])
    else:
        path = output / "btc.jsonl"
        run("record", "--duration-secs", "15", "--output", path)
    validate(path)
    for strategy in ("buy-and-hold", "ma-cross"):
        run("replay", "--input", path, "--strategy", strategy,
            "--verify-determinism", "--output-dir", output)


if __name__ == "__main__":
    main()
