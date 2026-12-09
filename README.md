# Fader Console

Motorised 4-fader desk controller with an encoder and 5 screens, built on an ESP32-S3.

- **PC volume mode:** each fader controls an app's volume (Windows / Linux), with app icons on the screens.
- **Smart home mode:** each Home Assistant area is a page and each fader dims a light. The faders move by themselves when lights change.

Switch modes from the console's menu (hold the encoder). Wi-Fi and Bluetooth stay connected in both modes, so switching is instant.

| Folder | Contents |
|---|---|
| [`firmware/`](firmware) | ESP32-S3 firmware (Arduino). Updates itself over Wi-Fi from this repo's releases. |
| [`pc/`](pc) | Desktop app for Windows and Linux (volume control over USB or Bluetooth) |
| [`docs/`](docs/protocol.md) | PC ↔ console protocol |

## Getting started

1. Flash the firmware once over USB. See [firmware/README.md](firmware/README.md).
2. Join the **Fader Console Setup** Wi-Fi and enter your Wi-Fi details. For smart home mode, also enter your Home Assistant address and token.
3. On the PC, run the app from [pc/](pc/README.md).

## Releases and updates

Push a version tag to release:

```
git tag v0.2.0
git push origin v0.2.0
```

GitHub Actions then builds everything and publishes a release with:
- `fader-console-esp32s3.bin`: the firmware the consoles download;
- `fader-console-esp32s3-full.bin`: the whole flash image, for a first USB flash at `0x0`;
- `FaderConsole-windows.exe` and `FaderConsole-linux`: the PC app.

Consoles update over Wi-Fi:
- They check for a newer release 30 s after connecting, then every 6 hours.
- An update installs once nobody has touched the console for 2 minutes. Turn this off in the setup page.
- **Check for updates** in the menu installs straight away.
- Tags with a dash (e.g. `v0.3.0-beta`) are published as pre-releases, and the consoles ignore them.

Every push and pull request also compiles the firmware and runs the PC app's tests.
