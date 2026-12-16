"""Small shared pieces for the settings window: theme, icons, colour button, app picker menu."""
from __future__ import annotations

import sys
from typing import Callable

from PIL import Image
from PySide6.QtCore import QPointF, Qt, Signal
from PySide6.QtGui import QColor, QIcon, QImage, QPainter, QPalette, QPixmap, QPolygonF
from PySide6.QtWidgets import (QApplication, QColorDialog, QInputDialog, QLabel, QMenu, QPushButton,
                               QWidget)

from ..art import app_icon
from ..audio import MASTER
from ..icons import fallback_color

ACCENT = "#3DA5FF"
BG = "#16181D"
PANEL = "#1F2228"
PANEL2 = "#272B33"
TEXT = "#E6E8EB"
MUTED = "#8A8F98"
RED = "#FF5A5A"

STYLE = f"""
QWidget {{ color: {TEXT}; font-size: 10pt; }}
QMainWindow, QDialog {{ background: {BG}; }}
QListWidget#nav {{ background: {PANEL}; border: none; padding: 8px 0; font-size: 11pt; }}
QListWidget#nav::item {{ padding: 9px 18px; border-left: 3px solid transparent; }}
QListWidget#nav::item:selected {{ background: {PANEL2}; border-left: 3px solid {ACCENT}; color: white; }}
QLabel#h1 {{ font-size: 16pt; font-weight: 600; }}
QLabel#hint {{ color: {MUTED}; }}
QLabel#small {{ color: {MUTED}; font-size: 9pt; }}
QFrame#card {{ background: {PANEL}; border: 1px solid #2E323B; border-radius: 10px; }}
QFrame#card[current="true"] {{ border: 1px solid {ACCENT}; }}
QPushButton {{ background: {PANEL2}; border: 1px solid #353A44; border-radius: 6px; padding: 6px 12px; }}
QPushButton:hover {{ border-color: {ACCENT}; }}
QPushButton:disabled {{ color: #5C616B; }}
QPushButton#primary {{ background: {ACCENT}; border: none; color: #0B1220; font-weight: 600; }}
QPushButton#flat {{ background: transparent; border: none; color: {ACCENT}; padding: 2px 4px; }}
QLineEdit, QComboBox {{ background: {PANEL2}; border: 1px solid #353A44; border-radius: 6px; padding: 5px 8px; }}
QLineEdit:focus, QComboBox:focus {{ border-color: {ACCENT}; }}
QListWidget, QTableWidget {{ background: {PANEL}; border: 1px solid #2E323B; border-radius: 8px; }}
QListWidget::item {{ padding: 4px; }}
QListWidget::item:selected, QTableWidget::item:selected {{ background: #2B3C52; color: white; }}
QCheckBox::indicator, QRadioButton::indicator, QListWidget::indicator {{ width: 16px; height: 16px; border: 1px solid #4A505B;
    background: {PANEL2}; border-radius: 4px; }}
QRadioButton::indicator {{ border-radius: 9px; }}
QCheckBox::indicator:checked, QRadioButton::indicator:checked, QListWidget::indicator:checked {{ background: {ACCENT}; border-color: {ACCENT}; }}
QCheckBox::indicator:hover, QRadioButton::indicator:hover {{ border-color: {ACCENT}; }}
QStatusBar QLabel {{ padding-left: 10px; }}
QHeaderView::section {{ background: {PANEL}; color: {MUTED}; border: none; padding: 6px; }}
QProgressBar {{ background: #2A2E36; border: none; border-radius: 4px; height: 8px; }}
QProgressBar::chunk {{ background: {ACCENT}; border-radius: 4px; }}
QTabBar::tab {{ background: transparent; color: {MUTED}; padding: 8px 14px; border-bottom: 2px solid transparent; }}
QTabBar::tab:selected {{ color: white; border-bottom: 2px solid {ACCENT}; }}
QMenu {{ background: {PANEL}; border: 1px solid #353A44; padding: 4px; }}
QMenu::item {{ padding: 6px 22px 6px 10px; border-radius: 4px; }}
QMenu::item:selected {{ background: #2B3C52; }}
QMenu::item:disabled {{ color: {MUTED}; }}
QCheckBox, QRadioButton {{ spacing: 8px; }}
QStatusBar {{ background: {PANEL}; color: {MUTED}; }}
QScrollArea {{ border: none; background: transparent; }}
QSpinBox {{ background: {PANEL2}; border: 1px solid #353A44; border-radius: 6px; padding: 4px 8px; }}
QSpinBox:focus {{ border-color: {ACCENT}; }}
QSlider::groove:horizontal {{ height: 4px; background: #353A44; border-radius: 2px; }}
QSlider::sub-page:horizontal {{ background: {ACCENT}; border-radius: 2px; }}
QSlider::handle:horizontal {{ background: {TEXT}; width: 14px; height: 14px; margin: -5px 0; border-radius: 7px; }}
"""


