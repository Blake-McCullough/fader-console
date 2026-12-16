"""The settings window."""
from __future__ import annotations

import copy

import time

from PySide6.QtCore import QRectF, QSize, Qt, QTimer, Signal
from PySide6.QtGui import QCloseEvent, QColor, QIcon, QImage, QMouseEvent, QPainter, QPaintEvent, QPixmap
from PySide6.QtWidgets import (QAbstractItemView, QButtonGroup, QCheckBox, QComboBox, QFileDialog, QFrame,
                               QGridLayout, QHBoxLayout, QHeaderView, QInputDialog, QLabel, QLineEdit,
                               QListWidget, QListWidgetItem, QMainWindow, QMenu, QMessageBox,
                               QPushButton, QRadioButton, QScrollArea, QSlider, QSpinBox, QStackedWidget, QTabBar,
                               QTableWidget, QTableWidgetItem, QVBoxLayout, QWidget)

from .. import __version__, autostart
from .. import updater as upd
from ..config import DEFAULT_GAME_FOLDERS, NUM_FADERS, new_id
from ..layout import Resolved, collection_pick
from .common import (ACCENT, ColorButton, IconCache, app_qicon, fill_app_menu, heading, hint, letter_tile,
                     speaker_tile)

BUTTON_ACTIONS = [("", "Nothing"), ("previous", "Previous track"), ("play_pause", "Play / pause"),
                  ("next", "Next track"), ("stop", "Stop"), ("mute_master", "Mute master volume"),
                  ("page_next", "Next page"), ("page_previous", "Previous page")]


def describe_slot(cfg, slot: dict) -> str:
    t = slot.get("type", "empty")
    if t == "master":
        return "Master volume"
    if t == "app":
        return f"App: {cfg.app_name(slot.get('app', ''))}"
    if t in ("joined", "collection"):
        g = cfg.group(t, slot.get("id", ""))
        return f"{'Joined' if t == 'joined' else 'Collection'}: {g['name'] if g else '(deleted)'}"
    if t == "auto":
        return "Any other app"
    return "Nothing"


def value_text(r: Resolved | None) -> str:
    if r is None:
        return ""
    if r.idle:
        return r.note or "not running"
    if r.muted:
        return "Muted"
    return f"{round(r.volume * 100)}%"


class Page(QWidget):
    """One page of the window. `live()` is called a few times a second while it's shown."""

    def __init__(self, win: "MainWindow") -> None:
        super().__init__()
        self.win = win
        self.app = win.app
        self.cfg = win.app.config
        self.icons = win.icons

    def live(self) -> None:
        pass

    def reload(self) -> None:
        pass

    def save(self) -> None:
        self.cfg.save()


# ------------------------------------------------------------------------------- faders

class FaderTrack(QWidget):
    """A drawing of the fader. Drag it to set the volume; the motor fader on the console follows."""
    moved = Signal(int)

    def __init__(self) -> None:
        super().__init__()
        self.setMinimumSize(70, 120)
        self.value = 0
        self.color = QColor(ACCENT)
        self.active = False
        self._held_until = 0.0
        self._last_emit = 0.0
        self.setCursor(Qt.CursorShape.PointingHandCursor)

    def set_state(self, value: int, color: int | None, active: bool) -> None:
        if time.monotonic() < self._held_until:
            return                          # you're dragging it: don't jump back
        new_color = QColor(f"#{color:06X}") if color is not None else QColor(ACCENT)
        if (value, new_color, active) != (self.value, self.color, self.active):
            self.value, self.color, self.active = value, new_color, active
            self.setCursor(Qt.CursorShape.PointingHandCursor if active else Qt.CursorShape.ArrowCursor)
            self.update()

    def _geometry(self) -> tuple[float, float, float]:
        top, bottom = 12.0, self.height() - 12.0
        return top, bottom, self.width() / 2

    def paintEvent(self, _e: QPaintEvent) -> None:
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        top, bottom, cx = self._geometry()
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QColor("#2A2E36"))
        p.drawRoundedRect(QRectF(cx - 3, top, 6, bottom - top), 3, 3)
        y = bottom - (bottom - top) * self.value / 100
        fill = QColor(self.color if self.active else QColor("#4A4F59"))
        p.setBrush(fill)
        p.drawRoundedRect(QRectF(cx - 3, y, 6, bottom - y), 3, 3)
        for i in range(11):                 # scale marks
            ty = top + (bottom - top) * i / 10
            p.setBrush(QColor("#3A3F49"))
            p.drawRect(QRectF(cx + 12, ty - 0.5, 6 if i % 5 == 0 else 3, 1))
        knob = QRectF(cx - 20, y - 9, 40, 18)
        p.setBrush(QColor("#3A3F49") if self.active else QColor("#30343C"))
        p.drawRoundedRect(knob, 4, 4)
        p.setBrush(fill)
        p.drawRect(QRectF(knob.left() + 6, y - 1, knob.width() - 12, 2))
        p.end()

    def _drag(self, e: QMouseEvent) -> None:
        if not self.active:
            return
        top, bottom, _ = self._geometry()
        v = round(max(0.0, min(1.0, (bottom - e.position().y()) / (bottom - top))) * 100)
        self._held_until = time.monotonic() + 1.2
        if v != self.value:
            self.value = v
            self.update()
            now = time.monotonic()
            if now - self._last_emit > 0.04:
                self._last_emit = now
                self.moved.emit(v)

    def mousePressEvent(self, e: QMouseEvent) -> None:
        self._drag(e)

    def mouseMoveEvent(self, e: QMouseEvent) -> None:
        self._drag(e)

    def mouseReleaseEvent(self, e: QMouseEvent) -> None:
        if self.active:
            self.moved.emit(self.value)


