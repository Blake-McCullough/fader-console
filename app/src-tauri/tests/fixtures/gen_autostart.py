"""Writes autostart_entries.json: what the Python app's autostart.py puts in the Linux
autostart file and the Windows Run value for a frozen (release) build at a few install paths.

Run from the repository root: python3 app/src-tauri/tests/fixtures/gen_autostart.py
"""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[3] / "pc"))

PATHS = [
    "/home/sam/Applications/fader-console-x86_64",
    "/home/sam/My Apps/fader-console-x86_64",
    "/opt/it's here/fader console",
    "/usr/bin/fader-console",
    "/home/sam/apps/fader-console@2+x,y=z%:.AppImage",
    "C:\\Users\\Sam\\AppData\\Local\\Programs\\Fader Console\\FaderConsole.exe",
    "C:\\Programs\\FaderConsole\\FaderConsole.exe",
    "C:\\Users\\Sam O\"Neil\\Fader Console\\FaderConsole.exe",
]


def main() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        os.environ["XDG_CONFIG_HOME"] = tmp
        from fader_console import autostart
        assert str(autostart._DESKTOP).startswith(tmp)
        sys.frozen = True
        out = []
        real = sys.platform
        for exe in PATHS:
            sys.executable = exe
            sys.platform = "linux"
            autostart.set_enabled(True)
            desktop = autostart._DESKTOP.read_text(encoding="utf-8")
            assert autostart.enabled()
            autostart.set_enabled(False)
            assert not autostart.enabled()
            out.append({"exe": exe, "desktop": desktop,
                        "windows_run": subprocess.list2cmdline(autostart.command())})
        sys.platform = real
    (HERE / "autostart_entries.json").write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
