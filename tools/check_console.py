"""Optional Windows 11 release smoke/latency check, in a private headless console."""
import argparse
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic, perf_counter_ns, sleep

from check_console_tail import WIDTH as TAIL_COLUMNS


def wait_for_output(session, transcript_file, marker):
    deadline = monotonic() + 8
    while monotonic() < deadline:
        transcript = transcript_file.read_bytes()
        if marker in transcript:
            return transcript
        if session.poll() is not None:
            break
        sleep(0.01)
    raise RuntimeError(f"missing {marker!r} in console transcript")


def check_prompt_history(root, exe, host):
    # Keep stdin open until exit: closing the ConPTY input pipe can tear down
    # the host before it has emitted the last repaint. A file drains VT output
    # without ever blocking the writer on a full pipe.
    env = {**os.environ, "HOME": str(root), "USERPROFILE": str(root), "PATH": str(root),
           "PROMPT": r"\e[32m作業\e[0m 🌏 ", "PROMPT_COMMAND": ""}
    transcript_file = root / "terminal.vt"
    with transcript_file.open("w+b") as vt:
        with subprocess.Popen([host, "--headless", "--width", "32", "--height", "8",
                               exe, "--no-rc"], cwd=root, env=env,
                              stdin=subprocess.PIPE, stdout=vt) as session:
            try:
                # Submit and then search for a Unicode command spanning several rows.
                value = "か\u3099👩‍💻" * 10
                session.stdin.write(f"echo 🦀\r\r\recho {value} >> result\r\x12か👩‍💻🦀".encode())
                session.stdin.flush()
                wait_for_output(session, transcript_file, b"reverse-i-search")
                session.stdin.write(b"\x7f\r\x03exit\r")
                session.stdin.flush()
                session.wait(timeout=12)
            finally:
                if session.poll() is None:
                    session.kill()
                    session.wait(timeout=8)
        vt.seek(0)
        transcript = vt.read().decode("utf-8")
    if (root / "result").read_bytes() != ((value + "\n") * 2).encode():
        raise RuntimeError("confirmed or recalled Unicode command differs from input")
    if "🌏" not in transcript or "🦀" not in transcript or "\ufffd" in transcript:
        raise RuntimeError("missing or replaced Unicode in the console transcript")


def check_completion_list(root, exe, host):
    root.mkdir()
    # More matches than fit below the wrapped input. Include an exact directory
    # match and a directory with spaces, just as in ordinary path completion.
    names = ["voxel-box", *(f"voxel-box-{i:02}" for i in range(12)), "voxel-box-card packs"]
    for name in [*names, "src", "src-hello"]:
        (root / name).mkdir()
    matches = [(name + "\\").encode() for name in names]
    # Two input rows and one ellipsis row leave space for five matches.
    visible = matches[:5]
    env = {**os.environ, "HOME": str(root), "USERPROFILE": str(root), "PATH": str(root),
           "PROMPT": "list> ", "PROMPT_COMMAND": ""}
    transcript_file = root / "terminal.vt"
    with transcript_file.open("wb") as vt:
        with subprocess.Popen([host, "--headless", "--width", "28", "--height", "8",
                               exe, "--no-rc"], cwd=root, env=env, stdin=subprocess.PIPE,
                              stdout=vt) as session:
            def send(keys):
                session.stdin.write(keys.encode("ascii"))
                session.stdin.flush()

            try:
                suffix = "' > picked"
                send("echo 'vo" + suffix + "\x1b[D" * len(suffix) + "\t")
                before = wait_for_output(session, transcript_file, b"xel-box")
                if any(name in before for name in matches):
                    raise RuntimeError("the first Tab already listed candidates")
                send("\t")
                wait_for_output(session, transcript_file, b"...")
                # Third Tab leaves the list in place. The next character goes
                # inside the existing quotes, before the redirection.
                send("\t-c\t\r")
                # Recall and completion are separate: a previously executed cd
                # must not appear alongside its matching directory name.
                send("cd src-hello\\\rcd ..\rcd sr\t\t")
                wait_for_output(session, transcript_file, b"src\\")
                send("\x03exit\r")
                session.wait(timeout=12)
            finally:
                if session.poll() is None:
                    session.kill()
                    session.wait(timeout=8)
    transcript = transcript_file.read_bytes()
    offsets = [transcript.find(name) for name in visible] + [transcript.find(b"...")]
    if -1 in offsets or offsets != sorted(offsets) or transcript.count(visible[0]) != 1:
        raise RuntimeError("completion matches were not displayed in order, once")
    if any(name in transcript for name in matches[len(visible):-1]):
        raise RuntimeError("the list exceeded the available rows")
    if b"list> echo 'voxel-box'" in transcript[offsets[-1]:]:
        raise RuntimeError("the prompt was repeated below the completion list")
    if (root / "picked").read_bytes() != matches[-1] + b"\n":
        raise RuntimeError("listing changed the input or the quoted caret position")
    src_listing = transcript.split(b"src\\", 1)[1]
    if b"src-hello\\" not in src_listing or b"cd src-hello\\" in src_listing:
        raise RuntimeError("the path list did not distinguish directories from command history")


