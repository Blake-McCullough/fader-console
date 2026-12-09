# Fader Console

Motorised 4-fader desk controller with an encoder and 5 screens, built on an ESP32-S3.

- **PC volume mode:** each fader controls an app's volume (Windows / Linux), with app icons on the screens.
- **Smart home mode:** each Home Assistant area is a page and each fader dims a light. The faders move by themselves when lights change.

| Folder | Contents |
|---|---|
| `firmware/` | ESP32-S3 firmware (Arduino). Updates itself over Wi-Fi from this repo's releases. |
| `pc/` | Desktop app for Windows and Linux (volume control over USB or Bluetooth) |
| `docs/` | PC ↔ console protocol |
