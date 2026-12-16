# PC ↔ console protocol

Plain text, one message per line (`\n`), the same over USB and Bluetooth.

- **USB:** either USB-C port on the ESP32-S3 board. The native USB port ignores the baud rate; the USB-serial port runs at **921600**.
- **Bluetooth LE:** Nordic UART service. Write to `6E400002-…`, notifications come from `6E400003-…`; service `6E400001-B5A3-F393-E0A9-E50E24DCCA9E`. The console advertises as **Fader Console**.

Unknown messages are ignored in both directions. Fader / channel numbers start at 1.

## PC → console

| Message | Meaning |
|---|---|
| `HELLO <app> <version>` | Start of a session. The console answers `HELLO` and `MODE`. |
| `PING` | Keep-alive, send every 2 s. The console answers `PONG`. It treats the PC as gone after 6 s of silence. |
| `PAGE <title>\|<subtitle>` | Text for the main screen, e.g. `PAGE Apps\|1-4 of 7`. |
| `CH <n> <icon\|-> <volume\|-> <mute> <name…>` | Fader *n* now controls something. `icon` is an icon id (or `-`), volume 0–100, mute 0/1, then the display name (may contain spaces). Volume `-` means the fader is set up but has nothing to control right now (e.g. a "Games" fader with no game running): the screen shows the name greyed out and the fader stays where it is. |
| `NOTE <n> <text…>` | Small text under fader *n*'s level bar (13 characters fit), e.g. the collection a game belongs to. Cleared by `CH` and `CLR`; `NOTE <n>` alone clears it. |
| `CLR <n>` | Fader *n* controls nothing. |
| `VOL <n> <0-100>` | Volume changed on the PC: the fader moves to it. |
| `MUTE <n> <0\|1>` | Mute changed on the PC. |
| `COLOR <n> <RRGGBB>` | Accent / LED colour for channel *n* (hex). |
| `ICON <id> 64 64 <base64>` | Icon pixels: 64×64 RGB565, little-endian, base64. Stored in the console's flash. Only sent when the console asks with `NEEDICON`. |
| `GETSET` | Send all the console's settings: the console answers with `SET` and `INFO` lines, then `SETEND`. |
| `SET <key> <value>` | Change a console setting (see the table below). It's saved, and the console answers with `SET <key> <value>` as it now is. |
| `GETAREAS` | List the Home Assistant areas that have lights: the console answers with `AREA` lines, then `AREAEND`. |
| `PREVIEW <0\|1>` | Start / stop sending what the screens show (`SCR`). USB only; it stops by itself when the PC goes quiet. |

Icon ids: 1–24 characters, letters, digits, `-` or `_`.

## Console → PC

| Message | Meaning |
|---|---|
| `HELLO FaderConsole <firmware> <faders>` | Reply to `HELLO`. |
| `MODE <pc\|home>` | Which mode the console is in. In `home` mode the faders control lights, not the PC. |
| `FADER <n> <0-100>` | You moved fader *n* by hand (max ~25 per second per fader). |
| `ENC <detents>` | Encoder turned (+ clockwise). The PC app uses this to page through apps. |
| `ENCBTN` | Encoder clicked. Holding it opens the console's own menu, so that isn't sent. |
| `BTN <n> <1\|0>` | Button *n* on the button board pressed / released. |
| `NEEDICON <id>` | The console doesn't have this icon yet. |
| `PONG` | Reply to `PING`. |
| `SET <key> <value>` | A setting's value (reply to `GETSET` or `SET`). |
| `INFO <key> <value>` | Read-only state, with `GETSET`: `wifi` (network name or `-`), `ip`, `ha` (`online`, `offline` or `off`), `main` (main screen size, e.g. `240x320`). |
| `SETEND` | End of the `GETSET` reply. |
| `RESTART` | The setting just changed needs a restart; the console restarts in about a second. |
| `AREA <id> <hidden 0\|1> <name…>` | A Home Assistant area with lights. |
| `AREAEND` | End of the area list. |
| `SCR <n> <w> <h> <data>` | What screen *n* shows (0 = main, 1–4 = fader screens), *w*×*h* pixels. `data` is base64 of RGB565 pixels (little-endian), run-length coded: a byte *h*, then if *h* < 128, *h*+1 pixels as they are; if *h* ≥ 128, one pixel repeated (*h* & 127) + 2 times. Sent when the screen changes, at most ~8 times a second per fader screen and ~3 for the main screen. |

## Console settings (`SET`)

| Key | Values | Notes |
|---|---|---|
| `backlight` | 10–255 | Screen brightness |
| `mainScreen` | 0 = 3.2" ILI9341 (240×320), 1 = 3.5" ST7796 (320×480) | Restarts the console; also sets `mainInvert` to the usual value for that screen |
| `mainInvert` | 0 / 1 | Main screen colours inverted |
| `mainFlip` | 0 / 1 | Main screen upside down |
| `faderInvert` | 0 / 1 | Fader screen colours inverted |
| `ledCount` | 0–200 | RGB LEDs on the strip (0 = none) |
| `ledBrightness` | 0–255 | |
| `encSteps` | 1–8 | Encoder steps per click |
| `bluetooth` | 0 / 1 | Bluetooth link to the PC. Turning it off drops a Bluetooth connection. |
| `autoUpdate` | 0 / 1 | Install firmware updates automatically |
| `haUrl` | text | Home Assistant address, e.g. `http://homeassistant.local:8123` |
| `haToken` | text, or `-` to clear | Home Assistant long-lived access token. The console never sends it back: `SET haToken` answers `1` (set) or `0`. |
| `hiddenAreas` | area ids, comma separated | Areas left out of smart home mode |
