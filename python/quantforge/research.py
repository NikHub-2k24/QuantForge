"""Chronological selection and seeded circular block bootstrap."""
from decimal import Decimal
import json
import math

from . import _native, backtest, describe


def walk_forward(path, strategy, candidates, *, train, test, config=None):
    """Select by in-sample net PnL only. Test the winner on the next cold window."""
    data = describe(path)
    candidates = [dict(c) for c in candidates]
    if not candidates:
        raise ValueError("supply at least one parameter set")
    folds = json.loads(_native.splits(data["events"], train, test))

    def evaluate(params, start, end):
        result = backtest(path, strategy, params=params, config=config, start=start, end=end)
        if result.report["input_sha256"] != data["sha256"]:
            raise ValueError("dataset changed during walk-forward evaluation")
        if not result.curve:
            raise ValueError("window contains no valid portfolio marks")
        return result

    for fold in folds:
        scores = []
        for params in candidates:
            run = evaluate(params, fold["train_start"], fold["train_end"])
            scores.append(Decimal(run.report["metrics"]["net_pnl_usd"]))
        chosen = max(range(len(scores)), key=scores.__getitem__)
        trial = evaluate(candidates[chosen], fold["test_start"], fold["test_end"])
        yield dict(window=fold, candidates=[dict(c) for c in candidates],
                   train_net_pnl_usd=scores, selected=chosen, out_of_sample=trial)


def monte_carlo(result, *, seed=42, paths=1000, block=8, horizon=None):
    """Resample consecutive event returns with replacement, wrapping at the end."""
    import numpy as np
    returns = result.returns()
    n = len(returns)
    if horizon is None:
        horizon = n
    if (n < 2 or any(type(k) is not int or k < 1 for k in (paths, block, horizon))
            or block > min(n, horizon) or type(seed) is not int or seed < 0):
        raise ValueError("invalid seed, sample, path count, horizon or block length")
    initial = float(result.report["metrics"]["initial_equity_usd"])
    rng = np.random.Generator(np.random.PCG64(seed))
    terminal = np.empty(paths)
    drawdown = np.empty(paths)
    chunk = max(1, min(1024, 250000 // horizon))
    blocks = math.ceil(horizon / block)
    offsets = np.arange(block)
    for first in range(0, paths, chunk):
        size = min(paths-first, chunk)
        starts = rng.integers(0, n, size=(size, blocks, 1))
        indices = ((starts + offsets) % n).reshape(size, -1)[:, :horizon]
        with np.errstate(over="raise", invalid="raise", divide="raise", under="raise"):
            equity = initial * np.cumprod(1 + returns[indices], axis=1)
            peak = np.maximum(initial, np.maximum.accumulate(equity, axis=1))
            terminal[first:first+size] = equity[:, -1]
            drawdown[first:first+size] = (1 - equity / peak).max(axis=1) * 100
    return dict(seed=seed, paths=paths, block=block, horizon=horizon,
                input_sha256=result.report["input_sha256"], window=(result.start, result.end),
                numpy_version=np.__version__, generator="PCG64",
                terminal_usd=np.quantile(terminal, [.05, .5, .95]).tolist(),
                max_drawdown_p95_pct=float(np.quantile(drawdown, .95)),
                loss_frequency=float(np.mean(terminal < initial)))