class FaderCard(QFrame):
    def __init__(self, page: "FadersPage", index: int) -> None:
        super().__init__()
        self.page = page
        self.index = index
        self.setObjectName("card")
        self.setMinimumWidth(170)
        lay = QVBoxLayout(self)
        lay.setContentsMargins(14, 12, 14, 14)
        lay.setSpacing(6)
        self.title = QLabel(f"Fader {index + 1}")
        self.title.setObjectName("small")
        self.icon = QLabel()
        self.icon.setFixedSize(64, 64)
        self.name = QLabel()
        self.name.setStyleSheet("font-weight: 600; font-size: 12pt;")
        self.kind = QLabel()
        self.kind.setObjectName("small")
        self.kind.setWordWrap(True)
        self.track = FaderTrack()
        self.track.moved.connect(self._dragged)
        self.value = QLabel()
        self.value.setObjectName("small")
        self.change = QPushButton("Change…")
        self.menu = QMenu(self)
        self.menu.aboutToShow.connect(self._build_menu)
        self.change.setMenu(self.menu)
        lay.addWidget(self.title)
        lay.addWidget(self.icon, 0, Qt.AlignmentFlag.AlignHCenter)
        lay.addWidget(self.name, 0, Qt.AlignmentFlag.AlignHCenter)
        lay.addWidget(self.kind, 0, Qt.AlignmentFlag.AlignHCenter)
        lay.addSpacing(4)
        lay.addWidget(self.track, 1)
        lay.addWidget(self.value, 0, Qt.AlignmentFlag.AlignHCenter)
        lay.addSpacing(4)
        lay.addWidget(self.change)

    def slot(self) -> dict:
        return self.page.current_faders()[self.index]

    def show_state(self, r: Resolved | None, on_console: bool) -> None:
        cfg = self.page.cfg
        slot = self.slot()
        self.kind.setText(describe_slot(cfg, slot))
        if r is None:
            t = slot.get("type")
            self._set_name("Nothing" if t == "empty" else "Nothing to show")
            self.icon.setPixmap(letter_tile("–", 0x4A4F59, 64, grey=True))
            self.track.set_state(0, None, False)
            self.value.setText("no other apps playing" if t == "auto" else "")
        else:
            self._set_name(r.name)
            pm = (speaker_tile(64, r.muted) if r.slot_type == "master"
                  else self.page.icons.pixmap(r.icon_key, r.name, 64, grey=r.idle or r.muted))
            self.icon.setPixmap(pm)
            color = 0x4A4F59 if r.muted else self.page.app.controller._color(r)
            self.track.set_state(round(r.volume * 100) if not r.idle else 0, color, not r.idle)
            self.value.setText(value_text(r) + (f"  ·  {r.note}" if r.note and not r.idle else ""))
        if self.property("current") != on_console:
            self.setProperty("current", on_console)
            self.style().unpolish(self)
            self.style().polish(self)

    def _set_name(self, text: str) -> None:
        fm = self.name.fontMetrics()
        self.name.setText(fm.elidedText(text, Qt.TextElideMode.ElideRight, max(80, self.width() - 30)))
        self.name.setToolTip(text)

    def _dragged(self, value: int) -> None:
        page, idx = self.page.tabs.currentIndex(), self.index
        self.value.setText(f"{value}%")
        self.page.app.call(lambda: self.page.app.controller.set_from_window(page, idx, value))

    def _set(self, slot: dict) -> None:
        self.page.set_slot(self.index, slot)

    def _build_menu(self) -> None:
        m = self.menu
        m.clear()
        cfg = self.page.cfg
        m.addAction(QIcon(speaker_tile(20)), "Master volume", lambda: self._set({"type": "master"}))
        m.addAction("Any other app (fills in by itself)", lambda: self._set({"type": "auto"}))
        apps = m.addMenu("One app")
        fill_app_menu(apps, self.page.app, self.page.icons, lambda k: self._set({"type": "app", "app": k}))
        for kind, title, new_label in (("joined", "Joined apps", "New joined group…"),
                                       ("collection", "Collection", "New collection…")):
            sub = m.addMenu(title)
            for g in (cfg.joined if kind == "joined" else cfg.collections):
                sub.addAction(g["name"], lambda g=g, kind=kind: self._set({"type": kind, "id": g["id"]}))
            if sub.actions():
                sub.addSeparator()
            sub.addAction(new_label, lambda kind=kind: self._new_group(kind))
        m.addSeparator()
        m.addAction("Nothing", lambda: self._set({"type": "empty"}))

    def _new_group(self, kind: str) -> None:
        gid = self.page.win.groups[kind].create()
        if gid:
            self._set({"type": kind, "id": gid})
            self.page.win.show_group(kind, gid)


class ScreensStrip(QWidget):
    """What the console's screens are showing right now (the console sends them over USB)."""
    HEIGHT = 128

    def __init__(self) -> None:
        super().__init__()
        lay = QHBoxLayout(self)
        lay.setContentsMargins(0, 6, 0, 6)
        lay.setSpacing(10)
        title = QLabel("On the console")
        title.setObjectName("small")
        lay.addWidget(title)
        self.labels = [QLabel() for _ in range(NUM_FADERS + 1)]     # 0 = main screen, 1-4 = fader screens
        for i, lab in enumerate(self.labels):
            lab.setToolTip("Main screen" if i == 0 else f"Fader {i}")
            lab.setFixedHeight(self.HEIGHT)
            lay.addWidget(lab)
        self.note = hint("")
        lay.addWidget(self.note, 1)
        self.version = -1

    def message(self, text: str) -> None:
        for lab in self.labels:
            lab.hide()
        self.note.setText(text)
        self.note.show()
        self.version = -1

    def update_from(self, controller) -> None:
        if controller.screen_version == self.version:
            return
        self.version = controller.screen_version
        self.note.hide()
        screens = controller.screens
        for n, lab in enumerate(self.labels):
            item = screens.get(n)
            if not item:
                lab.hide()
                continue
            w, h, pixels = item
            img = QImage(pixels, w, h, w * 2, QImage.Format.Format_RGB16).copy()
            lab.setPixmap(QPixmap.fromImage(img).scaledToHeight(self.HEIGHT, Qt.TransformationMode.SmoothTransformation))
            lab.show()


