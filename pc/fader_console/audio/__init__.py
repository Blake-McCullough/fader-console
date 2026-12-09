"""Pick the audio backend for this operating system."""
from __future__ import annotations

import sys

from .base import MASTER, AudioBackend, Session

__all__ = ["MASTER", "AudioBackend", "Session", "get_backend"]


def get_backend() -> AudioBackend:
    if sys.platform.startswith("win"):
        from .windows import WindowsAudio
        return WindowsAudio()
    if sys.platform.startswith("linux"):
        from .linux import LinuxAudio
        return LinuxAudio()
    raise RuntimeError(f"{sys.platform} isn't supported yet (Windows and Linux are)")
