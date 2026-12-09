"""What the controller needs from the operating system's audio."""
from __future__ import annotations

from dataclasses import dataclass, field

MASTER = "master"


@dataclass
class Session:
    key: str                     # stable id: "master", or the program (e.g. "spotify.exe")
    name: str                    # shown on the console
    volume: float                # 0.0 .. 1.0
    muted: bool
    icon_source: str | None = None   # exe path (Windows) / icon name or binary (Linux)
    path: str | None = None          # the program's file, used to spot games by their folder
    extra: dict = field(default_factory=dict)


class AudioBackend:
    """Interface implemented by windows.py and linux.py."""

    def sessions(self) -> list[Session]:
        """Master first, then every program currently playing / able to play sound."""
        raise NotImplementedError

    def set_volume(self, key: str, volume: float) -> None:
        raise NotImplementedError

    def set_mute(self, key: str, muted: bool) -> None:
        raise NotImplementedError

    def close(self) -> None:
        pass
