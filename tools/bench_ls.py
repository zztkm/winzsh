"""Run after cargo build --release --locked (Windows, Python 3, no packages)."""
import os
from pathlib import Path
import random
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter_ns


def main():
    target = Path(__file__).resolve().parents[1] / "target"
    exe = target / "release" / "winzsh.exe"
    with TemporaryDirectory(prefix="bench-ls-", dir=target) as temp:
        root = Path(temp)
        entries = root / "entries"
        entries.mkdir()
        names = [f"entry-{i:05}.txt" for i in range(5000)]
        expected = ("\n".join(names) + "\n").encode("ascii")
        random.Random(42).shuffle(names)
        for name in names:
            (entries / name).touch()
        for line, samples in [("exit 0", 51), ("ls entries > listing", 21)]:
            times = []
            for i in range(3 + samples):
                start = perf_counter_ns()
                subprocess.run([exe, "-c", line], cwd=root, check=True,
                               env={**os.environ, "USERPROFILE": temp},
                               stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                               timeout=30)
                elapsed = (perf_counter_ns() - start) / 1e6
                if i >= 3:
                    times.append(elapsed)
            print(f"{line}: median={median(times):.2f} ms (warm, n={samples})")
        if (root / "listing").read_bytes() != expected:
            raise ValueError("listing differs from expected names/order")


if __name__ == "__main__":
    main()