class FadersPage(Page):
    def __init__(self, win: "MainWindow") -> None:
        super().__init__(win)
        lay = QVBoxLayout(self)
        lay.setContentsMargins(28, 24, 28, 20)
        lay.addWidget(heading("Faders"))
        lay.addWidget(hint("Choose what each fader controls. Make more pages to have more faders: press and "
                           "turn the knob on the console to flip between them."))
        lay.addSpacing(8)

        bar = QHBoxLayout()
        self.tabs = QTabBar()
        self.tabs.setExpanding(False)
        self.tabs.setMovable(True)
        self.tabs.currentChanged.connect(lambda _: self.live())
        self.tabs.tabMoved.connect(self._moved)
        self.tabs.tabBarDoubleClicked.connect(lambda _: self._rename())
        bar.addWidget(self.tabs, 1)
        for text, fn in (("Add page", self._add), ("Rename", self._rename), ("Remove", self._remove)):
            b = QPushButton(text)
            b.clicked.connect(fn)
            bar.addWidget(b)
        lay.addLayout(bar)

        self.where = QLabel()
        self.where.setObjectName("small")
        show = QPushButton("Show this page on the console")
        show.setObjectName("flat")
        show.clicked.connect(lambda: self.app.call(lambda: self.app.controller.go_to_page(self.tabs.currentIndex())))
        row = QHBoxLayout()
        row.addWidget(self.where)
        row.addStretch(1)
        row.addWidget(show)
        lay.addLayout(row)

        self.strip = ScreensStrip()
        lay.addWidget(self.strip)

        cards = QHBoxLayout()
        cards.setSpacing(12)
        self.cards = [FaderCard(self, i) for i in range(NUM_FADERS)]
        for c in self.cards:
            cards.addWidget(c)
        lay.addLayout(cards, 1)

        self.extra = QCheckBox("Put apps that aren't on any fader on extra pages after these")
        self.extra.toggled.connect(self._extra)
        self.show_screens = QCheckBox("Show the console's screens here (over USB)")
        self.show_screens.toggled.connect(self._show_screens)
        lay.addSpacing(6)
        bottom = QHBoxLayout()
        bottom.addWidget(self.extra)
        bottom.addStretch(1)
        bottom.addWidget(self.show_screens)
        lay.addLayout(bottom)
        self.reload()

    def reload(self) -> None:
        cur = max(0, self.tabs.currentIndex())
        self.tabs.blockSignals(True)
        while self.tabs.count():
            self.tabs.removeTab(0)
        for p in self.cfg.pages:
            self.tabs.addTab(p["name"])
        self.tabs.setCurrentIndex(min(cur, self.tabs.count() - 1))
        self.tabs.blockSignals(False)
        self.extra.blockSignals(True)
        self.extra.setChecked(self.cfg.extra_pages)
        self.extra.blockSignals(False)
        self.show_screens.blockSignals(True)
        self.show_screens.setChecked(self.cfg.show_screens)
        self.show_screens.blockSignals(False)
        self.live()

    def current_faders(self) -> list[dict]:
        return self.cfg.pages[max(0, self.tabs.currentIndex())]["faders"]

    def live(self) -> None:
        snap = self.app.controller.snapshot
        idx = max(0, self.tabs.currentIndex())
        page = snap.pages[idx] if idx < len(snap.pages) and not snap.pages[idx].extra else None
        on_console = snap.attached and snap.page == idx
        for i, card in enumerate(self.cards):
            card.show_state(page.faders[i] if page else None, on_console)
        extra = sum(1 for p in snap.pages if p.extra)
        if snap.attached and snap.pages:
            shown = snap.pages[min(snap.page, len(snap.pages) - 1)].name
            text = f"The console is showing: {shown} (page {snap.page + 1} of {len(snap.pages)})"
        else:
            text = "The console isn't connected. You can still set things up."
        if extra:
            text += f"  ·  {extra} extra page{'s' if extra > 1 else ''} of other apps"
        self.where.setText(text)
        self._live_strip(snap)

    def _live_strip(self, snap) -> None:
        if not (self.cfg.show_screens and snap.attached):
            self.strip.hide()
            return
        self.strip.show()
        if self.app.transport_kind != "usb":
            self.strip.message("The screen preview works when the console is plugged in over USB.")
        elif not self.app.controller.screens:
            self.strip.message("Waiting for the console's screens… (this needs console firmware 0.3 or newer)"
                               if not snap.settings_loaded else "Waiting for the console's screens…")
        else:
            self.strip.update_from(self.app.controller)

    def preview_wanted(self) -> bool:
        return self.cfg.show_screens and self.app.transport_kind == "usb"

    def _show_screens(self, on: bool) -> None:
        self.cfg.show_screens = on
        self.save()
        self.live()

    def set_slot(self, index: int, slot: dict) -> None:
        pages = copy.deepcopy(self.cfg.pages)
        pages[max(0, self.tabs.currentIndex())]["faders"][index] = slot
        self.cfg.pages = pages
        self.save()
        self.live()

    def _add(self) -> None:
        name, ok = QInputDialog.getText(self, "Add page", "Name of the page (shown on the console):",
                                        text=f"Page {len(self.cfg.pages) + 1}")
        if ok:
            self.cfg.pages = [*copy.deepcopy(self.cfg.pages),
                              {"name": name.strip() or f"Page {len(self.cfg.pages) + 1}",
                               "faders": [{"type": "empty"} for _ in range(NUM_FADERS)]}]
            self.save()
            self.reload()
            self.tabs.setCurrentIndex(self.tabs.count() - 1)

    def _rename(self) -> None:
        i = self.tabs.currentIndex()
        if i < 0:
            return
        name, ok = QInputDialog.getText(self, "Rename page", "Name of the page:", text=self.cfg.pages[i]["name"])
        if ok and name.strip():
            pages = copy.deepcopy(self.cfg.pages)
            pages[i]["name"] = name.strip()
            self.cfg.pages = pages
            self.save()
            self.reload()

    def _remove(self) -> None:
        i = self.tabs.currentIndex()
        if i < 0 or len(self.cfg.pages) <= 1:
            QMessageBox.information(self, "Remove page", "There has to be at least one page.")
            return
        if QMessageBox.question(self, "Remove page", f"Remove the page “{self.cfg.pages[i]['name']}”?") \
                != QMessageBox.StandardButton.Yes:
            return
        pages = copy.deepcopy(self.cfg.pages)
        del pages[i]
        self.cfg.pages = pages
        self.save()
        self.reload()

    def _moved(self, a: int, b: int) -> None:
        pages = copy.deepcopy(self.cfg.pages)
        pages.insert(b, pages.pop(a))
        self.cfg.pages = pages
        self.save()
        self.live()

    def _extra(self, on: bool) -> None:
        self.cfg.extra_pages = on
        self.save()


# ------------------------------------------------------------------------------- joined apps / collections

