"""Run after cargo build --release --locked (Windows, Python 3, no packages)."""
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory

from bench_process import startup_and_ls


def main():
    target = Path(__file__).resolve().parents[1] / "target"
    with TemporaryDirectory(prefix="bench-ls-", dir=target) as temp:
        times = startup_and_ls(Path(temp), target / "release" / "winzsh.exe")
    for case, samples in times.items():
        print(f"{case}: median={median(samples):.2f} ms (warm, n={len(samples)})")


if __name__ == "__main__":
    main()
