"""Single-use guest transport. Source is never evaluated in the host interpreter."""

from contextlib import contextmanager
from pathlib import Path
import json, os, re, select, subprocess, time, uuid
from decimal import Decimal as D

IMAGE = "python@sha256:3ed2b2d6f92e4b4fce1ae0ea0e6759f05799626387ec288962e947565ab7d3dc"
GUEST = (
    Path("python/quantforge/lab.py").read_text()
    + "\n"
    + Path("scripts/lab_guest.py").read_text()
)


def parameters(source, values):
    params = {}
    decimals = []
    for i, line in enumerate(source.splitlines(), 1):
        if not line.strip().startswith("# @param "):
            continue
        try:
            _, _, key, kind, default, *args = line.split()
            if not re.fullmatch("[A-Za-z][A-Za-z0-9_]{0,39}", key) or key in params:
                raise ValueError
            v = str(values.get("param." + key, default))
            if kind in ("decimal", "int"):
                a, b = args
                for x in (a, b, v, default):
                    if not re.fullmatch(
                        r"-?[0-9]{1,12}"
                        + (r"(?:\.[0-9]{1,12})?" if kind == "decimal" else ""),
                        x,
                    ):
                        raise ValueError
                if not D(a) <= D(default) <= D(b) or not D(a) <= D(v) <= D(b):
                    raise ValueError
                if kind == "int":
                    v = int(v)
                else:
                    decimals.append(key)
            elif (
                kind == "bool"
                and not args
                and default in ("true", "false")
                and v in ("true", "false")
            ):
                v = v == "true"
            elif kind != "enum" or default not in args or v not in args:
                raise ValueError
            params[key] = v
        except ValueError:
            raise ValueError(f"Line {i}: invalid parameter, bounds or value") from None
    return params, decimals


class Guest:
    def __init__(self, process, cancel):
        self.child = process
        self.cancel = cancel
        self.end = time.monotonic() + 24
        self.logs = []
        self.output = 0
        self.line = 0
        self.buf = b""
        for f in (process.stdin, process.stdout):
            os.set_blocking(f.fileno(), False)

    def wait(self, write=False):
        while True:
            if self.cancel.exists():
                raise ValueError("Run cancelled")
            if time.monotonic() > self.end:
                raise ValueError("Execution timed out")
            ready = select.select(
                [] if write else [self.child.stdout],
                [self.child.stdin] if write else [],
                [],
                0.1,
            )
            if ready[0] or ready[1]:
                return

    def send(self, state):
        payload = memoryview(
            (json.dumps(state, default=str, allow_nan=False) + "\n").encode()
        )
        while payload:
            self.wait(True)
            payload = payload[os.write(self.child.stdin.fileno(), payload) :]
        r = self.read()
        if not isinstance(r.get("actions"), list) or len(r["actions"]) > 8:
            raise ValueError("Expected up to eight actions")
        if not isinstance(r.get("logs"), list):
            raise ValueError("Invalid logs")
        for msg in r["logs"][:4]:
            if isinstance(msg, str) and len(self.logs) < 200:
                self.logs.append(msg[:200])
        return r["actions"]

    def read(self):
        while b"\n" not in self.buf:
            self.wait()
            chunk = os.read(self.child.stdout.fileno(), 8192)
            if not chunk:
                raise ValueError(
                    "Guest stopped. Check CPU, memory, image and runtime limits."
                )
            self.buf += chunk
            self.output += len(chunk)
            if self.output > 8 * 1024 * 1024 or len(self.buf) > 16384:
                raise ValueError("Guest output limit exceeded")
        raw, self.buf = self.buf.split(b"\n", 1)
        try:
            r = json.loads(raw)
        except (ValueError, RecursionError):
            raise ValueError(
                "Invalid guest response. Use ctx.log instead of print."
            ) from None
        if not isinstance(r, dict):
            raise ValueError("Invalid guest message")
        if "error" in r:
            self.line = r.get("line") if type(r.get("line")) is int else 0
            raise ValueError(f"Line {self.line}: " + str(r["error"])[:360])
        return r


def check_runtime():
    info = subprocess.check_output(
        ["docker", "info", "--format", "{{json .SecurityOptions}}"], timeout=4
    )
    if b"name=rootless" not in info or b"name=seccomp" not in info:
        raise ValueError("Rootless Docker with seccomp required")


@contextmanager
def isolated(cancel):
    check_runtime()
    name = "qf-lab-" + uuid.uuid4().hex
    args = [
        "docker",
        "run",
        "--rm",
        "--name",
        name,
        "-i",
        "--pull=never",
        "--read-only",
        "--network=none",
        "--ipc=none",
        "--user=65534:65534",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges:true",
        "--log-driver=none",
        "--ulimit",
        "cpu=6:6",
        "--ulimit",
        "core=0",
        IMAGE,
        "python",
        "-ISB",
        "-c",
        GUEST,
    ]
    with subprocess.Popen(
        args,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        bufsize=0,
    ) as proc:
        try:
            guest = Guest(proc, cancel)
            if guest.read() != {"ready": True}:
                raise ValueError("Guest lockdown unavailable")
            yield guest
        finally:
            proc.stdin.close()
            try:
                proc.wait(0.25)
            except subprocess.TimeoutExpired:
                try:
                    subprocess.run(
                        ["docker", "rm", "-f", name],
                        timeout=4,
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                    )
                finally:
                    if proc.poll() is None:
                        proc.kill()


if __name__ == "__main__":
    check_runtime()
    subprocess.run(
        ["docker", "image", "inspect", IMAGE],
        stdout=subprocess.DEVNULL,
        check=True,
        timeout=4,
    )
