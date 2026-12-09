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
    assert w.faders.cards[0].name.text() == "Master"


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
