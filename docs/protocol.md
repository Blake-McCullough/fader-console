# PC ↔ console protocol

Plain text, one message per line (`\n`), the same over USB and Bluetooth.

- **USB:** either USB-C port on the ESP32-S3 board. The native USB port ignores the baud rate; the USB-serial port runs at **921600**.
- **Bluetooth LE:** Nordic UART service. Write to `6E400002-…`, notifications come from `6E400003-…`; service `6E400001-B5A3-F393-E0A9-E50E24DCCA9E`. The console advertises as **Fader Console**. The console can't take writes as fast as a PC can send them: the app writes at most ~2 KB before one write *with* response, keeps to ~24 KB/s on average, tries a refused write again, and starts each connection with an empty line (so half a line left from an earlier connection isn't read as part of its first line). The console (0.4.9 and newer) never makes the Bluetooth stack wait: a write with no room is dropped and the line it fell in thrown away (`INFO ble` counts the bytes).

Unknown messages are ignored in both directions. Fader / channel numbers start at 1.

## PC → console

| Message | Meaning |
|---|---|
| `HELLO <app> <version>` | Start of a session. The console answers `HELLO` and `MODE`. |
| `PING` | Keep-alive, send every 2 s. The console answers `PONG`. It treats the PC as gone after 10 s of silence (and clears its channels). |
| `PAGE <title>\|<subtitle>` | Text for the main screen, e.g. `PAGE Apps\|1-4 of 7`. |
| `CH <n> <icon\|-> <volume\|-> <mute> <name…>` | Fader *n* now controls something. `icon` is an icon id (or `-`), volume 0–100, mute 0/1, then the display name (may contain spaces). Volume `-` means the fader is set up but has nothing to control right now (e.g. a "Games" fader with no game running): the screen shows the name greyed out and the fader stays where it is. |
| `NOTE <n> <text…>` | Small text at the bottom of fader *n*'s screen (13 characters fit), e.g. the collection a game belongs to. Cleared by `CH` and `CLR`; `NOTE <n>` alone clears it. |
| `CLR <n>` | Fader *n* controls nothing. |
| `VOL <n> <0-100>` | Volume changed on the PC: the fader moves to it. |
| `MUTE <n> <0\|1>` | Mute changed on the PC. |
| `COLOR <n> <RRGGBB>` | Accent / LED colour for channel *n* (hex). |
| `ICON <id> 64 64 <base64>` | Icon pixels: 64×64 RGB565, little-endian, base64. Stored in the console's flash. Only sent when the console asks with `NEEDICON`. |
| `ART <n> 64 64 <base64>` | A picture for fader *n* that replaces its icon. Same pixel format as `ICON`, but kept in memory only. `ART <n>` alone clears it; so does `CLR`, and a `CH` with a different name or icon. (The PC app no longer sends it: song covers go to the main screen, `NOWART`.) |
| `NOW <title>\|<artist>` | What the PC is playing, for the main screen (under the master dial). `NOW` alone: nothing is playing. Cleared when the link drops or the app says `HELLO`. |
| `NOWART <size> <size> <base64>` | The cover of what's playing: *size*×*size* RGB565 little-endian, 16–128 (the app sends 88 for a 240×320 main screen, 128 for 320×480; 64 over Bluetooth). Drawn inside the master dial, shrunk if it doesn't fit. `NOWART` alone: no cover. |
| `UPDATE` | Check for new firmware now, as **Check for updates** in the console's menu does, and install it if there is one (the console restarts). The console answers `INFO update <status>` straight away ("Checking for updates...") and again when the check is done. |
| `MASTER <0-100> <mute 0\|1>` | The PC's master volume. Once the console has had one, its main screen shows a master volume dial (the knob) with the page title above it. `MASTER -` goes back to the plain page screen. |
| `GETSET` | Send all the console's settings: the console answers with `SET` and `INFO` lines, then `SETEND`. |
| `SET <key> <value>` | Change a console setting (see the table below). It's saved, and the console answers with `SET <key> <value>` as it now is. |
| `GETAREAS` | List the Home Assistant areas that have lights: the console answers with `AREA` lines, then `AREAEND`. |
| `PREVIEW <0\|1>` | Start / stop sending what the screens show (`SCR`). USB only; it stops by itself when the PC goes quiet. |

Icon ids: 1–24 characters, letters, digits, `-` or `_`.

### Firmware from the PC (0.4.7 and newer)