def check_bindings(root, exe, host):
    root.mkdir()
    target = root / "空白 日本語"
    target.mkdir()
    (root / ".winzshrc").write_text('''pick_repo() {
    cd "$(echo '空白 日本語' | head -n 1)"
    echo landed > landed
}
reject_repo() { echo invoked > rejected; cd "$(cd ..; pwd; exit 130)"; }
bindkey 'Ctrl+]' pick_repo
bindkey Ctrl+G reject_repo
''', encoding="utf-8")
    env = {**os.environ, "HOME": str(root), "USERPROFILE": str(root), "PATH": str(root),
           "PROMPT": "bind> ", "PROMPT_COMMAND": ""}
    transcript_file = root / "terminal.vt"
    with transcript_file.open("wb") as vt:
        with subprocess.Popen([host, "--headless", "--width", "80", "--height", "25", exe],
                              cwd=root, env=env, stdin=subprocess.PIPE, stdout=vt) as session:
            def send(keys):
                session.stdin.write(keys.encode("ascii"))
                session.stdin.flush()

            def expect(file, expected):
                deadline = monotonic() + 8
                while monotonic() < deadline and session.poll() is None:
                    if file.exists() and file.read_bytes() == expected:
                        return
                    sleep(0.01)
                raise RuntimeError(f"binding did not produce {file}: {expected!r}")

            try:
                wait_for_output(session, transcript_file, b"bind>")
                send("echo ac\x1b[D\x1d")  # VT encoding of Ctrl+].
                expect(target / "landed", b"landed\n")
                send("b\x1b[C > draft\r")
                expect(target / "draft", b"abc\n")
                # Native Ctrl+G record: VK_G, no Unicode unit, left Ctrl.
                send("\x1b[71;0;0;1;8;1_pwd > still-here\r")
                expect(target / "rejected", b"invoked\n")
                expect(target / "still-here", (str(target) + "\n").encode())
                # Partial definitions use the secondary prompt and Ctrl+C
                # cancels the whole definition without executing its body.
                send("later() {\recho wrong > stale\r")
                wait_for_output(session, transcript_file, b"> echo wrong")
                send("\x03echo ok > after-cancel\r")
                expect(target / "after-cancel", b"ok\n")
                if (target / "stale").exists():
                    raise RuntimeError("an unfinished function body ran")
                send("exit\r")
                session.wait(timeout=8)
            finally:
                if session.poll() is None:
                    session.kill()
                    session.wait(timeout=8)


