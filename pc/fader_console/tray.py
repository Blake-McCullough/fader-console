"""System tray icon: connection status and a few settings."""
from __future__ import annotations

import logging
import os
import subprocess
import sys

from PIL import Image, ImageDraw

from . import __version__, autostart, updater as upd
from .app import App

log = logging.getLogger(__name__)


def tray_image(connected: bool, size: int = 64) -> Image.Image:
    """The app icon: three fader caps on a dark tile (grey caps when not connected)."""
    k = size / 64
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle((2 * k, 2 * k, size - 3 * k, size - 3 * k), radius=12 * k, fill=(30, 32, 38, 255))
    accent = (61, 165, 255, 255) if connected else (120, 124, 132, 255)
    for i, y in enumerate((38, 20, 30)):
        x = (16 + i * 16) * k
        d.line((x, 12 * k, x, size - 13 * k), fill=(90, 94, 102, 255), width=max(1, round(3 * k)))
        d.rounded_rectangle((x - 7 * k, (y - 4) * k, x + 7 * k, (y + 4) * k), radius=3 * k, fill=accent)
    return img


def open_path(path) -> None:
    try:
        if sys.platform.startswith("win"):
            os.startfile(str(path))  # noqa: S606
        else:
            subprocess.Popen(["xdg-open", str(path)])
    except Exception as e:
        log.warning("can't open %s: %s", path, e)


def run_tray(app: App, updates: upd.Updater | None = None) -> bool:
    """Show the tray icon (blocks until Quit). Returns False if no tray is available."""
    try:
        import pystray
        from pystray import Menu, MenuItem as Item
    except Exception as e:
        log.warning("no system tray available (%s), running without one", e)
        return False

    cfg = app.config

    def set_transport(value):
        def act(icon, item):
            cfg.transport = value
            cfg.save()
            app.reconnect()
        return act

    def toggle(attr, reconnect=False):
        def act(icon, item):
            setattr(cfg, attr, not getattr(cfg, attr))
            cfg.save()
            if reconnect:
                app.reconnect()
        return act

    def toggle_autostart(icon, item):
        try:
            autostart.set_enabled(not autostart.enabled())
        except Exception as e:
            log.warning("autostart: %s", e)

    def forget_ble(icon, item):
        cfg.ble_address = ""
        cfg.save()
        app.reconnect()

    def quit_(icon, item):
        app.request_quit()

    def update_text(item):
        info = updates.info if updates else None
        if updates and updates.state:
            return updates.state
        if info and info.newer:
            return f"Update to {info.version}" if upd.can_install() else f"Version {info.version} is out (open the release page)"
        return ""

    def do_update(icon, item):
        info = updates.info if updates else None
        if not info or not info.newer or updates.busy:
            return
        if not upd.can_install():
            open_path(info.page_url)
            return
        updates.install_async(lambda action: app.request_quit(restart=(action == "restart")))

    def check_updates(icon, item):
        def run():
            info = updates.check_now()
            if updates.state:
                notify(updates.state)
            elif info and info.newer:
                notify(f"Version {info.version} is available.")
            else:
                notify(f"Fader Console {__version__} is up to date.")
        import threading
        threading.Thread(target=run, daemon=True).start()

    menu = Menu(
        Item(lambda item: app.status, None, enabled=False),
        Menu.SEPARATOR,
        Item("Connection", Menu(
            Item("Automatic (USB, then Bluetooth)", set_transport("auto"),
                 checked=lambda i: cfg.transport == "auto", radio=True),
            Item("USB only", set_transport("usb"), checked=lambda i: cfg.transport == "usb", radio=True),
            Item("Bluetooth only", set_transport("ble"), checked=lambda i: cfg.transport == "ble", radio=True),
            Menu.SEPARATOR,
            Item("Use Bluetooth when USB isn't plugged in", toggle("use_bluetooth", True),
                 checked=lambda i: cfg.use_bluetooth),
            Item("Forget Bluetooth console", forget_ble),
            Item("Reconnect", lambda icon, item: app.reconnect()),
        )),
        Item("Master volume on fader 1", toggle("show_master"), checked=lambda i: cfg.show_master),
        Item("Start when I log in", toggle_autostart, checked=lambda i: autostart.enabled()),
        Item("Open settings file", lambda icon, item: open_path(cfg.path)),
        Menu.SEPARATOR,
        Item(update_text, do_update, visible=lambda i: bool(update_text(i)), enabled=lambda i: updates is not None and not updates.busy),
        Item("Check for updates", check_updates, visible=lambda i: updates is not None),
        Item(f"Version {__version__}", None, enabled=False),
        Menu.SEPARATOR,
        Item("Quit", quit_),
    )

    icon = pystray.Icon("fader-console", tray_image(False), "Fader Console", menu)

    def notify(text: str) -> None:
        try:
            if getattr(icon, "HAS_NOTIFICATION", False):
                icon.notify(text, "Fader Console")
        except Exception:
            pass

    announced = set()

    def on_update_state() -> None:
        try:
            icon.update_menu()
        except Exception:
            pass
        info = updates.info if updates else None
        if info and info.newer and info.version not in announced:
            announced.add(info.version)
            notify(f"Version {info.version} is available. Update from the tray menu.")

    def on_status(text: str) -> None:
        try:
            icon.icon = tray_image(text.startswith("Connected"))
            icon.title = f"Fader Console – {text}"[:120]
            icon.update_menu()
        except Exception:
            pass

    app.status_listeners.append(on_status)
    app.quit_listeners.append(icon.stop)
    if updates:
        updates.listeners.append(on_update_state)
    try:
        icon.run(setup=lambda i: (setattr(i, "visible", True), on_status(app.status)))
    except Exception as e:
        log.warning("system tray failed (%s), running without one", e)
        return False
    return True
