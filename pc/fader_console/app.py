"""Finds the console, keeps the link alive and feeds the controller."""
from __future__ import annotations

import asyncio
import logging
import threading
import time
from typing import Callable

from . import __version__, protocol
from .audio import get_backend
from .config import Config
from .controller import AudioRunner, Controller
from .transport import (BleTransport, SerialTransport, Transport, find_ble_console,
                        find_serial_console)

log = logging.getLogger(__name__)

PING_EVERY = 2.0
SILENT_LIMIT = 6.0
RETRY_EVERY = 3.0
USB_CHECK_WHILE_BLE = 15.0


class App:
    def __init__(self, config: Config, audio_factory=get_backend) -> None:
        self.config = config
        self.audio = AudioRunner(audio_factory)
        self.controller = Controller(self.audio, config, on_status=self._status_changed)
        self.transport: Transport | None = None
        self.status = "Looking for the console…"
        self.status_listeners: list[Callable[[str], None]] = []
        self._loop: asyncio.AbstractEventLoop | None = None
        self._stop: asyncio.Event | None = None
        self._kick: asyncio.Event | None = None
        self._last_rx = 0.0
        self.quit_listeners: list[Callable[[], None]] = []
        self.restart_after_quit = False

    # ------------------------------------------------------------ status

    def _set_status(self, text: str) -> None:
        if text != self.status:
            self.status = text
            log.info(text)
            for cb in list(self.status_listeners):
                try:
                    cb(text)
                except Exception:
                    pass

    def _status_changed(self) -> None:
        if self.transport is None:
            return
        c = self.controller
        if c.restarting:
            self._set_status("The console is restarting…")
            return
        mode = "" if c.mode == "pc" else " · console is in smart home mode"
        ver = f" · firmware {c.console_version}" if c.console_version else ""
        self._set_status(f"Connected over {self.transport.description}{ver}{mode}")

    # ------------------------------------------------------------ control from other threads

    def reconnect(self) -> None:
        """Drop the link and search again (e.g. after changing settings)."""
        if self._loop and self._kick:
            self._loop.call_soon_threadsafe(self._kick.set)

    def stop(self) -> None:
        if self._loop and self._stop:
            self._loop.call_soon_threadsafe(self._stop.set)

    def request_quit(self, restart: bool = False) -> None:
        """Quit the whole app (tray included), from any thread."""
        self.restart_after_quit = self.restart_after_quit or restart
        self.stop()
        for cb in list(self.quit_listeners):
            try:
                cb()
            except Exception:
                pass

    def call(self, coro_fn) -> None:
        """Run `await coro_fn()` on the engine thread (from the settings window)."""
        if self._loop and not self._loop.is_closed():
            self._loop.call_soon_threadsafe(lambda: asyncio.ensure_future(coro_fn()))

    @property
    def transport_kind(self) -> str | None:
        """"usb", "ble" or None when not connected."""
        t = self.transport
        return t.kind if t is not None else None

    def request_icon(self, key: str) -> None:
        if self._loop and not self._loop.is_closed():
            self._loop.call_soon_threadsafe(self.controller.want_icon, key)

    def run_in_thread(self) -> threading.Thread:
        t = threading.Thread(target=lambda: asyncio.run(self.run()), name="fader-console", daemon=True)
        t.start()
        return t

    # ------------------------------------------------------------ main loop

    async def run(self) -> None:
        self._loop = asyncio.get_running_loop()
        self._stop = asyncio.Event()
        self._kick = asyncio.Event()
        poller = asyncio.ensure_future(self._poller())    # runs connected or not, for the settings window
        try:
            while not self._stop.is_set():
                self._kick.clear()
                transport = await self._connect()
                if transport is None:
                    await self._wait(RETRY_EVERY)
                    continue
                await self._session(transport)
                if not self._stop.is_set():
                    self._set_status("Console disconnected, looking again…")
                    await self._wait(1.0)
        finally:
            poller.cancel()
            await asyncio.gather(poller, return_exceptions=True)
            self.audio.close()

    async def _wait(self, seconds: float) -> None:
        stop = asyncio.ensure_future(self._stop.wait())
        kick = asyncio.ensure_future(self._kick.wait())
        try:
            await asyncio.wait({stop, kick}, timeout=seconds, return_when=asyncio.FIRST_COMPLETED)
        finally:
            stop.cancel()
            kick.cancel()

    async def _connect(self) -> Transport | None:
        cfg = self.config
        loop = asyncio.get_running_loop()
        if cfg.transport in ("auto", "usb"):
            port = await loop.run_in_executor(None, find_serial_console, cfg.serial_port)
            if port:
                t = SerialTransport(port)
                try:
                    await t.open()
                    return t
                except Exception as e:
                    log.warning("can't open %s: %s", port, e)
                    await t.close()
        if cfg.transport == "ble" or (cfg.transport == "auto" and cfg.use_bluetooth):
            try:
                dev = await find_ble_console(cfg.ble_address)
            except Exception as e:
                self._set_status(f"Bluetooth unavailable: {e}")
                return None
            if dev is not None:
                t = BleTransport(dev)
                try:
                    await t.open()
                    if cfg.ble_address != dev.address:
                        cfg.ble_address = dev.address
                        cfg.save()
                    return t
                except Exception as e:
                    log.warning("Bluetooth connect failed: %s", e)
                    self._set_status("Found the console over Bluetooth but couldn't connect "
                                     "(is it paired to another PC? Use 'Pair new PC' on the console)")
                    await t.close()
                    return None
        where = {"usb": "USB", "ble": "Bluetooth"}.get(cfg.transport, "USB or Bluetooth")
        self._set_status(f"No console found over {where}")
        return None

    async def _session(self, t: Transport) -> None:
        self.transport = t
        self.controller.attach(t.send)
        self._last_rx = time.monotonic()
        self._set_status(f"Connected over {t.description}")
        tasks = [asyncio.ensure_future(c) for c in
                 (self._reader(t), self._pinger(t), self._stop.wait(), self._kick.wait())]
        if t.kind == "ble" and self.config.transport == "auto":
            tasks.append(asyncio.ensure_future(self._usb_watch()))
        try:
            await t.send(protocol.hello(__version__))
            await self.controller.sync()
            done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            for d in done:
                if not d.cancelled() and d.exception() and not isinstance(d.exception(), ConnectionError):
                    log.error("link task failed", exc_info=d.exception())
        except ConnectionError as e:
            log.info("%s", e)
        finally:
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)
            self.controller.detach()
            self.transport = None
            await t.close()

    async def _reader(self, t: Transport) -> None:
        while True:
            line = await t.readline()
            self._last_rx = time.monotonic()
            await self.controller.handle_line(line)

    async def _poller(self) -> None:
        while True:
            try:
                await self.controller.refresh()
            except Exception:
                log.exception("refresh failed")
            await asyncio.sleep(max(0.05, float(self.config.poll_interval)))

    async def _pinger(self, t: Transport) -> None:
        while True:
            await asyncio.sleep(PING_EVERY)
            if time.monotonic() - self._last_rx > SILENT_LIMIT:
                raise ConnectionError("console stopped answering")
            await t.send(protocol.ping())

    async def _usb_watch(self) -> None:
        """On Bluetooth, switch to USB as soon as the console is plugged in."""
        loop = asyncio.get_running_loop()
        while True:
            await asyncio.sleep(USB_CHECK_WHILE_BLE)
            from .transport import candidate_ports
            if await loop.run_in_executor(None, candidate_ports):
                port = await loop.run_in_executor(None, find_serial_console, self.config.serial_port)
                if port:
                    log.info("console found on %s, switching from Bluetooth", port)
                    return