def check_repaint_tail(root, exe, host):
    driver = Path(__file__).with_name("check_console_tail.py")
    for case in ("joined", "last-column"):
        folder = root / case
        folder.mkdir()
        log = folder / "console.vt"
        with log.open("wb") as out:
            with subprocess.Popen([host, "--headless", "--width", str(TAIL_COLUMNS), "--height", "8",
                                   sys.executable, driver, exe, folder, case], stdin=subprocess.PIPE,
                                  stdout=out, stderr=out) as session:
                try:
                    session.wait(timeout=20)
                finally:
                    if session.poll() is None:
                        session.kill()
                        session.wait(timeout=8)
        if not (folder / "passed").exists():
            raise RuntimeError(f"{case} repaint check failed: {log.read_bytes()[-2000:]!r}")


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
            # Even a sole history match must not complete ordinary input.
            send("echo pick-local\r")
            expect("history-only", b"pick-\n", "echo pick-\t\t > history-only\r")
            # Up/Down still restore a draft after recalling a history entry.
            expect("draft", b"pick-log\n", "echo pick-log\x1b[A\x1b[B > draft\r")
            # Search backwards by non-consecutive characters, ignoring case.
            expect("search-run", b"older\n", "echo older >> search-run\r")
            expect("search-run", b"older\nnewer\n", "echo newer >> search-run\r")
            expect("search-run", b"older\nnewer\nolder\n", "\x12ECSR\x12\r")
            send("echo fuzzy-edit\r")
            expect("search-edit", b"fuzzy-edit\n", "\x12fzED\t > search-edit\r")
            # Enter with no match must leave the draft untouched. Esc restores its caret.
            # Send Esc as a Win32 key record so it can't combine with the next byte as Alt+b.
            esc = "\x1b[27;1;27;1;0;1_"
            expect("search-cancel", b"abc\n",
                   f"echo ac\x1b[D\x12zzzz-no-match\r{esc}b\x1b[C > search-cancel\r")
            expect("search-interrupt", b"ok\n", "echo wrong > stale\x12ecs\x03echo ok > search-interrupt\r")
            # Repeated Tab must not jump to a full path until the user narrows it down.
            (root / "apple-one").touch()
            (root / "apple-two").touch()
            expect("path-prefix", b"apple-\n", "echo ap\t\t > path-prefix\r")
            expect("path-picked", b"apple-two\n", "echo ap\t\tt\t > path-picked\r")
            (root / "Project data").write_bytes(b"contents\n")
            (root / "Project-notes").touch()
            expect("quoted-path", b"contents\n", 'cat "Pro\t data\t > quoted-path\r')
            (root / "report-logs").touch()
            send('echo "report-logbook"\r')
            expect("quoted-with-history", b"report-logs\n", 'echo "report-log\t > quoted-with-history\r')
            # A single directory completion still allows the next Tab to descend.
            (root / "nested").mkdir()
            (root / "nested" / "leaf").touch()
            expect("path", b"nested\\leaf\n", "echo nest\t\t> path\r")
            expect("stderr-tab", b"literal\n", "2>NUL ech\tliteral > stderr-tab\r")
            # An empty argument before > must not complete to 2 and redirect stderr.
            redirect_dir = root / "redirect-tab"
            redirect_dir.mkdir()
            for name in ("21.txt", "22.txt"):
                (redirect_dir / name).touch()
            send("cd redirect-tab\r")
            expect("redirect-tab/out", b"\n", "echo > out" + "\x1b[D" * len("> out") + "\t\r")
            send("cd ..\r")
            (root / "pipe-data").write_bytes(b"first\r\nremaining\x00\n")
            (root / "pipe-source.wz").write_text(
                "head -n 1 > pipe-first\nprobe copy > pipe-rest\n", encoding="utf-8")
            expect("pipe-rest", b"remaining\x00\n", "cat pipe-data | source pipe-source.wz\r")
            expect("pipe-first", b"first\r\n")
            expect("one-shot-head", b"first\r\n", "cat pipe-data | head -n 1 > one-shot-head\r")
            expect("resumed", b"ok\n", "echo wrong > stale\x03echo ok > resumed\r")
            if (root / "stale").exists():
                raise RuntimeError("canceled input was executed")
            # cat inherits the console as a data source; Ctrl+C must return to
            # the editor rather than copying the next command into its output.
            expect("cat-data", b"line\r\n", "cat > cat-data || echo stopped > cat-stopped\rline\r")
            expect("cat-stopped", b"stopped\n", "\x03")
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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--console-host", type=Path,
                        default=Path(os.environ["SystemRoot"]) / "System32/conhost.exe",
                        help="headless host for the transcript checks (e.g. OpenConsole.exe)")
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    exe = repo / "target/release/winzsh.exe"
    with TemporaryDirectory(prefix="check-console-", dir=repo / "target") as d:
        check_prompt_history(Path(d), exe, args.console_host)
        check_completion_list(Path(d) / "completion-list", exe, args.console_host)
        check_bindings(Path(d) / "bindings", exe, args.console_host)
        check_repaint_tail(Path(d), exe, args.console_host)
        check(Path(d), exe, repo / "tests/fixtures/probe.rs")
    print("private console checks passed")
