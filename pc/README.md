> **Replaced:** from 0.4.0 the releases ship the Rust app in [`app/`](../app). This Python app shipped up to 0.3.0; an installed copy updates to the new app by itself.

# PC app (Windows and Linux)

Puts your PC's volume on the console. It runs in the background with an icon in the system tray, and has a settings window where you choose what each fader controls. Moving a fader changes the volume, and changing a volume on the PC moves the fader.

It finds the console by itself: **USB first**, then **Bluetooth** when USB isn't plugged in.

## Install

**Windows:** download **FaderConsole-Setup-x64.exe** from the [latest release](https://github.com/Blake-McCullough/fader-console/releases/latest) and run it. It installs for your user only (no admin prompt), can start when you log in, and updates itself.

**Linux:** download **fader-console-x86_64** from the [latest release](https://github.com/Blake-McCullough/fader-console/releases/latest), `chmod +x` it and run it. If it's somewhere you can write to, like `~/.local/bin`, it updates itself without asking for a password. In a system folder, your desktop asks for the admin password.

**Arch:** `cd pc/packaging && makepkg -si` builds a package from the latest code on GitHub. `python-pulsectl` is in the AUR, so install it first, e.g. `paru -S python-pulsectl`.

**From source** (Python 3.10 or newer):

```
cd pc
pip install -r requirements.txt
python fader_console_app.py
```

Linux notes:
- Works with PulseAudio and with PipeWire (through `pipewire-pulse`, the default on most distros).
- USB access: add yourself to the serial group once, then log out and in. The group is `dialout` on Debian/Ubuntu and `uucp` on Arch: `sudo usermod -aG dialout $USER`.
- The tray icon works on KDE and most desktops. GNOME needs the *AppIndicator and KStatusNotifierItem Support* extension. Without a tray, closing the window leaves the app running, and starting it again opens the window.
- Media buttons use `playerctl` if it's installed.
- App icons in SVG only show if `cairosvg` is installed (`pip install cairosvg`). PNG icons always work.

## Running in the background

Started from the Start menu or app launcher, it opens the settings window. Closing the window keeps it running in the tray. Click the tray icon to open the window again.

When it starts at log-in, it goes straight to the tray (`--background`). Only one copy runs at a time: starting it again just opens the window. **Quit** in the tray menu stops it.

## What a fader can control

In the window, under **Faders**, every fader has a **Change…** menu:

| Choice | What the fader does |
|---|---|
| **Master volume** | The PC's main volume. |
| **One app** | That app only. When it isn't running, the fader shows its name greyed out and waits for it. |
| **Joined apps** | Several apps on one fader, always at the same volume. Muting mutes them all. E.g. Discord's voice and notification sounds, or Discord plus TeamSpeak. |
| **Collection** | Whichever app of the collection is running, e.g. the game you're playing. If several are running, the one started last wins. With none running, it shows "none running". |
| **Any other app** | The next app that's playing sound and isn't on another fader. |
| **Nothing** | Left empty. |

- **Pages:** make as many as you like, with **Add page**. Press and turn the knob on the console to flip between them. Apps that aren't on any fader get extra pages after yours (this can be turned off).
- **Collections:** a **Games** collection is ready to use. It counts any program in the usual game folders: Steam's `steamapps`, Epic Games, Riot Games, GOG, EA, Ubisoft, Xbox, Heroic and Lutris. You can add more folders, or add apps one by one.
- **Joined apps:** pick from apps that have played sound, or type a program name.
  - On Windows, Discord's voice and its notification sounds are both `discord.exe`, so **One app → Discord** already moves both.
- **Dragging:** you can drag the fader drawing in the window, and the real fader moves with it.

The **Apps** page lists every app seen so far. There you can:
- give an app a shorter name for the console;
- give it its own colour for the bar and LEDs (by default the colour comes from its icon);
- keep it off the "any other app" faders, e.g. system sounds.

## Using the console

| On the console | Does |
|---|---|
| Fader | volume of what's shown above it |
| Turn the knob | master volume (2% a click; can be changed, or swapped with paging, under **Console**) |
| Press and turn the knob | next / previous page |
| Click the knob | mute / unmute master |
| Hold the knob | the console's own menu |
| Buttons 1–4 | mute / unmute what's on that fader |
| Buttons 5 and up | your choice under **Console** (default: previous track, play/pause, next track, mute master) |

## The console's own settings

With the console connected (firmware 0.3 or newer), the **Console** page also changes the console itself. These are saved on the console, not on the PC:

- **Console settings:** screen brightness, which main screen is fitted (3.2" or 3.5"; the console restarts to switch), colour inversion and flip, how many RGB LEDs and how bright, encoder steps per click, Bluetooth on or off, and automatic firmware updates.
- **Smart home:** the Home Assistant address and token, and which areas show on the console in smart home mode (untick an area to hide it, then **Save**). The console's Wi-Fi and Home Assistant status are shown above. The token is never sent back to the PC: leave the box blank to keep the saved one.

On the **Faders** page, **Show the console's screens here** shows what the console's five screens are showing right now. This only works over USB, because Bluetooth is too slow for pictures.

## Settings file

Everything in the window is saved in:
- Windows: `%APPDATA%\FaderConsole\config.json`
- Linux: `~/.config/fader-console/config.json`

The log is `fader-console.log`, in the same folder.

Command-line options:
- `--background` starts in the tray.
- `--list` looks for consoles on USB and Bluetooth.
- `--apps` lists the apps playing sound and their keys.
- `--diagnose` checks the install.
- `--quit` closes the running copy.
- `--usb COM5` or `--ble` force one connection.
- `--headless` runs without a window or tray.
- `-v` logs every message.

## Code

| File | What it does |
|---|---|
| `fader_console/layout.py` | Works out what each fader controls: pages, single apps, joined apps, collections |
| `fader_console/controller.py` | Keeps faders and volumes in step both ways, paging, buttons |
| `fader_console/ui/` | Settings window and tray icon (Qt / PySide6) |
| `fader_console/audio/windows.py` | Windows Core Audio (pycaw) |
| `fader_console/audio/linux.py` | PulseAudio / PipeWire (pulsectl) |
| `fader_console/transport.py` | USB serial and Bluetooth LE links |
| `fader_console/app.py` | Finding the console, reconnecting, keep-alive |
| `fader_console/icons.py` | Finding app icons and converting them to 64×64 RGB565 |
| `fader_console/protocol.py` | The text protocol (see `docs/protocol.md`) |
| `fader_console/updater.py` | Updates from GitHub releases |
| `fader_console/autostart.py`, `media.py`, `instance.py` | Start at login, media keys, one copy at a time |
| `packaging/` | Windows installer (Inno Setup) and Arch PKGBUILD |
| `data/` | Icon and Linux desktop file |

Tests: `pip install pytest && python -m pytest`. The window tests run without a screen (`QT_QPA_PLATFORM=offscreen`).
