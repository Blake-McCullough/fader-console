"""Only one copy of the app at a time (two would fight over the console), plus `--quit`."""
from __future__ import annotations

import logging
import os
import socket
import sys
import threading
import time
from typing import Callable

log = logging.getLogger(__name__)

WIN_PORT = 47613


def _address():
    if sys.platform.startswith("win"):
        return socket.AF_INET, ("127.0.0.1", WIN_PORT)
    # Linux abstract socket: per user, disappears with the process
    return socket.AF_UNIX, f"\0fader-console-{os.getuid()}"


class Instance:
    def __init__(self) -> None:
        self._sock: socket.socket | None = None
        self.on_show: Callable[[], None] | None = None     # another copy was started: show the window

    def acquire(self, wait: float = 0.0) -> bool:
        """Take the lock. `wait`: keep trying this long (used when restarting after an update)."""
        deadline = time.monotonic() + wait
        while not self._try():
            if time.monotonic() >= deadline:
                return False
            time.sleep(0.1)
        return True

    def _try(self) -> bool:
        family, addr = _address()
        s = socket.socket(family, socket.SOCK_STREAM)
        if family == socket.AF_INET and hasattr(socket, "SO_EXCLUSIVEADDRUSE"):
            s.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        try:
            s.bind(addr)
            s.listen(2)
        except OSError:
            s.close()
            return False
        self._sock = s
        return True

    def serve(self, on_quit: Callable[[], None]) -> None:
        def loop():
            while self._sock is not None:
                try:
                    conn, _ = self._sock.accept()
                except OSError:
                    return
                with conn:
                    conn.settimeout(2)
                    try:
                        msg = conn.recv(64).strip()
                    except OSError:
                        continue
                    if msg == b"quit":
                        log.info("asked to quit")
                        on_quit()
                    elif msg == b"show" and self.on_show:
                        self.on_show()
        threading.Thread(target=loop, name="instance", daemon=True).start()

    def release(self) -> None:
        s, self._sock = self._sock, None
        if s is not None:
            try:
                s.shutdown(socket.SHUT_RDWR)     # wakes the accept() so the name is freed straight away
            except OSError:
                pass
            try:
                s.close()
            except OSError:
                pass


def _send(word: bytes) -> bool:
    family, addr = _address()
    try:
        with socket.socket(family, socket.SOCK_STREAM) as s:
            s.settimeout(2)
            s.connect(addr)
            s.sendall(word + b"\n")
        return True
    except OSError:
        return False


def send_quit() -> bool:
    """Ask a running copy to quit. True if one was running."""
    return _send(b"quit")


def send_show() -> bool:
    """Ask a running copy to open its window."""
    return _send(b"show")
