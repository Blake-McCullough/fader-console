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
        self.items = {}
        for a in apps:
            key, name, vol = a[:3]
            path = a[3] if len(a) > 3 else None
            self.items[key] = Session(key, name, vol, False, None, path)

    def sessions(self):
        return [Session(s.key, s.name, s.volume, s.muted, None, s.path) for s in self.items.values()]

    def set_volume(self, key, volume):
        self.items[key].volume = volume

    def set_mute(self, key, muted):
        self.items[key].muted = muted


APPS = [(MASTER, "Master", 0.5), ("spotify.exe", "Spotify", 0.8), ("discord.exe", "Discord", 0.3),
        ("chrome.exe", "Chrome", 1.0), ("game.exe", "Game", 0.6), ("obs64.exe", "Obs64", 0.2)]


# master on fader 1, as the default was before the knob took over the master volume
OLD_DEFAULT_PAGES = [{"name": "Main", "faders": [{"type": "master"}, {"type": "auto"}, {"type": "auto"}, {"type": "auto"}]}]


def make(apps=APPS, **cfg):
    fake = FakeAudio(apps)
    runner = ctl.AudioRunner(lambda: fake)
    sent = []

    async def send(line):
        sent.append(line)

    store = IconStore()
    for k, *_ in apps:            # pretend icon lookups already ran (no app has an icon)
        store.add_image(k, None)
    cfg.setdefault("pages", OLD_DEFAULT_PAGES)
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
        assert sent[0] == "PAGE Main|page 1 of 2"
        assert lines(sent, "CH") == ["CH 1 - 50 0 Master", "CH 2 - 80 0 Spotify",
                                     "CH 3 - 30 0 Discord", "CH 4 - 100 0 Chrome"]
        assert len(lines(sent, "COLOR")) == 4
        sent.clear()
        await c.refresh()
        assert sent == []          # nothing changed, nothing sent
    run(go())


def test_press_and_turn_pages_and_clears_unused_faders():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        sent.clear()
        await c.handle_line("ENCP 1")
        assert sent[0] == "PAGE More apps|page 2 of 2"
        assert lines(sent, "CH") == ["CH 1 - 60 0 Game", "CH 2 - 20 0 Obs64"]
        assert lines(sent, "CLR") == ["CLR 3", "CLR 4"]
        sent.clear()
        await c.handle_line("ENCP 5")          # already on the last page
        assert lines(sent, "PAGE") == [] and lines(sent, "CH") == []
        await c.handle_line("ENCP -1")
        assert lines(sent, "CH")[0] == "CH 1 - 50 0 Master"
    run(go())


def test_knob_turns_master_volume_and_shows_the_dial():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        assert "MASTER 50 0" in sent                     # the main screen becomes the master dial
        sent.clear()
        await c.handle_line("ENC 3")                     # 3 clicks x 2% (the default step)
        assert fake.items[MASTER].volume == pytest.approx(0.56)
        assert "MASTER 56 0" in sent
        assert "VOL 1 56" in sent                        # fader 1 shows the master volume: it follows
        assert c.page == 0
        sent.clear()
        await c.handle_line("ENC -100")                  # stops at 0
        assert fake.items[MASTER].volume == 0
        await c.handle_line("ENCBTN")
        await c.refresh()
        assert "MASTER 0 1" in sent                      # muted
        # swapped: turning pages, pressing and turning sets the master volume
        c.config.knob = "pages"
        sent.clear()
        await c.refresh()
        assert sent.count("MASTER -") == 1               # back to the plain page screen
        await c.handle_line("ENC 1")
        assert c.page == 1
        await c.handle_line("ENCP 5")
        assert fake.items[MASTER].volume == pytest.approx(0.10)
    run(go())


def test_master_dial_is_sent_again_after_the_console_restarts():
    async def go():
        c, fake, sent = make()
        await c.refresh()
        sent.clear()
        await c.refresh()
        assert lines(sent, "MASTER") == []               # nothing changed
        await c.handle_line("HELLO FaderConsole 0.4.0 4")
        await c.refresh()
        assert "MASTER 50 0" in sent
    run(go())


def test_knob_off_never_sends_the_dial():
    async def go():
        c, fake, sent = make(knob="pages")
        await c.refresh()
        assert lines(sent, "MASTER") == []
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
        c.sent[2].hand_until = time.monotonic() - 1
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


