# PC app (Windows and Linux)

Puts your PC's volume on the console: fader 1 is the master volume, the others are the apps that are playing sound, with their icons on the screens. Moving a fader changes the app's volume, and changing a volume on the PC moves the fader.

It sits in the system tray and finds the console by itself: **USB first**, then **Bluetooth** when USB isn't plugged in.

## Install

**Windows:** download **FaderConsole-Setup-x64.exe** from the [latest release](https://github.com/Blake-McCullough/fader-console/releases/latest) and run it. It installs for your user only (no admin prompt), can start when you log in, and updates itself from the tray menu.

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
- The tray icon needs AppIndicator support. GNOME needs the *AppIndicator and KStatusNotifierItem Support* extension. Without a tray, run `python fader_console_app.py --no-tray`.
- Media buttons use `playerctl` if it's installed.
- App icons in SVG only show if `cairosvg` is installed (`pip install cairosvg`). PNG icons always work.

## Using it

| On the console | Does |
|---|---|
| Fader | volume of the app shown above it |
| Turn the encoder | next / previous page of apps |
| Click the encoder | mute / unmute master |
| Buttons 1–4 | mute / unmute the app on that fader |
| Buttons 5–8 | previous track, play/pause, next track, mute master (change in the settings file) |

Tray menu:
- connection (automatic / USB only / Bluetooth only);
- whether fader 1 is the master volume;
- start when you log in;
- open the settings file;
- **Update to …** when there's a new release, and **Check for updates**.

### Bluetooth

There's nothing to pair in Windows or Linux settings. The app finds the console by its name, connects, and remembers it. The console only talks to the first PC that connects. To move it to another PC, use **Pair new PC** in the console's menu (hold the encoder).

## Settings file

- Windows: `%APPDATA%\FaderConsole\config.json`
- Linux: `~/.config/fader-console/config.json`

The app reads it at start-up. After editing, quit and start the app again.

```json
{
  "pinned": ["spotify.exe", "discord.exe"],
  "hidden": ["system"],
  "names": {"firefox.exe": "Web"},
  "colors": {"spotify.exe": "1DB954"},
  "buttons": {"5": "previous", "6": "play_pause", "7": "next", "8": "mute_master"},
  "check_updates": true
}
```

- **pinned:** apps that always come right after master, in this order. Others follow in the order they first played sound.
- **hidden:** apps never shown.
- **names:** the name shown on the console, per app.
- **colors:** the bar and LED colour, per app. By default it's taken from the app's icon.
- **check_updates:** look for new releases. Set it to `false` to stop.
- **buttons:** what buttons 5 and up do. Options: `play_pause`, `next`, `previous`, `stop`, `mute_master`, `page_next`, `page_previous`.

`python fader_console_app.py --apps` lists the app keys to use in these settings: `spotify.exe` on Windows, the program name on Linux.

Other options:
- `--list` looks for consoles on USB and Bluetooth.
- `--diagnose` checks the install (what loads, audio, serial ports).
- `--quit` closes the running copy. Only one copy runs at a time.
- `--usb COM5` or `--ble` force one connection.
- `-v` logs every message.

The log is `fader-console.log`, next to the settings file.

## Code

| File | What it does |
|---|---|
| `fader_console/controller.py` | Which app is on which fader, syncing volumes both ways, paging, buttons |
| `fader_console/audio/windows.py` | Windows Core Audio (pycaw) |
| `fader_console/audio/linux.py` | PulseAudio / PipeWire (pulsectl) |
| `fader_console/transport.py` | USB serial and Bluetooth LE links |
| `fader_console/app.py` | Finding the console, reconnecting, keep-alive |
| `fader_console/icons.py` | Finding app icons and converting them to 64×64 RGB565 |
| `fader_console/protocol.py` | The text protocol (see `docs/protocol.md`) |
| `fader_console/updater.py` | Updates from GitHub releases |
| `fader_console/tray.py`, `autostart.py`, `media.py`, `instance.py` | Tray icon, start at login, media keys, one copy at a time |
| `packaging/` | Windows installer (Inno Setup) and Arch PKGBUILD |
| `data/` | Icon and Linux desktop file |

Tests: `pip install pytest && python -m pytest`
