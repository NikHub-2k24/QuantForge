"""Trusted bootstrap appended to the standalone SDK in the disposable image."""

import ctypes
import errno
import json
import math
import os
import resource
import signal
import sys
import time
import decimal


def lock():
    if os.uname().machine != "x86_64" or os.getuid() != 65534:
        raise RuntimeError("unsupported guest")
    for key, limit in [
        (resource.RLIMIT_AS, 128 << 20),
        (resource.RLIMIT_NPROC, 1),
        (resource.RLIMIT_CORE, 0),
        (resource.RLIMIT_FSIZE, 0),
        (resource.RLIMIT_NOFILE, 3),
        (resource.RLIMIT_CPU, 6),
    ]:
        resource.setrlimit(key, (limit, limit))
    signal.alarm(25)

    # Linux classic BPF. Only stdio, private memory, timing and interpreter
    # housekeeping remain. Reject other ABIs, including x32 syscall numbers.
    class Ins(ctypes.Structure):
        _fields_ = [
            ("op", ctypes.c_ushort),
            ("yes", ctypes.c_ubyte),
            ("no", ctypes.c_ubyte),
            ("value", ctypes.c_uint),
        ]

    class Program(ctypes.Structure):
        _fields_ = [("length", ctypes.c_ushort), ("filters", ctypes.POINTER(Ins))]

    rules = [
        Ins(0x20, 0, 0, 4),
        Ins(0x15, 1, 0, 0xC000003E),
        Ins(6, 0, 0, 0x80000000),
        Ins(0x20, 0, 0, 0),
    ]
    # read, write, close, fstat, lseek, mmap, mprotect, munmap, brk,
    # rt_sigreturn, mremap, madvise, exit, getrusage, futex, clock_gettime, exit_group
    for syscall in (0, 1, 3, 5, 8, 9, 10, 11, 12, 15, 25, 28, 60, 98, 202, 228, 231):
        rules.extend([Ins(0x15, 0, 1, syscall), Ins(6, 0, 0, 0x7FFF0000)])
    rules.append(Ins(6, 0, 0, 0x50000 | errno.EPERM))
    program = Program(len(rules), (Ins * len(rules))(*rules))
    libc = ctypes.CDLL(None)
    if libc.prctl(38, 1, 0, 0, 0) or libc.prctl(22, 2, ctypes.byref(program), 0, 0):
        raise RuntimeError("guest lockdown failed")
    try:
        os.open("/etc/hosts", os.O_RDONLY)
    except PermissionError:
        return
    raise RuntimeError("unexpected guest capability")


def emit(value):
    print(json.dumps(value, separators=(",", ":"), allow_nan=False), flush=True)


def run():
    lock()
    emit({"ready": True})
    request = json.loads(input())
    scope = {"__name__": "strategy", "Decimal": D, "math": math}
    ctx = Context(
        {
            k: D(v) if isinstance(v, str) and k in request["decimals"] else v
            for k, v in request["params"].items()
        },
        request["mode"],
    )
    ctx.cash = ctx.equity = D(request["capital"])
    exec(compile(request["source"], "strategy.py", "exec"), scope)
    needed = ("on_candle",) if ctx.mode == "candle" else ("on_book", "on_trade")
    if not any(callable(scope.get(n)) for n in needed):
        raise ValueError("Define " + " or ".join(needed))
    if "initialize" in scope:
        scope["initialize"](ctx)
    emit({"logs": ctx.logs, "actions": ctx.actions})
    for line in sys.stdin:
        state = json.loads(line)
        ctx.reset()
        if state is None:
            if "finish" in scope:
                scope["finish"](ctx)
            emit({"logs": ctx.logs, "actions": ctx.actions})
            return
        name, value = ctx.observe(state)
        if name and name in scope:
            scope[name](ctx, value)
        emit({"logs": ctx.logs, "actions": ctx.actions})


try:
    run()
except BaseException as error:
    tb = error.__traceback__
    at = getattr(error, "lineno", 0)
    while tb:
        if tb.tb_frame.f_code.co_filename == "strategy.py":
            at = tb.tb_lineno
        tb = tb.tb_next
    emit({"error": (type(error).__name__ + ": " + str(error))[:360], "line": at})
