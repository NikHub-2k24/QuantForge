"""Check optional BTC/USD execution constraints using synthetic or saved cloud logs."""
import json
import subprocess
import sys
import tempfile
from decimal import Decimal as D
from pathlib import Path


def verify(source, directory, model):
    profile = directory / "profile.json"
    profile.write_text(json.dumps(model), encoding="utf-8")
    subprocess.run([
        "target/release/quantforge", "replay", "--input", source, "--venue", profile,
        "--strategy", "buy-and-hold", "--output-dir", directory, "--verify-determinism",
    ], check=True, stdout=subprocess.DEVNULL)
    report = json.loads((directory / "buy-and-hold_report.json").read_text(encoding="utf-8"))
    assert report["config"]["execution"]["venue"]["symbol"] == "BTC/USD"
    assert report["execution_summary"]["submission_errors"] == 0
    fills = report["fills"]
    assert fills, "inconclusive run without fills"
    history = []
    for fill in fills:
        now = fill["timestamp_ns"]
        prior = sum(amount for ts, amount in history if now - ts < 30 * 86400 * 10**9)
        px, qty = D(fill["price"]), D(fill["qty"])
        assert px > 0 and px % D(model["price_increment"]) == 0
        assert qty > 0 and qty % D(model["qty_increment"]) == 0
        assert fill["role"] == "taker" and fill["side"] == "buy"
        bps = D(26)
        for tier in model.get("tiers", []):
            if prior >= D(tier["from_usd"]):
                bps = D(tier["taker_bps"])
        assert D(fill["fee_usd"]) == px * qty * bps / 10000
        history.append((now, px * qty))
    print(source, "impact bps", model.get("impact_bps", 0), "verified fills", len(fills))


if __name__ == "__main__":
    rules = json.loads(Path("profiles/kraken-btc-usd.json").read_text(encoding="utf-8"))
    stress = dict(rules, impact_bps="10",
                  tiers=[dict(from_usd="1", maker_bps="10", taker_bps="15")])
    for path in sys.argv[1:] or ["fixtures/synthetic_btcusd.jsonl"]:
        for settings in (rules, stress):
            with tempfile.TemporaryDirectory() as root:
                verify(path, Path(root), settings)
