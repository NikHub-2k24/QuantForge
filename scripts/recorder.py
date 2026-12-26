"""Run one independent rotating public feed per pair."""

import argparse, json, os, signal, subprocess, threading, uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path("data/sessions")
CLI = os.environ.get("QF_CLI", "target/release/quantforge")
stop = threading.Event()


def pack(path):
    with path.open() as f:
        header = json.loads(next(f))
        first = last = next(f)
        snapshot = False
        for line in f:
            snapshot |= '"kind":"book_snapshot"' in line
            last = line
    if not snapshot:
        raise ValueError("No snapshot")
    tmp = path.with_suffix(".packing")
    if tmp.exists():
        tmp.rename(path.with_suffix(".interrupted-" + uuid.uuid4().hex))
    subprocess.run(
        [CLI, "pack", "--input", str(path), "--output", str(tmp)], check=True
    )
    manifest = json.loads((tmp / "manifest.json").read_text())
    sha = manifest["input_sha256"]
    info = dict(
        digest=sha,
        source=header["source"],
        synthetic=False,
        symbol=header["symbol"],
        count=manifest["rows"],
        first=json.loads(first)["local_receipt_ts_ns"] // 1000000,
        last=json.loads(last)["local_receipt_ts_ns"] // 1000000,
    )
    (tmp / "session.json").write_text(json.dumps(info))
    target = ROOT / sha
    if not target.exists():
        tmp.rename(target)
    else:
        if json.loads((target / "session.json").read_text()) != info:
            raise ValueError("Session conflict")
        import shutil

        shutil.rmtree(tmp)
    path.unlink()
    path.with_suffix(".jsonl.sha256").unlink(missing_ok=True)
    print("Saved", sha, flush=True)


def worker(asset, args):
    prefix = ("manual" if args.once else "auto") + asset
    if not args.once:
        for stage in ROOT.glob(prefix + "*.jsonl"):
            try:
                pack(stage)
            except (ValueError, StopIteration, subprocess.CalledProcessError):
                stage.rename(stage.with_suffix(".invalid"))
    delay = 5
    while not stop.is_set():
        path = ROOT / (prefix + uuid.uuid4().hex + ".jsonl")
        child = subprocess.Popen(
            [
                CLI,
                "record",
                "--symbol",
                asset + "/USD",
                "--duration-secs",
                str(args.seconds),
                "--max-events",
                "100000",
                "--output",
                str(path),
            ]
        )
        while child.poll() is None:
            if stop.wait(0.5):
                child.send_signal(signal.SIGINT)
                child.wait()
                break
        try:
            if child.returncode:
                raise ValueError("Recording failed")
            pack(path)
            delay = 5
        except (ValueError, StopIteration, subprocess.CalledProcessError):
            if path.exists():
                path.rename(path.with_suffix(".invalid"))
            if args.once:
                raise
            stop.wait(delay)
            delay = min(120, delay * 2)
        if args.once:
            return


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--seconds", type=int, default=900)
    parser.add_argument("--once", action="store_true")
    parser.add_argument("assets", nargs="*", default=["BTC", "ETH", "SOL"])
    args = parser.parse_args()
    if args.seconds < 5 or not set(args.assets) <= set(["BTC", "ETH", "SOL"]):
        parser.error("Check pairs and duration")
    ROOT.mkdir(parents=True, exist_ok=True)
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, lambda *_: stop.set())
    with ThreadPoolExecutor(max_workers=3) as pool:
        list(pool.map(lambda a: worker(a, args), set(args.assets)))
