"""PC companion app for the Fader Console: per-app volume on motorised faders."""
from pathlib import Path


def _version() -> str:
    try:
        from ._build_version import VERSION   # written by the release build
        return VERSION
    except ImportError:
        pass
    root = Path(__file__).resolve().parents[2]
    if (root / "pc" / "fader_console").is_dir():    # running from a checkout: the repo's VERSION file
        try:
            return (root / "VERSION").read_text(encoding="utf-8").strip() + "-dev"
        except OSError:
            pass
    try:
        from importlib.metadata import version      # installed as a package
        return version("fader-console")
    except Exception:
        return "0.0.0-dev"


__version__ = _version()
