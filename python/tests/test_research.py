"""Exercise an installed wheel and the CLI compiled from the same checkout."""
import csv
import hashlib
import json
import os
from decimal import Decimal
from pathlib import Path
import subprocess
import tempfile
import unittest

import numpy as np
import quantforge as q

BIN = os.getenv("QF_BIN", "target/release/quantforge")
CFG = {"monte_carlo": None}


def cli(*args):
    subprocess.run([BIN, *args], check=True, stdout=subprocess.DEVNULL)


class ResearchTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.root = Path(tmp.name)
        cls.source = cls.root / "synthetic.jsonl"
        cls.lake = cls.root / "lake"
        cli("generate-fixture", "--steps", "400", "--seed", "42", "--output", cls.source)
        cli("pack", "--input", cls.source, "--output", cls.lake)

    def test_native_cli_parity(self):
        for name in ("ma-cross", "buy-and-hold"):
            cli("replay", "--input", self.source, "--strategy", name, "--output-dir", self.root)
            result = q.backtest(self.lake, name)
            base = result.report["strategy_name"]
            expected = json.loads((self.root / f"{base}_report.json").read_bytes())
            self.assertEqual(result.report, expected)
            with (self.root / f"{base}_equity_curve.csv").open() as f:
                rows = list(csv.DictReader(f))
            self.assertEqual([r["equity_usd"] for r in rows],
                             [r["equity_usd"] for r in result.curve])
            self.assertEqual(result.equity().height, len(rows))
            self.assertEqual(result.fills().height, len(expected["fills"]))
            self.assertAlmostEqual(float(np.prod(1 + result.returns())),
                                   float(expected["metrics"]["final_equity_usd"]) / 100000)

    def test_python_strategies(self):
        for strategy in ("market-maker", "momentum", "mean-reversion"):
            result = q.backtest(self.lake, strategy, config=CFG)
            self.assertEqual(result, q.backtest(self.source, strategy, config=CFG))
            self.assertTrue(result.report["fills"])
            self.assertEqual(result.report["execution_summary"]["submission_errors"], 0)

    def test_point_in_time_and_suffix_isolation(self):
        observed = []

        class Probe(q.Strategy):
            def on_event(self, state):
                observed.append(state)
                if len(observed) == 1:
                    return q.Decision((q.Order("buy", "0.01"),))
                return q.Decision()

        first = q.backtest(self.source, Probe, start=80, end=160, config=CFG)
        self.assertEqual([s["seq"] for s in observed], list(range(81, 161)))
        self.assertEqual(observed[0]["position"], 0)
        self.assertEqual(observed[0]["receipt_ns"], json.loads(self.source.read_bytes().splitlines()[81])["local_receipt_ts_ns"])
        self.assertIsInstance(observed[0]["asks"][0]["price"], Decimal)
        self.assertGreater(first.report["fills"][0]["timestamp_ns"], observed[0]["time_ns"])
        shorter = self.root / "short.jsonl"
        shorter.write_bytes(b"".join(self.source.read_bytes().splitlines(keepends=True)[:161]))
        Path(str(shorter) + ".sha256").write_text(hashlib.sha256(shorter.read_bytes()).hexdigest())
        states = observed.copy()
        observed.clear()
        second = q.backtest(shorter, Probe, start=80, end=160, config=CFG)
        self.assertEqual(states, observed)
        self.assertEqual(first.curve, second.curve)
        self.assertEqual(first.report["fills"], second.report["fills"])

    def test_walk_forward_train_only(self):
        candidates = [{"fast_window": 5}, {"fast_window": 8}]
        folds = list(q.walk_forward(self.lake, "ma-cross", candidates,
                                    train=300, test=120, config=CFG))
        self.assertEqual(len(folds), 3)
        for i, fold in enumerate(folds):
            trial = fold["out_of_sample"]
            start = i * 120
            self.assertEqual((trial.start, trial.end), (start + 300, start + 420))
            scores = [Decimal(q.backtest(self.source, params=p, start=start,
                                         end=start+300, config=CFG).report["metrics"]["net_pnl_usd"])
                      for p in candidates]
            self.assertEqual(scores, fold["train_net_pnl_usd"])
            winner = scores.index(max(scores))
            self.assertEqual(fold["selected"], winner)
            self.assertEqual(trial, q.backtest(self.source, params=candidates[winner],
                                               start=trial.start, end=trial.end, config=CFG))
            self.assertTrue(all(f["timestamp_ns"] >= trial.curve[0]["timestamp_ns"]
                                for f in trial.report["fills"]))

    def test_bootstrap(self):
        run = q.backtest(self.source, config=CFG)
        params = dict(seed=3, paths=100, block=5)
        self.assertEqual(q.monte_carlo(run, **params), q.monte_carlo(run, **params))
        # A full circular block preserves the compounded return regardless of rotation.
        bootstrap = q.monte_carlo(run, seed=8, paths=20, block=len(run.curve))
        np.testing.assert_allclose(bootstrap["terminal_usd"],
                                   float(run.report["metrics"]["final_equity_usd"]), rtol=1e-12)
        with self.assertRaises(ValueError):
            q.monte_carlo(run, block=0)

    def test_errors_propagate(self):
        class Fails(q.Strategy):
            def on_event(self, state):
                raise RuntimeError("stop now")
        with self.assertRaisesRegex(RuntimeError, "stop now"):
            q.backtest(self.lake, Fails)
        for args in (dict(end=9999), dict(start=2, end=2), dict(params={"slow_window": 2}),
                     dict(config={"misspelled": 1})):
            with self.assertRaises(ValueError):
                q.backtest(self.source, **args)
        bad = self.root / "bad.jsonl"
        bad.write_bytes(self.source.read_bytes())
        Path(str(bad) + ".sha256").write_text("wrong")
        with self.assertRaisesRegex(ValueError, "integrity mismatch"):
            q.backtest(bad, end=10)