def apply_theme(app: QApplication) -> None:
    app.setStyle("Fusion")
    pal = QPalette()
    for role, col in ((QPalette.ColorRole.Window, BG), (QPalette.ColorRole.Base, PANEL),
                      (QPalette.ColorRole.AlternateBase, PANEL2), (QPalette.ColorRole.Text, TEXT),
                      (QPalette.ColorRole.WindowText, TEXT), (QPalette.ColorRole.Button, PANEL2),
                      (QPalette.ColorRole.ButtonText, TEXT), (QPalette.ColorRole.Highlight, ACCENT),
                      (QPalette.ColorRole.HighlightedText, "#0B1220"), (QPalette.ColorRole.ToolTipBase, PANEL),
                      (QPalette.ColorRole.ToolTipText, TEXT), (QPalette.ColorRole.PlaceholderText, MUTED)):
        pal.setColor(role, QColor(col))
    app.setPalette(pal)
    app.setStyleSheet(STYLE)


def pil_to_pixmap(img) -> QPixmap:
    img = img.convert("RGBA")
    data = img.tobytes("raw", "RGBA")
    qi = QImage(data, img.width, img.height, img.width * 4, QImage.Format.Format_RGBA8888)
    return QPixmap.fromImage(qi.copy())


def app_qicon(connected: bool = True) -> QIcon:
    icon = QIcon()
    for size in (16, 24, 32, 48, 64, 128, 256):
        icon.addPixmap(pil_to_pixmap(app_icon(connected, size)))
    return icon


def _tile(size: int, color: QColor) -> tuple[QPixmap, QPainter]:
    pm = QPixmap(size, size)
    pm.fill(Qt.GlobalColor.transparent)
    p = QPainter(pm)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setPen(Qt.PenStyle.NoPen)
    p.setBrush(color)
    p.drawRoundedRect(0, 0, size, size, size * 0.22, size * 0.22)
    return pm, p


def letter_tile(text: str, color: int, size: int, grey: bool = False) -> QPixmap:
    pm, p = _tile(size, QColor("#4A4F59") if grey else QColor(f"#{color & 0xFFFFFF:06X}"))
    f = p.font()
    f.setBold(True)
    f.setPixelSize(max(8, int(size * 0.5)))
    p.setFont(f)
    p.setPen(QColor("white"))
    p.drawText(pm.rect(), Qt.AlignmentFlag.AlignCenter, (text.strip()[:1] or "?").upper())
    p.end()
    return pm


def speaker_tile(size: int, grey: bool = False) -> QPixmap:
    pm, p = _tile(size, QColor("#4A4F59") if grey else QColor(ACCENT))
    s = size / 64
    p.setBrush(QColor("white"))
    p.drawPolygon(QPolygonF([QPointF(16 * s, 26 * s), QPointF(25 * s, 26 * s), QPointF(36 * s, 16 * s),
                             QPointF(36 * s, 48 * s), QPointF(25 * s, 38 * s), QPointF(16 * s, 38 * s)]))
    pen = p.pen()
    pen.setColor(QColor("white"))
    pen.setWidthF(3 * s)
    pen.setCapStyle(Qt.PenCapStyle.RoundCap)
    p.setPen(pen)
    p.setBrush(Qt.BrushStyle.NoBrush)
    p.drawArc(int(30 * s), int(22 * s), int(20 * s), int(20 * s), -50 * 16, 100 * 16)
    p.drawArc(int(28 * s), int(14 * s), int(32 * s), int(36 * s), -50 * 16, 100 * 16)
    p.end()
    return pm


