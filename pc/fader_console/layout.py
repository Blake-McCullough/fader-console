"""Works out what every fader controls right now, from the pages set up in the settings.

Pure logic, no I/O: given the settings and the programs currently making sound, returns pages of
4 `Resolved` faders.
"""
from __future__ import annotations

from dataclasses import dataclass, field

from .audio import MASTER, Session
from .config import NUM_FADERS, Config


@dataclass
class Resolved:
    slot_type: str              # master / app / joined / collection / auto
    label: str                  # what it's set to, for the settings window ("Collection: Games")
    name: str                   # shown on the console
    keys: list[str] = field(default_factory=list)   # programs it controls right now (empty = idle)
    icon_key: str | None = None # program whose icon is shown
    volume: float = 0.0
    muted: bool = False
    note: str = ""              # small text under the level bar
    color: str = ""             # "RRGGBB" chosen for the group / app, or "" for the icon's colour
    group_id: str = ""

    @property
    def idle(self) -> bool:
        """Set up, but nothing to control right now (e.g. no game running)."""
        return not self.keys

    def ident(self) -> str:
        return f"{self.slot_type}:{self.group_id}:{','.join(self.keys) or self.icon_key or ''}"


@dataclass
class Page:
    name: str
    faders: list[Resolved | None]
    extra: bool = False         # made up of left-over apps, not one of the pages from the settings


def _norm(path: str) -> str:
    return path.replace("\\", "/").lower().rstrip("/")


def collection_matches(group: dict, s: Session) -> bool:
    if s.key == MASTER:
        return False
    if s.key in (a.lower() for a in group.get("apps") or []):
        return True
    path = _norm(s.path or "")
    if not path:
        return False
    return any(f and _norm(f) in path for f in group.get("folders") or [])


def collection_pick(group: dict, sessions: dict[str, Session], hidden: set[str],
                    appeared: dict[str, float]) -> Session | None:
    """The running member: the one that started most recently if several are."""
    found = [s for s in sessions.values() if s.key not in hidden and collection_matches(group, s)]
    if not found:
        return None
    return max(found, key=lambda s: (appeared.get(s.key, 0.0), s.key))


def _combine(r: Resolved, members: list[Session]) -> Resolved:
    r.keys = [m.key for m in members]
    if members:
        r.volume = max(m.volume for m in members)
        r.muted = all(m.muted for m in members)
    return r


def resolve(cfg: Config, sessions: dict[str, Session], first_seen: dict[str, int],
            appeared: dict[str, float]) -> list[Page]:
    hidden = {h.lower() for h in cfg.hidden}
    claimed: set[str] = set()
    pages: list[Page] = []
    autos: list[tuple[int, int]] = []

    def app_slot(key: str, slot_type: str = "app") -> Resolved:
        s = sessions.get(key)
        name = cfg.app_name(key, s.name if s else key)
        r = Resolved(slot_type, "Any other app" if slot_type == "auto" else f"App: {name}", name,
                     icon_key=key, color=cfg.colors.get(key, ""))
        if s is None:
            r.note = "not running"
        return _combine(r, [s] if s else [])

    for pi, p in enumerate(cfg.pages):
        row: list[Resolved | None] = []
        for fi, slot in enumerate((p.get("faders") or [])[:NUM_FADERS]):
            t = slot.get("type", "empty")
            r: Resolved | None = None
            if t == "master":
                s = sessions.get(MASTER)
                r = _combine(Resolved("master", "Master volume", "Master", color=cfg.colors.get(MASTER, "")),
                             [s] if s else [])
                claimed.add(MASTER)
            elif t == "app" and slot.get("app"):
                key = str(slot["app"]).lower()
                r = app_slot(key)
                claimed.add(key)
            elif t == "joined":
                g = cfg.group("joined", slot.get("id", ""))
                if g:
                    members = [sessions[a] for a in g["apps"] if a in sessions]
                    r = _combine(Resolved("joined", f"Joined: {g['name']}", g["name"], color=g.get("color", ""),
                                          group_id=g["id"]), members)
                    r.icon_key = members[0].key if members else (g["apps"][0] if g["apps"] else None)
                    if not members:
                        r.note = "not running"
                    claimed.update(m.key for m in members)
            elif t == "collection":
                g = cfg.group("collection", slot.get("id", ""))
                if g:
                    s = collection_pick(g, sessions, hidden, appeared)
                    r = Resolved("collection", f"Collection: {g['name']}", g["name"], color=g.get("color", ""),
                                 group_id=g["id"], note=g["name"] if s else "none running")
                    if s:
                        r.name = cfg.app_name(s.key, s.name)
                        r.icon_key = s.key
                        if not r.color:
                            r.color = cfg.colors.get(s.key, "")
                        claimed.add(s.key)
                    _combine(r, [s] if s else [])
            elif t == "auto":
                autos.append((pi, fi))
            row.append(r)
        row += [None] * (NUM_FADERS - len(row))
        pages.append(Page(p.get("name") or f"Page {pi + 1}", row))

    queue = sorted((k for k in sessions if k != MASTER and k not in claimed and k not in hidden),
                   key=lambda k: (first_seen.get(k, 1 << 30), k))
    for pi, fi in autos:
        if queue:
            pages[pi].faders[fi] = app_slot(queue.pop(0), "auto")
    if cfg.extra_pages:
        while queue:
            chunk, queue = queue[:NUM_FADERS], queue[NUM_FADERS:]
            row = [app_slot(k, "auto") for k in chunk] + [None] * (NUM_FADERS - len(chunk))
            pages.append(Page("More apps", row, extra=True))
    if not pages:
        pages.append(Page("Volume", [None] * NUM_FADERS))
    return pages
