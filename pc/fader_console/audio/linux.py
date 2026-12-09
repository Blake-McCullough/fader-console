"""Linux: PulseAudio / PipeWire (through pipewire-pulse) using pulsectl."""
from __future__ import annotations

import os

import pulsectl

from .base import MASTER, AudioBackend, Session


def _exe_path(pid) -> str | None:
    try:
        return os.readlink(f"/proc/{int(pid)}/exe")
    except (TypeError, ValueError, OSError):
        return None


class LinuxAudio(AudioBackend):
    def __init__(self) -> None:
        self._pulse: pulsectl.Pulse | None = None
        self._groups: dict[str, list] = {}

    def _p(self) -> pulsectl.Pulse:
        if self._pulse is None:
            self._pulse = pulsectl.Pulse("fader-console")
        return self._pulse

    def _default_sink(self):
        p = self._p()
        name = p.server_info().default_sink_name
        for s in p.sink_list():
            if s.name == name:
                return s
        return None

    def sessions(self) -> list[Session]:
        try:
            return self._sessions()
        except pulsectl.PulseError:
            self.close()                 # sound server restarted: reconnect next time
            return []

    def _sessions(self) -> list[Session]:
        p = self._p()
        out: list[Session] = []
        sink = self._default_sink()
        if sink is not None:
            out.append(Session(MASTER, "Master", p.volume_get_all_chans(sink), bool(sink.mute)))
        groups: dict[str, list] = {}
        info: dict[str, Session] = {}
        for si in p.sink_input_list():
            props = si.proplist
            binary = props.get("application.process.binary", "")
            app = props.get("application.name", "") or binary or "App"
            key = (binary or app).lower()
            if key in ("pavucontrol", "pulseaudio-volume-control"):
                continue
            groups.setdefault(key, []).append(si)
            if key not in info:
                icon = props.get("application.icon_name") or binary or None
                info[key] = Session(key, app, p.volume_get_all_chans(si), bool(si.mute), icon,
                                    _exe_path(props.get("application.process.id")))
        self._groups = groups
        out.extend(info.values())
        return out

    def set_volume(self, key: str, volume: float) -> None:
        volume = min(1.0, max(0.0, volume))
        p = self._p()
        try:
            if key == MASTER:
                sink = self._default_sink()
                if sink is not None:
                    p.volume_set_all_chans(sink, volume)
                return
            for si in self._groups.get(key, []):
                p.volume_set_all_chans(si, volume)
        except pulsectl.PulseError:
            pass

    def set_mute(self, key: str, muted: bool) -> None:
        p = self._p()
        try:
            if key == MASTER:
                sink = self._default_sink()
                if sink is not None:
                    p.mute(sink, muted)
                return
            for si in self._groups.get(key, []):
                p.mute(si, muted)
        except pulsectl.PulseError:
            pass

    def close(self) -> None:
        if self._pulse is not None:
            try:
                self._pulse.close()
            finally:
                self._pulse = None
