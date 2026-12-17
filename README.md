# Fader Console

Motorised 4-fader desk controller with an encoder and 5 screens, built on an ESP32-S3.

- **PC volume mode:** each fader controls an app's volume (Windows / Linux), with app icons on the screens. In the PC app's settings window you choose what goes on each fader: one app, several apps joined together, a collection like "Games" (whichever game is running), the master volume, or whatever else is playing.
- **Smart home mode:** each Home Assistant area is a page and each fader dims a light. The faders move by themselves when lights change.

Switch modes from the console's menu (hold the encoder). Wi-Fi and Bluetooth stay connected in both modes, so switching is instant.

| Folder | Contents |
|---|---|
| [`firmware/`](firmware) | ESP32-S3 firmware (Arduino). Updates itself over Wi-Fi from this repo's releases. |
| [`app/`](app) | Desktop app for Windows and Linux (volume control over USB or Bluetooth), Rust + Tauri |
| [`pc/`](pc) | The previous desktop app (Python), shipped up to 0.3.0 |
| [`docs/`](docs/protocol.md) | PC ↔ console protocol |

## Getting started

1. Flash the firmware once over USB. See [firmware/README.md](firmware/README.md).
2. Join the **Fader Console Setup** Wi-Fi and enter your Wi-Fi details. For smart home mode, also enter your Home Assistant address and token.
3. On the PC, install the app (below).

## Install the PC app

- **Windows 10 / 11:** download **FaderConsole-Setup-x64.exe** from the [latest release](https://github.com/Blake-McCullough/fader-console/releases/latest) and run it. It installs for your user only, so there's no admin prompt.
- **Linux:** download **fader-console-x86_64** (an AppImage) from the [latest release](https://github.com/Blake-McCullough/fader-console/releases/latest), then `chmod +x` it and run it. Keeping it in `~/.local/bin` lets it update itself without a password.
- **Arch:** `cd app/packaging && makepkg -si` builds a package from the latest code.

Installing over the Python app (0.3.0 and older) keeps your settings, and an installed Python app updates to this one by itself. More in [app/README.md](app/README.md).

## Updates

Both halves update themselves from this repository's GitHub releases:

- **Console:** checks 30 s after joining Wi-Fi, then every 6 hours. It installs an update once nobody has touched it for 2 minutes (this can be turned off on the setup page), or straight away from **Check for updates** in its menu.
- **PC app:** checks when it starts and every 6 hours.
  - When there's a new version, the tray menu shows **Update to …**. It downloads the new build and checks it against the release's checksum.
  - On Windows, it runs the installer silently and the app starts again by itself.
  - On Linux, it swaps the binary and restarts.
  - Running from source, it only tells you about the new version: update with `git pull`.

## Releases

Releases are built automatically:
1. Change the version in [`VERSION`](VERSION).
2. Push to `main`.
3. GitHub Actions builds the firmware, the Windows installer and the Linux AppImage, tests them, and publishes the release `v<version>`.

| File | What it is |
|---|---|
| `fader-console-esp32s3.bin` | Firmware the consoles download |
| `fader-console-esp32s3-full.bin` | Whole flash image, for a first USB flash at `0x0` |
| `fader-console-hardware-test-esp32s3-full.bin` | Hardware test for a newly built board (see [firmware/README.md](firmware/README.md#hardware-test-new-boards)) |
| `FaderConsole-Setup-x64.exe` | Windows installer |
| `fader-console-x86_64` | Linux app (AppImage) |
| `*.sha256` | Checksums |

Every push that changes `firmware/`, `app/` or `pc/` also builds those parts, so a broken build shows up straight away.