class GroupsPage(Page):
    def __init__(self, win: "MainWindow", kind: str) -> None:
        super().__init__(win)
        self.kind = kind
        coll = kind == "collection"
        lay = QVBoxLayout(self)
        lay.setContentsMargins(28, 24, 28, 20)
        lay.addWidget(heading("Collections" if coll else "Joined apps"))
        lay.addWidget(hint(
            "A fader set to a collection controls whichever of its apps is running, e.g. the game you're "
            "playing. If several are running, the one started last wins. Games in the usual game folders "
            "(Steam, Epic, Riot…) are found by themselves."
            if coll else
            "Apps joined together move as one: the fader sets all of them to the same volume, and muting "
            "mutes them all. Handy for e.g. Discord and your game's voice chat, or two music players."))
        lay.addSpacing(8)

        body = QHBoxLayout()
        left = QVBoxLayout()
        self.list = QListWidget()
        self.list.setFixedWidth(220)
        self.list.currentRowChanged.connect(self._select)
        left.addWidget(self.list, 1)
        row = QHBoxLayout()
        new = QPushButton("New")
        new.clicked.connect(lambda: self._new_and_select())
        self.delete = QPushButton("Delete")
        self.delete.clicked.connect(self._delete)
        row.addWidget(new)
        row.addWidget(self.delete)
        left.addLayout(row)
        body.addLayout(left)
        body.addSpacing(16)

        self.editor = QWidget()
        ed = QVBoxLayout(self.editor)
        ed.setContentsMargins(0, 0, 0, 0)
        grid = QGridLayout()
        grid.addWidget(QLabel("Name"), 0, 0)
        self.name = QLineEdit()
        self.name.setPlaceholderText("Shown on the console")
        self.name.editingFinished.connect(self._rename)
        grid.addWidget(self.name, 0, 1)
        grid.addWidget(QLabel("Colour"), 1, 0)
        self.color = ColorButton()
        self.color.changed.connect(lambda c: self._update(color=c))
        grid.addWidget(self.color, 1, 1, Qt.AlignmentFlag.AlignLeft)
        grid.setColumnStretch(1, 1)
        ed.addLayout(grid)

        ed.addSpacing(8)
        ed.addWidget(QLabel("Apps"))
        self.apps = QListWidget()
        self.apps.setIconSize(QSize(24, 24))
        self.apps.setSelectionMode(QAbstractItemView.SelectionMode.ExtendedSelection)
        ed.addWidget(self.apps, 2)
        row = QHBoxLayout()
        add = QPushButton("Add app")
        self.add_menu = QMenu(self)
        self.add_menu.aboutToShow.connect(self._build_add_menu)
        add.setMenu(self.add_menu)
        rem = QPushButton("Remove")
        rem.clicked.connect(self._remove_apps)
        row.addWidget(add)
        row.addWidget(rem)
        row.addStretch(1)
        ed.addLayout(row)

        self.folders = None
        if coll:
            ed.addSpacing(8)
            ed.addWidget(QLabel("Also count any program in these folders"))
            self.folders = QListWidget()
            self.folders.itemChanged.connect(lambda _: self._folders_changed())
            ed.addWidget(self.folders, 1)
            row = QHBoxLayout()
            for text, fn in (("Add folder…", self._add_folder), ("Add text…", self._add_folder_text),
                             ("Remove", self._remove_folder), ("Add the usual game folders", self._game_folders)):
                b = QPushButton(text)
                b.clicked.connect(fn)
                row.addWidget(b)
            row.addStretch(1)
            ed.addLayout(row)

        ed.addSpacing(6)
        self.running = QLabel()
        self.running.setObjectName("small")
        self.used = QLabel()
        self.used.setObjectName("small")
        ed.addWidget(self.running)
        ed.addWidget(self.used)
        body.addWidget(self.editor, 1)
        lay.addLayout(body, 1)
        self.reload()

    # data
    def groups(self) -> list[dict]:
        return self.cfg.collections if self.kind == "collection" else self.cfg.joined

    def set_groups(self, groups: list[dict]) -> None:
        if self.kind == "collection":
            self.cfg.collections = groups
        else:
            self.cfg.joined = groups
        self.save()

    def current(self) -> dict | None:
        i = self.list.currentRow()
        g = self.groups()
        return g[i] if 0 <= i < len(g) else None

    def _update(self, **changes) -> None:
        cur = self.current()
        if cur is None:
            return
        groups = copy.deepcopy(self.groups())
        for g in groups:
            if g["id"] == cur["id"]:
                g.update(changes)
        self.set_groups(groups)
        self._fill_editor()

    def create(self) -> str:
        noun = "collection" if self.kind == "collection" else "group"
        name, ok = QInputDialog.getText(self, f"New {noun}", "Name (shown on the console):",
                                        text="Games" if self.kind == "collection" and not self.groups() else "")
        if not ok:
            return ""
        g = {"id": new_id("c" if self.kind == "collection" else "j"), "name": name.strip() or f"New {noun}",
             "apps": [], "color": ""}
        if self.kind == "collection":
            g["folders"] = []
        self.set_groups([*copy.deepcopy(self.groups()), g])
        self.reload()
        return g["id"]

    def _new_and_select(self) -> None:
        gid = self.create()
        if gid:
            self.select(gid)

    def select(self, gid: str) -> None:
        self.reload()
        for i, g in enumerate(self.groups()):
            if g["id"] == gid:
                self.list.setCurrentRow(i)

    def _delete(self) -> None:
        cur = self.current()
        if cur is None:
            return
        if QMessageBox.question(self, "Delete", f"Delete “{cur['name']}”? Faders set to it will be emptied.") \
                != QMessageBox.StandardButton.Yes:
            return
        self.set_groups([g for g in copy.deepcopy(self.groups()) if g["id"] != cur["id"]])
        pages = copy.deepcopy(self.cfg.pages)
        for p in pages:
            p["faders"] = [{"type": "empty"} if f.get("type") == self.kind and f.get("id") == cur["id"] else f
                           for f in p["faders"]]
        self.cfg.pages = pages
        self.save()
        self.reload()

    # ui
    def reload(self) -> None:
        row = self.list.currentRow()
        self.list.blockSignals(True)
        self.list.clear()
        for g in self.groups():
            self.list.addItem(g["name"])
        self.list.blockSignals(False)
        if self.list.count():
            self.list.setCurrentRow(min(max(row, 0), self.list.count() - 1))
        self._fill_editor()

    def _select(self, _row: int) -> None:
        self._fill_editor()

    def _fill_editor(self) -> None:
        g = self.current()
        self.editor.setEnabled(g is not None)
        self.delete.setEnabled(g is not None)
        if g is None:
            self.name.setText("")
            self.apps.clear()
            if self.folders is not None:
                self.folders.clear()
            self.running.setText("Make one with New.")
            self.used.setText("")
            return
        if self.list.currentItem() and self.list.currentItem().text() != g["name"]:
            self.list.currentItem().setText(g["name"])
        if not self.name.hasFocus():
            self.name.setText(g["name"])
        self.color.set_hex(g.get("color", ""))
        self.apps.clear()
        for key in g["apps"]:
            name = self.cfg.app_name(key)
            item = QListWidgetItem(QIcon(self.icons.pixmap(key, name, 24)), f"{name}   ({key})")
            item.setData(Qt.ItemDataRole.UserRole, key)
            self.apps.addItem(item)
        if self.folders is not None:
            self.folders.blockSignals(True)
            self.folders.clear()
            for f in g.get("folders", []):
                item = QListWidgetItem(f)
                item.setFlags(item.flags() | Qt.ItemFlag.ItemIsEditable)
                self.folders.addItem(item)
            self.folders.blockSignals(False)
        places = [f"{p['name']} → fader {i + 1}" for p in self.cfg.pages for i, f in enumerate(p["faders"])
                  if f.get("type") == self.kind and f.get("id") == g["id"]]
        self.used.setText("On " + ", ".join(places) if places else
                          "Not on a fader yet: choose it under Faders → Change…")
        self.live()

    def live(self) -> None:
        g = self.current()
        if g is None:
            return
        snap = self.app.controller.snapshot
        if self.kind == "collection":
            s = collection_pick(g, snap.sessions, {h.lower() for h in self.cfg.hidden}, self.app.controller.appeared)
            self.running.setText(f"Running now: {self.cfg.app_name(s.key, s.name)}" if s else "Running now: none")
        else:
            on = [self.cfg.app_name(k) for k in g["apps"] if k in snap.sessions]
            self.running.setText("Running now: " + (", ".join(on) if on else "none"))

    def _build_add_menu(self) -> None:
        self.add_menu.clear()
        g = self.current()
        if g is None:
            return
        fill_app_menu(self.add_menu, self.app, self.icons,
                      lambda k: self._update(apps=[*g["apps"], k]) if k not in g["apps"] else None,
                      exclude=set(g["apps"]))

    def _remove_apps(self) -> None:
        g = self.current()
        if g is None:
            return
        gone = {i.data(Qt.ItemDataRole.UserRole) for i in self.apps.selectedItems()}
        if gone:
            self._update(apps=[a for a in g["apps"] if a not in gone])

    def _rename(self) -> None:
        g = self.current()
        if g and self.name.text().strip() and self.name.text().strip() != g["name"]:
            self._update(name=self.name.text().strip())
            self.list.currentItem().setText(self.name.text().strip())

    def _folders_changed(self) -> None:
        items = [self.folders.item(i).text().strip() for i in range(self.folders.count())]
        self._update(folders=[f for f in items if f])

    def _add_folder(self) -> None:
        g = self.current()
        path = QFileDialog.getExistingDirectory(self, "Folder with games in it")
        if g and path:
            self._update(folders=[*g.get("folders", []), path])

    def _add_folder_text(self) -> None:
        g = self.current()
        text, ok = QInputDialog.getText(self, "Add folder name",
                                        "Any program whose path contains this counts, e.g. steamapps")
        if g and ok and text.strip():
            self._update(folders=[*g.get("folders", []), text.strip()])

    def _remove_folder(self) -> None:
        g = self.current()
        if g is None or self.folders.currentRow() < 0:
            return
        folders = list(g.get("folders", []))
        del folders[self.folders.currentRow()]
        self._update(folders=folders)

    def _game_folders(self) -> None:
        g = self.current()
        if g:
            have = {f.lower() for f in g.get("folders", [])}
            self._update(folders=[*g.get("folders", []), *(f for f in DEFAULT_GAME_FOLDERS if f.lower() not in have)])


# ------------------------------------------------------------------------------- apps

