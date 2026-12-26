"""Run the SDK against a synthetic fixture and write one research summary to stdout."""
import json
from pathlib import Path

import quantforge as qf


def main():
    source = Path("fixtures/synthetic_btcusd.jsonl")
    info = qf.describe(source)
    if not info["header"]["is_synthetic"]:
        raise ValueError("this example requires a synthetic fixture")
    config = {"monte_carlo": None}
    summary = {"source": info, "engine_version": qf.__version__, "strategies": {}, "folds": []}
    for name in ("buy-and-hold", "ma-cross", "momentum", "mean-reversion", "market-maker"):
        result = qf.backtest(source, name, config=config)
        summary["config"] = result.report["config"]
        summary["strategies"][name] = {
            "parameters": result.report["strategy_parameters"],
            "fills": result.fills().height,
            "marks": result.equity().height,
            "metrics": result.report["metrics"],
            "bootstrap": qf.monte_carlo(result, seed=42, paths=1000, block=8),
        }
    candidates = [{"fast_window": 5, "slow_window": 16}, {"fast_window": 8, "slow_window": 24}]
    for fold in qf.walk_forward(source, "ma-cross", candidates, train=300, test=120, config=config):
        trial = fold.pop("out_of_sample")
        summary["folds"].append({
            **fold, "test_metrics": trial.report["metrics"],
            "test_fills": trial.fills().height,
        })
    print(json.dumps(summary, default=str, sort_keys=True, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