class IconCache:
    """App icons as pixmaps; asks the engine to look up icons it hasn't found yet."""

    def __init__(self, app) -> None:
        self.app = app
        self._cache: dict[tuple, QPixmap] = {}

    def pixmap(self, key: str | None, name: str, size: int = 32, grey: bool = False,
               color: int | None = None) -> QPixmap:
        if key == MASTER:
            return speaker_tile(size, grey)
        store = self.app.controller.icons
        info = store.get(key) if key else None
        if info is not None and info.image is not None:
            ck = (key, size, grey)
            pm = self._cache.get(ck)
            if pm is None:
                img = info.image
                if grey:      # greyed out but keeping transparency
                    lum, alpha = img.convert("LA").split()
                    img = Image.merge("LA", (lum.point(lambda v: int(v * 0.6)), alpha)).convert("RGBA")
                pm = pil_to_pixmap(img).scaled(size, size, Qt.AspectRatioMode.KeepAspectRatio,
                                               Qt.TransformationMode.SmoothTransformation)
                self._cache[ck] = pm
            return pm
        if key and not store.known(key):
            self.app.request_icon(key)
        return letter_tile(name or key or "?", color if color is not None else fallback_color(key or name), size, grey)


class ColorButton(QPushButton):
    """Shows a colour; click to pick one. Empty = automatic."""
    changed = Signal(str)

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self._hex = ""
        self.clicked.connect(self._pick)
        self._menu = QMenu(self)
        self._menu.addAction("Choose colour…", self._choose)
        self._menu.addAction("Automatic (from the icon)", lambda: self.set_hex("", emit=True))
        self.set_hex("")

    def set_hex(self, hexcol: str, emit: bool = False) -> None:
        self._hex = (hexcol or "").lstrip("#").upper()
        if self._hex:
            self.setText(f"  #{self._hex}")
            self.setStyleSheet(f"QPushButton {{ border-left: 14px solid #{self._hex}; }}")
        else:
            self.setText("Automatic")
            self.setStyleSheet("")
        if emit:
            self.changed.emit(self._hex)

    def _pick(self) -> None:
        self._menu.popup(self.mapToGlobal(self.rect().bottomLeft()))

    def _choose(self) -> None:
        start = QColor(f"#{self._hex}") if self._hex else QColor(ACCENT)
        c = QColorDialog.getColor(start, self.window(), "Colour on the console")
        if c.isValid():
            self.set_hex(c.name()[1:], emit=True)


def normalise_program(text: str) -> str:
    text = text.strip().lower()
    if sys.platform.startswith("win") and text and "." not in text:
        text += ".exe"
    return text


def ask_program(parent: QWidget) -> str:
    hint = ("The program's file name, as Task Manager shows it under Details, e.g. valorant.exe"
            if sys.platform.startswith("win") else "The program's name, e.g. spotify or firefox")
    text, ok = QInputDialog.getText(parent, "Add a program", hint)
    return normalise_program(text) if ok else ""


def fill_app_menu(menu: QMenu, app, icons: IconCache, pick: Callable[[str], None],
                  exclude: set[str] = frozenset()) -> None:
    """Every app seen so far, playing ones first, plus 'Other program…'."""
    snap = app.controller.snapshot
    cfg = app.config
    keys = [k for k in cfg.known_apps if k not in exclude]
    playing = sorted((k for k in keys if k in snap.sessions), key=lambda k: cfg.app_name(k).lower())
    others = sorted((k for k in keys if k not in snap.sessions), key=lambda k: cfg.app_name(k).lower())
    def label(text):
        a = menu.addAction(text)
        a.setEnabled(False)

    if playing:
        label("Playing now")
        for k in playing:
            menu.addAction(QIcon(icons.pixmap(k, cfg.app_name(k), 20)), cfg.app_name(k), lambda k=k: pick(k))
    if others:
        if playing:
            menu.addSeparator()
        label("Not running")
        for k in others:
            menu.addAction(QIcon(icons.pixmap(k, cfg.app_name(k), 20)), cfg.app_name(k), lambda k=k: pick(k))
    if not playing and not others:
        a = menu.addAction("No apps seen yet: play some sound first")
        a.setEnabled(False)
    menu.addSeparator()

    def other():
        key = ask_program(menu.parentWidget() or None)
        if key:
            pick(key)
    menu.addAction("Other program…", other)


def hint(text: str) -> QLabel:
    lab = QLabel(text)
    lab.setObjectName("hint")
    lab.setWordWrap(True)
    return lab


def heading(text: str) -> QLabel:
    lab = QLabel(text)
    lab.setObjectName("h1")
    return lab