def test_joined_fader_moves_and_mutes_every_member():
    async def go():
        c, fake, sent = make(
            pages=[{"name": "Chat", "faders": [{"type": "joined", "id": "j1"}, {"type": "empty"},
                                               {"type": "empty"}, {"type": "empty"}]}],
            joined=[{"id": "j1", "name": "Voice", "apps": ["discord.exe", "chrome.exe"], "color": "FF0000"}],
            extra_pages=False)
        await c.refresh()
        assert lines(sent, "CH") == ["CH 1 - 100 0 Voice"]
        assert "COLOR 1 FF0000" in sent
        await c.handle_line("FADER 1 35")
        assert fake.items["discord.exe"].volume == pytest.approx(0.35)
        assert fake.items["chrome.exe"].volume == pytest.approx(0.35)
        await c.handle_line("BTN 1 1")
        assert fake.items["discord.exe"].muted and fake.items["chrome.exe"].muted
        assert fake.items["spotify.exe"].muted is False
    run(go())


def test_collection_waits_then_picks_up_a_game():
    async def go():
        game_path = "C:/Games/steamapps/common/Cool/cool.exe"
        c, fake, sent = make(
            apps=APPS[:3],
            pages=[{"name": "Play", "faders": [{"type": "collection", "id": "games"}, {"type": "auto"},
                                               {"type": "empty"}, {"type": "empty"}]}])
        await c.refresh()
        assert lines(sent, "CH")[0] == "CH 1 - - 0 Games"          # nothing running: idle, fader stays put
        assert "NOTE 1 none running" in sent
        sent.clear()
        await c.handle_line("FADER 1 70")                           # ignored while idle
        assert lines(sent, "VOL") == []

        fake.items["cool.exe"] = Session("cool.exe", "Cool", 0.45, False, None, game_path)
        c.icons.add_image("cool.exe", None)
        await c.refresh()
        assert lines(sent, "CH")[0] == "CH 1 - 45 0 Cool"
        assert "NOTE 1 Games" in sent
        await c.handle_line("FADER 1 20")
        assert fake.items["cool.exe"].volume == pytest.approx(0.2)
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


def test_reattach_resends_everything_and_snapshot_without_console():
    async def go():
        c, fake, sent = make()
        c.detach()
        await c.refresh()
        snap = c.snapshot
        assert not snap.attached and snap.pages[0].faders[1].name == "Spotify"
        sent2 = []

        async def send2(line):
            sent2.append(line)
        c.attach(send2)
        await c.refresh()
        assert len(lines(sent2, "CH")) == 4 and sent2[0].startswith("PAGE")
    run(go())


def test_new_apps_are_remembered():
    async def go():
        c, fake, sent = make(apps=APPS[:2])
        await c.refresh()
        assert c.config.known_apps["spotify.exe"]["name"] == "Spotify"
        assert MASTER not in c.config.known_apps
    run(go())


def test_console_info():
    async def go():
        c, fake, sent = make()
        await c.handle_line("HELLO FaderConsole 0.1.0 4")
        await c.handle_line("MODE home")
        assert c.console_version == "0.1.0" and c.mode == "home"
    run(go())


def test_console_settings_areas_and_preview():
    async def go():
        c, _fake, sent = make()
        await c.handle_line("HELLO FaderConsole 0.3.0 4")
        assert "GETSET" in sent and "GETAREAS" in sent
        for line in ("SET backlight 180", "SET haUrl http://ha.local:8123", "SET hiddenAreas", "INFO ha online",
                     "INFO wifi My Net", "SETEND", "AREA kitchen 0 Kitchen", "AREA garage 1 Big Garage", "AREAEND"):
            await c.handle_line(line)
        s = c.snapshot
        assert s.settings_loaded and s.console_settings["backlight"] == "180"
        assert s.console_settings["haUrl"] == "http://ha.local:8123" and s.console_settings["hiddenAreas"] == ""
        assert s.console_info["wifi"] == "My Net"
        assert s.areas == (("kitchen", False, "Kitchen"), ("garage", True, "Big Garage"))

        await c.change_setting("mainFlip", True)
        await c.change_setting("haToken", "secret")
        assert sent[-2:] == ["SET mainFlip 1", "SET haToken secret"]
        assert c.snapshot.console_settings["haToken"] == "1"          # the token itself isn't kept

        await c.set_preview(True)
        await c.set_preview(True)
        assert sent.count("PREVIEW 1") == 1
        import base64
        pixel = (0x001F).to_bytes(2, "little")
        data = base64.b64encode(bytes([0x80 | 127]) + pixel + bytes([0x80 | 127]) + pixel).decode()   # 258 pixels
        await c.handle_line(f"SCR 2 2 129 {data}")
        assert c.screens[2][:2] == (2, 129) and len(c.screens[2][2]) == 2 * 129 * 2
        await c.set_preview(False)
        assert sent[-1] == "PREVIEW 0" and not c.screens

        await c.handle_line("RESTART")
        assert c.snapshot.restarting
        c.attach(lambda line: asyncio.sleep(0))                      # new connection: settings start again
        assert not c.settings_loaded and c.console_settings == {} and c.areas == ()
    run(go())
