import base64

import pytest

from fader_console import protocol


def test_channel_line():
    assert protocol.channel(2, "a1b2c3d4", 57, False, "Spotify") == "CH 2 a1b2c3d4 57 0 Spotify"
    assert protocol.channel(1, None, 100, True, "Master") == "CH 1 - 100 1 Master"


def test_names_are_one_clean_line():
    line = protocol.channel(3, None, 10, False, "  Two\nlines  |  pipe ")
    assert line == "CH 3 - 10 0 Two lines / pipe"
    assert protocol.channel(3, None, 10, False, "") .endswith(" ?")
    assert len(protocol.channel(1, None, 0, False, "x" * 100)) < 60
    assert protocol.channel(1, None, 0, False, "Músic · Ünit") == "CH 1 - 0 0 Music Unit"


def test_page_and_simple_messages():
    assert protocol.page("Volume", "1-4 of 7") == "PAGE Volume|1-4 of 7"
    assert protocol.clear(4) == "CLR 4"
    assert protocol.volume(1, 33) == "VOL 1 33"
    assert protocol.mute(2, True) == "MUTE 2 1"
    assert protocol.color(1, 0x3DA5FF) == "COLOR 1 3DA5FF"


def test_icon_line_round_trip():
    pixels = bytes(range(256)) * 32
    line = protocol.icon("abc123", pixels)
    kind, ident, w, h, data = line.split(" ")
    assert (kind, ident, w, h) == ("ICON", "abc123", "64", "64")
    assert base64.b64decode(data) == pixels
    assert len(line) < 16384          # fits the console's line buffer


def test_icon_size_checked():
    with pytest.raises(ValueError):
        protocol.icon("x", b"\0" * 10)


def test_parse():
    m = protocol.parse("FADER 3 42\r\n")
    assert m.kind == "FADER" and m.int_arg(0) == 3 and m.int_arg(1) == 42
    assert m.int_arg(5, -1) == -1
    assert protocol.parse("   ") is None
    assert protocol.parse("enc -2").kind == "ENC"


def test_idle_channel_and_note():
    assert protocol.channel(1, "abc", None, False, "Games") == "CH 1 abc - 0 Games"
    assert protocol.note(2, "none running") == "NOTE 2 none running"
    assert protocol.note(3, "") == "NOTE 3"
    assert len(protocol.note(1, "x" * 40)) == len("NOTE 1 ") + 13


def _rle(pixels):
    """The console's run-length coding (PcSettings.cpp), for the tests."""
    out, i, n = bytearray(), 0, len(pixels)
    while i < n:
        run = 1
        while i + run < n and run < 129 and pixels[i + run] == pixels[i]:
            run += 1
        if run >= 3:
            out += bytes([0x80 | (run - 2)]) + pixels[i].to_bytes(2, "little")
            i += run
            continue
        start, lit = i, 0
        while i < n and lit < 128:
            if i + 2 < n and pixels[i] == pixels[i + 1] == pixels[i + 2]:
                break
            i += 1
            lit += 1
        out += bytes([lit - 1]) + b"".join(p.to_bytes(2, "little") for p in pixels[start:start + lit])
    return out


def test_settings_messages():
    assert protocol.get_settings() == "GETSET"
    assert protocol.set_setting("backlight", 200) == "SET backlight 200"
    assert protocol.set_setting("mainFlip", True) == "SET mainFlip 1"
    assert protocol.set_setting("haUrl", "") == "SET haUrl"
    assert protocol.set_setting("hiddenAreas", "a,b\nc") == "SET hiddenAreas a,b c"
    assert protocol.get_areas() == "GETAREAS"
    assert protocol.preview(True) == "PREVIEW 1" and protocol.preview(False) == "PREVIEW 0"


def test_screen_decode_round_trip():
    import base64
    import random
    random.seed(3)
    w, h = 80, 160
    px = [0] * 300 + [random.randrange(65536) for _ in range(500)] + [0xF800] * 1000
    px += [random.choice([1, 2]) for _ in range(w * h - len(px))]
    data = base64.b64encode(_rle(px)).decode()
    raw = protocol.decode_screen(w, h, data)
    assert raw == b"".join(p.to_bytes(2, "little") for p in px)
    assert protocol.decode_screen(w, h + 1, data) is None          # wrong size
    assert protocol.decode_screen(w, h, "not base64!") is None


def test_master_and_art_messages():
    assert protocol.master(56, False) == "MASTER 56 0"
    assert protocol.master(140, True) == "MASTER 100 1"
    assert protocol.master(None) == "MASTER -"
    assert protocol.art(2, None) == "ART 2"
    import base64
    px = bytes(range(256)) * 32                        # 64x64x2 bytes
    line = protocol.art(3, px)
    assert line.startswith("ART 3 64 64 ") and base64.b64decode(line.split()[-1]) == px