class AppsPage(Page):
    COLS = ["App", "Program", "Now", "Name on the console", "Colour", "Keep off\n“any app” faders"]

    def __init__(self, win: "MainWindow") -> None:
        super().__init__(win)
        lay = QVBoxLayout(self)
        lay.setContentsMargins(28, 24, 28, 20)
        lay.addWidget(heading("Apps"))
        lay.addWidget(hint("Every app that has played sound while Fader Console was running. Give apps a "
                           "shorter name or their own colour, or keep ones you never want on a fader "
                           "(like system sounds) off the “any other app” faders."))
        lay.addSpacing(8)
        self.table = QTableWidget(0, len(self.COLS))
        self.table.setHorizontalHeaderLabels(self.COLS)
        self.table.verticalHeader().setVisible(False)
        self.table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        h = self.table.horizontalHeader()
        h.setSectionResizeMode(0, QHeaderView.ResizeMode.Stretch)
        for c in range(1, len(self.COLS)):
            h.setSectionResizeMode(c, QHeaderView.ResizeMode.ResizeToContents)
        self.table.verticalHeader().setDefaultSectionSize(40)
        lay.addWidget(self.table, 1)
        row = QHBoxLayout()
        add = QPushButton("Add program…")
        add.clicked.connect(self._add)
        forget = QPushButton("Forget selected")
        forget.clicked.connect(self._forget)
        row.addWidget(add)
        row.addWidget(forget)
        row.addStretch(1)
        lay.addLayout(row)
        self._keys: list[str] = []
        self.reload()

    def _sorted_keys(self) -> list[str]:
        return sorted(self.cfg.known_apps, key=lambda k: self.cfg.app_name(k).lower())

    def reload(self) -> None:
        self._keys = self._sorted_keys()
        self.table.setRowCount(len(self._keys))
        for r, key in enumerate(self._keys):
            info = self.cfg.known_apps.get(key, {})
            name = info.get("name") or key
            item = QTableWidgetItem(QIcon(self.icons.pixmap(key, name, 28)), name)
            self.table.setItem(r, 0, item)
            prog = QTableWidgetItem(key)
            prog.setToolTip(info.get("path", ""))
            self.table.setItem(r, 1, prog)
            self.table.setItem(r, 2, QTableWidgetItem(""))
            edit = QLineEdit(self.cfg.names.get(key, ""))
            edit.setPlaceholderText(name)
            edit.editingFinished.connect(lambda key=key, e=edit: self._name(key, e.text()))
            self.table.setCellWidget(r, 3, edit)
            col = ColorButton()
            col.set_hex(self.cfg.colors.get(key, ""))
            col.changed.connect(lambda c, key=key: self._color(key, c))
            self.table.setCellWidget(r, 4, col)
            box = QCheckBox()
            box.setChecked(key in {h.lower() for h in self.cfg.hidden})
            box.toggled.connect(lambda on, key=key: self._hide(key, on))
            holder = QWidget()
            hl = QHBoxLayout(holder)
            hl.setContentsMargins(0, 0, 0, 0)
            hl.addWidget(box, 0, Qt.AlignmentFlag.AlignCenter)
            self.table.setCellWidget(r, 5, holder)
        self.live()

    def live(self) -> None:
        if self._keys != self._sorted_keys():
            self.reload()
            return
        sessions = self.app.controller.snapshot.sessions
        for r, key in enumerate(self._keys):
            s = sessions.get(key)
            text = "not running" if s is None else ("muted" if s.muted else f"{round(s.volume * 100)}%")
            item = self.table.item(r, 2)
            if item and item.text() != text:
                item.setText(text)
            icon_item = self.table.item(r, 0)
            if icon_item is not None and self.app.controller.icons.get(key) is not None \
                    and not icon_item.data(Qt.ItemDataRole.UserRole):
                icon_item.setIcon(QIcon(self.icons.pixmap(key, icon_item.text(), 28)))
                icon_item.setData(Qt.ItemDataRole.UserRole, True)

    def _name(self, key: str, text: str) -> None:
        names = dict(self.cfg.names)
        if text.strip():
            names[key] = text.strip()
        else:
            names.pop(key, None)
        if names != self.cfg.names:
            self.cfg.names = names
            self.save()

    def _color(self, key: str, hexcol: str) -> None:
        colors = dict(self.cfg.colors)
        if hexcol:
            colors[key] = hexcol
        else:
            colors.pop(key, None)
        self.cfg.colors = colors
        self.save()

    def _hide(self, key: str, on: bool) -> None:
        hidden = [h for h in self.cfg.hidden if h.lower() != key]
        if on:
            hidden.append(key)
        self.cfg.hidden = hidden
        self.save()

    def _add(self) -> None:
        from .common import ask_program
        key = ask_program(self)
        if key and key not in self.cfg.known_apps:
            self.cfg.known_apps = {**self.cfg.known_apps, key: {"name": key.rsplit(".", 1)[0].title(), "path": "",
                                                                "icon": ""}}
            self.save()
            self.reload()

    def _forget(self) -> None:
        rows = sorted({i.row() for i in self.table.selectedIndexes()})
        keys = [self._keys[r] for r in rows if r < len(self._keys)]
        if not keys:
            return
        self.cfg.known_apps = {k: v for k, v in self.cfg.known_apps.items() if k not in keys}
        self.cfg.names = {k: v for k, v in self.cfg.names.items() if k not in keys}
        self.cfg.colors = {k: v for k, v in self.cfg.colors.items() if k not in keys}
        self.save()
        self.reload()


# ------------------------------------------------------------------------------- console

MAIN_SCREENS = [("0", "3.2\" · 240×320 (ILI9341)"), ("1", "3.5\" · 320×480 (ST7796)")]


def _console_note(page: "Page", snap, started: float) -> str:
    """Why the console's settings can't be shown, or "" when they can."""
    if not snap.attached:
        return "Connect the console to change these."
    if snap.restarting:
        return "The console is restarting…"
    if not snap.settings_loaded:
        if time.monotonic() - started > 4:
            return ("The console's firmware is too old for this. Update it from the console's menu "
                    "(hold the encoder → Check for updates).")
        return "Reading the console's settings…"
    return ""


