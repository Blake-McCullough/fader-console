"""Keeps the console's faders and the PC's volumes in step.

The controller knows nothing about USB or Bluetooth: it gets lines from the console through
`handle_line()` and talks back through the `send` coroutine it's given. What each fader controls
comes from `layout.resolve()`.
"""
from __future__ import annotations

import asyncio
import logging
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from typing import Awaitable, Callable

from . import media, protocol
from .audio import MASTER, AudioBackend, Session
from .config import Config
from .icons import IconStore, fallback_color
from .layout import Page, Resolved, resolve

log = logging.getLogger(__name__)

N = protocol.NUM_FADERS
HAND_HOLD = 1.0      # s: after a hand move, don't push the PC's value back to that fader
MASTER_COLOR = 0x3DA5FF


class AudioRunner:
    """Runs every audio call on one thread (Windows COM objects must stay on their thread)."""

    def __init__(self, factory: Callable[[], AudioBackend]) -> None:
        self._factory = factory
        self._backend: AudioBackend | None = None
        self._exec = ThreadPoolExecutor(1, thread_name_prefix="audio")

    def _run(self, fn):
        if self._backend is None:
            self._backend = self._factory()
        return fn(self._backend)

    async def call(self, fn):
        return await asyncio.get_running_loop().run_in_executor(self._exec, self._run, fn)

    def close(self) -> None:
        def stop(_=None):
            if self._backend is not None:
                self._backend.close()
        try:
            self._exec.submit(stop).result(timeout=2)
        except Exception:
            pass
        self._exec.shutdown(wait=False)


@dataclass
class Sent:
    """What the console was last told about one fader."""
    ident: str = ""
    name: str = ""
    icon: str | None = None
    volume: int = -1
    muted: bool | None = None
    idle: bool = False
    note: str = ""
    color: int | None = None
    cleared: bool = False
    hand_until: float = 0.0


@dataclass(frozen=True)
class Snapshot:
    """Read-only state for the settings window (built on the engine thread, read on the UI thread)."""
    sessions: dict[str, Session] = field(default_factory=dict)
    pages: list[Page] = field(default_factory=list)
    page: int = 0
    console_version: str | None = None
    mode: str = "pc"
    attached: bool = False
    console_settings: dict[str, str] = field(default_factory=dict)   # key -> value, see docs/protocol.md
    console_info: dict[str, str] = field(default_factory=dict)       # wifi, ip, ha, main
    settings_loaded: bool = False      # the console answered GETSET (older firmware doesn't)
    areas: tuple = ()                  # Home Assistant areas: (id, hidden, name)
    restarting: bool = False


