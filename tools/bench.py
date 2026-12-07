"""Build winzsh and collect one Windows x64 golden benchmark report."""
import argparse
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import platform
from statistics import median
import subprocess
from tempfile import TemporaryDirectory

import bench_console
import bench_process


ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
TRIPLE = "x86_64-pc-windows-msvc"
GOLDEN = ROOT / "benchmarks/windows-x64.json"
CONSOLE_ENTRIES = 5000
CONSOLE_WARMUP = 5
CONSOLE_SAMPLES = 100


def output(*cmd):
    return subprocess.check_output(cmd, cwd=ROOT, text=True).strip()


def summarize(case, samples):
    mid = median(samples)
    p95 = sorted(samples)[math.ceil(len(samples) * 0.95) - 1]
    stats = {"n": len(samples), "median_ms": round(mid, 3), "p95_ms": round(p95, 3)}
    if case.startswith("script/"):
        stats["ms_per_command"] = round(mid / bench_process.COMMANDS, 3)
    if case.startswith("copy/"):
        stats["mib_per_second"] = round((bench_process.COPY_BYTES / 2**20) / (mid / 1000), 2)
    return stats


def render(metadata, times):
    # Keep the reviewable summaries together; one line of raw samples per case
    # avoids hundreds of unrelated +/- lines in a normal git diff.
    samples = {key: [round(ms, 6) for ms in times[key]] for key in sorted(times)}
    summary = {key: summarize(key, values) for key, values in samples.items()}
    sections = [f'  "{key}": ' + json.dumps(value, indent=2, allow_nan=False).replace("\n", "\n  ")
                for key, value in {**metadata, "summary": summary}.items()]
    rows = [f"    {json.dumps(key)}: {json.dumps(values, allow_nan=False)}" for key, values in samples.items()]
    sections.append('  "samples_ms": {\n' + ",\n".join(rows) + "\n  }")
    return "{\n" + ",\n".join(sections) + "\n}\n"


def collect():
    subprocess.run(["cargo", "build", "--locked", "--release", "--target", TRIPLE,
                    "--target-dir", TARGET], cwd=ROOT, check=True)
    exe = TARGET / TRIPLE / "release/winzsh.exe"
    host = Path(os.environ["SystemRoot"]) / "System32/conhost.exe"
    metadata = {
        "schema_version": 1,
        "build": {"git_head": output("git", "rev-parse", "HEAD"),
                  "source_modified": bool(output("git", "status", "--porcelain", "--", "src", "Cargo.*",
                                                 "rust-toolchain.toml", ".cargo")),
                  "target": TRIPLE, "profile": "release", "rustc": output("rustc", "--version"),
                  "exe_sha256": sha256(exe.read_bytes()).hexdigest()},
        "environment": {"windows": platform.version(), "cpu": platform.processor(),
                        "python": platform.python_version(), "conhost_sha256": sha256(host.read_bytes()).hexdigest(),
                        "runner_image": os.environ.get("ImageOS"), "runner_image_version": os.environ.get("ImageVersion")},
        "parameters": {"process_warmup": bench_process.WARMUP, "ls_files": bench_process.LS_FILES,
                       "commands_per_script": bench_process.COMMANDS, "copy_bytes": bench_process.COPY_BYTES,
                       "console_warmup": CONSOLE_WARMUP, "console_path_entries": CONSOLE_ENTRIES + 2,
                       "console_columns": 80, "console_rows": 25},
    }
    with TemporaryDirectory(prefix="bench-", dir=TARGET) as temp:
        root = Path(temp)
        times = bench_process.startup_and_ls(root, exe)
        times.update(bench_process.scripts_and_pipes(root, exe))
        console = bench_console.bench(root, bench_console.CASES, {"current": exe}, console_host=host,
                                      entries=CONSOLE_ENTRIES, warmup=CONSOLE_WARMUP, samples=CONSOLE_SAMPLES)
        times.update({f"console/{key}": values for key, values in console["current"].items()})
    return render(metadata, times)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--update", action="store_true", help="replace the tracked golden JSON instead of writing to target/")
    args = parser.parse_args()
    if platform.system() != "Windows":
        parser.error("requires Windows x64 and native Windows Python 3")
    path = GOLDEN if args.update else TARGET / GOLDEN.name
    report = collect()
    path.parent.mkdir(exist_ok=True)
    path.write_bytes(report.encode("utf-8"))
    print(f"Wrote {path}")


if __name__ == "__main__":
    main()
