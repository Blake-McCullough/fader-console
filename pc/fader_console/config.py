"""Settings, stored as JSON in the user's config folder."""
from __future__ import annotations

import json
import logging
import os
import sys
from dataclasses import asdict, dataclass, field, fields
from pathlib import Path

log = logging.getLogger(__name__)


def config_dir() -> Path:
    if sys.platform.startswith("win"):
        base = Path(os.environ.get("APPDATA") or Path.home() / "AppData" / "Roaming")
        return base / "FaderConsole"
    base = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    return base / "fader-console"


@dataclass
class Config:
    # how to reach the console: "auto" (USB, then Bluetooth), "usb" or "ble"
    transport: str = "auto"
    use_bluetooth: bool = True          # in auto mode, fall back to Bluetooth when no USB console is found
    serial_port: str = ""               # e.g. "COM5" or "/dev/ttyACM0"; empty = find it
    ble_address: str = ""               # remembered after the first Bluetooth connection

    show_master: bool = True            # fader 1 on the first page is the master volume
    pinned: list[str] = field(default_factory=list)   # app keys shown first, in this order
    hidden: list[str] = field(default_factory=list)   # app keys never shown
    names: dict[str, str] = field(default_factory=dict)    # app key -> name on the console
    colors: dict[str, str] = field(default_factory=dict)   # app key -> "RRGGBB"

    # buttons 1-4 mute the app on that fader; the rest can do media actions:
    # play_pause, next, previous, stop, mute_master, page_next, page_previous
    buttons: dict[str, str] = field(default_factory=lambda: {
        "5": "previous", "6": "play_pause", "7": "next", "8": "mute_master"})

    poll_interval: float = 0.3          # seconds between reads of the PC's volumes
    check_updates: bool = True          # look for new releases of this app on GitHub

    _path: Path | None = field(default=None, repr=False, compare=False)

    @classmethod
    def load(cls, path: Path | None = None) -> "Config":
        path = path or config_dir() / "config.json"
        cfg = cls()
        if path.exists():
            try:
                data = json.loads(path.read_text(encoding="utf-8"))
                known = {f.name for f in fields(cls) if not f.name.startswith("_")}
                for k, v in data.items():
                    if k in known:
                        setattr(cfg, k, v)
            except (OSError, ValueError) as e:
                log.warning("couldn't read %s (%s), using defaults", path, e)
        cfg._path = path
        if not path.exists():
            cfg.save()
        return cfg

    def save(self) -> None:
        if self._path is None:
            return
        data = {k: v for k, v in asdict(self).items() if not k.startswith("_")}
        try:
            self._path.parent.mkdir(parents=True, exist_ok=True)
            tmp = self._path.with_suffix(".tmp")
            tmp.write_text(json.dumps(data, indent=2), encoding="utf-8")
            tmp.replace(self._path)
        except OSError as e:
            log.warning("couldn't save settings: %s", e)

    @property
    def path(self) -> Path | None:
        return self._path
