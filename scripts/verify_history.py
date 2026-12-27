"""Compare official cached Binance spot klines with the daily Parquet rows."""

import csv
import io
from decimal import Decimal
from zipfile import ZipFile
from itertools import zip_longest
from history import ROOT, db, digest, directory


def verify(con, archive):
    if digest(archive) != archive.with_suffix(".zip.CHECKSUM").read_text().split()[0]:
        raise ValueError("Archive checksum mismatch")
    pair, interval, month = archive.stem.split("-", 2)
    path = (
        directory("Binance", pair[:-4], interval)
        / ("date=" + month + "-*")
        / "part.parquet"
    )
    cursor = con.execute(
        "select t,o,h,l,c,v from read_parquet(?) order by t", [str(path)]
    )

    def stored():
        while batch := cursor.fetchmany(512):
            yield from batch

    count = 0
    with ZipFile(archive) as z, z.open(archive.stem + ".csv") as stream:
        for source, row in zip_longest(csv.reader(io.TextIOWrapper(stream)), stored()):
            multiplier = 1000000 if month >= "2025-01" else 1000
            if (
                not source
                or not row
                or int(source[0]) != row[0] * multiplier
                or tuple(map(Decimal, source[1:6])) != row[1:]
            ):
                raise ValueError(f"{archive.name} mismatch at {count+1}")
            count += 1
    print(archive.name, count, "verified")
    return count


if __name__ == "__main__":
    with db() as con:
        files = sorted((ROOT / "cache").glob("*USDT-1m-*.zip"))
        if not files:
            raise SystemExit("No downloaded archives")
        print(sum(verify(con, f) for f in files), "rows")
