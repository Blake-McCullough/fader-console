"""Updates the PC app from this repository's GitHub releases.

Windows: downloads the installer and runs it silently; it closes the app, replaces it and starts it again.
Linux: downloads the new binary, checks it runs, and swaps it in place (asking for the admin password
through polkit if it lives in a system folder), then restarts.
Running from source (git checkout or a distro package) it only says that an update is out.
"""
from __future__ import annotations

import hashlib
import json
import logging
import os
import platform
import re
import shutil
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

from . import __version__

log = logging.getLogger(__name__)

API_URL = os.environ.get("FADER_CONSOLE_UPDATE_API",
                         "https://api.github.com/repos/Blake-McCullough/fader-console/releases/latest")
WINDOWS_ASSET = "FaderConsole-Setup-x64.exe"
LINUX_ASSET = "fader-console-x86_64"
CHECK_EVERY = 6 * 3600
FIRST_CHECK_AFTER = 10


class UpdateError(Exception):
    pass


def parse_version(v: str) -> tuple[int, int, int] | None:
    m = re.match(r"\s*[vV]?(\d+)\.(\d+)\.(\d+)", v or "")
    return (int(m[1]), int(m[2]), int(m[3])) if m else None


def is_newer(candidate: str, current: str) -> bool:
    a, b = parse_version(candidate), parse_version(current)
    return a is not None and (b is None or a > b)


def asset_name() -> str | None:
    if sys.platform.startswith("win"):
        return WINDOWS_ASSET
    if sys.platform.startswith("linux") and platform.machine() in ("x86_64", "AMD64"):
        return LINUX_ASSET
    return None


def can_install() -> bool:
    """Only the release builds replace themselves; source installs update with git pull / the package manager."""
    return bool(getattr(sys, "frozen", False)) and asset_name() is not None


@dataclass
class UpdateInfo:
    version: str = ""
    page_url: str = ""
    download_url: str = ""
    sha256: str = ""
    newer: bool = False


def parse_release(data: dict, current: str = __version__) -> UpdateInfo:
    info = UpdateInfo(version=str(data.get("tag_name", "")).lstrip("vV"), page_url=data.get("html_url", ""))
    want = asset_name()
    for a in data.get("assets") or []:
        if a.get("name") == want:
            info.download_url = a.get("browser_download_url", "")
            digest = a.get("digest") or ""
            if digest.startswith("sha256:"):
                info.sha256 = digest[7:].lower()
    info.newer = is_newer(info.version, current)
    return info


