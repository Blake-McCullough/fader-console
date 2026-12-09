"""Keeps the console's faders and the PC's volumes in step.

The controller knows nothing about USB or Bluetooth: it gets lines from the console through
`handle_line()` and talks back through the `send` coroutine it's given.
"""
from __future__ import annotations

import asyncio
import logging
import math
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from typing import Awaitable, Callable

from . import media, protocol
from .audio import MASTER, AudioBackend, Session
from .config import Config
from .icons import IconStore, fallback_color

log = logging.getLogger(__name__)

N = protocol.NUM_FADERS
HAND_HOLD = 1.0      # s: after a hand move, don't push the PC's value back to that fader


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
class Slot:
    key: str | None = None
    name: str = ""
    icon: str | None = None
    volume: int = -1
    muted: bool | None = None
    color: int | None = None
    cleared: bool = False
    hand_until: float = 0.0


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
        self.order: list[str] = []
        self._first_seen: dict[str, int] = {}
        self.page = 0
        self.slots = [Slot() for _ in range(N)]
        self._page_text: str | None = None
        self.mode = "pc"
        self.console_version: str | None = None
        self._icon_jobs: set[str] = set()
        self._audio_error = ""

    # ------------------------------------------------------------ connection

    def attach(self, send: Callable[[str], Awaitable[None]]) -> None:
        """New connection: everything gets sent again."""
        self._send = send
        self.slots = [Slot() for _ in range(N)]
        self._page_text = None
        self.console_version = None

    def detach(self) -> None:
        self._send = None

    async def send(self, line: str) -> None:
        if self._send is not None:
            log.debug("> %s", line[:120])
            await self._send(line)

    # ------------------------------------------------------------ PC side

    async def refresh(self) -> None:
        """Read the PC's volumes and update the console where something changed."""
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
        self._set_sessions(sessions)
        await self._sync()

    def _set_sessions(self, sessions: list[Session]) -> None:
        cfg = self.config
        hidden = {h.lower() for h in cfg.hidden}
        self.sessions = {s.key: s for s in sessions if s.key not in hidden}
        if not cfg.show_master:
            self.sessions.pop(MASTER, None)
        for k in self.sessions:
            self._first_seen.setdefault(k, len(self._first_seen))
        pinned = [p.lower() for p in cfg.pinned]
        head = [MASTER] if MASTER in self.sessions else []
        head += [p for p in pinned if p in self.sessions and p != MASTER]
        rest = sorted((k for k in self.sessions if k not in head), key=self._first_seen.__getitem__)
        self.order = head + rest

    @property
    def pages(self) -> int:
        return max(1, math.ceil(len(self.order) / N))

    def _name(self, s: Session) -> str:
        return self.config.names.get(s.key, s.name)

    def _color(self, key: str) -> int:
        custom = self.config.colors.get(key)
        if custom:
            try:
                return int(custom.lstrip("#"), 16)
            except ValueError:
                pass
        if key == MASTER:
            return 0x3DA5FF
        info = self.icons.get(key)
        if info and info.color is not None:
            return info.color
        return fallback_color(key)

    def _want_icon(self, s: Session) -> None:
        """Start looking for an app's icon in the background; the channel is re-sent when found."""
        if s.key == MASTER or self.icons.known(s.key) or s.key in self._icon_jobs:
            return
        self._icon_jobs.add(s.key)

        async def job():
            try:
                await asyncio.get_running_loop().run_in_executor(None, self.icons.load, s.key, s.icon_source)
            finally:
                self._icon_jobs.discard(s.key)
            await self._sync()
        asyncio.get_running_loop().create_task(job())

    async def _sync(self) -> None:
        if self._send is None:
            return
        self.page = min(self.page, self.pages - 1)
        first = self.page * N
        visible = self.order[first:first + N]
        total = len(self.order)
        title = "Volume"
        sub = f"{first + 1}-{first + len(visible)} of {total}" if total else "no apps playing"
        if self.pages > 1:
            sub += f", page {self.page + 1}/{self.pages}"
        text = protocol.page(title, sub)
        if text != self._page_text:
            self._page_text = text
            await self.send(text)

        now = time.monotonic()
        for i in range(N):
            n = i + 1
            slot = self.slots[i]
            key = visible[i] if i < len(visible) else None
            if key is None:
                if not slot.cleared:
                    self.slots[i] = Slot(cleared=True)
                    await self.send(protocol.clear(n))
                continue
            s = self.sessions[key]
            self._want_icon(s)
            info = self.icons.get(key)
            icon = info.id if info else None
            vol = max(0, min(100, round(s.volume * 100)))
            name = self._name(s)
            if slot.key != key or slot.name != name or slot.icon != icon:
                hand = slot.hand_until if slot.key == key else 0.0
                if slot.key == key and now < hand:
                    vol = slot.volume          # keep the hand-set value while it settles
                self.slots[i] = slot = Slot(key, name, icon, vol, s.muted, None, False, hand)
                await self.send(protocol.channel(n, icon, vol, s.muted, name))
            else:
                if vol != slot.volume and now >= slot.hand_until:
                    slot.volume = vol
                    await self.send(protocol.volume(n, vol))
                if s.muted != slot.muted:
                    slot.muted = s.muted
                    await self.send(protocol.mute(n, s.muted))
            color = self._color(key)
            if color != slot.color:
                slot.color = color
                await self.send(protocol.color(n, color))

    # ------------------------------------------------------------ console side

    async def handle_line(self, line: str) -> None:
        msg = protocol.parse(line)
        if msg is None:
            return
        log.debug("< %s", line[:120])
        k = msg.kind
        if k == "HELLO" and msg.args and msg.args[0] == "FaderConsole":
            self.console_version = msg.args[1] if len(msg.args) > 1 else "?"
            self.on_status()
        elif k == "MODE" and msg.args:
            self.mode = msg.args[0]
            self.on_status()
        elif k == "FADER":
            await self._fader(msg.int_arg(0), msg.int_arg(1))
        elif k == "ENC":
            await self.turn_page(msg.int_arg(0))
        elif k == "ENCBTN":
            await self.toggle_mute(MASTER)
        elif k == "BTN":
            if msg.int_arg(1) == 1:
                await self._button(msg.int_arg(0))
        elif k == "NEEDICON" and msg.args:
            pixels = self.icons.pixels(msg.args[0])
            if pixels:
                await self.send(protocol.icon(msg.args[0], pixels))

    async def _fader(self, n: int, value: int) -> None:
        if not 1 <= n <= N:
            return
        slot = self.slots[n - 1]
        if slot.key is None:
            return
        value = max(0, min(100, value))
        slot.volume = value
        slot.hand_until = time.monotonic() + HAND_HOLD
        key = slot.key
        try:
            await self.audio.call(lambda b: b.set_volume(key, value / 100))
        except Exception as e:
            log.warning("set volume failed: %s", e)

    async def turn_page(self, steps: int) -> None:
        if not steps:
            return
        new = max(0, min(self.pages - 1, self.page + steps))
        if new != self.page:
            self.page = new
            await self._sync()

    async def toggle_mute(self, key: str | None) -> None:
        s = self.sessions.get(key) if key else None
        if s is None:
            return
        muted = not s.muted
        s.muted = muted
        try:
            await self.audio.call(lambda b: b.set_mute(key, muted))
        except Exception as e:
            log.warning("mute failed: %s", e)
        await self._sync()

    async def _button(self, n: int) -> None:
        if 1 <= n <= N:
            await self.toggle_mute(self.slots[n - 1].key)
            return
        action = self.config.buttons.get(str(n), "")
        if action == "mute_master":
            await self.toggle_mute(MASTER)
        elif action == "page_next":
            await self.turn_page(1)
        elif action == "page_previous":
            await self.turn_page(-1)
        elif action:
            await asyncio.get_running_loop().run_in_executor(None, media.press, action)
