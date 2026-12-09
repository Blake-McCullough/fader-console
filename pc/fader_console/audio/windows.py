"""Windows: master volume + per-app volume through the Core Audio API (pycaw)."""
from __future__ import annotations

import os
import time
from ctypes import POINTER, cast

import comtypes
from comtypes import CLSCTX_ALL
from pycaw.pycaw import AudioUtilities, IAudioEndpointVolume

from .base import MASTER, AudioBackend, Session


def _pretty(exe: str) -> str:
    name = os.path.splitext(exe)[0]
    return name[:1].upper() + name[1:]


class WindowsAudio(AudioBackend):
    def __init__(self) -> None:
        comtypes.CoInitialize()          # must run on the thread that uses the backend
        self._endpoint = None
        self._endpoint_at = 0.0
        self._groups: dict[str, list] = {}

    def _master(self):
        # look the speakers up again every few seconds so a change of output device is followed
        if self._endpoint is None or time.monotonic() - self._endpoint_at > 3:
            self._endpoint_at = time.monotonic()
            speakers = AudioUtilities.GetSpeakers()
            ep = getattr(speakers, "EndpointVolume", None)      # newer pycaw
            if ep is None:                                       # older pycaw
                iface = speakers.Activate(IAudioEndpointVolume._iid_, CLSCTX_ALL, None)
                ep = cast(iface, POINTER(IAudioEndpointVolume))
            self._endpoint = ep
        return self._endpoint

    def sessions(self) -> list[Session]:
        out: list[Session] = []
        try:
            m = self._master()
            out.append(Session(MASTER, "Master", float(m.GetMasterVolumeLevelScalar()), bool(m.GetMute())))
        except Exception:
            self._endpoint = None        # output device changed: look it up again next time

        groups: dict[str, list] = {}
        info: dict[str, Session] = {}
        for s in AudioUtilities.GetAllSessions():
            try:
                if getattr(s, "State", 0) == 2:      # AudioSessionStateExpired
                    continue
                vol = s.SimpleAudioVolume
                if s.Process is not None:
                    exe = s.Process.name()
                    key = exe.lower()
                    try:
                        path = s.Process.exe()
                    except Exception:
                        path = None
                    name = _pretty(exe)
                else:
                    key, name, path = "system", "System", None
                groups.setdefault(key, []).append(vol)
                if key not in info:
                    info[key] = Session(key, name, float(vol.GetMasterVolume()), bool(vol.GetMute()), path, path)
            except Exception:
                continue
        self._groups = groups
        out.extend(info.values())
        return out

    def set_volume(self, key: str, volume: float) -> None:
        volume = min(1.0, max(0.0, volume))
        if key == MASTER:
            self._master().SetMasterVolumeLevelScalar(volume, None)
            return
        for v in self._groups.get(key, []):
            try:
                v.SetMasterVolume(volume, None)
            except Exception:
                pass

    def set_mute(self, key: str, muted: bool) -> None:
        if key == MASTER:
            self._master().SetMute(1 if muted else 0, None)
            return
        for v in self._groups.get(key, []):
            try:
                v.SetMute(1 if muted else 0, None)
            except Exception:
                pass
