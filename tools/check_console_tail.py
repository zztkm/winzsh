"""Check the live edit row from inside a fresh, private 16-column console."""
import ctypes as c
from ctypes import wintypes as w
import os
from pathlib import Path
import subprocess
import sys
from time import monotonic, sleep


WIDTH = 16


class Coord(c.Structure):
    _fields_ = [("x", c.c_short), ("y", c.c_short)]


class ScreenInfo(c.Structure):
    _fields_ = [("size", Coord), ("cursor", Coord), ("attributes", w.WORD),
                ("window", c.c_short * 4), ("maximum", Coord)]


class Key(c.Structure):
    _fields_ = [("down", w.BOOL), ("count", w.WORD), ("key", w.WORD),
                ("scan", w.WORD), ("unit", w.WORD), ("control", w.DWORD)]


class Input(c.Structure):
    _fields_ = [("kind", w.WORD), ("key", Key)]


def check(exe, root, case):
    # Only run inside the private headless console opened by check_console.py.
    k = c.WinDLL("kernel32", use_last_error=True)
    k.GetStdHandle.argtypes = (w.DWORD,)
    k.GetStdHandle.restype = w.HANDLE
    k.GetConsoleProcessList.argtypes = (c.POINTER(w.DWORD), w.DWORD)
    k.GetConsoleScreenBufferInfo.argtypes = (w.HANDLE, c.POINTER(ScreenInfo))
    k.ReadConsoleOutputCharacterW.argtypes = (w.HANDLE, w.LPWSTR, w.DWORD, Coord, c.POINTER(w.DWORD))
    k.WriteConsoleInputW.argtypes = (w.HANDLE, c.POINTER(Input), w.DWORD, c.POINTER(w.DWORD))
    processes = (w.DWORD * 2)()
    if k.GetConsoleProcessList(processes, len(processes)) != 1 or processes[0] != os.getpid():
        raise RuntimeError("requires a private console")

    def send(text):
        utf16 = text.encode("utf-16-le")
        units = [int.from_bytes(utf16[i:i+2], "little") for i in range(0, len(utf16), 2)]
        keys = [Input(1, Key(1, 1, {3: 0x43, 8: 8, 13: 13}.get(u, 0), 0, u, 8 if u == 3 else 0))
                for u in units]
        written = w.DWORD()
        if not k.WriteConsoleInputW(k.GetStdHandle(-10), (Input * len(keys))(*keys), len(keys),
                                    c.byref(written)) or written.value != len(keys):
            raise RuntimeError("could not send console input")

    def expect(session, predicate, description, caret_row=None):
        screen = k.GetStdHandle(-11)
        row = c.create_unicode_buffer(WIDTH)
        length = w.DWORD()
        info = ScreenInfo()
        deadline = monotonic() + 4
        while monotonic() < deadline and session.poll() is None:
            if not k.GetConsoleScreenBufferInfo(screen, c.byref(info)):
                raise c.WinError(c.get_last_error())
            if not k.ReadConsoleOutputCharacterW(screen, row, WIDTH, Coord(0, 0), c.byref(length)):
                raise c.WinError(c.get_last_error())
            text = row[:length.value]
            if (caret_row is None or info.cursor.y == caret_row) and predicate(text):
                return text
            sleep(.01)
        raise RuntimeError(f"{case}: expected {description}, live row was {ascii(row[:length.value])}")

    if case == "joined":
        # Some hosts join this grapheme across separate prompt/input writes.
        prompt, command = "👩\u200d", "💻Q"
        caret_row = None
    elif case == "last-column":
        # A full row and a row missing just its last cell report the same
        # console cursor column when wrapping is disabled.
        prompt, command = "日> ", "p" * (WIDTH - 5) + "Q"
        caret_row = 1  # Layout puts the caret on the next row after an exact fit.
    else:
        raise ValueError(case)
    env = {**os.environ, "HOME": str(root), "USERPROFILE": str(root), "PATH": str(root),
           "PROMPT": prompt, "PROMPT_COMMAND": ""}
    with subprocess.Popen([exe, "--no-rc"], cwd=root, env=env) as session:
        try:
            send(command)
            before = expect(session, lambda row: row.rstrip().endswith("Q"),
                            "the marker Q after typing", caret_row)
            send("\x08")
            expect(session, lambda row: row.rstrip() == before.rstrip()[:-1],
                   "the same text without Q after Backspace", 0)
            send("\x03exit 0\r")
            if session.wait(timeout=8):
                raise RuntimeError("winzsh did not exit successfully")
        finally:
            if session.poll() is None:
                session.kill()
                session.wait(timeout=5)
    (root / "passed").touch()


if __name__ == "__main__":
    check(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
