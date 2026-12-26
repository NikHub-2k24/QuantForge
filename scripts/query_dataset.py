"""Read verified QuantForge Parquet partitions with DuckDB and emit CSV."""
import argparse
import csv
import datetime as dt
import hashlib
import json
import re
import sys
import tempfile
from pathlib import Path

import duckdb


def verified_parts(root, start, end):
    """Validate manifest structure and hash only files selected for this query."""
    raw = (root / "manifest.json").read_bytes()
    if hashlib.sha256(raw).hexdigest() != (root / "manifest.sha256").read_text().strip():
        raise ValueError("manifest digest mismatch")
    manifest = json.loads(raw)
    header = json.loads(manifest["header_json"])
    venues = {"synthetic_fixture": "synthetic", "kraken_spot_ws_v2": "kraken"}
    venue = venues[header["source"]]
    symbol = header["symbol"]
    if (manifest["version"] != 1 or header["schema_version"] != 1
            or header["is_synthetic"] != (venue == "synthetic")
            or not re.fullmatch(r"[A-Za-z0-9/_.-]{1,96}", symbol)):
        raise ValueError("invalid dataset version or provenance")
    prefix = f"venue={venue}/instrument={symbol.replace('/', '%2F')}/date="
    paths = []
    count = 0
    for index, part in enumerate(manifest["parts"]):
        name = part["path"]
        date = name[len(prefix):len(prefix) + 10]
        day = dt.date.fromisoformat(date)
        if (name != f"{prefix}{day.isoformat()}/part-{index:08}.parquet"
                or part["first_seq"] != count + 1 or not 1 <= part["rows"] <= 65536):
            raise ValueError("invalid partition path or sequence")
        count += part["rows"]
        if (start and day < start) or (end and day >= end):
            continue
        path = (root / name).resolve(strict=True)
        if not path.is_relative_to(root) or path.stat().st_size != part["bytes"]:
            raise ValueError(f"invalid partition {name}")
        digest = hashlib.sha256()
        with path.open("rb") as stream:
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(block)
        if digest.hexdigest() != part["sha256"]:
            raise ValueError(f"partition digest mismatch {name}")
        paths.append(str(path))
    if count != manifest["rows"] or not paths:
        raise ValueError("manifest count mismatch or no matching dates")
    return paths, header, manifest["input_sha256"]


SUMMARY = """
SELECT date AS receipt_date, count(*) AS events,
       count(*) FILTER (WHERE kind = 'book_snapshot') AS snapshots,
       count(*) FILTER (WHERE kind = 'book_update') AS updates,
       count(*) FILTER (WHERE kind = 'trade') AS trades,
       count(*) FILTER (WHERE kind = 'book_invalidated') AS invalidations,
       min(seq) AS first_seq, max(seq) AS last_seq,
       min(receipt_ns) AS first_ns, max(receipt_ns) AS last_ns
FROM events GROUP BY date ORDER BY date
"""

CANDLES = """
WITH prints AS (
  SELECT date, seq, date_trunc('minute',make_timestamp_ns(receipt_ns)) AS minute_utc,
         CAST(trade_price AS DECIMAL(38,18)) AS price,
         CAST(trade_qty AS DECIMAL(38,18)) AS qty, trade_side
  FROM events WHERE kind = 'trade'
)
SELECT date AS receipt_date, minute_utc, arg_min(price, seq) AS open,
       max(price) AS high, min(price) AS low, arg_max(price, seq) AS close,
       sum(qty) AS volume, count(*) AS trades,
       sum(CASE WHEN trade_side='buy' THEN qty ELSE 0 END) AS taker_buy_volume
FROM prints GROUP BY date, minute_utc ORDER BY minute_utc
"""


def query(root, mode, start, end, memory_mib, output):
    if memory_mib < 32 or (start and end and start >= end):
        raise ValueError("need at least 32 MiB and an increasing date range")
    paths, header, digest = verified_parts(root.resolve(), start, end)
    with tempfile.TemporaryDirectory() as spill, duckdb.connect(config={
        "memory_limit": f"{memory_mib}MiB", "threads": 1, "temp_directory": spill,
        "preserve_insertion_order": False, "autoload_known_extensions": False,
        "autoinstall_known_extensions": False,
    }) as db:
        db.read_parquet(paths, hive_partitioning=True).create_view("events")
        if mode == "candles" and db.execute("""
            SELECT EXISTS(SELECT 1 FROM events WHERE kind='trade' AND
                (length(split_part(trade_price, '.', 2)) > 18
                OR length(split_part(trade_qty, '.', 2)) > 18))
        """).fetchone()[0]:
            raise ValueError("trade precision exceeds candle DECIMAL(38,18)")
        result = db.execute({"summary": SUMMARY, "candles": CANDLES}[mode])
        writer = csv.writer(output, lineterminator="\n")
        writer.writerow(["source", "symbol", "input_sha256", *(d[0] for d in result.description)])
        while rows := result.fetchmany(512):
            for row in rows:
                writer.writerow([header["source"], header["symbol"], digest, *row])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("mode", choices=["summary", "candles"])
    parser.add_argument("--start", type=dt.date.fromisoformat, help="inclusive UTC date")
    parser.add_argument("--end", type=dt.date.fromisoformat, help="exclusive UTC date")
    parser.add_argument("--memory-mib", type=int, default=128)
    args = parser.parse_args()
    query(args.dataset, args.mode, args.start, args.end, args.memory_mib, sys.stdout)
