"""Makes icon_pixels.json: what the Python app's icons.py makes of some test pictures (the
console's 64x64 RGB565 pixels, the accent colour and the window's thumbnail). The Rust icon
code makes the same pictures and must give the same bytes (icons.rs, test
`same_pixels_as_the_python_app`).

The pictures are made from a small random number generator that icons.rs copies, so only the
results are stored. Also decodes test.xpm with Pillow.

Run from the repository root:  python3 app/src-tauri/tests/fixtures/gen_icon_pixels.py
"""
import base64
import hashlib
import json
import sys
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "pc"))
sys.dont_write_bytecode = True          # leave pc/ as it is

from fader_console import icons  # noqa: E402

# (width, height, seed, alpha): alpha is "opaque", "random", "mask" (a see-through frame
# around a solid middle) or "smooth" (colours that change slowly, in a see-through frame)
CASES = [
    (64, 64, 1, "opaque"),
    (128, 128, 2, "random"),
    (256, 256, 3, "mask"),
    (512, 512, 4, "random"),
    (48, 48, 5, "mask"),
    (32, 32, 6, "random"),
    (96, 96, 7, "opaque"),
    (300, 200, 8, "random"),
    (100, 37, 9, "mask"),
    (37, 100, 10, "opaque"),
    (255, 255, 11, "random"),
    (1000, 999, 12, "mask"),
    (24, 24, 13, "opaque"),
    (65, 64, 14, "random"),
    (130, 520, 15, "mask"),
    (7, 3, 16, "random"),
    (256, 256, 17, "smooth"),
    (128, 128, 18, "smooth"),
    (48, 48, 19, "smooth"),
    (200, 90, 20, "smooth"),
]


def picture(w: int, h: int, seed: int, alpha: str) -> Image.Image:
    state = seed

    def rand() -> int:
        nonlocal state
        state ^= (state << 13) & 0xFFFFFFFF
        state ^= state >> 17
        state ^= (state << 5) & 0xFFFFFFFF
        return state >> 24

    data = bytearray()
    for y in range(h):
        for x in range(w):
            r, g, b, a = rand(), rand(), rand(), rand()
            if alpha == "opaque":
                a = 255
            elif alpha in ("mask", "smooth"):
                inside = w // 4 <= x < w - w // 4 and h // 4 <= y < h - h // 4
                a = 255 if inside else 0
                if alpha == "smooth":
                    r, g, b = x * 255 // w, y * 255 // h, (seed * 40) % 256
            data += bytes((r, g, b, a))
    return Image.frombytes("RGBA", (w, h), bytes(data))


def main() -> None:
    out = []
    for w, h, seed, alpha in CASES:
        img = picture(w, h, seed, alpha)
        thumb = img.copy()
        thumb.thumbnail((icons.SIZE, icons.SIZE), Image.LANCZOS)
        out.append({
            "width": w, "height": h, "seed": seed, "alpha": alpha,
            "rgb565": base64.b64encode(icons.to_rgb565(img)).decode("ascii"),
            "accent": icons.accent_color(img),
            "thumb_size": list(thumb.size),
            "thumb_sha1": hashlib.sha1(thumb.tobytes()).hexdigest(),
        })
    for rgb in [(200, 20, 20), (128, 128, 128), (20, 200, 90), (250, 250, 10), (5, 5, 200)]:
        out.append({"solid": list(rgb), "accent": icons.accent_color(Image.new("RGB", (32, 32), rgb))})
    xpm = Image.open(HERE / "test.xpm").convert("RGBA")
    result = {
        "cases": out,
        "xpm": {"size": list(xpm.size), "rgba": base64.b64encode(xpm.tobytes()).decode("ascii")},
    }
    (HERE / "icon_pixels.json").write_text(json.dumps(result, indent=1) + "\n")


if __name__ == "__main__":
    main()
