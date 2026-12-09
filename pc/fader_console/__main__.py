"""python -m fader_console"""
from __future__ import annotations

import argparse
import asyncio
import logging
import logging.handlers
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


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="fader-console", description="Fader Console PC app")
    ap.add_argument("--version", action="version", version=__version__)
    ap.add_argument("--no-tray", action="store_true", help="run in the terminal, without a tray icon")
    link = ap.add_mutually_exclusive_group()
    link.add_argument("--usb", nargs="?", const="", metavar="PORT", help="use USB only (optionally this port)")
    link.add_argument("--ble", nargs="?", const="", metavar="ADDRESS", help="use Bluetooth only")
    ap.add_argument("--list", action="store_true", help="look for consoles and exit")
    ap.add_argument("--apps", action="store_true", help="list audio apps and their keys (for the settings file)")
    ap.add_argument("-v", "--verbose", action="store_true", help="log every message")
    args = ap.parse_args(argv)

    setup_logging(args.verbose)
    if args.list:
        list_devices()
        return 0
    if args.apps:
        list_apps()
        return 0

    cfg = Config.load()
    if args.usb is not None:
        cfg.transport = "usb"
        cfg.serial_port = args.usb or cfg.serial_port
    elif args.ble is not None:
        cfg.transport = "ble"
        cfg.ble_address = args.ble or cfg.ble_address

    from .app import App
    app = App(cfg)
    logging.getLogger(__name__).info("Fader Console app %s, settings in %s", __version__, cfg.path)

    if not args.no_tray:
        from .tray import run_tray
        thread = app.run_in_thread()
        if run_tray(app):
            thread.join(timeout=3)
            return 0
        try:
            thread.join()
        except KeyboardInterrupt:
            app.stop()
            thread.join(timeout=3)
        return 0
    try:
        asyncio.run(app.run())
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
