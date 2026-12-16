"""Builds the settings window offscreen with a pretend PC, and clicks through it."""
import os
import time

import pytest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
QtWidgets = pytest.importorskip("PySide6.QtWidgets")

from PySide6.QtCore import QPoint, Qt  # noqa: E402
from PySide6.QtTest import QTest  # noqa: E402

from fader_console.app import App  # noqa: E402
from fader_console.audio import MASTER, AudioBackend, Session  # noqa: E402
from fader_console.config import Config  # noqa: E402
from fader_console.updater import Updater  # noqa: E402


class Fake(AudioBackend):
    def __init__(self):
        self.items = {MASTER: Session(MASTER, "Master", .6, False),
                      "spotify.exe": Session("spotify.exe", "Spotify", .8, False),
                      "game.exe": Session("game.exe", "Game", .5, False, None, "D:/SteamLibrary/steamapps/common/G/game.exe")}

    def sessions(self):
        return [Session(s.key, s.name, s.volume, s.muted, None, s.path) for s in self.items.values()]

    def set_volume(self, key, v):
        self.items[key].volume = v

    def set_mute(self, key, m):
        self.items[key].muted = m


@pytest.fixture
def window(tmp_path):
    from fader_console.ui.common import apply_theme
    from fader_console.ui.window import MainWindow
    qa = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])
    apply_theme(qa)
    cfg = Config.load(tmp_path / "config.json")
    cfg.transport = "usb"
    cfg.serial_port = str(tmp_path / "no-such-port")
    app = App(cfg, audio_factory=Fake)
    thread = app.run_in_thread()
    w = MainWindow(app, Updater())
    w.show()

    def pump(n=8):
        for _ in range(n):
            qa.processEvents()
            time.sleep(0.08)
            w._tick()
    pump()
    yield w, app, cfg, pump
    app.stop()
    thread.join(3)
    w.quitting = True
    w.close()


def test_every_page_opens(window):
    w, app, cfg, pump = window
    for row in range(w.nav.count()):
        w.nav.setCurrentRow(row)
        pump(2)
    assert w.faders.cards[0].name.text() == "Spotify"       # the faders start on apps; master is the knob


def test_assign_collection_and_drag(window):
    w, app, cfg, pump = window
    w.nav.setCurrentRow(0)
    card = w.faders.cards[1]
    card._build_menu()
    sub = [a for a in card.menu.actions() if a.text() == "Collection"][0].menu()
    [a for a in sub.actions() if a.text() == "Games"][0].trigger()
    pump()
    assert cfg.pages[0]["faders"][1] == {"type": "collection", "id": "games"}
    assert card.name.text() == "Game"

    tr = card.track
    mid = QPoint(tr.width() // 2, tr.height() // 2)
    QTest.mousePress(tr, Qt.MouseButton.LeftButton, pos=mid)
    QTest.mouseRelease(tr, Qt.MouseButton.LeftButton, pos=mid)
    pump()
    assert abs(app.audio._backend.items["game.exe"].volume - 0.5) < 0.02


def test_new_joined_group(window, monkeypatch):
    w, app, cfg, pump = window
    page = w.groups["joined"]
    monkeypatch.setattr(QtWidgets.QInputDialog, "getText", lambda *a, **k: ("Music", True))
    gid = page.create()
    page.select(gid)
    page._update(apps=["spotify.exe", "game.exe"])
    pump()
    assert cfg.joined[0]["name"] == "Music" and cfg.joined[0]["apps"] == ["spotify.exe", "game.exe"]
    assert page.apps.count() == 2


CONSOLE_LINES = ("HELLO FaderConsole 0.3.0 4", "SET backlight 120", "SET mainScreen 0", "SET mainInvert 0",
                 "SET mainFlip 0", "SET faderInvert 1", "SET ledCount 8", "SET ledBrightness 40", "SET encSteps 4",
                 "SET bluetooth 1", "SET autoUpdate 1", "SET haUrl http://ha:8123", "SET haToken 1",
                 "SET hiddenAreas garage", "INFO ha online", "INFO wifi Home", "INFO ip 10.0.0.5", "SETEND",
                 "AREA kitchen 0 Kitchen", "AREA garage 1 Garage", "AREAEND")


def test_console_settings_and_smart_home(window):
    w, app, cfg, pump = window
    sent = []

    async def fake_send(line):
        sent.append(line)

    async def feed():
        app.controller.attach(fake_send)
        for line in CONSOLE_LINES:
            await app.controller.handle_line(line)
    app.call(feed)
    pump()
    w.nav.setCurrentRow(4)
    pump(4)
    box, home = w.console.settings_box, w.console.home_box
    assert not box.form.isHidden() and box.backlight.value() == 120
    assert box.checks["faderInvert"].isChecked() and not box.checks["mainFlip"].isChecked()
    assert box.leds.value() == 8 and box.main.currentData() == "0"
    assert home.url.text() == "http://ha:8123" and "Home" in home.status.text()
    assert home.list.count() == 2
    assert home.list.item(0).checkState() == Qt.CheckState.Checked
    assert home.list.item(1).checkState() == Qt.CheckState.Unchecked

    box.checks["mainFlip"].setChecked(True)
    pump()
    assert "SET mainFlip 1" in sent
    box.leds.setValue(12)
    pump(8)
    assert "SET ledCount 12" in sent
    home.list.item(1).setCheckState(Qt.CheckState.Checked)
    home.token.setText("abc")
    home._save()
    pump()
    assert "SET hiddenAreas" in sent and "SET haToken abc" in sent and home.token.text() == ""


def test_screen_strip_shows_previews(window):
    w, app, cfg, pump = window
    import base64

    async def fake_send(line):
        pass

    pixel = (0xF800).to_bytes(2, "little")
    small = base64.b64encode(bytes([0x80 | 127]) + pixel).decode()            # 129 red pixels

    async def feed():
        app.controller.attach(fake_send)
        for line in CONSOLE_LINES[:1] + ("SETEND", f"SCR 1 1 129 {small}", f"SCR 0 1 129 {small}"):
            await app.controller.handle_line(line)
    app.call(feed)
    pump()
    w.nav.setCurrentRow(0)
    app.transport = type("T", (), {"kind": "usb"})()          # pretend it's on USB
    pump(4)
    strip = w.faders.strip
    assert not strip.isHidden()
    assert not strip.labels[0].isHidden() and not strip.labels[1].isHidden() and strip.labels[2].isHidden()
    assert strip.labels[1].pixmap().height() == strip.HEIGHT
    app.transport = None
