"""Media keys for the extra buttons (play/pause, next, previous, stop)."""
from __future__ import annotations

import logging
import shutil
import subprocess
import sys

log = logging.getLogger(__name__)

_VK = {"play_pause": 0xB3, "next": 0xB0, "previous": 0xB1, "stop": 0xB2}
_PLAYERCTL = {"play_pause": "play-pause", "next": "next", "previous": "previous", "stop": "stop"}

MEDIA_ACTIONS = tuple(_VK)


def press(action: str) -> bool:
    if action not in _VK:
        return False
    try:
        if sys.platform.startswith("win"):
            import ctypes
            user32 = ctypes.windll.user32
            vk = _VK[action]
            user32.keybd_event(vk, 0, 1, 0)        # KEYEVENTF_EXTENDEDKEY
            user32.keybd_event(vk, 0, 1 | 2, 0)    # + KEYEVENTF_KEYUP
            return True
        if shutil.which("playerctl"):
            subprocess.Popen(["playerctl", _PLAYERCTL[action]],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            return True
        log.info("install playerctl to use media buttons on Linux")
    except Exception as e:
        log.warning("media key %s failed: %s", action, e)
    return False
