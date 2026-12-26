"""Sample Linux process high-water RSS for a synthetic release run."""
import subprocess
import tempfile
import time
from pathlib import Path

binary = "target/release/quantforge"


def profile(*args):
    start = time.perf_counter()
    peak = 0
    with subprocess.Popen([binary, *args]) as proc:
        while proc.poll() is None:
            try:
                status = Path(f"/proc/{proc.pid}/status").read_text()
            except (FileNotFoundError, ProcessLookupError):
                break
            for line in status.splitlines():
                if line.startswith("VmHWM:"):
                    peak = max(peak, int(line.split()[1]))
            time.sleep(0.001)
        if proc.wait() or not peak:
            raise RuntimeError("CLI failed or Linux RSS unavailable")
    print(args[0], f"{time.perf_counter() - start:.3f} s, sampled peak {peak} KiB")


with tempfile.TemporaryDirectory() as root:
    log = Path(root) / "synthetic.jsonl"
    subprocess.run([binary, "generate-fixture", "--steps", "5000", "--seed", "42",
                    "--output", log], check=True)
    profile("inspect", "--input", log, "--strict")
    profile("replay", "--input", log, "--strategy", "ma-cross", "--output-dir", root)
