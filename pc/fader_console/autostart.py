"""Start the app when the user logs in (Windows Run key / Linux XDG autostart)."""
from __future__ import annotations

import os
import shlex
import sys
from pathlib import Path

NAME = "FaderConsole"
_DESKTOP = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config") / "autostart" / "fader-console.desktop"


def command() -> list[str]:
    return _program() + ["--background"]       # at log-in: tray only, no window


def _program() -> list[str]:
    if getattr(sys, "frozen", False):          # PyInstaller build
        return [sys.executable]
    exe = sys.executable
    if sys.platform.startswith("win"):
        pyw = Path(exe).with_name("pythonw.exe")
        if pyw.exists():
            exe = str(pyw)                     # no console window
    script = Path(__file__).resolve().parent.parent / "fader_console_app.py"
    if script.exists():
        return [exe, str(script)]
    return [exe, "-m", "fader_console"]


def enabled() -> bool:
    if sys.platform.startswith("win"):
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run") as k:
                winreg.QueryValueEx(k, NAME)
                return True
        except OSError:
            return False
    return _DESKTOP.exists()


def set_enabled(on: bool) -> None:
    if sys.platform.startswith("win"):
        import subprocess
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run",
                            0, winreg.KEY_SET_VALUE) as k:
            if on:
                winreg.SetValueEx(k, NAME, 0, winreg.REG_SZ, subprocess.list2cmdline(command()))
            else:
                try:
                    winreg.DeleteValue(k, NAME)
                except FileNotFoundError:
                    pass
        return
    if on:
        _DESKTOP.parent.mkdir(parents=True, exist_ok=True)
        _DESKTOP.write_text(
            "[Desktop Entry]\nType=Application\nName=Fader Console\n"
            f"Exec={shlex.join(command())}\nX-GNOME-Autostart-enabled=true\nNoDisplay=true\n",
            encoding="utf-8")
    elif _DESKTOP.exists():
        _DESKTOP.unlink()
