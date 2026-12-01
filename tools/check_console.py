"""Optional Windows 11 release smoke/latency check, in a private headless console."""
import os
from pathlib import Path
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic, perf_counter_ns, sleep


def check(root, exe, probe_source):
    # Do not search the caller's PATH, run a user rc or invoke a prompt helper.
    bin_dir = root / "bin"
    bin_dir.mkdir()
    for i in range(3000):
        (bin_dir / f"unrelated-{i:04}.exe").touch()
    subprocess.run(["rustc", probe_source, "-o", bin_dir / "probe.exe"], cwd=root,
                   check=True, timeout=60)
    env = {**os.environ, "HOME": str(root), "USERPROFILE": str(root), "PATH": str(bin_dir),
           "PATHEXT": ".EXE", "PROMPT": "check> ", "PROMPT_COMMAND": ""}
    host = Path(os.environ["SystemRoot"]) / "System32" / "conhost.exe"
    with subprocess.Popen([host, "--headless", "--width", "80", "--height", "25", exe, "--no-rc"],
                          stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                          cwd=root, env=env) as session:
        def send(keys):
            session.stdin.write(keys.encode("ascii"))
            session.stdin.flush()

        def expect(file, expected, keys=None):
            if keys is not None:
                send(keys)
            deadline = monotonic() + 8
            while monotonic() < deadline and session.poll() is None:
                try:
                    if (root / file).read_bytes() == expected:
                        return
                except FileNotFoundError:
                    pass
                sleep(0.001)
            raise RuntimeError(f"console did not produce {file}: {expected!r}")

        try:
            expect("ready", b"yes\n", "echo yes > ready\r")
            expect("arrow", b"abc\n", "echo ac\x1b[Db\x1b[C > arrow\r")
            expect("history", b"again\n", "echo again >> history\r")
            expect("history", b"again\nagain\n", "\x1b[A\r")
            expect("resumed", b"ok\n", "echo wrong > stale\x03echo ok > resumed\r")
            if (root / "stale").exists():
                raise RuntimeError("canceled input was executed")
            expect("child", b"child-ready\n", "probe wait > child || echo stopped > interrupted\r")
            expect("interrupted", b"stopped\n", "\x03")
            # Same suffix and marker length throughout. Includes key handling,
            # redraw, command execution, marker visibility and polling overhead.
            for prefix in ["echo ", "ech\t"]:
                times = []
                for i in range(24):
                    start = perf_counter_ns()
                    expect("marker", f"{i:02}\n".encode(), f"{prefix}{i:02} > marker\r")
                    if i >= 3:
                        times.append((perf_counter_ns() - start) / 1e6)
                print(f"{prefix!r} to marker: median={median(times):.2f} ms (warm, n=21)")
            send("exit\r")
            session.wait(timeout=8)
        finally:
            # Only the private host created above; never signal a user console.
            if session.poll() is None:
                session.kill()
                session.wait(timeout=8)


if __name__ == "__main__":
    repo = Path(__file__).resolve().parents[1]
    with TemporaryDirectory(prefix="check-console-", dir=repo / "target") as d:
        check(Path(d), repo / "target/release/winzsh.exe", repo / "tests/fixtures/probe.rs")
    print("private console checks passed")
