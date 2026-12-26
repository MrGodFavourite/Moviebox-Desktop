"""Runs the Rust engine in a hidden pseudo terminal (PTY on Linux, ConPTY on Windows)."""

from __future__ import annotations

import os
import subprocess
import threading
from pathlib import Path

from . import winsupport


class Engine:
    def __init__(self, binary: str, env: dict[str, str], files: Path) -> None:
        self.files = files
        self.cmds = files / "ui-cmds"
        self.cmds.mkdir(parents=True, exist_ok=True)
        for stale in [files / "ui.json", *self.cmds.glob("*.cmd")]:
            stale.unlink(missing_ok=True)
        env = dict(env, MOVIEBOX_NATIVE_UI="1", MOVIEBOX_GUI_HOST="1", MOVIEBOX_FILES=str(files),
                   MOVIEBOX_IMAGE_PROTOCOL="none", TERM="xterm-256color")
        self.seq = 0
        self.exited = threading.Event()
        (self._start_windows if winsupport.IS_WINDOWS else self._start_posix)(binary, env)

    def _start_posix(self, binary: str, env: dict[str, str]) -> None:
        import fcntl
        import pty
        import struct
        import termios

        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 140, 0, 0))
        self.proc = subprocess.Popen(
            [binary], env=env, stdin=slave, stdout=slave, stderr=slave, close_fds=True,
            start_new_session=True, preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
        os.close(slave)
        self._write = lambda data: os.write(master, data)

        def drain() -> None:
            try:
                while data := os.read(master, 65536):
                    if b"\x1b[6n" in data:  # cursor position query
                        os.write(master, b"\x1b[1;1R")
            except OSError:
                pass
            self.proc.wait()
            self.exited.set()

        threading.Thread(target=drain, daemon=True).start()

    def _start_windows(self, binary: str, env: dict[str, str]) -> None:
        import ctypes
        from ctypes import wintypes as w

        k = ctypes.WinDLL("kernel32", use_last_error=True)

        class COORD(ctypes.Structure):
            _fields_ = [("X", w.SHORT), ("Y", w.SHORT)]

        class STARTUPINFO(ctypes.Structure):
            _fields_ = [("cb", w.DWORD), ("lpReserved", w.LPWSTR), ("lpDesktop", w.LPWSTR),
                        ("lpTitle", w.LPWSTR), ("dwX", w.DWORD), ("dwY", w.DWORD),
                        ("dwXSize", w.DWORD), ("dwYSize", w.DWORD), ("dwXCountChars", w.DWORD),
                        ("dwYCountChars", w.DWORD), ("dwFillAttribute", w.DWORD),
                        ("dwFlags", w.DWORD), ("wShowWindow", w.WORD), ("cbReserved2", w.WORD),
                        ("lpReserved2", ctypes.c_void_p), ("hStdInput", w.HANDLE),
                        ("hStdOutput", w.HANDLE), ("hStdError", w.HANDLE)]

        class STARTUPINFOEX(ctypes.Structure):
            _fields_ = [("StartupInfo", STARTUPINFO), ("lpAttributeList", ctypes.c_void_p)]

        class PROCESS_INFORMATION(ctypes.Structure):
            _fields_ = [("hProcess", w.HANDLE), ("hThread", w.HANDLE),
                        ("dwProcessId", w.DWORD), ("dwThreadId", w.DWORD)]

        H, P, V = w.HANDLE, ctypes.POINTER, ctypes.c_void_p
        k.CreatePipe.argtypes = [P(H), P(H), V, w.DWORD]
        k.CreatePseudoConsole.argtypes = [COORD, H, H, w.DWORD, P(H)]
        k.CreatePseudoConsole.restype = ctypes.c_long
        k.InitializeProcThreadAttributeList.argtypes = [V, w.DWORD, w.DWORD, P(ctypes.c_size_t)]
        k.UpdateProcThreadAttribute.argtypes = [V, w.DWORD, ctypes.c_size_t, V, ctypes.c_size_t, V, V]
        k.CreateProcessW.argtypes = [w.LPCWSTR, w.LPWSTR, V, V, w.BOOL, w.DWORD, V, w.LPCWSTR, V, V]
        k.ReadFile.argtypes = k.WriteFile.argtypes = [H, V, w.DWORD, P(w.DWORD), V]
        k.WaitForSingleObject.argtypes = [H, w.DWORD]
        k.CloseHandle.argtypes = [H]
        k.ClosePseudoConsole.argtypes = [H]

        def check(ok: object) -> None:
            if not ok:
                raise ctypes.WinError(ctypes.get_last_error())

        in_r, in_w, out_r, out_w, hpc = H(), H(), H(), H(), H()
        check(k.CreatePipe(ctypes.byref(in_r), ctypes.byref(in_w), None, 0))
        check(k.CreatePipe(ctypes.byref(out_r), ctypes.byref(out_w), None, 0))
        if k.CreatePseudoConsole(COORD(140, 40), in_r, out_w, 0, ctypes.byref(hpc)) != 0:
            raise OSError("CreatePseudoConsole failed (Windows 10 1809 or newer is required)")

        size = ctypes.c_size_t()
        k.InitializeProcThreadAttributeList(None, 1, 0, ctypes.byref(size))
        attrs = ctypes.create_string_buffer(size.value)
        check(k.InitializeProcThreadAttributeList(attrs, 1, 0, ctypes.byref(size)))
        check(k.UpdateProcThreadAttribute(attrs, 0, 0x00020016, hpc, ctypes.sizeof(H), None, None))

        si = STARTUPINFOEX()
        si.StartupInfo.cb = ctypes.sizeof(si)
        si.StartupInfo.dwFlags = 0x100  # STARTF_USESTDHANDLES: don't inherit ours
        si.lpAttributeList = ctypes.cast(attrs, V)
        block = ctypes.create_unicode_buffer("".join(f"{a}={b}\0" for a, b in sorted(env.items())) + "\0")
        pi = PROCESS_INFORMATION()
        cmd = ctypes.create_unicode_buffer(subprocess.list2cmdline([binary]))
        check(k.CreateProcessW(None, cmd, None, None, False, 0x00080000 | 0x400, block, None,
                               ctypes.byref(si), ctypes.byref(pi)))
        k.CloseHandle(in_r)
        k.CloseHandle(out_w)

        def write(data: bytes) -> None:
            done = w.DWORD()
            k.WriteFile(in_w, data, len(data), ctypes.byref(done), None)

        def drain() -> None:
            buf, got = ctypes.create_string_buffer(65536), w.DWORD()
            while k.ReadFile(out_r, buf, len(buf), ctypes.byref(got), None) and got.value:
                pass

        def wait() -> None:
            k.WaitForSingleObject(pi.hProcess, 0xFFFFFFFF)
            self.exited.set()

        self._write = write
        self._close = lambda: k.ClosePseudoConsole(hpc)
        threading.Thread(target=drain, daemon=True).start()
        threading.Thread(target=wait, daemon=True).start()

    def key(self, sequence: str) -> None:
        try:
            self._write(sequence.encode())
        except OSError:
            pass

    def command(self, line: str) -> None:
        """Queue an action, then press F12 so the engine reads it."""
        self.seq += 1
        tmp = self.files / "cmd.tmp"
        tmp.write_text(line + "\n", encoding="utf-8")
        tmp.replace(self.cmds / f"cmd-{self.seq:012d}.cmd")
        self.key("\x1b[24~")

    def close(self) -> None:
        if winsupport.IS_WINDOWS:
            self._close()
        elif self.proc.poll() is None:
            self.proc.terminate()
