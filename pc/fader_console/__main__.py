"""python -m fader_console"""
from __future__ import annotations

import argparse
import asyncio
import logging
import logging.handlers
import os
import sys

from . import __version__
from .config import Config, config_dir


def setup_logging(verbose: bool) -> None:
    root = logging.getLogger()
    root.setLevel(logging.DEBUG if verbose else logging.INFO)
    fmt = logging.Formatter("%(asctime)s %(levelname)s %(name)s: %(message)s", "%H:%M:%S")
    try:
        config_dir().mkdir(parents=True, exist_ok=True)
        fh = logging.handlers.RotatingFileHandler(config_dir() / "fader-console.log",
                                                  maxBytes=512_000, backupCount=1, encoding="utf-8")
        fh.setFormatter(fmt)
        root.addHandler(fh)
    except OSError:
        pass
    if sys.stderr is not None:            # pythonw / windowed builds have no stderr
        sh = logging.StreamHandler()
        sh.setFormatter(fmt)
        root.addHandler(sh)
    for noisy in ("bleak", "comtypes", "PIL"):
        logging.getLogger(noisy).setLevel(logging.WARNING)


def list_devices() -> None:
    from .transport import candidate_ports, find_ble_console, probe_port
    ports = candidate_ports()
    print("USB:")
    if not ports:
        print("  no candidate serial ports")
    for p in ports:
        print(f"  {p}: {'console' if probe_port(p) else 'no answer'}")
    print("Bluetooth (scanning 6 s):")
    try:
        dev = asyncio.run(find_ble_console())
        print(f"  {dev.address} {dev.name}" if dev else "  none found")
    except Exception as e:
        print(f"  unavailable: {e}")


def list_apps() -> None:
    from .audio import get_backend
    backend = get_backend()
    print(f"{'key':28} {'name':24} volume")
    for s in backend.sessions():
        print(f"{s.key:28} {s.name:24} {round(s.volume * 100):3d}%{'  muted' if s.muted else ''}")
    backend.close()


def diagnose(path: str | None) -> None:
    """Report what this build can do; the release builds run it as a smoke test."""
    import importlib
    import platform

    lines = [f"fader-console {__version__}",
             f"python {platform.python_version()} on {platform.platform()}, "
             f"{'release build' if getattr(sys, 'frozen', False) else 'from source'}",
             f"settings {config_dir() / 'config.json'}"]
    mods = ["PIL", "serial", "serial.tools.list_ports", "bleak", "PySide6.QtWidgets"]
    mods += ["comtypes", "pycaw.pycaw", "psutil"] if sys.platform.startswith("win") else ["pulsectl"]
    for name in mods:
        try:
            importlib.import_module(name)
            lines.append(f"module {name}: ok")
        except Exception as e:
            lines.append(f"module {name}: FAILED {type(e).__name__}: {e}")
    try:
        from .audio import get_backend
        backend = get_backend()
        sessions = backend.sessions()
        backend.close()
        lines.append(f"audio: {len(sessions)} channels: " + ", ".join(s.key for s in sessions))
    except Exception as e:
        lines.append(f"audio: unavailable ({type(e).__name__}: {e})")
    try:
        from serial.tools import list_ports
        ports = [f"{p.device} [{p.vid or 0:04X}:{p.pid or 0:04X}] {p.description}" for p in list_ports.comports()]
        lines.append("serial ports: " + ("; ".join(ports) or "none"))
    except Exception as e:
        lines.append(f"serial ports: FAILED {e}")
    text = "\n".join(lines) + "\n"
    if sys.stdout is not None:
        sys.stdout.write(text)
    if path:
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="fader-console", description="Fader Console PC app")
    ap.add_argument("--version", action="version", version=__version__)
    ap.add_argument("--background", action="store_true", help="start in the tray without opening the window")
    ap.add_argument("--no-tray", "--headless", dest="headless", action="store_true",
                    help="no window or tray icon: run in the terminal")
    link = ap.add_mutually_exclusive_group()
    link.add_argument("--usb", nargs="?", const="", metavar="PORT", help="use USB only (optionally this port)")
    link.add_argument("--ble", nargs="?", const="", metavar="ADDRESS", help="use Bluetooth only")
    ap.add_argument("--list", action="store_true", help="look for consoles and exit")
    ap.add_argument("--apps", action="store_true", help="list audio apps and their keys")
    ap.add_argument("--diagnose", nargs="?", const="", metavar="FILE", help="check this install and exit")
    ap.add_argument("--quit", action="store_true", help="close the running copy of the app")
    ap.add_argument("-v", "--verbose", action="store_true", help="log every message")
    args = ap.parse_args(argv)

    if args.quit:
        from .instance import send_quit
        return 0 if send_quit() else 1
    if args.diagnose is not None:
        diagnose(args.diagnose or None)
        return 0

    setup_logging(args.verbose)
    if args.list:
        list_devices()
        return 0
    if args.apps:
        list_apps()
        return 0

    from .instance import Instance, send_show
    lock = Instance()
    if not lock.acquire(wait=10 if os.environ.pop("FADER_CONSOLE_RESTARTED", "") else 0):
        # already running: open its window instead (unless this was the log-in start)
        if not args.background and not args.headless:
            send_show()
        logging.getLogger(__name__).info("Fader Console is already running")
        return 0

    cfg = Config.load()
    if args.usb is not None:
        cfg.transport = "usb"
        cfg.serial_port = args.usb or cfg.serial_port
    elif args.ble is not None:
        cfg.transport = "ble"
        cfg.ble_address = args.ble or cfg.ble_address

    from .app import App
    from .updater import Updater, restart
    app = App(cfg)
    log = logging.getLogger(__name__)
    log.info("Fader Console app %s, settings in %s", __version__, cfg.path)
    lock.serve(on_quit=app.request_quit)
    updates = Updater(enabled=lambda: cfg.check_updates)
    updates.start()

    thread = app.run_in_thread()
    try:
        ran_gui = False
        if not args.headless:
            try:
                from .ui.gui import run_gui
            except Exception as e:          # no Qt / no display: keep working without a window
                log.warning("no window or tray available (%s), running in the background only", e)
            else:
                run_gui(app, updates, lock, background=args.background)
                ran_gui = True
        if not ran_gui:
            while thread.is_alive():
                thread.join(0.5)
    except KeyboardInterrupt:
        pass
    app.request_quit()
    thread.join(timeout=5)
    lock.release()
    if app.restart_after_quit:
        log.info("starting the updated version")
        restart()
    return 0


if __name__ == "__main__":
    sys.exit(main())
