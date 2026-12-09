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
