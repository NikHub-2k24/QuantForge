"""Run explicitly in the configured rootless environment after pulling the pinned image."""

import json
import os
import subprocess
import time
import unittest
import uuid
from pathlib import Path
from threading import Timer


@unittest.skipUnless(os.getenv("QF_LAB") == "1", "requires opt-in isolated runtime")
class Isolation(unittest.TestCase):
    def setUp(self):
        self.token = uuid.uuid4().hex
        self.cancel = Path("data/lab") / self.token
        self.cancel.parent.mkdir(parents=True, exist_ok=True)

    def tearDown(self):
        self.cancel.unlink(missing_ok=True)
        self.assertFalse(
            subprocess.check_output(
                ["docker", "ps", "-q", "--filter", "name=qf-lab-"]
            ).strip()
        )

    def send(self, source):
        from lab_runner import isolated

        with isolated(self.cancel) as guest:
            guest.send(
                dict(
                    source=source + "\ndef on_candle(ctx, bar): pass",
                    mode="candle",
                    capital="100",
                    decimals=[],
                    params={},
                )
            )
            guest.send(None)
            return guest.logs

    def test_no_file_or_child(self):
        for code in (
            "open('/etc/passwd')",
            "import os; os.fork()",
            "import socket; socket.socket()",
        ):
            with self.assertRaisesRegex(
                ValueError, "PermissionError|ModuleNotFoundError|BlockingIOError"
            ):
                self.send(code)

    def test_limits(self):
        with self.assertRaisesRegex(ValueError, "MemoryError|Guest stopped"):
            self.send("data=bytearray(200*1024*1024)")
        with self.assertRaisesRegex(ValueError, "output limit"):
            self.send("print('x'*30000)")
        start = time.monotonic()
        with self.assertRaisesRegex(ValueError, "Guest stopped|timed out"):
            self.send("while True: pass")
        self.assertLess(time.monotonic() - start, 29)

    def test_cancel(self):
        timer = Timer(2, self.cancel.touch)
        timer.start()
        try:
            with self.assertRaisesRegex(ValueError, "cancelled"):
                self.send("while True: pass")
        finally:
            timer.cancel()

    def test_invalid_source(self):
        with self.assertRaisesRegex(ValueError, "Line 1: SyntaxError"):
            self.send("def broken(:")


class FailClosed(unittest.TestCase):
    def test_missing_isolation_never_starts_guest(self):
        from unittest.mock import patch
        from lab_runner import isolated

        for info in [b"[]", b'["name=seccomp"]', b'["name=rootless"]']:
            with patch("subprocess.check_output", return_value=info), patch("subprocess.Popen") as start:
                with self.assertRaisesRegex(ValueError, "Rootless Docker"):
                    with isolated(None):
                        self.fail("Unexpected execution")
                start.assert_not_called()
