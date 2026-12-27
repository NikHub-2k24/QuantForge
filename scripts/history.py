"""UTC spot history. Run from the workspace root."""

import calendar, csv, hashlib, io, json, os, sys, tempfile, time, urllib.request, zipfile
from datetime import date, timedelta
from decimal import Decimal as D
from itertools import groupby
from pathlib import Path
import duckdb

ROOT = Path(os.getenv("QF_HISTORY", "data/history"))
FRAMES = {
    "1m": 60,
    "5m": 300,
    "15m": 900,
    "30m": 1800,
    "1h": 3600,
    "4h": 14400,
    "1d": 86400,
}
ASSETS = ("BTC", "ETH", "SOL")
DAY = 86400


def epoch(day):
    return (date.fromisoformat(day) - date(1970, 1, 1)).days * DAY


def iso(t):
    return str(date(1970, 1, 1) + timedelta(days=t // DAY))


def db():
    return duckdb.connect(
        config={"threads": 1, "memory_limit": "64MB", "preserve_insertion_order": False}
    )


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def atomic(path, data):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data))
    tmp.replace(path)


def directory(venue, asset, frame, kind="ohlcv"):
    if asset not in ASSETS or venue not in ("Binance", "Kraken") or frame not in FRAMES:
        raise ValueError("Unsupported market")
    symbol = asset + ("_USD" if venue == "Kraken" else "_USDT")
    return (
        ROOT
        / f"exchange={venue}"
        / f"symbol={symbol}"
        / f"type={kind}"
        / f"frame={frame}"
    )


