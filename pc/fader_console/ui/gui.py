"""Runs the tray icon and the settings window on the main thread; the engine runs on its own thread."""
from __future__ import annotations

import logging
import sys

from PySide6.QtCore import QObject, Signal
from PySide6.QtGui import QAction
from PySide6.QtWidgets import QApplication, QMenu, QSystemTrayIcon

from .. import updater as upd
from .common import app_qicon, apply_theme
from .window import MainWindow

log = logging.getLogger(__name__)


class Bridge(QObject):
    """Signals from other threads, delivered on the Qt thread."""
    show_window = Signal()
    quit_app = Signal()


def run_gui(app, updates, instance, background: bool) -> int:
    qapp = QApplication.instance() or QApplication(sys.argv[:1])
    qapp.setApplicationName("Fader Console")
    qapp.setDesktopFileName("io.github.blake_mccullough.fader_console")
    qapp.setQuitOnLastWindowClosed(False)
    apply_theme(qapp)
    icon_on, icon_off = app_qicon(True), app_qicon(False)
    qapp.setWindowIcon(icon_on)

    bridge = Bridge()
    window: MainWindow | None = None

    def show():
        nonlocal window
        if window is None:
            window = MainWindow(app, updates)
            window.on_hidden = told_hidden
        window.bring_up()

    def quit_():
        if window is not None:
            window.quitting = True
            window.close()
        tray.hide()
        qapp.quit()

    bridge.show_window.connect(show)
    bridge.quit_app.connect(quit_)
    instance.on_show = bridge.show_window.emit
    app.quit_listeners.append(bridge.quit_app.emit)

    tray = QSystemTrayIcon(icon_off)
    tray.setToolTip("Fader Console")
    menu = QMenu()
    status = QAction("Looking for the console…", menu)
    status.setEnabled(False)
    menu.addAction(status)
    menu.addSeparator()
    menu.addAction("Open Fader Console", show)
    update_action = QAction("", menu)
    update_action.setVisible(False)

    def do_update():
        info = updates.info
        if not info or not info.newer or updates.busy:
            return
        if not upd.can_install():
            show()
            window.nav.setCurrentRow(5)
            return
        updates.install_async(lambda action: app.request_quit(restart=(action == "restart")))
    update_action.triggered.connect(do_update)
    menu.addAction(update_action)
    menu.addSeparator()
    menu.addAction("Quit", app.request_quit)
    tray.setContextMenu(menu)
    tray.activated.connect(lambda reason: show() if reason in (QSystemTrayIcon.ActivationReason.Trigger,
                                                               QSystemTrayIcon.ActivationReason.DoubleClick) else None)
    has_tray = QSystemTrayIcon.isSystemTrayAvailable()
    if has_tray:
        tray.show()
    else:
        log.info("no system tray here: closing the window leaves Fader Console running; start it again to reopen")

    def told_hidden():
        if has_tray:
            tray.showMessage("Fader Console", "Still running in the background. Open it again from this icon.",
                             icon_on, 4000)

    announced: set[str] = set()
    last = {"status": None, "connected": None}

    def tick():
        text = app.status
        if text != last["status"]:
            last["status"] = text
            status.setText(text if len(text) < 70 else text[:67] + "…")
            tray.setToolTip(f"Fader Console\n{text}")
        connected = text.startswith("Connected")
        if connected != last["connected"]:
            last["connected"] = connected
            tray.setIcon(icon_on if connected else icon_off)
        info = updates.info
        if updates.state and updates.busy:
            update_action.setText(updates.state)
            update_action.setVisible(True)
            update_action.setEnabled(False)
        elif info and info.newer:
            update_action.setText(f"Update to {info.version}")
            update_action.setVisible(True)
            update_action.setEnabled(True)
            if info.version not in announced:
                announced.add(info.version)
                if has_tray:
                    tray.showMessage("Fader Console", f"Version {info.version} is available. "
                                     "Update from this icon's menu.", icon_on, 6000)
        else:
            update_action.setVisible(False)

    from PySide6.QtCore import QTimer
    timer = QTimer()
    timer.timeout.connect(tick)
    timer.start(500)
    tick()

    if not background or not has_tray:
        show()
    return qapp.exec()
