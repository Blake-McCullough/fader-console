"""Find each app's icon, shrink it to 64x64 and convert it to RGB565 for the console."""
from __future__ import annotations

import colorsys
import configparser
import glob
import hashlib
import logging
import os
import shlex
import struct
import sys
from dataclasses import dataclass
from pathlib import Path

from PIL import Image

log = logging.getLogger(__name__)

SIZE = 64

# accent colours for apps without an icon (and the master channel)
PALETTE = [0x3DA5FF, 0xFF8A3D, 0x4CD964, 0xC86BFF, 0xFFD23D, 0xFF5A7A, 0x3DE0D0, 0xA0A8FF]


def icon_id(key: str) -> str:
    """Short id the console stores the icon under. Same app -> same id, so it's sent once."""
    return hashlib.sha1(key.encode("utf-8")).hexdigest()[:8]


def to_rgb565(img: Image.Image, size: int = SIZE) -> bytes:
    """Fit `img` into size x size on black (the console's background), RGB565 little-endian."""
    img = img.convert("RGBA")
    img.thumbnail((size, size), Image.LANCZOS)
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 255))
    canvas.alpha_composite(img, ((size - img.width) // 2, (size - img.height) // 2))
    rgb = canvas.convert("RGB").tobytes()
    out = bytearray(size * size * 2)
    for i in range(size * size):
        r, g, b = rgb[3 * i], rgb[3 * i + 1], rgb[3 * i + 2]
        struct.pack_into("<H", out, 2 * i, ((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3))
    return bytes(out)


def accent_color(img: Image.Image) -> int | None:
    """The icon's main colourful hue, bright enough to read on black. None if it's grey."""
    px = img.convert("RGBA").resize((24, 24)).tobytes()
    rs = gs = bs = n = 0
    for i in range(0, len(px), 4):
        r, g, b, a = px[i], px[i + 1], px[i + 2], px[i + 3]
        if a < 128:
            continue
        h, s, v = colorsys.rgb_to_hsv(r / 255, g / 255, b / 255)
        if s < 0.35 or v < 0.25:
            continue
        w = s * v
        rs, gs, bs, n = rs + r * w, gs + g * w, bs + b * w, n + w
    if n < 3:
        return None
    h, s, v = colorsys.rgb_to_hsv(rs / n / 255, gs / n / 255, bs / n / 255)
    r, g, b = colorsys.hsv_to_rgb(h, max(s, 0.55), max(v, 0.85))
    return (int(r * 255) << 16) | (int(g * 255) << 8) | int(b * 255)


def fallback_color(key: str) -> int:
    return PALETTE[int(icon_id(key), 16) % len(PALETTE)]


# ---------------------------------------------------------------- Windows

def _windows_exe_icon(path: str, size: int = SIZE) -> Image.Image | None:
    import ctypes
    from ctypes import wintypes

    user32 = ctypes.WinDLL("user32", use_last_error=True)
    gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)

    class BITMAPINFOHEADER(ctypes.Structure):
        _fields_ = [("biSize", wintypes.DWORD), ("biWidth", wintypes.LONG), ("biHeight", wintypes.LONG),
                    ("biPlanes", wintypes.WORD), ("biBitCount", wintypes.WORD),
                    ("biCompression", wintypes.DWORD), ("biSizeImage", wintypes.DWORD),
                    ("biXPelsPerMeter", wintypes.LONG), ("biYPelsPerMeter", wintypes.LONG),
                    ("biClrUsed", wintypes.DWORD), ("biClrImportant", wintypes.DWORD)]

    HANDLE = ctypes.c_void_p
    user32.PrivateExtractIconsW.argtypes = [wintypes.LPCWSTR, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                            ctypes.POINTER(HANDLE), ctypes.POINTER(wintypes.UINT),
                                            wintypes.UINT, wintypes.UINT]
    user32.PrivateExtractIconsW.restype = wintypes.UINT
    user32.GetDC.argtypes = [HANDLE]
    user32.GetDC.restype = HANDLE
    user32.ReleaseDC.argtypes = [HANDLE, HANDLE]
    user32.DrawIconEx.argtypes = [HANDLE, ctypes.c_int, ctypes.c_int, HANDLE, ctypes.c_int, ctypes.c_int,
                                  wintypes.UINT, HANDLE, wintypes.UINT]
    user32.DestroyIcon.argtypes = [HANDLE]
    gdi32.CreateCompatibleDC.argtypes = [HANDLE]
    gdi32.CreateCompatibleDC.restype = HANDLE
    gdi32.CreateDIBSection.argtypes = [HANDLE, ctypes.c_void_p, wintypes.UINT, ctypes.POINTER(ctypes.c_void_p),
                                       HANDLE, wintypes.DWORD]
    gdi32.CreateDIBSection.restype = HANDLE
    gdi32.SelectObject.argtypes = [HANDLE, HANDLE]
    gdi32.SelectObject.restype = HANDLE
    gdi32.DeleteObject.argtypes = [HANDLE]
    gdi32.DeleteDC.argtypes = [HANDLE]

    hicon = HANDLE()
    got = wintypes.UINT()
    if user32.PrivateExtractIconsW(path, 0, size, size, ctypes.byref(hicon), ctypes.byref(got), 1, 0) < 1 \
            or not hicon.value:
        return None
    screen = user32.GetDC(None)
    hdc = gdi32.CreateCompatibleDC(screen)
    try:
        bmi = BITMAPINFOHEADER()
        bmi.biSize = ctypes.sizeof(BITMAPINFOHEADER)
        bmi.biWidth, bmi.biHeight = size, -size          # top-down
        bmi.biPlanes, bmi.biBitCount = 1, 32
        bits = ctypes.c_void_p()
        hbmp = gdi32.CreateDIBSection(hdc, ctypes.byref(bmi), 0, ctypes.byref(bits), None, 0)
        if not hbmp:
            return None
        old = gdi32.SelectObject(hdc, hbmp)
        user32.DrawIconEx(hdc, 0, 0, hicon, size, size, 0, None, 3)    # DI_NORMAL, onto black
        data = ctypes.string_at(bits, size * size * 4)
        gdi32.SelectObject(hdc, old)
        gdi32.DeleteObject(hbmp)
    finally:
        gdi32.DeleteDC(hdc)
        user32.ReleaseDC(None, screen)
        user32.DestroyIcon(hicon)
    img = Image.frombuffer("RGB", (size, size), data, "raw", "BGRX", 0, 1)
    return img if img.getbbox() else None


# ---------------------------------------------------------------- Linux

_HOME = Path.home()
_ICON_BASES = [_HOME / ".local/share/icons", _HOME / ".icons", Path("/usr/share/icons"),
               Path("/usr/local/share/icons"), Path("/var/lib/flatpak/exports/share/icons"),
               _HOME / ".local/share/flatpak/exports/share/icons"]
_PIXMAPS = [Path("/usr/share/pixmaps"), Path("/var/lib/snapd/desktop/icons")]
_APP_DIRS = [_HOME / ".local/share/applications", Path("/usr/share/applications"),
             Path("/usr/local/share/applications"), Path("/var/lib/flatpak/exports/share/applications"),
             _HOME / ".local/share/flatpak/exports/share/applications",
             Path("/var/lib/snapd/desktop/applications")]
_desktop_index: dict[str, str] | None = None


def _index_desktop_files() -> dict[str, str]:
    """Map program names / desktop ids to the Icon= of their .desktop file."""
    index: dict[str, str] = {}
    for d in _APP_DIRS:
        for f in sorted(d.glob("*.desktop")) if d.is_dir() else []:
            cp = configparser.RawConfigParser(strict=False, interpolation=None)
            try:
                cp.read(f, encoding="utf-8")
                entry = cp["Desktop Entry"]
            except Exception:
                continue
            icon = entry.get("Icon")
            if not icon:
                continue
            names = {f.stem.lower(), f.stem.split(".")[-1].lower()}
            if entry.get("StartupWMClass"):
                names.add(entry["StartupWMClass"].lower())
            try:
                exe = shlex.split(entry.get("Exec", ""))[0]
                names.add(os.path.basename(exe).lower())
            except (ValueError, IndexError):
                pass
            for n in names:
                index.setdefault(n, icon)
    return index


def _find_icon_file(name: str) -> str | None:
    if os.path.isabs(name):
        return name if os.path.exists(name) else None
    for size in (64, 128, 96, 48, 256, 512, 32):
        for base in _ICON_BASES:
            hits = glob.glob(str(base / "*" / f"{size}x{size}" / "apps" / f"{name}.png"))
            if hits:
                # prefer hicolor (the app's own icon) over themed ones
                hits.sort(key=lambda p: "/hicolor/" not in p)
                return hits[0]
    for base in _PIXMAPS:
        for ext in (".png", ".xpm", ".svg"):
            p = base / f"{name}{ext}"
            if p.exists():
                return str(p)
    for base in _ICON_BASES:
        hits = glob.glob(str(base / "*" / "scalable" / "apps" / f"{name}.svg"))
        if hits:
            return hits[0]
    return None


def _open_image(path: str) -> Image.Image | None:
    try:
        if path.endswith(".svg"):
            try:
                import cairosvg  # optional
            except ImportError:
                return None
            import io
            return Image.open(io.BytesIO(cairosvg.svg2png(url=path, output_width=SIZE, output_height=SIZE)))
        img = Image.open(path)
        img.load()
        return img
    except Exception as e:
        log.debug("can't open icon %s: %s", path, e)
        return None


def _linux_icon(source: str) -> Image.Image | None:
    global _desktop_index
    candidates = [source, source.lower()]
    if _desktop_index is None:
        _desktop_index = _index_desktop_files()
    mapped = _desktop_index.get(source.lower())
    if mapped:
        candidates.insert(0, mapped)
    for name in candidates:
        path = _find_icon_file(name)
        if path:
            img = _open_image(path)
            if img is not None:
                return img
    return None


# ---------------------------------------------------------------- store

@dataclass
class IconInfo:
    id: str
    pixels: bytes       # 64x64 RGB565 little-endian
    color: int | None   # accent taken from the icon
    image: Image.Image | None = None    # up to 64x64 RGBA, for the settings window


class IconStore:
    """Looks up icons once per app and remembers them for NEEDICON requests."""

    def __init__(self) -> None:
        self._by_key: dict[str, IconInfo | None] = {}
        self._by_id: dict[str, IconInfo] = {}

    def known(self, key: str) -> bool:
        return key in self._by_key

    def get(self, key: str) -> IconInfo | None:
        return self._by_key.get(key)

    def pixels(self, icon_id_: str) -> bytes | None:
        info = self._by_id.get(icon_id_)
        return info.pixels if info else None

    def add_image(self, key: str, img: Image.Image | None) -> IconInfo | None:
        info = None
        if img is not None:
            try:
                thumb = img.convert("RGBA")
                thumb.thumbnail((SIZE, SIZE), Image.LANCZOS)
                info = IconInfo(icon_id(key), to_rgb565(img), accent_color(img), thumb)
                self._by_id[info.id] = info
            except Exception as e:
                log.debug("icon for %s failed: %s", key, e)
        self._by_key[key] = info
        return info

    def load(self, key: str, source: str | None) -> IconInfo | None:
        """Find the icon for an app (slow-ish: call from a worker thread)."""
        img = None
        if source:
            try:
                if sys.platform.startswith("win"):
                    img = _windows_exe_icon(source)
                else:
                    img = _linux_icon(source)
            except Exception as e:
                log.debug("no icon for %s (%s): %s", key, source, e)
        return self.add_image(key, img)