class ConsoleSettingsBox(QWidget):
    """The console's own settings, changed over the USB / Bluetooth link."""

    def __init__(self, page: "ConsolePage") -> None:
        super().__init__()
        self.app = page.app
        self.shown: dict[str, str] = {}
        self.timers: dict[str, QTimer] = {}
        self.attached_at = 0.0
        lay = QVBoxLayout(self)
        lay.setContentsMargins(0, 0, 0, 0)
        self.note = hint("")
        lay.addWidget(self.note)
        self.form = QWidget()
        grid = QGridLayout(self.form)
        grid.setContentsMargins(0, 4, 0, 0)
        grid.setHorizontalSpacing(14)
        grid.setColumnStretch(1, 1)
        rows = 0

        def add(label: str, widget: QWidget) -> None:
            nonlocal rows
            if label:
                grid.addWidget(QLabel(label), rows, 0)
                grid.addWidget(widget, rows, 1)
            else:
                grid.addWidget(widget, rows, 0, 1, 2)
            rows += 1

        self.backlight = self._slider("backlight", 10, 255)
        add("Screen brightness", self.backlight)
        self.main = QComboBox()
        for value, text in MAIN_SCREENS:
            self.main.addItem(text, value)
        self.main.currentIndexChanged.connect(self._main_screen)
        add("Main screen", self.main)
        self.checks: dict[str, QCheckBox] = {}
        for key, text in (("mainInvert", "Main screen colours inverted (3.5\" IPS screens usually need this)"),
                          ("mainFlip", "Main screen upside down"),
                          ("faderInvert", "Fader screen colours inverted (most 0.96\" screens need this)")):
            add("", self._check(key, text))
        self.leds = self._spin("ledCount", 0, 200)
        add("RGB LEDs on the strip", self.leds)
        self.led_bright = self._slider("ledBrightness", 0, 255)
        add("LED brightness", self.led_bright)
        self.enc = self._spin("encSteps", 1, 8)
        self.enc.setToolTip("4 for most EC11 encoders; 2 if it skips")
        add("Encoder steps per click", self.enc)
        add("", self._check("bluetooth", "Bluetooth link to the PC"))
        add("", self._check("autoUpdate", "Install console firmware updates automatically"))
        lay.addWidget(self.form)
        self.widgets: dict[str, QWidget] = {"backlight": self.backlight, "ledBrightness": self.led_bright,
                                            "ledCount": self.leds, "encSteps": self.enc, **self.checks}

    # building blocks: each sends its value to the console a moment after it stops changing
    def _later(self, key: str, value_fn) -> None:
        t = self.timers.get(key)
        if t is None:
            t = QTimer(self)
            t.setSingleShot(True)
            t.setInterval(350)
            t.timeout.connect(lambda: self._send(key, value_fn()))
            self.timers[key] = t
        t.start()

    def _slider(self, key: str, lo: int, hi: int) -> QSlider:
        s = QSlider(Qt.Orientation.Horizontal)
        s.setRange(lo, hi)
        s.valueChanged.connect(lambda _: self._later(key, s.value))
        return s

    def _spin(self, key: str, lo: int, hi: int) -> QSpinBox:
        s = QSpinBox()
        s.setRange(lo, hi)
        s.setMaximumWidth(110)
        s.valueChanged.connect(lambda _: self._later(key, s.value))
        return s

    def _check(self, key: str, text: str) -> QCheckBox:
        c = QCheckBox(text)
        c.toggled.connect(lambda on: self._toggled(key, on))
        self.checks[key] = c
        return c

    def _toggled(self, key: str, on: bool) -> None:
        if key == "bluetooth" and not on and self.app.transport_kind == "ble":
            if QMessageBox.question(self, "Bluetooth", "You're connected over Bluetooth, so turning it off "
                                    "disconnects this PC until the console is plugged in over USB. Turn it off?") \
                    != QMessageBox.StandardButton.Yes:
                self.shown.pop(key, None)        # put the tick back on the next refresh
                return
        self._send(key, on)

    def _main_screen(self, _index: int) -> None:
        value = self.main.currentData()
        if value == self.shown.get("mainScreen"):
            return
        if QMessageBox.question(self, "Main screen", "The console restarts to switch its main screen. "
                                "Switch now?") != QMessageBox.StandardButton.Yes:
            self.shown.pop("mainScreen", None)
            return
        self._send("mainScreen", value)

    def _send(self, key: str, value) -> None:
        self.shown[key] = str(int(value) if isinstance(value, bool) else value)
        self.app.call(lambda: self.app.controller.change_setting(key, value))

    # ------------------------------------------------------------ showing the console's values
    def update_from(self, snap) -> None:
        if not snap.attached:
            self.attached_at = 0.0
            self.shown.clear()
        elif not self.attached_at:
            self.attached_at = time.monotonic()
        note = _console_note(self, snap, self.attached_at)
        self.note.setText(note)
        self.note.setVisible(bool(note))
        self.form.setVisible(not note)
        if note:
            return
        for key, value in snap.console_settings.items():
            if self.shown.get(key) == value or (key in self.timers and self.timers[key].isActive()):
                continue
            w = self.widgets.get(key) if key != "mainScreen" else self.main
            if w is None:
                continue
            w.blockSignals(True)
            try:
                if isinstance(w, QCheckBox):
                    w.setChecked(value == "1")
                elif isinstance(w, QComboBox):
                    w.setCurrentIndex(max(0, w.findData(value)))
                elif isinstance(w, (QSlider, QSpinBox)) and not w.hasFocus() and not getattr(w, "isSliderDown", lambda: False)():
                    w.setValue(int(value or 0))
                else:
                    continue
            except ValueError:
                continue
            finally:
                w.blockSignals(False)
            self.shown[key] = value


class SmartHomeBox(QWidget):
    """Home Assistant address, token and which areas show on the console (smart home mode)."""

    def __init__(self, page: "ConsolePage") -> None:
        super().__init__()
        self.app = page.app
        self.attached_at = 0.0
        self.areas_shown: tuple | None = None
        self.hidden_shown: str | None = None
        self.areas_edited = False
        lay = QVBoxLayout(self)
        lay.setContentsMargins(0, 0, 0, 0)
        self.note = hint("")
        lay.addWidget(self.note)
        self.form = QWidget()
        f = QVBoxLayout(self.form)
        f.setContentsMargins(0, 0, 0, 0)
        self.status = QLabel()
        self.status.setObjectName("small")
        f.addWidget(self.status)
        grid = QGridLayout()
        grid.setHorizontalSpacing(14)
        grid.setColumnStretch(1, 1)
        self.url = QLineEdit()
        self.url.setPlaceholderText("http://homeassistant.local:8123")
        self.token = QLineEdit()
        self.token.setEchoMode(QLineEdit.EchoMode.Password)
        grid.addWidget(QLabel("Home Assistant address"), 0, 0)
        grid.addWidget(self.url, 0, 1)
        grid.addWidget(QLabel("Long-lived access token"), 1, 0)
        grid.addWidget(self.token, 1, 1)
        f.addLayout(grid)
        f.addWidget(hint("Make a token in Home Assistant: your profile → Security → Long-lived access tokens."))
        f.addSpacing(6)
        f.addWidget(QLabel("Areas shown on the console"))
        self.list = QListWidget()
        self.list.setMinimumHeight(110)
        self.list.setMaximumHeight(220)
        self.list.itemChanged.connect(self._area_ticked)
        f.addWidget(self.list)
        row = QHBoxLayout()
        save = QPushButton("Save smart home settings")
        save.setObjectName("primary")
        save.clicked.connect(self._save)
        refresh = QPushButton("Refresh areas")
        refresh.clicked.connect(lambda: self.app.call(self.app.controller.reload_console_settings))
        row.addWidget(save)
        row.addWidget(refresh)
        row.addStretch(1)
        f.addLayout(row)
        lay.addWidget(self.form)

    def _area_ticked(self, _item) -> None:
        self.areas_edited = True

    def _hidden_now(self) -> str:
        ids = []
        for i in range(self.list.count()):
            it = self.list.item(i)
            aid = it.data(Qt.ItemDataRole.UserRole)
            if aid and it.checkState() != Qt.CheckState.Checked:
                ids.append(aid)
        return ",".join(ids)

    def _save(self) -> None:
        snap = self.app.controller.snapshot
        changes = []
        url = self.url.text().strip()
        if url != snap.console_settings.get("haUrl", ""):
            changes.append(("haUrl", url))
        if self.token.text().strip():
            changes.append(("haToken", self.token.text().strip()))
            self.token.clear()
        if self.areas_edited:
            hidden = self._hidden_now()
            if hidden != snap.console_settings.get("hiddenAreas", ""):
                changes.append(("hiddenAreas", hidden))
            self.areas_edited = False

        async def send_all():
            for key, value in changes:
                await self.app.controller.change_setting(key, value)
        if changes:
            self.app.call(send_all)

    def update_from(self, snap) -> None:
        if not snap.attached:
            self.attached_at = 0.0
            self.areas_shown = None
        elif not self.attached_at:
            self.attached_at = time.monotonic()
        note = _console_note(self, snap, self.attached_at)
        self.note.setText(note)
        self.note.setVisible(bool(note))
        self.form.setVisible(not note)
        if note:
            return
        cs, info = snap.console_settings, snap.console_info
        ha = {"online": "connected", "offline": "can't reach it right now", "off": "not set up"}.get(
            info.get("ha", ""), "…")
        wifi = info.get("wifi", "-")
        wifi_text = "not connected" if wifi in ("", "-") else f"{wifi} ({info.get('ip', '')})"
        self.status.setText(f"Home Assistant: {ha}   ·   Console Wi-Fi: {wifi_text}")
        if not self.url.hasFocus() and self.url.text() != cs.get("haUrl", "") and not self.url.isModified():
            self.url.setText(cs.get("haUrl", ""))
        self.token.setPlaceholderText("(saved: leave blank to keep it)" if cs.get("haToken") == "1"
                                      else "paste the token here")
        hidden = cs.get("hiddenAreas", "")
        if not self.areas_edited and (snap.areas != self.areas_shown or hidden != self.hidden_shown):
            self.areas_shown, self.hidden_shown = snap.areas, hidden
            hide = set(filter(None, hidden.split(",")))
            self.list.blockSignals(True)
            self.list.clear()
            for aid, _was_hidden, name in snap.areas:
                it = QListWidgetItem(name)
                it.setData(Qt.ItemDataRole.UserRole, aid)
                it.setFlags(it.flags() | Qt.ItemFlag.ItemIsUserCheckable)
                it.setCheckState(Qt.CheckState.Unchecked if aid in hide else Qt.CheckState.Checked)
                self.list.addItem(it)
            if not snap.areas:
                it = QListWidgetItem("No areas yet: the console lists them once it's connected to Home Assistant.")
                it.setFlags(Qt.ItemFlag.NoItemFlags)
                self.list.addItem(it)
            self.list.blockSignals(False)