def check(current: str = __version__, timeout: float = 15) -> UpdateInfo | None:
    """Latest release, or None if the repository has none yet."""
    req = urllib.request.Request(API_URL, headers={"User-Agent": f"fader-console/{current}",
                                                   "Accept": "application/vnd.github+json"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return parse_release(json.load(r), current)
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        raise UpdateError(f"Could not check for updates: GitHub said {e.code}") from e
    except (urllib.error.URLError, OSError, ValueError) as e:
        raise UpdateError(f"Could not check for updates: {e}") from e


def _cache_dir() -> Path:
    if sys.platform.startswith("win"):
        base = Path(os.environ.get("LOCALAPPDATA") or Path.home() / "AppData" / "Local") / "FaderConsole"
    else:
        base = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "fader-console"
    return base / "update"


def download(info: UpdateInfo, progress: Callable[[float], None] | None = None) -> Path:
    if not info.newer or not info.download_url:
        raise UpdateError("This release has no build for this system.")
    folder = _cache_dir()
    folder.mkdir(parents=True, exist_ok=True)
    name = f"FaderConsole-Setup-{info.version}.exe" if sys.platform.startswith("win") else f"fader-console-{info.version}"
    path = folder / name
    req = urllib.request.Request(info.download_url, headers={"User-Agent": f"fader-console/{__version__}"})
    h = hashlib.sha256()
    try:
        with urllib.request.urlopen(req, timeout=60) as r, open(path, "wb") as f:
            total = int(r.headers.get("Content-Length") or 0)
            got = 0
            while chunk := r.read(256 * 1024):
                f.write(chunk)
                h.update(chunk)
                got += len(chunk)
                if progress and total:
                    progress(got / total)
    except (urllib.error.URLError, OSError) as e:
        path.unlink(missing_ok=True)
        raise UpdateError(f"Download failed: {e}") from e
    if info.sha256 and h.hexdigest() != info.sha256:
        path.unlink(missing_ok=True)
        raise UpdateError("The download didn't match the published checksum. Nothing was installed.")
    return path


def _clean_env() -> dict:
    env = dict(os.environ)
    env["PYINSTALLER_RESET_ENVIRONMENT"] = "1"    # start the other build as its own program
    return env


def install(path: Path, info: UpdateInfo) -> str:
    """Returns "quit" (the installer takes over) or "restart" (start the new binary)."""
    if sys.platform.startswith("win"):
        flags = 0x00000008 | 0x00000200            # DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        try:
            subprocess.Popen([str(path), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"],
                             creationflags=flags, close_fds=True, env=_clean_env())
        except OSError as e:
            raise UpdateError(f"The installer couldn't be started: {e}") from e
        return "quit"

    os.chmod(path, 0o755)
    # make sure the new build runs on this system before replacing anything
    try:
        out = subprocess.run([str(path), "--version"], capture_output=True, text=True, timeout=60, env=_clean_env())
    except (OSError, subprocess.TimeoutExpired) as e:
        path.unlink(missing_ok=True)
        raise UpdateError(f"The downloaded build couldn't be started: {e}") from e
    if out.returncode != 0 or info.version not in out.stdout:
        path.unlink(missing_ok=True)
        raise UpdateError("The downloaded build doesn't run on this system.")

    target = Path(sys.executable).resolve()
    if os.access(target.parent, os.W_OK):
        staged = target.with_name(target.name + ".new")
        try:
            shutil.copy2(path, staged)
            os.chmod(staged, 0o755)
            os.replace(staged, target)
        except OSError as e:
            staged.unlink(missing_ok=True)
            raise UpdateError(f"Couldn't replace {target}: {e}") from e
    else:
        try:
            r = subprocess.run(["pkexec", "install", "-m", "755", str(path), str(target)])
        except OSError as e:
            raise UpdateError("pkexec isn't available, so the update can't be installed to a system folder.") from e
        if r.returncode in (126, 127):
            raise UpdateError("Update cancelled: admin permission wasn't given.")
        if r.returncode != 0:
            raise UpdateError("Installing the update failed.")
    path.unlink(missing_ok=True)
    return "restart"


def restart() -> None:
    """Start the (new) program again. Call after this one has let go of the console."""
    args = [sys.executable] if getattr(sys, "frozen", False) else [sys.executable, "-m", "fader_console"]
    extra = [a for a in sys.argv[1:] if a != "--background"] + ["--background"]
    env = _clean_env()
    env["FADER_CONSOLE_RESTARTED"] = "1"           # the new copy waits for this one to let go
    subprocess.Popen(args + extra, env=env, start_new_session=True, close_fds=True)


class Updater:
    """Background checks plus the state the tray menu shows."""

    def __init__(self, enabled: Callable[[], bool] = lambda: True) -> None:
        self.enabled = enabled
        self.info: UpdateInfo | None = None
        self.state = ""                  # shown in the tray while busy, or the last error
        self.busy = False
        self.listeners: list[Callable[[], None]] = []
        self._announced = ""
        self._lock = threading.Lock()

    def _changed(self) -> None:
        for cb in list(self.listeners):
            try:
                cb()
            except Exception:
                pass

    @property
    def available(self) -> bool:
        return bool(self.info and self.info.newer)

    def start(self) -> None:
        def loop():
            time.sleep(FIRST_CHECK_AFTER)
            while True:
                if self.enabled():
                    self.check_now()
                time.sleep(CHECK_EVERY)
        threading.Thread(target=loop, name="update-check", daemon=True).start()

    def check_now(self) -> UpdateInfo | None:
        with self._lock:
            if self.busy:
                return self.info
            self.busy = True
        try:
            self.info = check()
            self.state = ""
            if self.available and self._announced != self.info.version:
                self._announced = self.info.version
                log.info("update available: %s (%s)", self.info.version, self.info.page_url)
        except UpdateError as e:
            self.state = str(e)
            log.info("%s", e)
        finally:
            self.busy = False
            self._changed()
        return self.info

    def install_async(self, done: Callable[[str], None]) -> None:
        """Download and install in the background; `done("quit" | "restart")` on success."""
        info = self.info
        if not info or not info.newer:
            return
        with self._lock:
            if self.busy:
                return
            self.busy = True

        def work():
            try:
                def prog(f):
                    self.state = f"Downloading update… {int(f * 100)}%"
                    self._changed()
                self.state = "Downloading update…"
                self._changed()
                path = download(info, prog)
                self.state = "Installing update…"
                self._changed()
                action = install(path, info)
                self.state = ""
                self.busy = False
                self._changed()
                done(action)
            except UpdateError as e:
                self.state = str(e)
                log.warning("%s", e)
            except Exception as e:
                self.state = f"Update failed: {e}"
                log.exception("update failed")
            finally:
                self.busy = False
                self._changed()
        threading.Thread(target=work, name="update-install", daemon=True).start()
