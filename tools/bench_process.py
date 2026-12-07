"""Warm process-to-exit benchmarks. Setup and output checks are outside the timer."""
import os
import random
import subprocess
from time import perf_counter_ns


WARMUP = 3
LS_FILES = 5000
COMMANDS = 32
COPY_BYTES = 4 * 1024 * 1024


def measure(root, exe, args, samples, *, stdout=None, result=None):
    env = {**os.environ, "USERPROFILE": str(root), "HOME": str(root),
           "PATH": str(exe.parent), "PATHEXT": ".EXE", "PROMPT_COMMAND": ""}
    times = []
    for i in range(WARMUP + samples):
        if result is not None:
            # A previous iteration's output must not satisfy this check.
            (root / "result").unlink(missing_ok=True)
        start = perf_counter_ns()
        proc = subprocess.run([exe, *args], cwd=root, env=env, check=True, timeout=30,
                              stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL if stdout is None else subprocess.PIPE)
        elapsed = (perf_counter_ns() - start) / 1e6
        if stdout is not None and proc.stdout != stdout:
            raise ValueError(f"unexpected stdout from {args}")
        if result is not None and (root / "result").read_bytes() != result:
            raise ValueError(f"unexpected result file from {args}")
        if i >= WARMUP:
            times.append(elapsed)
    return times


def startup_and_ls(root, exe):
    entries = root / "entries"
    entries.mkdir()
    names = [f"entry-{i:05}.txt" for i in range(LS_FILES)]
    expected = ("\n".join(names) + "\n").encode("ascii")
    random.Random(42).shuffle(names)
    for name in names:
        (entries / name).touch()
    return {
        "startup/exit": measure(root, exe, ["-c", "exit 0"], 51),
        "ls/to-file": measure(root, exe, ["-c", "ls entries > result"], 21, result=expected),
    }


def scripts_and_pipes(root, exe):
    times = {}
    for case, line in (("builtin", b"echo ok"), ("external", b'winzsh -c "echo ok"')):
        (root / "script").write_bytes((line + b"\n") * COMMANDS)
        times[f"script/{case}"] = measure(root, exe, ["script"], 21, stdout=b"ok\n" * COMMANDS)

    payload = bytes(range(256)) * (COPY_BYTES // 256)
    (root / "input").write_bytes(payload)
    for case, line in (("direct", "cat input > result"), ("pipe", "cat input | cat > result")):
        times[f"copy/{case}"] = measure(root, exe, ["-c", line], 21, result=payload)
    return times
