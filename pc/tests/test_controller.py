import asyncio
import time

import pytest
from PIL import Image

from fader_console import controller as ctl
from fader_console.audio import MASTER, AudioBackend, Session
from fader_console.config import Config
from fader_console.icons import IconStore


class FakeAudio(AudioBackend):
    def __init__(self, apps):
        self.items = {k: Session(k, name, vol, False) for k, name, vol in apps}

    def sessions(self):
        return [Session(s.key, s.name, s.volume, s.muted) for s in self.items.values()]

    def set_volume(self, key, volume):
        self.items[key].volume = volume

    def set_mute(self, key, muted):
        self.items[key].muted = muted


APPS = [(MASTER, "Master", 0.5), ("spotify.exe", "Spotify", 0.8), ("discord.exe", "Discord", 0.3),
        ("chrome.exe", "Chrome", 1.0), ("game.exe", "Game", 0.6), ("obs64.exe", "Obs64", 0.2)]


def make(apps=APPS, **cfg):
    fake = FakeAudio(apps)
    runner = ctl.AudioRunner(lambda: fake)
    sent = []

    async def send(line):
        sent.append(line)

    store = IconStore()
    for k, *_ in apps:            # pretend icon lookups already ran (no app has an icon)
        store.add_image(k, None)
    c = ctl.Controller(runner, Config(**cfg), store)
    c.attach(send)
    return c, fake, sent


def run(coro):
    return asyncio.run(coro)


def lines(sent, kind):
    return [s for s in sent if s.startswith(kind + " ")]


def test_first_page_sent():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        assert sent[0] == "PAGE Volume|1-4 of 6, page 1/2"
        assert lines(sent, "CH") == ["CH 1 - 50 0 Master", "CH 2 - 80 0 Spotify",
                                     "CH 3 - 30 0 Discord", "CH 4 - 100 0 Chrome"]
        assert len(lines(sent, "COLOR")) == 4
        sent.clear()
        await c.refresh()
        assert sent == []          # nothing changed, nothing sent
    run(go())


def test_encoder_pages_and_clears_unused_faders():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        sent.clear()
        await c.handle_line("ENC 1")
        assert lines(sent, "CH") == ["CH 1 - 60 0 Game", "CH 2 - 20 0 Obs64"]
        assert lines(sent, "CLR") == ["CLR 3", "CLR 4"]
        sent.clear()
        await c.handle_line("ENC 5")           # already on the last page
        assert sent == []
        await c.handle_line("ENC -1")
        assert lines(sent, "CH")[0] == "CH 1 - 50 0 Master"
    run(go())


def test_hand_move_sets_volume_without_echo():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        sent.clear()
        await c.handle_line("FADER 2 25")
        assert fake.items["spotify.exe"].volume == pytest.approx(0.25)
        await c.refresh()
        assert lines(sent, "VOL") == []
    run(go())


def test_pc_change_moves_fader_but_not_right_after_hand_move():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        sent.clear()
        fake.items["discord.exe"].volume = 0.9
        await c.refresh()
        assert lines(sent, "VOL") == ["VOL 3 90"]

        await c.handle_line("FADER 3 40")
        fake.items["discord.exe"].volume = 0.7      # e.g. the app changed it itself
        sent.clear()
        await c.refresh()
        assert lines(sent, "VOL") == []            # still within the hand-move hold
        c.slots[2].hand_until = time.monotonic() - 1
        await c.refresh()
        assert lines(sent, "VOL") == ["VOL 3 70"]
    run(go())


def test_buttons_mute_and_encoder_click_mutes_master():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        sent.clear()
        await c.handle_line("BTN 2 1")
        assert fake.items["spotify.exe"].muted is True
        assert "MUTE 2 1" in sent
        await c.handle_line("BTN 2 0")             # release does nothing
        assert fake.items["spotify.exe"].muted is True
        await c.handle_line("ENCBTN")
        assert fake.items[MASTER].muted is True
        assert "MUTE 1 1" in sent
    run(go())


def test_hidden_pinned_and_no_master():
    async def go():
        c, fake, sent = make(show_master=False, hidden=["discord.exe"], pinned=["obs64.exe"])
        await c.refresh()
        assert lines(sent, "CH") == ["CH 1 - 20 0 Obs64", "CH 2 - 80 0 Spotify",
                                     "CH 3 - 100 0 Chrome", "CH 4 - 60 0 Game"]
    run(go())


def test_app_closing_shifts_list_and_clears():
    async def go():
        c, fake, sent = make(apps=APPS[:3])
        await c.refresh()
        assert lines(sent, "CLR") == ["CLR 4"]
        sent.clear()
        del fake.items["spotify.exe"]
        await c.refresh()
        assert lines(sent, "CH") == ["CH 2 - 30 0 Discord"]
        assert lines(sent, "CLR") == ["CLR 3"]
    run(go())


def test_needicon_gets_pixels():
    async def go():
        c, fake, sent = make()
        info = c.icons.add_image("spotify.exe", Image.new("RGB", (64, 64), (30, 215, 96)))
        await c.refresh()
        assert f"CH 2 {info.id} 80 0 Spotify" in sent
        sent.clear()
        await c.handle_line(f"NEEDICON {info.id}")
        assert len(sent) == 1 and sent[0].startswith(f"ICON {info.id} 64 64 ")
        sent.clear()
        await c.handle_line("NEEDICON unknown")
        assert sent == []
    run(go())


def test_reattach_resends_everything():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        sent2 = []

        async def send2(line):
            sent2.append(line)
        c.attach(send2)
        await c.refresh()
        assert len(lines(sent2, "CH")) == 4 and sent2[0].startswith("PAGE")
    run(go())


def test_console_info():
    async def go():
        c, fake, sent = make()
        await c.handle_line("HELLO FaderConsole 0.1.0 4")
        await c.handle_line("MODE home")
        assert c.console_version == "0.1.0" and c.mode == "home"
    run(go())
