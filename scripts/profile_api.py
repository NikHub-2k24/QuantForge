"""Profile a private release service on Linux with port 8787 free."""
import hashlib
import json
import statistics
import subprocess
import tempfile
import time
from pathlib import Path
from urllib.request import urlopen


def request(route, data=None):
    from urllib.request import Request
    url = "http://127.0.0.1:8787/api/" + route
    with urlopen(Request(url, data, {"Content-Type": "application/json"}), timeout=15) as response:
        return response.read()


with tempfile.TemporaryDirectory() as root:
    path = Path(root) / "fixture.jsonl"
    subprocess.run(["target/release/quantforge", "generate-fixture", "--steps", "2500",
                    "--seed", "42", "--output", path], check=True, stdout=subprocess.DEVNULL)
    start = time.perf_counter()
    api = subprocess.Popen(["target/release/quantforge-api", path], env={"QF_LIVE": "0"})
    try:
        while True:
            if api.poll() is not None or time.perf_counter() - start > 15:
                raise RuntimeError("API startup failed")
            try:
                request("health")
                break
            except OSError:
                time.sleep(.005)
        print("startup ms", round(1000*(time.perf_counter()-start)), "events",
              len(path.read_bytes().splitlines())-1)
        selection = "?dataset=" + hashlib.sha256(path.read_bytes()).hexdigest()
        payload = json.dumps(dict(strategy="cross", fast=5, slow=16, fee=26,
                                  allocation=50, slippage=0, latency=0)).encode()
        for route, body in [("replay", None), ("backtest", payload)]:
            times = []
            for i in range(11):
                start = time.perf_counter()
                result = request(route + selection, body)
                times.append(1000*(time.perf_counter()-start))
            print(route, "median ms", round(statistics.median(times[1:]), 2),
                  len(result), hashlib.sha256(result).hexdigest())
        print(next(line for line in Path(f"/proc/{api.pid}/status").read_text().splitlines()
                   if line.startswith("VmHWM:")))
    finally:
        api.terminate()
        api.wait()