The PC app downloads the console's firmware (`fader-console-esp32s3.bin` from a release) and
sends it over the link: the console needs no Wi-Fi and no TLS connection to GitHub, and its
settings stay (only the spare app slot is written, as for an update over Wi-Fi). One piece at a
time: the next goes only after the console has written the last (on the USB-serial port, bytes
that arrive while it writes flash could be lost).

| Message | Meaning |
|---|---|
| `FWBEGIN <size> [version]` | Start an update of *size* bytes. The console answers `FW READY` (or `FW ERR <why>`), locks its main screen and shows the progress. |
| `FWDATA <offset> <length> <crc32> <base64>` | One piece (up to 4096 bytes) at *offset*, *crc32* in hex (as zip computes it). The console answers `FW ACK <bytes so far>`, or `FW NAK <bytes so far>` when the piece came damaged or out of turn (send from there again). |
| `FWEND` | All sent: the console checks and installs it, answers `FW DONE`, says `RESTART` and restarts. |
| `FWABORT` | Stop; the console keeps its firmware. It also gives up by itself after 20 s without a piece. |

The PC asks again after 5 s without an answer (3 times). Firmware from before 0.4.7 doesn't
answer `FWBEGIN`; the app then leaves updating to the console (`UPDATE`, over its Wi-Fi).

## Console → PC

| Message | Meaning |
|---|---|
| `HELLO FaderConsole <firmware> <faders>` | Reply to `HELLO`. |
| `MODE <pc\|home>` | Which mode the console is in. In `home` mode the faders control lights, not the PC. |
| `FADER <n> <0-100>` | You moved fader *n* by hand (max ~25 per second per fader). |
| `ENC <detents>` | Encoder turned (+ clockwise). The PC app turns the master volume with it (or pages, if set to). |
| `ENCP <detents>` | Encoder turned while pressed in (+ clockwise). The PC app pages with it. That press sends no `ENCBTN` and doesn't open the menu. |
| `ENCBTN` | Encoder clicked. Holding it opens the console's own menu, so that isn't sent. |
| `BTN <n> <1\|0>` | Button *n* on the button board pressed / released. |
| `NEEDICON <id>` | The console doesn't have this icon yet. |
| `PONG` | Reply to `PING`. |
| `SENDALL` | The console has none of the channels, page, master or what's playing any more (it cleared them after 10 s of silence, or it restarted while the PC stayed connected, as on the USB-serial port) and the PC carried on without a new `HELLO`: send everything again. |
| `SET <key> <value>` | A setting's value (reply to `GETSET` or `SET`). |
| `INFO <key> <value>` | Read-only state, with `GETSET`: `wifi` (network name or `-`), `ip`, `ha` (`online`, `offline` or `off`), `main` (main screen size, e.g. `240x320`), `update` (the last update check's result, e.g. `Up to date (0.4.1)`; also sent after `UPDATE`), `reset` (why the console last started: `power on`, `reset button`, `restarted itself`, `crash`, `task watchdog`, `power dip (brownout)`, ...), `uptime` (seconds since), `heap` (memory left: internal RAM free and its largest piece, PSRAM free; TLS for the update check needs internal RAM), `temp` (the chip's temperature, °C), `ble` (`<n> bytes lost`: Bluetooth writes that had no room since the console started; 0.4.9 and newer). |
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
| `encReverse` | 0/1 | The knob turns the other way (for an encoder wired A/B the other way round) |
| `bluetooth` | 0 / 1 | Bluetooth link to the PC. Turning it off drops a Bluetooth connection. |
| `autoUpdate` | 0 / 1 | Install firmware updates automatically |
| `haUrl` | text | Home Assistant address, e.g. `http://homeassistant.local:8123` |
| `haToken` | text, or `-` to clear | Home Assistant long-lived access token. The console never sends it back: `SET haToken` answers `1` (set) or `0`. |
| `hiddenAreas` | area ids, comma separated | Areas left out of smart home mode |
| `faderReverse` | 0–15, bit *n* = fader *n*+1 | Sliders wired the other way round (the top reads low). The motor direction is found by calibration anyway. Changing it moves each fader to its level from the other end. |
| `wifiSsid` | text | Wi-Fi network name. The console joins the network about 1.5 s after the last of `wifiSsid` / `wifiPass` changes. |
| `wifiPass` | text, or `-` for none | Wi-Fi password. Never sent back: `SET wifiPass` answers `1` (set) or `0`. |
