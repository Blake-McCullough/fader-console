import struct

from PIL import Image

from fader_console import icons


def pixel(data: bytes, x: int, y: int, size: int = 64) -> int:
    return struct.unpack_from("<H", data, 2 * (y * size + x))[0]


def test_rgb565_colours_little_endian():
    for rgb, expected in [((255, 0, 0), 0xF800), ((0, 255, 0), 0x07E0), ((0, 0, 255), 0x001F),
                          ((255, 255, 255), 0xFFFF), ((0, 0, 0), 0x0000)]:
        data = icons.to_rgb565(Image.new("RGB", (64, 64), rgb))
        assert len(data) == 64 * 64 * 2
        assert pixel(data, 10, 10) == expected
    assert icons.to_rgb565(Image.new("RGB", (64, 64), (255, 0, 0)))[:2] == b"\x00\xf8"


def test_transparent_parts_become_black_and_image_is_centred():
    img = Image.new("RGBA", (128, 64), (0, 0, 0, 0))
    img.paste((255, 255, 255, 255), (0, 0, 128, 64))    # wide image -> letterboxed
    data = icons.to_rgb565(img)
    assert pixel(data, 32, 32) == 0xFFFF
    assert pixel(data, 32, 2) == 0x0000                 # bar above the image
    clear = icons.to_rgb565(Image.new("RGBA", (64, 64), (255, 0, 0, 0)))
    assert pixel(clear, 5, 5) == 0


def test_icon_id_stable_and_short():
    assert icons.icon_id("spotify.exe") == icons.icon_id("spotify.exe")
    assert icons.icon_id("spotify.exe") != icons.icon_id("discord.exe")
    assert len(icons.icon_id("x")) == 8


def test_accent_colour():
    red = icons.accent_color(Image.new("RGB", (32, 32), (200, 20, 20)))
    assert red is not None and (red >> 16) > 200 and (red & 0xFF) < 80
    assert icons.accent_color(Image.new("RGB", (32, 32), (128, 128, 128))) is None


def test_store_serves_pixels_by_id():
    store = icons.IconStore()
    info = store.add_image("app", Image.new("RGB", (16, 16), (0, 128, 255)))
    assert store.known("app") and store.get("app") is info
    assert store.pixels(info.id) == info.pixels
    assert store.add_image("none", None) is None and store.known("none")
