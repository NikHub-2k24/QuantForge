import tempfile, unittest
from pathlib import Path
from decimal import Decimal as D
from candles import compare, stream
from history import save, db, DAY


class History(unittest.TestCase):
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