class Controller:
    def __init__(self, audio: AudioRunner, config: Config, icons: IconStore | None = None,
                 send: Callable[[str], Awaitable[None]] | None = None,
                 on_status: Callable[[], None] | None = None) -> None:
        self.audio = audio
        self.config = config
        self.icons = icons or IconStore()
        self._send = send
        self.on_status = on_status or (lambda: None)
        self.sessions: dict[str, Session] = {}
        self.first_seen: dict[str, int] = {}
        self.appeared: dict[str, float] = {}
        self.pages: list[Page] = []
        self.page = 0
        self.sent = [Sent() for _ in range(N)]
        self._page_text: str | None = None
        self._master_sent: tuple | None = None       # (volume, muted) last sent with MASTER, or ("off",)
        self.mode = "pc"
        self.console_version: str | None = None
        self._icon_jobs: set[str] = set()
        self._audio_error = ""
        self.console_settings: dict[str, str] = {}
        self.console_info: dict[str, str] = {}
        self.settings_loaded = False
        self.areas: tuple = ()
        self._new_areas: list[tuple[str, bool, str]] = []
        self.restarting = False
        # what the console's screens show: n (0 = main, 1-4 faders) -> (width, height, RGB565 bytes)
        self.screens: dict[int, tuple[int, int, bytes]] = {}
        self.screen_version = 0
        self.preview_wanted = False
        self._preview_sent = False
        self.snapshot = Snapshot()

    # ------------------------------------------------------------ connection

    def attach(self, send: Callable[[str], Awaitable[None]]) -> None:
        """New connection: everything gets sent again."""
        self._send = send
        self.sent = [Sent() for _ in range(N)]
        self._page_text = None
        self._master_sent = None
        self.console_version = None
        self.console_settings = {}
        self.console_info = {}
        self.settings_loaded = False
        self.areas = ()
        self._new_areas = []
        self.restarting = False
        self.screens = {}
        self.screen_version += 1
        self._preview_sent = False

    def detach(self) -> None:
        self._send = None
        self._snap()

    async def send(self, line: str) -> None:
        if self._send is not None:
            log.debug("> %s", line[:120])
            await self._send(line)

    # ------------------------------------------------------------ PC side

    async def refresh(self) -> None:
        """Read the PC's volumes, work out the faders and update the console where something changed."""
        try:
            sessions = await self.audio.call(lambda b: b.sessions())
        except Exception as e:
            # e.g. no output device: say so once, not three times a second
            msg = f"reading volumes failed: {e}"
            if msg != self._audio_error:
                self._audio_error = msg
                log.warning("%s", msg)
            return
        self._audio_error = ""
        self.set_sessions(sessions)
        await self.sync()

    def set_sessions(self, sessions: list[Session]) -> None:
        now = time.monotonic()
        current = {s.key: s for s in sessions}
        for k in current:
            if k not in self.sessions:
                self.appeared[k] = now          # (re)started: newest for collections
            self.first_seen.setdefault(k, len(self.first_seen))
        self.sessions = current
        self._remember(sessions)

    def _remember(self, sessions: list[Session]) -> None:
        """Keep a list of every app seen, so it can be put on a fader while it isn't running."""
        cfg = self.config
        known = cfg.known_apps
        changed = {}
        for s in sessions:
            if s.key == MASTER:
                continue
            info = {"name": s.name, "path": s.path or "", "icon": s.icon_source or ""}
            old = known.get(s.key)
            if old is None or any(info[k] and info[k] != old.get(k) for k in info):
                changed[s.key] = {**(old or {}), **{k: v for k, v in info.items() if v}}
        if changed:
            cfg.known_apps = {**known, **changed}
            cfg.save()

    def _resolve(self) -> None:
        self.pages = resolve(self.config, self.sessions, self.first_seen, self.appeared)
        self.page = max(0, min(self.page, len(self.pages) - 1))

    def _snap(self) -> None:
        self.snapshot = Snapshot(dict(self.sessions), list(self.pages), self.page, self.console_version,
                                 self.mode, self._send is not None, dict(self.console_settings),
                                 dict(self.console_info), self.settings_loaded, self.areas, self.restarting)

    def _color(self, r: Resolved) -> int:
        for c in (r.color, self.config.colors.get(r.icon_key or "", "")):
            if c:
                try:
                    return int(c.lstrip("#"), 16) & 0xFFFFFF
                except ValueError:
                    pass
        if r.slot_type == "master":
            return MASTER_COLOR
        info = self.icons.get(r.icon_key) if r.icon_key else None
        if info and info.color is not None:
            return info.color
        return fallback_color(r.group_id or r.icon_key or r.name)

    def want_icon(self, key: str | None) -> None:
        """Start looking for an app's icon in the background; the faders are updated when found."""
        if not key or key == MASTER or self.icons.known(key) or key in self._icon_jobs:
            return
        s = self.sessions.get(key)
        source = (s.icon_source if s else None) or (self.config.known_apps.get(key) or {}).get("icon") \
            or (self.config.known_apps.get(key) or {}).get("path") or None
        self._icon_jobs.add(key)

        async def job():
            try:
                await asyncio.get_running_loop().run_in_executor(None, self.icons.load, key, source)
            finally:
                self._icon_jobs.discard(key)
            await self.sync()
        asyncio.get_running_loop().create_task(job())

    @property
    def visible(self) -> list[Resolved | None]:
        return self.pages[self.page].faders if self.pages else [None] * N

    async def sync(self) -> None:
        self._resolve()
        for p in self.pages:
            for r in p.faders:
                if r is not None:
                    self.want_icon(r.icon_key)
        self._snap()
        if self._send is None:
            return
        page = self.pages[self.page]
        sub = f"page {self.page + 1} of {len(self.pages)}" if len(self.pages) > 1 else ""
        text = protocol.page(page.name, sub)
        if text != self._page_text:
            self._page_text = text
            await self.send(text)
        await self._send_master()

        now = time.monotonic()
        for i, r in enumerate(page.faders):
            n = i + 1
            old = self.sent[i]
            if r is None:
                if not old.cleared:
                    self.sent[i] = Sent(cleared=True)
                    await self.send(protocol.clear(n))
                continue
            info = self.icons.get(r.icon_key) if r.icon_key else None
            icon = info.id if info else None
            vol = max(0, min(100, round(r.volume * 100)))
            ident = r.ident()
            same = old.ident == ident
            hand = old.hand_until if same else 0.0
            if same and now < hand:
                vol = old.volume                    # keep the hand-set value while it settles
            if not same or old.name != r.name or old.icon != icon or old.idle != r.idle:
                self.sent[i] = old = Sent(ident, r.name, icon, vol, r.muted, r.idle, "", None, False, hand)
                await self.send(protocol.channel(n, icon, None if r.idle else vol, r.muted, r.name))
            else:
                if not r.idle and vol != old.volume and now >= old.hand_until:
                    old.volume = vol
                    await self.send(protocol.volume(n, vol))
                if r.muted != old.muted:
                    old.muted = r.muted
                    await self.send(protocol.mute(n, r.muted))
            if r.note != old.note:
                old.note = r.note
                await self.send(protocol.note(n, r.note))
            color = self._color(r)
            if color != old.color:
                old.color = color
                await self.send(protocol.color(n, color))

    async def _send_master(self) -> None:
        """Keep the main screen's master dial up to date (only while the knob sets the master volume)."""
        m = self.sessions.get(MASTER)
        if self.config.knob == "master" and m is not None:
            want: tuple = (max(0, min(100, round(m.volume * 100))), bool(m.muted))
        else:
            want = ("off",)
        if want == self._master_sent:
            return
        if self._master_sent is None and want == ("off",):
            self._master_sent = want                     # never turned it on for this console
            return
        self._master_sent = want
        await self.send(protocol.master(None) if want == ("off",) else protocol.master(*want))

    async def turn_master(self, clicks: int) -> None:
        """The knob was turned: master volume up / down."""
        m = self.sessions.get(MASTER)
        if m is None or not clicks:
            return
        step = max(1, min(20, int(self.config.knob_step or 2)))
        value = max(0, min(100, round(m.volume * 100) + clicks * step))
        m.volume = value / 100
        try:
            await self.audio.call(lambda b: b.set_volume(MASTER, value / 100))
        except Exception as e:
            log.warning("set master volume failed: %s", e)
        self._snap()
        await self._send_master()
        # a fader showing the master volume follows too
        for i, r in enumerate(self.visible):
            if r is not None and MASTER in r.keys and not r.idle:
                self.sent[i].volume = value
                await self.send(protocol.volume(i + 1, value))

    async def _knob(self, clicks: int, pressed: bool) -> None:
        # knob "master": turn = master volume, press + turn = pages; "pages": the other way round
        if (self.config.knob == "master") != pressed:
            await self.turn_master(clicks)
        else:
            await self.turn_page(clicks)

    # ------------------------------------------------------------ console side

    async def handle_line(self, line: str) -> None:
        msg = protocol.parse(line)
        if msg is None:
            return
        log.debug("< %s", line[:120])
        k = msg.kind
        if k == "HELLO" and msg.args and msg.args[0] == "FaderConsole":
            self.console_version = msg.args[1] if len(msg.args) > 1 else "?"
            self._master_sent = None                    # a console that (re)started has no dial yet
            self._snap()
            self.on_status()
            await self.send(protocol.get_settings())       # older firmware ignores these
            await self.send(protocol.get_areas())
            if self.preview_wanted:
                await self.set_preview(True)
        elif k == "SET" and msg.args:
            self.console_settings[msg.args[0]] = " ".join(msg.args[1:])
            self._snap()
        elif k == "INFO" and msg.args:
            self.console_info[msg.args[0]] = " ".join(msg.args[1:])
            self._snap()
        elif k == "SETEND":
            self.settings_loaded = True
            self._snap()
        elif k == "RESTART":
            self.restarting = True
            self._snap()
            self.on_status()
        elif k == "AREA" and len(msg.args) >= 2:
            self._new_areas.append((msg.args[0], msg.args[1] == "1", " ".join(msg.args[2:]) or msg.args[0]))
        elif k == "AREAEND":
            self.areas = tuple(self._new_areas)
            self._new_areas = []
            self._snap()
        elif k == "SCR" and len(msg.args) >= 4:
            n, w, h = msg.int_arg(0, -1), msg.int_arg(1), msg.int_arg(2)
            pixels = protocol.decode_screen(w, h, msg.args[3]) if 0 <= n <= N and 0 < w * h <= 320 * 480 else None
            if pixels:
                self.screens = {**self.screens, n: (w, h, pixels)}
                self.screen_version += 1
        elif k == "MODE" and msg.args:
            self.mode = msg.args[0]
            self._snap()
            self.on_status()
        elif k == "FADER":
            await self._fader(msg.int_arg(0), msg.int_arg(1))
        elif k == "ENC":
            await self._knob(msg.int_arg(0), pressed=False)
        elif k == "ENCP":
            await self._knob(msg.int_arg(0), pressed=True)
        elif k == "ENCBTN":
            await self.toggle_mute([MASTER])
        elif k == "BTN":
            if msg.int_arg(1) == 1:
                await self._button(msg.int_arg(0))
        elif k == "NEEDICON" and msg.args:
            pixels = self.icons.pixels(msg.args[0])
            if pixels:
                await self.send(protocol.icon(msg.args[0], pixels))

    # ------------------------------------------------------------ console settings (from the window)

    async def change_setting(self, key: str, value) -> None:
        shown = "1" if key == "haToken" and value not in ("", "-") else str(int(value) if isinstance(value, bool) else value)
        self.console_settings[key] = "0" if key == "haToken" and value == "-" else shown
        self._snap()
        await self.send(protocol.set_setting(key, value))

    async def reload_console_settings(self) -> None:
        await self.send(protocol.get_settings())
        await self.send(protocol.get_areas())

    async def set_preview(self, on: bool) -> None:
        self.preview_wanted = on
        if self._send is None or on == self._preview_sent:
            return
        self._preview_sent = on
        await self.send(protocol.preview(on))
        if not on:
            self.screens = {}
            self.screen_version += 1

    async def _fader(self, n: int, value: int) -> None:
        if not 1 <= n <= N:
            return
        r = self.visible[n - 1]
        if r is None or r.idle:
            return
        value = max(0, min(100, value))
        sent = self.sent[n - 1]
        sent.volume = value
        sent.hand_until = time.monotonic() + HAND_HOLD
        keys = list(r.keys)
        for key in keys:
            if key in self.sessions:
                self.sessions[key].volume = value / 100

        def apply(b):
            for key in keys:
                b.set_volume(key, value / 100)
        try:
            await self.audio.call(apply)
        except Exception as e:
            log.warning("set volume failed: %s", e)

    async def set_from_window(self, page: int, fader: int, value: int) -> None:
        """The fader was dragged in the settings window: set the volume (the motor fader follows)."""
        if not (0 <= page < len(self.pages)) or not (0 <= fader < N):
            return
        r = self.pages[page].faders[fader]
        if r is None or r.idle:
            return
        value = max(0, min(100, value))
        keys = [k for k in r.keys if k in self.sessions]
        for k in keys:
            self.sessions[k].volume = value / 100

        def apply(b):
            for k in keys:
                b.set_volume(k, value / 100)
        try:
            await self.audio.call(apply)
        except Exception as e:
            log.warning("set volume failed: %s", e)
        await self.sync()

    async def turn_page(self, steps: int) -> None:
        if steps:
            await self.go_to_page(self.page + steps)

    async def go_to_page(self, index: int) -> None:
        new = max(0, min(len(self.pages) - 1, index))
        if new != self.page:
            self.page = new
            await self.sync()

    async def toggle_mute(self, keys: list[str]) -> None:
        found = [self.sessions[k] for k in keys if k in self.sessions]
        if not found:
            return
        muted = not all(s.muted for s in found)
        for s in found:
            s.muted = muted

        def apply(b):
            for s in found:
                b.set_mute(s.key, muted)
        try:
            await self.audio.call(apply)
        except Exception as e:
            log.warning("mute failed: %s", e)
        await self.sync()

    async def _button(self, n: int) -> None:
        if 1 <= n <= N:
            r = self.visible[n - 1]
            if r is not None:
                await self.toggle_mute(r.keys)
            return
        action = self.config.buttons.get(str(n), "")
        if action == "mute_master":
            await self.toggle_mute([MASTER])
        elif action == "page_next":
            await self.turn_page(1)
        elif action == "page_previous":
            await self.turn_page(-1)
        elif action:
            await asyncio.get_running_loop().run_in_executor(None, media.press, action)
