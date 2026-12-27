import tempfile, unittest
from pathlib import Path
from decimal import Decimal as D
from candles import compare, stream
from history import save, db, DAY


class History(unittest.TestCase):
    def test_download_limit(self):
        from history import bounded_copy
        from io import BytesIO
        output = BytesIO()
        bounded_copy(BytesIO(b"abc"), output, 3)
        self.assertEqual(output.getvalue(), b"abc")
        with self.assertRaisesRegex(ValueError, "size limit"):
            bounded_copy(BytesIO(b"abcd"), output, 3)
        self.assertEqual(output.getvalue(), b"abc")

    def test_next_open_and_costs(self):
        data = [
            (i, D(o), D(100), D(1), D(c), 0)
            for i, (o, c) in enumerate([(1, 1), (2, 2), (50, 100)])
        ]
        r = compare(data, 3, D(101), D(".01"), D(0), 1, 2)
        self.assertEqual(r["cross"]["equity"], 200)
        self.assertEqual(r["cross"]["fees"], 1)
        self.assertEqual(r["hold"]["equity"], 5000)
        self.assertEqual(
            compare(data[:2], 2, D(101), D(0), D(0), 1, 2)["cross"]["trades"], 0
        )

    def test_resume_gap_and_corruption(self):
        with tempfile.TemporaryDirectory() as root, db() as con:
            base = Path(root)
            rows = [[t, 1, 2, 1, 2, 3] for t in range(0, DAY, 3600)]

            def read():
                return list(stream(con, base, 0, DAY, 14400, 3600))

            for _ in range(2):
                save(con, base, rows[:-1], "test", 3600)
            with self.assertRaises(ValueError):
                read()
            save(con, base, rows[-1:], "test", 3600)
            self.assertEqual(len(read()), 6)
            self.assertEqual(read()[0][-1], 12)
            with self.assertRaises(ValueError):
                save(con, base, [[0, 1, 2, 1, 1, 3]], "test", 3600)
            next(base.rglob("*.parquet")).write_bytes(b"bad")
            with self.assertRaises(ValueError):
                read()

    def test_exchange_archive_to_report(self):
        import zipfile
        import history
        import candles
        from unittest.mock import patch

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache = root / "cache"
            cache.mkdir()
            archive = cache / "BTCUSDT-1m-2025-01.zip"
            start = history.epoch("2025-01-01")
            rows = "".join(
                f"{t*1000000},2,3,1,2,1\n" for t in range(start, start + DAY, 60)
            )
            with zipfile.ZipFile(archive, "w") as z:
                z.writestr(archive.stem + ".csv", rows)
            checksum = archive.with_suffix(".zip.CHECKSUM")
            checksum.write_text(history.digest(archive))
            with (
                patch.object(history, "ROOT", root),
                patch.object(candles, "ROOT", root),
            ):
                # Fail mid-stream and retain the archive reference so garbage
                # collection cannot hide a leaked handle on any platform.
                opened = zipfile.ZipFile(archive)
                with (
                    patch.object(zipfile, "ZipFile", return_value=opened),
                    patch.object(history, "save", side_effect=OSError("disk full")),
                    self.assertRaisesRegex(OSError, "disk full"),
                ):
                    history.ingest("binance", ["BTC"], ["2025-01"])
                self.assertIsNone(opened.fp)
                for _ in range(2):
                    history.ingest("binance", ["BTC"], ["2025-01"])
                d = history.catalog()["datasets"][0]
                self.assertEqual(d["count"], 1440)
                result = candles.run(
                    dict(
                        id=d["id"],
                        frame="1h",
                        start=d["start"],
                        end=d["end"],
                        capital=100,
                        fee=0,
                        slip=0,
                        fast=2,
                        slow=3,
                    )
                )
                self.assertEqual(result["count"], 24)
                self.assertEqual(result["hold"]["equity"], 100)
                checksum.write_text("invalid")
                with self.assertRaises(ValueError):
                    history.ingest("binance", ["BTC"], ["2025-01"])

    def test_drawdown_stop_uses_next_open(self):
        rows = [
            (i, D(o), D(10), D(1), D(c), 1)
            for i, (o, c) in enumerate([(1, 1), (2, 2), (10, 5), (4, 6), (8, 9)])
        ]
        r = compare(rows, 5, D(100), D(0), D(0), 1, 2, D(".5"), D(20))
        m = r["cross"]
        self.assertEqual([x["t"] for x in m["events"]], [2000, 3000])
        self.assertEqual((m["pnl"], m["orders"], m["win"]), (-30, 2, 0))
        self.assertEqual(m["turnover"], 70)
        self.assertTrue(m["stopped"])
        self.assertFalse(r["hold"]["stopped"])

    def test_strategy_decisions_match_builtin_without_future_rows(self):
        prices = [10, 11, 13, 15, 17, 10, 8, 9, 12, 15, 20]
        rows = [(i * 60, D(v), D(v), D(v), D(v), D(1)) for i, v in enumerate(prices)]
        seen = []

        def crossover(state):
            seen.append(int(state["bar"]["close"]))
            self.assertEqual(seen, prices[: len(seen)])
            if len(seen) < 3:
                return None
            return D(int(sum(seen[-2:]) * 3 > sum(seen[-3:]) * 2))

        args = (rows, len(rows), D(100), D(".001"), D(".0002"), 2, 3)
        standard = compare(*args)
        custom = compare(*args, decide=crossover)
        self.assertEqual(custom["cross"], standard["cross"])
        self.assertEqual(custom["hold"], standard["hold"])
        self.assertEqual(seen, prices)