class ConsolePage(Page):
    def __init__(self, win: "MainWindow") -> None:
        super().__init__(win)
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        inner = QWidget()
        scroll.setWidget(inner)
        outer.addWidget(scroll)
        lay = QVBoxLayout(inner)
        lay.setContentsMargins(28, 24, 28, 20)
        lay.addWidget(heading("Console"))
        self.state = QLabel()
        self.state.setWordWrap(True)
        lay.addWidget(self.state)
        lay.addSpacing(12)

        lay.addWidget(QLabel("<b>Connection</b>"))
        self.modes = QButtonGroup(self)
        for i, (value, text) in enumerate((("auto", "Automatic: USB, then Bluetooth"),
                                            ("usb", "USB only"), ("ble", "Bluetooth only"))):
            rb = QRadioButton(text)
            rb.setProperty("value", value)
            self.modes.addButton(rb, i)
            lay.addWidget(rb)
        self.modes.buttonClicked.connect(self._mode)
        self.use_ble = QCheckBox("In automatic mode, use Bluetooth when USB isn't plugged in")
        self.use_ble.toggled.connect(self._use_ble)
        lay.addWidget(self.use_ble)
        row = QHBoxLayout()
        rec = QPushButton("Reconnect")
        rec.clicked.connect(self.app.reconnect)
        forget = QPushButton("Forget Bluetooth console")
        forget.clicked.connect(self._forget_ble)
        row.addWidget(rec)
        row.addWidget(forget)
        row.addStretch(1)
        lay.addLayout(row)
        lay.addWidget(hint("Over Bluetooth the console only talks to the first PC that connects. To move it to "
                           "another PC, use “Pair new PC” in the console's menu (hold the encoder)."))
        lay.addSpacing(16)

        lay.addWidget(QLabel("<b>Console settings</b>"))
        self.settings_box = ConsoleSettingsBox(self)
        lay.addWidget(self.settings_box)
        lay.addSpacing(16)

        lay.addWidget(QLabel("<b>Smart home</b>"))
        self.home_box = SmartHomeBox(self)
        lay.addWidget(self.home_box)
        lay.addSpacing(16)

        lay.addWidget(QLabel("<b>Knob and buttons</b>"))
        knob_row = QHBoxLayout()
        knob_row.addWidget(QLabel("Knob"))
        self.knob = QComboBox()
        self.knob.addItem("Turn: master volume · press and turn: pages", "master")
        self.knob.addItem("Turn: pages · press and turn: master volume", "pages")
        self.knob.currentIndexChanged.connect(self._knob)
        knob_row.addWidget(self.knob, 1)
        knob_row.addSpacing(12)
        knob_row.addWidget(QLabel("Master volume per click"))
        self.knob_step = QSpinBox()
        self.knob_step.setRange(1, 10)
        self.knob_step.setSuffix(" %")
        self.knob_step.setMaximumWidth(110)
        self.knob_step.valueChanged.connect(self._knob_step)
        knob_row.addWidget(self.knob_step)
        lay.addLayout(knob_row)
        lay.addWidget(hint("Clicking the knob mutes the master volume. Holding it (without turning) opens the "
                           "console's menu. Buttons 1–4 mute and unmute what's on the fader above them."))
        grid = QGridLayout()
        self.combos: dict[str, QComboBox] = {}
        for i, n in enumerate(range(5, 13)):
            grid.addWidget(QLabel(f"Button {n}"), i // 2, (i % 2) * 2)
            cb = QComboBox()
            for value, text in BUTTON_ACTIONS:
                cb.addItem(text, value)
            cb.currentIndexChanged.connect(lambda _, n=n, cb=cb: self._button(n, cb.currentData()))
            grid.addWidget(cb, i // 2, (i % 2) * 2 + 1)
            self.combos[str(n)] = cb
        grid.setColumnStretch(1, 1)
        grid.setColumnStretch(3, 1)
        lay.addLayout(grid)
        lay.addSpacing(16)

        lay.addWidget(QLabel("<b>This PC</b>"))
        self.autostart = QCheckBox("Start Fader Console when I log in")
        self.autostart.toggled.connect(self._autostart)
        lay.addWidget(self.autostart)
        lay.addStretch(1)
        self.reload()

    def reload(self) -> None:
        for b in self.modes.buttons():
            b.setChecked(b.property("value") == self.cfg.transport)
        self.use_ble.blockSignals(True)
        self.use_ble.setChecked(self.cfg.use_bluetooth)
        self.use_ble.blockSignals(False)
        for n, cb in self.combos.items():
            cb.blockSignals(True)
            idx = cb.findData(self.cfg.buttons.get(n, ""))
            cb.setCurrentIndex(max(0, idx))
            cb.blockSignals(False)
        self.knob.blockSignals(True)
        self.knob.setCurrentIndex(max(0, self.knob.findData(self.cfg.knob)))
        self.knob.blockSignals(False)
        self.knob_step.blockSignals(True)
        self.knob_step.setValue(int(self.cfg.knob_step or 2))
        self.knob_step.blockSignals(False)
        self.autostart.blockSignals(True)
        try:
            self.autostart.setChecked(autostart.enabled())
        except Exception:
            self.autostart.setEnabled(False)
        self.autostart.blockSignals(False)
        self.live()

    def live(self) -> None:
        snap = self.app.controller.snapshot
        lines = [self.app.status]
        if snap.console_version:
            lines.append(f"Console firmware {snap.console_version}")
        if snap.attached and snap.mode == "home":
            lines.append("The console is in smart home mode: switch it to PC volume in its menu.")
        self.state.setText("\n".join(lines))
        self.settings_box.update_from(snap)
        self.home_box.update_from(snap)

    def _mode(self, button) -> None:
        self.cfg.transport = button.property("value")
        self.save()
        self.app.reconnect()

    def _use_ble(self, on: bool) -> None:
        self.cfg.use_bluetooth = on
        self.save()
        self.app.reconnect()

    def _forget_ble(self) -> None:
        self.cfg.ble_address = ""
        self.save()
        self.app.reconnect()

    def _button(self, n: str, action: str) -> None:
        buttons = dict(self.cfg.buttons)
        if action:
            buttons[str(n)] = action
        else:
            buttons.pop(str(n), None)
        self.cfg.buttons = buttons
        self.save()

    def _knob(self, _index: int) -> None:
        self.cfg.knob = self.knob.currentData()
        self.save()

    def _knob_step(self, value: int) -> None:
        self.cfg.knob_step = value
        self.save()

    def _autostart(self, on: bool) -> None:
        try:
            autostart.set_enabled(on)
        except Exception as e:
            QMessageBox.warning(self, "Start when I log in", f"Couldn't change that: {e}")


# ------------------------------------------------------------------------------- updates

class UpdatesPage(Page):
    def __init__(self, win: "MainWindow") -> None:
        super().__init__(win)
        self.updates = win.updates
        lay = QVBoxLayout(self)
        lay.setContentsMargins(28, 24, 28, 20)
        lay.addWidget(heading("Updates"))
        lay.addWidget(QLabel(f"Fader Console {__version__}"))
        lay.addWidget(hint("New versions come from github.com/Blake-McCullough/fader-console. The console "
                           "updates its own firmware over Wi-Fi."))
        lay.addSpacing(10)
        self.auto = QCheckBox("Check for updates automatically")
        self.auto.setChecked(self.cfg.check_updates)
        self.auto.toggled.connect(self._auto)
        lay.addWidget(self.auto)
        row = QHBoxLayout()
        self.check = QPushButton("Check now")
        self.check.clicked.connect(self._check)
        self.install = QPushButton()
        self.install.setObjectName("primary")
        self.install.clicked.connect(self._install)
        row.addWidget(self.check)
        row.addWidget(self.install)
        row.addStretch(1)
        lay.addLayout(row)
        self.state = QLabel()
        self.state.setWordWrap(True)
        lay.addWidget(self.state)
        lay.addStretch(1)
        self._checked = False
        self.live()

    def live(self) -> None:
        u = self.updates
        info = u.info
        self.check.setEnabled(not u.busy)
        if info and info.newer:
            self.install.setVisible(True)
            self.install.setEnabled(not u.busy)
            self.install.setText(f"Update to {info.version}" if upd.can_install() else "Open the release page")
        else:
            self.install.setVisible(False)
        if u.state:
            text = u.state
        elif u.busy:
            text = "Checking…"
        elif info and info.newer:
            text = f"Version {info.version} is out." + ("" if upd.can_install() else
                                                         " You're running from source: update with git pull.")
        elif info or self._checked:
            text = "You have the latest version."
        else:
            text = ""
        self.state.setText(text)

    def _auto(self, on: bool) -> None:
        self.cfg.check_updates = on
        self.save()

    def _check(self) -> None:
        import threading
        self._checked = True
        threading.Thread(target=self.updates.check_now, daemon=True).start()

    def _install(self) -> None:
        info = self.updates.info
        if not info:
            return
        if not upd.can_install():
            from PySide6.QtGui import QDesktopServices
            from PySide6.QtCore import QUrl
            QDesktopServices.openUrl(QUrl(info.page_url))
            return
        self.updates.install_async(lambda action: self.app.request_quit(restart=(action == "restart")))


# ------------------------------------------------------------------------------- window

class MainWindow(QMainWindow):
    def __init__(self, app, updates) -> None:
        super().__init__()
        self.app = app
        self.updates = updates
        self.icons = IconCache(app)
        self.quitting = False
        self.told_about_tray = False
        self.on_hidden = None           # called the first time the window is closed (it keeps running)
        self.setWindowTitle("Fader Console")
        self.setWindowIcon(app_qicon(True))
        self.resize(1040, 680)

        central = QWidget()
        h = QHBoxLayout(central)
        h.setContentsMargins(0, 0, 0, 0)
        h.setSpacing(0)
        self.nav = QListWidget()
        self.nav.setObjectName("nav")
        self.nav.setFixedWidth(190)
        self.stack = QStackedWidget()
        h.addWidget(self.nav)
        h.addWidget(self.stack, 1)
        self.setCentralWidget(central)

        self.faders = FadersPage(self)
        self.groups = {"collection": GroupsPage(self, "collection"), "joined": GroupsPage(self, "joined")}
        self.apps = AppsPage(self)
        self.console = ConsolePage(self)
        self.update_page = UpdatesPage(self)
        for title, page in (("Faders", self.faders), ("Collections", self.groups["collection"]),
                            ("Joined apps", self.groups["joined"]), ("Apps", self.apps),
                            ("Console", self.console), ("Updates", self.update_page)):
            self.nav.addItem(title)
            self.stack.addWidget(page)
        self.nav.currentRowChanged.connect(self._go)
        self.nav.setCurrentRow(0)

        self.preview_on = False
        self.status = QLabel()
        self.statusBar().addWidget(self.status, 1)
        self.timer = QTimer(self)
        self.timer.timeout.connect(self._tick)
        self.timer.start(400)

    def _go(self, row: int) -> None:
        self.stack.setCurrentIndex(row)
        page = self.stack.currentWidget()
        page.reload()

    def show_group(self, kind: str, gid: str) -> None:
        self.nav.setCurrentRow(1 if kind == "collection" else 2)
        self.groups[kind].select(gid)

    def _tick(self) -> None:
        # the console only streams its screens while they're on show here
        want = self.isVisible() and self.stack.currentWidget() is self.faders and self.faders.preview_wanted()
        if want != self.preview_on:
            self.preview_on = want
            self.app.call(lambda: self.app.controller.set_preview(want))
        if not self.isVisible():
            return
        self.status.setText(self.app.status)
        self.stack.currentWidget().live()

    def bring_up(self) -> None:
        self.show()
        self.setWindowState(self.windowState() & ~Qt.WindowState.WindowMinimized)
        self.raise_()
        self.activateWindow()
        self.stack.currentWidget().reload()

    def closeEvent(self, event: QCloseEvent) -> None:
        if self.quitting:
            event.accept()
            return
        event.ignore()
        self.hide()
        if not self.told_about_tray and self.on_hidden:
            self.told_about_tray = True
            self.on_hidden()

