"""Measure one key to VT output in a private Windows headless console."""
import argparse
from contextlib import ExitStack
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import platform
from queue import Empty, Queue
import re
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread
from time import monotonic, perf_counter_ns


READY = b"bench-ready>"
# ConPTY can split an update across reads or emit only the changed cells. Match
# visible text, not a complete line, and never count a letter in a CSI sequence.
CONTROL = re.compile(rb"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\))")
RESET = rb"\^C\s*" + re.escape(READY)
EDIT = b"echo " + ("日本語" * 32).encode() + b" bench-edit"
CASES = {
    "ascii": (b"echo bench-edit", ("direct",)),
    "wrapped": (EDIT, ("direct",)),
    "narrow": (b"bench-narrow", ("direct", "tab")),
    "broad": (b"bench-match", ("direct", "tab")),
}


class Console:
    def __init__(self, stack, host, exe, root):
        env = {**os.environ, "HOME": str(root), "USERPROFILE": str(root),
               "PATH": str(root / "bin"), "PATHEXT": ".EXE",
               "PROMPT": READY.decode("ascii") + " ", "PROMPT_COMMAND": ""}
        self.output = Queue()
        self.proc = stack.enter_context(subprocess.Popen(
            [host, "--headless", "--width", "80", "--height", "25", exe, "--no-rc"],
            cwd=root, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
        ))
        self.reader = Thread(target=self.drain, daemon=True)
        self.reader.start()
        stack.callback(self.close)
        self.expect(re.escape(READY))

    def drain(self):
        try:
            while chunk := self.proc.stdout.read(4096):
                self.output.put((perf_counter_ns(), chunk))
        finally:
            self.output.put(None)

    def expect(self, pattern):
        deadline = monotonic() + 8
        data = b""
        while monotonic() < deadline:
            try:
                item = self.output.get(timeout=max(0, deadline - monotonic()))
            except Empty:
                break
            if item is None:
                raise RuntimeError(f"console closed while waiting for {pattern!r}: {data[-400:]!r}")
            timestamp, chunk = item
            data += chunk
            if re.search(pattern, CONTROL.sub(b"", data)):
                return timestamp
        raise RuntimeError(f"no VT output matching {pattern!r}: {data[-400:]!r}")

    def sample(self, prefix, mode):
        self.proc.stdin.write(prefix)
        # The last word of the prepared input must be visible before measuring.
        self.expect(re.escape(prefix.rsplit(b" ", 1)[-1]))
        start = perf_counter_ns()
        self.proc.stdin.write(b"\t" if mode == "tab" else b"Q")
        elapsed = self.expect(b"Q") - start
        self.proc.stdin.write(b"\x03")
        self.expect(RESET)
        return elapsed / 1e6

    def close(self):
        if self.proc.poll() is None:
            try:
                self.proc.stdin.write(b"exit\r")
                self.proc.wait(timeout=2)
            except (OSError, subprocess.TimeoutExpired):
                self.proc.kill()
                self.proc.wait(timeout=8)
        self.reader.join(timeout=2)


def bench(root, cases, executables, *, console_host, entries, warmup, samples):
    bin_dir = root / "bin"
    bin_dir.mkdir()
    # Empty .exe entries suffice: measuring completion never executes them.
    for name in ("bench-narrowQ.exe", "bench-matchQ.exe"):
        (bin_dir / name).touch()
    # Keep Q as the shared extension in the broad case so that Tab emits
    # the same marker as the direct-input control without choosing a candidate.
    for i in range(entries):
        (bin_dir / f"bench-matchQR-{i:06}.exe").touch()

    result = {label: {} for label in executables}
    with ExitStack() as stack:
        consoles = {label: Console(stack, console_host, exe, root)
                    for label, exe in executables.items()}
        for case in cases:
            prefix, modes = CASES[case]
            conditions = [(label, mode) for mode in modes for label in consoles]
            for label, mode in conditions:
                result[label][f"{case}/{mode}"] = []
            for i in range(warmup + samples):
                # Interleave builds and balance which condition goes first.
                for label, mode in conditions if i % 2 == 0 else reversed(conditions):
                    elapsed = consoles[label].sample(prefix, mode)
                    if i >= warmup:
                        result[label][f"{case}/{mode}"].append(elapsed)
            for label, mode in conditions:
                times = result[label][f"{case}/{mode}"]
                p95 = sorted(times)[math.ceil(0.95 * len(times)) - 1]
                print(f"{label:8} {case:8} {mode:6} median={median(times):7.2f} ms"
                      f"  p95={p95:7.2f} ms  (n={len(times)})", flush=True)
    return result


def main():
    target = Path(__file__).resolve().parents[1] / "target"
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=target / "release/winzsh.exe")
    parser.add_argument("--baseline", type=Path, help="optional comparison build")
    parser.add_argument("--console-host", type=Path,
                        default=Path(os.environ["SystemRoot"]) / "System32/conhost.exe")
    parser.add_argument("--case", choices=CASES, action="append", help="repeat to select cases")
    parser.add_argument("--entries", type=int, default=5000, help="extra PATH entries")
    parser.add_argument("--warmup", type=int, default=5, help="discarded samples per condition")
    parser.add_argument("--samples", type=int, default=100, help="recorded samples per condition")
    parser.add_argument("--json", type=Path, help="save settings and raw milliseconds")
    args = parser.parse_args()
    if args.entries < 0 or args.warmup < 0 or args.samples < 1:
        parser.error("entries and warmup must be nonnegative and samples must be positive")
    executables = {"current": args.exe.resolve(strict=True)}
    if args.baseline is not None:
        executables = {"baseline": args.baseline.resolve(strict=True), **executables}
    args.console_host = args.console_host.resolve(strict=True)
    cases = list(dict.fromkeys(args.case or CASES))
    print(f"80x25, {args.entries + 2} PATH entries, warmup={args.warmup}, "
          f"host={args.console_host}", flush=True)
    target.mkdir(exist_ok=True)
    with TemporaryDirectory(prefix="bench-console-", dir=target) as temp:
        result = bench(Path(temp), cases, executables, console_host=args.console_host,
                       entries=args.entries, warmup=args.warmup, samples=args.samples)
    if args.json:
        info = {"windows": platform.version(), "python": platform.python_version(),
                "host": str(args.console_host), "host_sha256": sha256(args.console_host.read_bytes()).hexdigest(),
                "terminal": [80, 25], "path_entries": args.entries + 2, "warmup": args.warmup,
                "executables": {label: {"path": str(exe), "sha256": sha256(exe.read_bytes()).hexdigest()}
                                for label, exe in executables.items()},
                "samples_ms": result}
        args.json.write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
