"""The app's icon, drawn with Pillow (used for the window, the tray and the installers)."""
from __future__ import annotations

from PIL import Image, ImageDraw


def app_icon(connected: bool = True, size: int = 64) -> Image.Image:
    """Three fader caps on a dark tile (grey caps when the console isn't connected)."""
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
