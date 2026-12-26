"""Cross-check normalized Kraken depth independently of the Rust book and parser."""
import argparse
import hashlib
import json
import zlib
from collections import Counter
from decimal import Decimal
from pathlib import Path


def digits(number):
    return format(number, "f").replace(".", "").lstrip("0")


def audit(path, minimum_seconds):
    digest = hashlib.sha256()
    counts = Counter()
    depth = first = last = last_trade = None
    largest_gap = 0
    sides = {"asks": {}, "bids": {}}
    with path.open("rb") as stream:
        line = next(stream)
        digest.update(line)
        header = json.loads(line)
        if (header["source"], header["symbol"], header["is_synthetic"]) != (
            "kraken_spot_ws_v2", "BTC/USD", False
        ):
            raise ValueError("expected public Kraken BTC/USD")
        for seq, line in enumerate(stream, 1):
            digest.update(line)
            event = json.loads(line)
            ts = event["local_receipt_ts_ns"]
            if event["seq"] != seq or ts <= 0 or (last is not None and ts < last):
                raise ValueError(f"invalid sequence or receipt time at {seq}")
            if event["symbol"] != header["symbol"] or event["source"] != header["source"]:
                raise ValueError(f"source changed at {seq}")
            first = first or ts
            largest_gap = max(largest_gap, ts - (last or ts))
            last = ts
            data = event["payload"]
            kind = data["kind"]
            counts[kind] += 1
            if kind == "connection_status" or kind == "book_invalidated":
                depth = None
            if kind == "trade":
                when = event["exchange_ts_ns"]
                if last_trade is not None and when < last_trade:
                    counts["trade_time_regressions"] += 1
                last_trade = when
            if kind == "book_snapshot":
                depth = data["depth"]
                for side in sides.values():
                    side.clear()
            if kind not in ("book_snapshot", "book_update"):
                continue
            if not depth:
                raise ValueError(f"unsynchronized update at {seq}")
            parts = []
            for name, levels in sides.items():
                for level in data[name]:
                    px, qty = Decimal(level["price"]), Decimal(level["qty"])
                    if px <= 0 or qty < 0:
                        raise ValueError(f"invalid level at {seq}")
                    if qty:
                        levels[px] = digits(px) + digits(qty)
                    else:
                        levels.pop(px, None)
                ordered = sorted(levels, reverse=name == "bids")
                for px in ordered[depth:]:
                    del levels[px]
                parts.extend(levels[px] for px in ordered[:min(depth, 10)])
            if not all(sides.values()) or max(sides["bids"]) >= min(sides["asks"]):
                raise ValueError(f"missing or crossed side at {seq}")
            if zlib.crc32("".join(parts).encode("ascii")) != data["checksum"]:
                raise ValueError(f"CRC32 mismatch at {seq}")
    if digest.hexdigest() != Path(str(path) + ".sha256").read_text().split()[0]:
        raise ValueError("file digest mismatch")
    if not counts["book_update"] or not counts["trade"]:
        raise ValueError("no updates or trades")
    duration = (last - first) / 1e9
    print(json.dumps(dict(counts=counts, seconds=duration, max_gap_sec=largest_gap / 1e9,
                          sha256=digest.hexdigest()), indent=2))
    if duration < minimum_seconds or counts["book_invalidated"] or counts["connection_status"] != 1:
        raise ValueError("short or interrupted capture")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--minimum-seconds", type=int, default=0)
    args = parser.parse_args()
    audit(args.path, args.minimum_seconds)
