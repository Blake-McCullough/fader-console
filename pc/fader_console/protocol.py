"""Text protocol shared with the console firmware (see docs/protocol.md)."""
from __future__ import annotations

import base64
import unicodedata
from dataclasses import dataclass

APP_NAME = "FaderConsoleApp"
NUM_FADERS = 4

# Bluetooth LE: Nordic UART service
NUS_SERVICE = "6e400001-b5a3-f393-e0a9-e50e24dcca9e"
NUS_RX = "6e400002-b5a3-f393-e0a9-e50e24dcca9e"  # we write here
NUS_TX = "6e400003-b5a3-f393-e0a9-e50e24dcca9e"  # console notifies here
BLE_NAME = "Fader Console"


def _clean(text: str) -> str:
    """One line of plain ASCII (the console's fonts have no accents or symbols)."""
    text = unicodedata.normalize("NFKD", str(text)).encode("ascii", "ignore").decode("ascii")
    return " ".join(text.replace("|", "/").split())[:40]


def hello(version: str) -> str:
    return f"HELLO {APP_NAME} {version}"


def ping() -> str:
    return "PING"


def page(title: str, subtitle: str = "") -> str:
    return f"PAGE {_clean(title)}|{_clean(subtitle)}"


def channel(n: int, icon_id: str | None, volume: int | None, muted: bool, name: str) -> str:
    """volume None: the fader is set up but has nothing to control right now (it stays where it is)."""
    vol = "-" if volume is None else str(int(volume))
    return f"CH {n} {icon_id or '-'} {vol} {1 if muted else 0} {_clean(name) or '?'}"


def note(n: int, text: str) -> str:
    return f"NOTE {n} {_clean(text)[:13]}".rstrip()


def clear(n: int) -> str:
    return f"CLR {n}"


def volume(n: int, value: int) -> str:
    return f"VOL {n} {int(value)}"


def mute(n: int, muted: bool) -> str:
    return f"MUTE {n} {1 if muted else 0}"


def color(n: int, rgb: int) -> str:
    return f"COLOR {n} {rgb & 0xFFFFFF:06X}"


def icon(icon_id: str, rgb565: bytes, size: int = 64) -> str:
    if len(rgb565) != size * size * 2:
        raise ValueError("icon must be size*size RGB565 pixels")
    return f"ICON {icon_id} {size} {size} {base64.b64encode(rgb565).decode('ascii')}"


@dataclass
class Message:
    kind: str
    args: list[str]

    def int_arg(self, i: int, default: int = 0) -> int:
        try:
            return int(self.args[i])
        except (IndexError, ValueError):
            return default


def parse(line: str) -> Message | None:
    line = line.strip()
    if not line:
        return None
    parts = line.split()
    return Message(parts[0].upper(), parts[1:])
