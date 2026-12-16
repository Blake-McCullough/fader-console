"""Settings, stored as JSON in the user's config folder.

The settings window and the background engine run on different threads and share one Config.
Never change a list or dict in place: build a new one and assign it (`cfg.hidden = [*cfg.hidden, key]`),
so the other thread never sees a half-changed value.
"""
from __future__ import annotations

import copy
import json
import logging
import os
import secrets
import sys
import threading
from dataclasses import dataclass, field, fields
from pathlib import Path

log = logging.getLogger(__name__)

NUM_FADERS = 4

# Folders games are installed in. A "Games" collection counts any program inside one of these.
DEFAULT_GAME_FOLDERS = [
    "steamapps", "Epic Games", "Riot Games", "GOG Galaxy/Games", "EA Games",
    "Ubisoft Game Launcher/games", "XboxGames", "Games/Heroic", "lutris",
]

# What a fader can be set to (the "type" of a slot):
#   master                       the PC's main volume
#   app         app=<key>        one program
#   joined      id=<group id>    several programs on one fader, always at the same volume
#   collection  id=<group id>    whichever program of the collection is running (e.g. the game you're playing)
#   auto                         the next program that isn't on any other fader
#   empty                        nothing
SLOT_TYPES = ("master", "app", "joined", "collection", "auto", "empty")


def config_dir() -> Path:
    if sys.platform.startswith("win"):
        base = Path(os.environ.get("APPDATA") or Path.home() / "AppData" / "Roaming")
        return base / "FaderConsole"
    base = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    return base / "fader-console"


def new_id(prefix: str) -> str:
    return f"{prefix}{secrets.token_hex(3)}"


def default_pages() -> list[dict]:
    # the knob is the master volume, so all four faders start on apps
    return [{"name": "Main", "faders": [{"type": "auto"}, {"type": "auto"}, {"type": "auto"}, {"type": "auto"}]}]


def default_collections() -> list[dict]:
    return [{"id": "games", "name": "Games", "apps": [], "folders": list(DEFAULT_GAME_FOLDERS), "color": ""}]


@dataclass
class Config:
    # how to reach the console: "auto" (USB, then Bluetooth), "usb" or "ble"
    transport: str = "auto"
    use_bluetooth: bool = True          # in auto mode, fall back to Bluetooth when no USB console is found
    serial_port: str = ""               # e.g. "COM5" or "/dev/ttyACM0"; empty = find it
    ble_address: str = ""               # remembered after the first Bluetooth connection

    # pages of 4 faders; pressing and turning the console's knob flips between them
    pages: list[dict] = field(default_factory=default_pages)
    extra_pages: bool = True            # apps that aren't on any fader get pages of their own after these
    joined: list[dict] = field(default_factory=list)            # {"id", "name", "apps": [keys], "color"}
    collections: list[dict] = field(default_factory=default_collections)  # {"id", "name", "apps", "folders", "color"}

    hidden: list[str] = field(default_factory=list)            # app keys never put on a fader by themselves
    names: dict[str, str] = field(default_factory=dict)        # app key -> name on the console
    colors: dict[str, str] = field(default_factory=dict)       # app key -> "RRGGBB"
    known_apps: dict[str, dict] = field(default_factory=dict)  # every app seen: key -> {"name", "path", "icon"}

    # buttons 1-4 mute what's on that fader; the rest can do media actions:
    # play_pause, next, previous, stop, mute_master, page_next, page_previous
    buttons: dict[str, str] = field(default_factory=lambda: {
        "5": "previous", "6": "play_pause", "7": "next", "8": "mute_master"})

    # the console's knob: "master" = turning it sets the master volume and pressing + turning flips pages;
    # "pages" = the other way round
    knob: str = "master"
    knob_step: int = 2                  # master volume change per click of the knob, in %

    show_screens: bool = True           # show what the console's screens are showing on the Faders page (USB)
    poll_interval: float = 0.3          # seconds between reads of the PC's volumes
    check_updates: bool = True          # look for new releases of this app on GitHub

    _path: Path | None = field(default=None, repr=False, compare=False)
    _lock: threading.Lock = field(default_factory=threading.Lock, repr=False, compare=False)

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
        cfg.tidy()
        if not path.exists():
            cfg.save()
        return cfg

    def tidy(self) -> None:
        """Repair anything a hand edit may have broken."""
        pages = []
        for i, p in enumerate(self.pages if isinstance(self.pages, list) else []):
            if not isinstance(p, dict):
                continue
            faders = [f if isinstance(f, dict) and f.get("type") in SLOT_TYPES else {"type": "empty"}
                      for f in (p.get("faders") or [])][:NUM_FADERS]
            faders += [{"type": "empty"} for _ in range(NUM_FADERS - len(faders))]
            pages.append({"name": str(p.get("name") or f"Page {i + 1}"), "faders": faders})
        self.pages = pages or default_pages()
        for attr, prefix in (("joined", "j"), ("collections", "c")):
            groups = []
            for g in getattr(self, attr) if isinstance(getattr(self, attr), list) else []:
                if isinstance(g, dict):
                    g = {"id": str(g.get("id") or new_id(prefix)), "name": str(g.get("name") or "Group"),
                         "apps": [str(a).lower() for a in g.get("apps") or []], "color": str(g.get("color") or ""),
                         **({"folders": [str(f) for f in g.get("folders") or []]} if attr == "collections" else {})}
                    groups.append(g)
            setattr(self, attr, groups)

    def save(self) -> None:
        if self._path is None:
            return
        with self._lock:
            data = {f.name: copy.deepcopy(getattr(self, f.name)) for f in fields(self) if not f.name.startswith("_")}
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

    # -------------------------------------------------- lookups

    def group(self, kind: str, gid: str) -> dict | None:
        for g in self.collections if kind == "collection" else self.joined:
            if g.get("id") == gid:
                return g
        return None

    def app_name(self, key: str, fallback: str = "") -> str:
        return self.names.get(key) or (self.known_apps.get(key) or {}).get("name") or fallback or key