def save(con, base, rows, source, step, trade=False):
    # Sorted input, one day on disk at a time. Never overwrite conflicting history.
    previous = -1
    for day, group in groupby(rows, lambda r: iso(r[0] // 1000000 if trade else r[0])):
        folder = base / ("date=" + day)
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / "part.parquet"
        meta = folder / "info.json"
        with tempfile.TemporaryDirectory(dir=folder) as temp:
            raw = Path(temp) / "rows.csv"
            with raw.open("w", encoding="utf-8", newline="") as out:
                writer = csv.writer(out, lineterminator="\n")
                for row in group:
                    t = row[0]
                    key = row[1] if trade else t
                    if trade and previous >= 0 and key != previous + 1:
                        raise ValueError("Non-contiguous trade IDs")
                    if key <= previous or (
                        not trade and (t % step or t + step > time.time())
                    ):
                        raise ValueError(
                            f"Duplicate, unordered, partial or misaligned row {t}"
                        )
                    previous = key
                    if trade:
                        if not all(D(x).is_finite() and D(x) > 0 for x in row[2:]):
                            raise ValueError("Invalid trade")
                    else:
                        o, h, l, c, v = map(D, row[1:])
                        if not all(x.is_finite() for x in [o, h, l, c, v]) or not (
                            0 < l <= min(o, c) <= max(o, c) <= h and v >= 0
                        ):
                            raise ValueError("Invalid OHLCV")
                    writer.writerow(row)
            names = (
                ["t", "id", "price", "qty"] if trade else ["t", "o", "h", "l", "c", "v"]
            )
            schema = {
                n: "BIGINT" if n in ("t", "id") else "DECIMAL(36,14)" for n in names
            }
            con.execute(
                "create or replace temp table incoming as select * from read_csv("
                f"?,columns={schema},header=false,auto_detect=false,delim=',')",
                [str(raw)],
            )
            sql = "select * from incoming"
            if meta.exists():
                info = json.loads(meta.read_text())
                if digest(path) != info["sha256"]:
                    raise ValueError("Corrupt partition " + day)
                if info["source"] != source:
                    raise ValueError("Use separate roots for different sources")
                con.execute(
                    "create or replace temp table prior as select * from read_parquet(?,hive_partitioning=false)",
                    [str(path)],
                )
                sql += " union select * from prior"
            key = "id" if trade else "t"
            count, unique, first, last = con.execute(
                f"select count(*),count(distinct {key}),min(t),max(t) from ({sql})"
            ).fetchone()
            if count != unique:
                raise ValueError("Conflicting observations")
            tmp = Path(temp) / "part.parquet"
            con.execute(
                f"copy ({sql} order by {key}) to ? (format parquet, compression zstd)",
                [str(tmp)],
            )
            tmp.replace(path)
            atomic(
                meta,
                dict(
                    first=first,
                    last=last,
                    count=count,
                    size=path.stat().st_size,
                    source=source,
                    sha256=digest(path),
                ),
            )


def catalog():
    result = []
    for base in sorted(ROOT.glob("exchange=*/symbol=*/type=ohlcv/frame=*")):
        venue, symbol, _, frame = [p.split("=")[1] for p in base.parts[-4:]]
        items = [
            json.loads(m.read_text()) for m in sorted(base.glob("date=*/info.json"))
        ]
        if not items:
            continue
        first, last = items[0]["first"], items[-1]["last"]
        count = sum(i["count"] for i in items)
        result.append(
            dict(
                id=str(base.relative_to(ROOT)),
                venue=venue,
                pair=symbol.replace("_", "/"),
                frame=frame,
                start=iso(first + DAY - 1),
                end=iso(last + FRAMES[frame] - DAY),
                first=first,
                last=last,
                count=count,
                size=sum(i["size"] for i in items),
                missing=(last - first) // FRAMES[frame] + 1 - count,
                source=", ".join(sorted({i["source"] for i in items})),
            )
        )
    progress = ROOT / "progress.json"
    return dict(
        datasets=result,
        progress=json.loads(progress.read_text()) if progress.exists() else None,
    )


def bounded_copy(response, out, limit):
    while chunk := response.read(1024 * 1024):
        limit -= len(chunk)
        if limit < 0:
            raise ValueError("Exchange download exceeds size limit")
        out.write(chunk)


def fetch(url, path):
    if path.exists():
        return
    time.sleep(1.1)
    tmp = path.with_suffix(".partial")
    limit = 4096 if url.endswith(".CHECKSUM") else (
        8 * 1024**3 if "-trades-" in url else 32 * 1024**2
    )
    try:
        with urllib.request.urlopen(url, timeout=60) as response, tmp.open("wb") as out:
            bounded_copy(response, out, limit)
        tmp.replace(path)
    finally:
        tmp.unlink(missing_ok=True)


def month(con, asset, ym, trade=False):
    base = directory("Binance", asset, "1m", "trades" if trade else "ohlcv")
    begin = epoch(ym + "-01")
    end = begin + DAY * calendar.monthrange(*map(int, ym.split("-")))[1]
    if end > time.time():
        raise ValueError("Choose a completed month")
    cache = ROOT / "cache"
    cache.mkdir(parents=True, exist_ok=True)
    pair = asset + "USDT"
    category = "trades" if trade else "klines"
    part = "trades" if trade else "1m"
    name = f"{pair}-{part}-{ym}.zip"
    url = (
        f"https://data.binance.vision/data/spot/monthly/{category}/{pair}/"
        + ("" if trade else "1m/")
        + name
    )
    path = cache / name
    checksum = cache / (name + ".CHECKSUM")
    fetch(url + ".CHECKSUM", checksum)
    fetch(url, path)
    if digest(path) != checksum.read_text().split()[0]:
        raise ValueError("Exchange checksum mismatch")
    checkpoint = cache / (name + ".done")
    if checkpoint.exists() and checkpoint.stat().st_size:
        saved = json.loads(checkpoint.read_text())
        if saved["archive"] == digest(path) and all(
            (base / day / "info.json").exists()
            and (base / day / "part.parquet").exists()
            and digest(base / day / "part.parquet") == sha
            for day, sha in saved["parts"].items()
        ):
            return
    source = "Binance Spot · data.binance.vision"

    def rows(stream):
        for r in csv.reader(stream):
            if r[0] == "timestamp":
                continue
            stamp = int(r[4 if trade else 0])
            us = stamp if stamp >= 10**15 else stamp * 1000
            if not begin * 10**6 <= us < end * 10**6:
                raise ValueError("Wrong month")
            if trade:
                yield [us, int(r[0]), r[1], r[2]]
            else:
                if us % 1000000:
                    raise ValueError("Invalid open time")
                i = 1
                yield [us // 1000000, *r[i : i + 5]]

    with (
        zipfile.ZipFile(path) as archive,
        archive.open(name[:-3] + "csv") as member,
        io.TextIOWrapper(member, encoding="utf-8", newline="") as stream,
    ):
        if archive.getinfo(name[:-3] + "csv").file_size > (64 * 1024**3 if trade else 64 * 1024**2):
            raise ValueError("Exchange CSV exceeds size limit")
        save(con, base, rows(stream), source, 60, trade)
    parts = {}
    for t in range(begin, end, DAY):
        day = "date=" + iso(t)
        info = base / day / "info.json"
        if info.exists():
            parts[day] = json.loads(info.read_text())["sha256"]
    if not parts:
        raise ValueError("Empty archive")
    atomic(checkpoint, dict(archive=digest(path), parts=parts))


def kraken(con, asset, frame):
    base = directory("Kraken", asset, frame)
    step = FRAMES[frame]
    time.sleep(1.2)
    url = f"https://api.kraken.com/0/public/OHLC?pair={asset}USD&interval={step//60}"
    with urllib.request.urlopen(url, timeout=30) as response:
        payload = io.BytesIO()
        bounded_copy(response, payload, 2 * 1024**2)
        data = json.loads(payload.getvalue())
    if data["error"]:
        raise ValueError(data["error"])
    candles = next(v for k, v in data["result"].items() if k != "last")
    save(
        con,
        base,
        ([r[0], *r[1:5], r[6]] for r in candles[:-1]),
        "Kraken REST OHLC",
        step,
    )


def ingest(provider, assets, periods):
    if provider not in ("binance", "trades", "kraken"):
        raise ValueError(provider)
    ROOT.mkdir(parents=True, exist_ok=True)
    jobs = [(a, m) for a in assets for m in periods]
    with db() as con:
        for i, (a, m) in enumerate(jobs):
            atomic(
                ROOT / "progress.json",
                f"{provider} · {a} {m} · {i}/{len(jobs)} complete",
            )
            try:
                if provider == "kraken":
                    kraken(con, a, m)
                else:
                    month(con, a, m, provider == "trades")
            except Exception:
                atomic(
                    ROOT / "progress.json",
                    f"Stopped at {a} {m} · {i}/{len(jobs)} complete",
                )
                raise
    atomic(ROOT / "progress.json", f"{provider} · {len(jobs)}/{len(jobs)} complete")


if __name__ == "__main__":
    if sys.argv[1] == "catalog":
        print(json.dumps(catalog()))
    else:
        ingest(sys.argv[1], sys.argv[2].split(","), sys.argv[3:])
