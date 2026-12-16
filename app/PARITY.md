# Parity checklist: the Rust app against the Python app

The rewrite spec's 15 parity items, each split into the claims it makes, with what was checked
on a Linux machine (x86_64, 2 cores) with no Windows, no Bluetooth adapter and no real console.
The Python app stays the shipped app until every item passes on Windows **and** Linux with a
real console; the last section is the list of what is still to do for that.

Checked on branch `rust-app`. First round: the release build of 3b3a71b, with the window,
tray and memory checks run again after f466609. Second round (after the owner's decisions):
the scripted console scenario and the restart runs on the release build of 10c4f7d; the
window/flyout let-go checks, memory and opening times on the build of b082683 (the two later
commits don't touch the windows).

Python app: `pc/` from the same commit, run from source in a venv (PySide6
6.12, pyserial, pulsectl, Pillow, bleak), and a PyInstaller one-file build of it at 0.2.9 for
the upgrade test.

**Status words**

- **PASS**: checked here against the real thing (real PulseAudio server, real D-Bus, real
  WebKitGTK window, real files and sockets), with the console as the only stand-in.
- **PASS-FAKE**: checked only against stand-ins (the pretend console, a pretend MPRIS player,
  fake port lists, fake links in the engine tests).
- **UNTESTED**: needs something this machine doesn't have (Windows, a real console, Bluetooth,
  real players, a desktop panel).
- **FAIL**: checked, and doesn't meet the item.

**How the end-to-end runs were done.** A pretend console written for this check (Python, on a
pseudo-terminal behind a fixed symlink, so it can be "unplugged" and "plugged in" again at
the same path) answers like firmware 0.3.0: `HELLO`, `MODE`, `PONG`, a full `GETSET` reply
(`SET`, `INFO`, `SETEND`), `AREA` lines, echoes `SET` (and `RESTART` after `mainScreen`),
asks `NEEDICON` for every new icon id, and records every line. Audio is a real PulseAudio 16.1
server with two null sinks and `pacat` streams posing as apps (`application.name`,
`application.process.binary`); a "game" is a copy of `pacat` started from
`…/steamapps/common/My Game/mygame`, so its path puts it in the Games collection. Icons come
from `.desktop` files and icon themes made in a scratch `$HOME`. Both apps were run with
`--headless -v --usb <symlink>` through **the same scripted scenario** (connect, game
start/stop, hand moves, PC changes, joined fader, buttons 1–11, knob, pages, extra pages,
`NEEDICON`, three kinds of restart, unplug, `HELLO` again, `MODE home`), and every line each
app sent was compared step by step.

**Result of that comparison:** 47/47 checks pass for both apps, and the lines the two apps
sent are identical, in the same order, in every one of the 37 steps, except where the Rust app is meant to
differ: it adds `ART` lines (song covers, new) and it sends an icon for an app whose only
icon is an SVG (the Python app can't draw SVGs without cairosvg, which isn't installed; the
spec asks the Rust app to always draw them). Every `ICON` payload both apps sent (PNG icons of
48, 64, 128 and 256 px on transparent backgrounds, one semi-transparent, found through the
`.desktop` file name, `Exec=` and `StartupWMClass=`, one from the Flatpak export folders) is
byte-identical.
A second scenario (knob in `pages` mode, `knob_step` 5) also gives identical lines (6/6).

Unit and integration tests at 10c4f7d: `cargo test` 210 + 10 passed (2 live tests
ignored by default; both pass when run with `--ignored` against the PulseAudio server and a
pretend MPRIS player), `npm test` 28 passed, `cargo fmt --check`, `cargo clippy --all-targets
-D warnings` and `npm run check` clean, and the Windows type check (`cargo clippy` for
`x86_64-pc-windows-msvc` with `-Zbuild-std`, as in README) clean.

## 1. Finds the console over USB and Bluetooth; auto prefers USB and switches from Bluetooth to USB

| Claim | Status | Evidence |
|---|---|---|
| Talks to a console on a serial port: probe `HELLO FaderConsoleApp probe`, then `HELLO FaderConsoleApp <version>` and a full sync | PASS-FAKE | Pretend console on a pty; identical lines to the Python app |
| Finds the port by itself: `0x303A` (ESP32-S3 USB) first, then CH340/CH343, CP210x, FTDI; `serial_port` set = only that port | PASS-FAKE | Unit tests with fake port lists (`esp32_port_first_then_usb_serial_chips_in_system_order`, `preferred_port_is_the_only_one_tried_and_never_counted`). Real enumeration: this machine has only `/dev/ttyS0` (no USB id); both apps list it the same in `--diagnose` and both say "no candidate serial ports" in `--list` |
| A USB-serial port that fails 3 probes is skipped until unplugged | PASS-FAKE | `usb_serial_port_is_skipped_after_three_misses_until_unplugged`, `another_board_on_the_same_port_name_is_counted_apart` |
| Probe opens with DTR and RTS low, so a USB-serial board isn't reset | UNTESTED | A pty has no modem lines. Code: `dtr_on_open(false)` and both lines written low (best effort). Must be checked on a CH340 board |
| ESP32-S3 native port, CH340 board, real console | UNTESTED | No hardware |
| Bluetooth: scan by name/service, connect, notify/write characteristics, remember the address | UNTESTED | No adapter. Without one both apps say the same: "Bluetooth unavailable: …" (auto and `--ble`). Name/service matching and address case: unit tests |
| Bluetooth writes: chunks of MTU−3 (20–509), last chunk of a long line with response | PASS-FAKE | Unit tests (`chunk_size_follows_the_link_within_20_to_509_bytes`, `long_lines_end_with_a_write_with_response`). Whether btleplug reports the MTU on Windows/BlueZ is unknown: if not, 20-byte writes (slow icons) |
| Auto mode: USB first, then Bluetooth if `use_bluetooth` | PASS-FAKE | Engine tests with fake links in paused time; status texts "No console found over USB / Bluetooth / USB or Bluetooth" match the Python app |
| On Bluetooth in auto mode, checks for USB every 15 s and switches | PASS-FAKE | `auto_mode_switches_from_bluetooth_to_usb_when_plugged_in`, `bluetooth_only_mode_never_checks_usb` |
| "Found the console over Bluetooth but couldn't connect (…Pair new PC…)" | PASS-FAKE | `bluetooth_problems_are_shown` |

**Item 1: PASS-FAKE for USB logic, UNTESTED for Bluetooth and any real port.**

## 2. Reconnects after unplugging, after the console restarts, and after `RESTART`

| Claim | Status | Evidence |
|---|---|---|
| Unplug (port gone 2.5 s, back at the same path): "Console disconnected, looking again…", probes again, sends everything | PASS-FAKE | Both apps, identical lines |
| `RESTART` with the port going away (ESP32-S3 native USB resets with the chip): status "The console is restarting…", reconnects, sends everything | PASS-FAKE | Both apps, identical lines |
| `RESTART` on a port that stays (USB-serial board), console silent 8 s: link dropped after 6 s of silence, found again, everything re-sent | PASS-FAKE | Both apps, identical lines; ping/silence timing also in `ping_every_2s_and_a_silent_console_is_dropped_after_6s` |
| `RESTART` on a port that stays, console back within 3 s (USB-serial board rebooting quickly) | PASS-FAKE (fixed in ca19d94; **the Python app still has this gap**) | Since ca19d94 the Rust app drops the link as soon as the console says `RESTART`, keeps "The console is restarting…", searches 2 s later and then every 3 s: probe at 2.0 s (console still silent), probe at 7.0 s, then `HELLO` and the full sync (lines below). The Python app keeps the link (the pings are answered again before its 6 s limit), sends nothing and stays "restarting". Engine tests: `restart_drops_the_link_and_the_console_gets_everything_again`, `a_console_slow_to_restart_is_searched_for_at_the_usual_pace`, `restart_over_bluetooth_drops_the_link_too` |
| Console says `HELLO` again: dial (`MASTER`) and settings asked again | PASS-FAKE | Both apps, identical lines |

Live, Rust app (pretend console, times from the console's `RESTART`; PINGs left out):

```
a) port kept, silent 3 s       b) port kept, silent 8 s       c) port gone 2 s
 2.02s HELLO FaderConsoleApp probe   2.02s probe  7.01s probe     5.02s HELLO FaderConsoleApp probe
 7.03s HELLO FaderConsoleApp probe  12.02s probe                   5.04s HELLO FaderConsoleApp 0.3.0-dev+…
 7.05s HELLO FaderConsoleApp 0.3.0-dev+…, PAGE Main|, MASTER 50 0, CH 1 - 50 0 Master, COLOR 1 3DA5FF,
       CH 2 75a25c2b 80 0 Spotify, COLOR 2 21D862, CH 3 acb943ac 80 0 Firefox, COLOR 3 FF7803, CLR 4,
       GETSET, GETAREAS, MASTER 50 0        (b and c: the same lines at 12.04 s and 5.04 s)
status: … · firmware 0.3.0 → The console is restarting… → No console found over USB → Connected over USB …
```

The Python app, same run: a) nothing at all; b) probes at 7.4 s and 12.4 s, then the same
sync; c) probe at 3.4 s and the same sync. The full scripted scenario (now with the
quick-restart step expecting a re-sync from the Rust app) passes 47/47 again.

**Item 2: PASS-FAKE.** The quick-reboot case is now handled by the Rust app on purpose; the
Python app still misses it (see "Known differences").

## 3. Faders show master, one app, joined apps, a collection, any other app, nothing; extra pages come and go

| Claim | Status | Evidence |
|---|---|---|
| Master (`CH n - 50 0 Master`, colour 3DA5FF) | PASS-FAKE | Real PulseAudio default sink |
| One app; idle "not running" when it isn't (`CH 4 - - 0 VLC`, `NOTE 4 not running`); name from `names` | PASS-FAKE | |
| Joined apps: one fader named after the group with the first member's icon; moves and mutes every member | PASS-FAKE | pactl confirms both members (volume rule "highest member" in unit/trace tests) |
| Collection: game starts → `CH 4 … MyGame` + `NOTE 4 Games`; stops → `CH 4 - - 0 Games` + `NOTE 4 none running` | PASS-FAKE | Game = pacat run from a `steamapps` folder |
| Any other app (auto) fills in by first appearance; nothing → `CLR` | PASS-FAKE | |
| Extra "More apps" pages appear (page 2 of 3) and go (page 2 of 2, page index kept in range) as streams start and stop | PASS-FAKE | |
| Windows (Core Audio sessions) | UNTESTED | Type-checked only |

**Item 3: PASS-FAKE on Linux (real audio, pretend console); UNTESTED on Windows.**

## 4. Hand moves set the volume with no fight; PC changes move the motor fader

| Claim | Status | Evidence |
|---|---|---|
| `FADER 2 40` sets the app's volume (pactl shows 40), no `VOL 2` echo | PASS-FAKE | |
| A PC change inside the 1 s hold reaches the fader only after the hold (`VOL 2 55` after 1 s) | PASS-FAKE | Same in both apps |
| 60 `FADER` lines at 25/s: volume follows to the last value, nothing sent back during or after | PASS-FAKE | Both apps |
| PC volume / mute change → `VOL` / `MUTE` within one poll (~0.2–0.3 s); master → `VOL 1` + `MASTER` | PASS-FAKE | Measured 0.21 s in both apps |
| Joined fader moves every member | PASS-FAKE | pactl: both members 30 % |
| A real motor fader doesn't fight the hand | UNTESTED | |
| Windows | UNTESTED | |

**Item 4: PASS-FAKE on Linux; UNTESTED with a real motor and on Windows.**

## 5. Knob: turn = master, press + turn = pages, click = mute master; swapped mode; dial on the main screen

| Claim | Status | Evidence |
|---|---|---|
| `ENC 2` → master +2 × `knob_step`, `MASTER` + `VOL` to the master fader; clamped | PASS-FAKE | pactl confirms |
| `ENCP` → pages, stops at the first/last page | PASS-FAKE | |
| `ENCBTN` toggles master mute | PASS-FAKE | |
| `knob = pages`: turn = pages, press + turn = master (step 5), never a `MASTER` dial | PASS-FAKE | Identical lines to Python |
| Dial re-sent after the console restarts (`HELLO`) | PASS-FAKE | |
| Real console | UNTESTED | |

**Item 5: PASS-FAKE.**

## 6. Buttons 1–4 mute; buttons 5+ media actions

| Claim | Status | Evidence |
|---|---|---|
| `BTN n 1` (1–4) toggles mute of what's on fader n (all members of a joined group); `BTN n 0` does nothing | PASS-FAKE | pactl confirms |
| `page_next`, `page_previous`, `mute_master` | PASS-FAKE | |
| Linux media buttons: `previous`, `play_pause`, `next`, `stop` reach the MPRIS player | PASS-FAKE | Pretend MPRIS player on a private session bus; `dbus-monitor` saw `Previous`, `PlayPause`, `Next`, `Stop` from the Rust app (direct D-Bus) and from the Python app (playerctl) |
| Linux fallback to `playerctl` when no player answers over D-Bus | UNTESTED live | Only runs when no MPRIS player answers, when playerctl has none either; command mapping unit-tested |
| Windows media keys (`SendInput` VK B3/B0/B1/B2) | UNTESTED | |
| Real players (Spotify, browsers) | UNTESTED | |

**Item 6: PASS-FAKE on Linux; UNTESTED on Windows.**

## 7. Icons appear for Windows .exe apps, Linux desktop apps (PNG and SVG) and Flatpaks; ids match the Python app

| Claim | Status | Evidence |
|---|---|---|
| Icon ids = first 8 hex of SHA-1 of the key, same as Python | PASS | Same ids in both apps' `CH` lines; unit tests against Python's hashlib values |
| Linux PNG icons via `.desktop` (stem, last dot-part, `Exec=` basename, `StartupWMClass=`) and the icon themes | PASS | `ICON` payloads byte-identical to the Python app's (48/128/256 px, transparent backgrounds, one semi-transparent) |
| Flatpak (`~/.local/share/flatpak/exports`) | PASS | 64 px, byte-identical to Python |
| SVG icons | PASS (new) | The Rust app draws them (resvg); the Python app sends none without cairosvg |
| XPM, Snap folders | PASS-FAKE | XPM against Pillow's output in `tests/fixtures/icon_pixels.json`; Snap path only in code |
| Windows .exe icons | UNTESTED | |
| Icons appear on a real console (and stored ones are reused: no new `NEEDICON` for apps the Python app already sent) | UNTESTED | |

**Item 7: PASS on Linux; UNTESTED on Windows and on a real console.**

## 8. Song covers for Spotify and a browser playing video; cleared when playback stops

| Claim | Status | Evidence |
|---|---|---|
| `ART n 64 64 …` after the fader's `CH` for an MPRIS player matched by `DesktopEntry` | PASS-FAKE | Pretend MPRIS player |
| Cleared (`ART n`) on stop, when the track has no art, and when the player quits; kept while paused; new track → new `ART` | PASS-FAKE | |
| Re-sent after a `CH` that changes name or icon (e.g. after renaming the app in the window) | PASS-FAKE | |
| `file://` and `http://` covers | PASS-FAKE | Both tried live; `https://` only in code |
| At most one `ART` a second over Bluetooth | PASS-FAKE | Engine test `over_bluetooth_one_cover_a_second_and_the_last_one_goes` |
| Real Spotify, Firefox/Chromium on Linux | UNTESTED | |
| Windows media sessions (Spotify, Edge/Chrome, Firefox's hashed id) | UNTESTED | |

**Item 8: PASS-FAKE on Linux; UNTESTED with real players and on Windows.**

## 9. All six pages of option A work; the tray popup (option C) controls volume, mute and pages

Run in a real WebKitGTK window under Xvfb + openbox, driven with xdotool, against the pretend
console and real PulseAudio.

| Claim | Status | Evidence |
|---|---|---|
| Faders: strips, master card, page pills, connection chip, where line | PASS | Screenshots |
| Drag a fader → `VOL 2 58`, `VOL 2 37` to the console, pactl 37 % | PASS | |
| Mute button on a joined fader → both members muted, `MUTE 3 1` | PASS | |
| Page pill + "Show this page on the console" → `PAGE Two|page 2 of 3` and its faders | PASS | |
| Change menu → Collection → Games → `CH 3 - - 0 Games`, saved in `config.json` | PASS | |
| Collections, Joined, Apps, Console, Updates open | PASS | Screenshots |
| Joined: New (asks the name) → group saved; Add app → member saved | PASS | |
| Apps: rename → `CH 2 … Tunes` (then `ART` again); "Keep off" → `hidden`, extra page count drops | PASS | |
| Tray menu: Quick controls · status · Open Fader Console · Quit (+ "Update to x.y.z") | PASS | Read and clicked over D-Bus (dbusmenu), there being no panel |
| Flyout: master slider → `MASTER 23 0` + `VOL 1 23`, row mute → `MUTE 2 1`, page switcher → `PAGE Two…`; also playing list; closes on Esc and on losing focus | PASS | |
| Closing the window hides it; a second start shows it | PASS | |
| Tray "Update to x.y.z" on a build that can't install opens the Updates page | PASS | |
| UI tests (Vitest, the Python `test_ui.py` five and more) | PASS | 26 tests |
| Windows: WebView2, tray left-click opening the flyout above the icon | UNTESTED | |
| Linux panels (GNOME + AppIndicator extension, KDE), the "Still running in the background" notification | UNTESTED | No panel or notification daemon here |

Notes: the window sends `VOL 1 23` twice when the master slider is let go on the same value
(harmless). Under Xvfb the flyout briefly showed a white strip below its content the first
time, before it fitted itself.

**Item 9: PASS on Linux/WebKitGTK; UNTESTED on Windows and on real desktop panels.**

## 10. Console settings and smart home settings change the console; screen previews stream over USB only

| Claim | Status | Evidence |
|---|---|---|
| Console page fills from `GETSET` | PASS | |
| Checkbox → `SET mainFlip 1` at once; slider → `SET backlight 128`; number → `SET ledCount 9` | PASS | Window → pretend console |
| Main screen → confirm "The console restarts to switch its main screen. Switch now?" → `SET mainScreen 1`; console's `RESTART` → "The console is restarting…" on the page | PASS | |
| Smart home: untick an area, type a token, Save → `SET haToken abc 123`, `SET hiddenAreas kitchen` (nothing unchanged sent) | PASS | |
| `PREVIEW 1` while the Faders page is shown over USB, `PREVIEW 0` when leaving it; `SCR` frames drawn in the strips and the master card | PASS | Pretend `SCR` frames (RLE) drawn correctly |
| No previews over Bluetooth | PASS-FAKE | `previews_stream_only_over_usb_while_the_faders_page_is_shown` |
| Real console | UNTESTED | |

**Item 10: PASS against the pretend console; UNTESTED with a real one.**

## 11. The existing `config.json` loads with nothing lost; start at log-in carries over

| Claim | Status | Evidence |
|---|---|---|
| A rich hand-made config (every key, odd pages, a group without an id, a backslash folder, non-ASCII names, an unknown key) saved by the Python app, then loaded and saved by the Rust app: same bytes, same key order, plus `"show_covers": true` (and the new app it saw) | PASS | Live run of both apps on one config folder; also the fixture tests |
| Both apps persist a `--usb PORT` choice into `config.json` the same way | PASS | |
| Linux autostart: an entry the Python app wrote shows as on in the Rust app; the Rust app writes the same six lines | PASS | |
| Windows Run value `FaderConsole` = `"…\FaderConsole.exe" --background` | PASS-FAKE | Byte-for-byte fixture made by `autostart.py`; never written on Windows |

**Item 11: PASS on Linux; Windows Run value UNTESTED live.**

## 12. Only one copy runs; a second start shows the window; `--quit` works

| Claim | Status | Evidence |
|---|---|---|
| Rust running → Python started: Python exits ("already running") and the Rust window appears | PASS | Window count 0 → 1 |
| Python running → Rust started: Rust exits and Python gets `show`; `--background` sends nothing | PASS | Python's own `Instance` listener |
| `--quit` from either app stops the other; exit 1 when none is running (both) | PASS | |
| `FADER_CONSOLE_RESTARTED=1` waits for the lock | PASS | |
| Windows TCP `127.0.0.1:47613` with exclusive use | UNTESTED | |

**Item 12: PASS on Linux; UNTESTED on Windows.**

## 13. Self-update from a lower version on both OSes; a Python install updates to the Rust app in place

| Claim | Status | Evidence |
|---|---|---|
| Linux AppImage 0.3.0 → 0.3.1 from a pretend GitHub release: downloaded, digest checked, `--version` checked, file replaced, old copy quits, new copy runs with `--background`, settings unchanged | PASS | `app/packaging/try-self-update.sh`, both AppImages freshly built during this check (the updater is unchanged since) |
| A download that doesn't match the digest: "The download didn't match the published checksum. Nothing was installed.", file unchanged | PASS | Live, with the AppImage |
| Python 0.2.9 (PyInstaller one-file) updates itself to the Rust 0.3.1 AppImage in place; the Rust app starts clean of PyInstaller's paths; settings kept | PASS | |
| Windows: installer download, `/VERYSILENT …`, restart; Python Windows install → Rust installer (same AppId) | UNTESTED | The `app.yml` installer job has never run |

**Item 13: PASS on Linux; UNTESTED on Windows.**

## 14. `--version`, `--diagnose`, `--list`, `--apps` print what CI and support expect

| Claim | Status | Evidence |
|---|---|---|
| `--version` prints the version alone (also from the AppImage) | PASS | |
| `--diagnose`: first line `fader-console <version>`, no `FAILED`, writes the file | PASS | Release binary and the 0.3.1 AppImage |
| `--apps`: same table as the Python app (byte for byte here: key, name, volume, muted) | PASS | |
| `--list`: same text as the Python app | PASS | No candidate ports and no adapter here |
| Windows | UNTESTED | |

**Item 14: PASS on Linux; UNTESTED on Windows.**

## 15. Idle CPU under 1% and memory under the Python app's

Both apps idling against the pretend console with six PulseAudio streams playing, update
checks off, 20 s to settle, then 120 s measured (90 s for the first round's "opened" rows): CPU from
`/proc/<pid>/stat` (utime+stime, % of one core), memory from `/proc/<pid>/smaps_rollup`
summed over the app's process tree (the Rust window adds WebKitWebProcess and
WebKitNetworkProcess). PSS shares common libraries out fairly between processes; RSS counts
them in full. Windows on Xvfb (software rendering), Python with a pretend
StatusNotifierWatcher so both apps see a tray.

| State | Rust CPU | Python CPU | Rust RSS / PSS (MB) | Python RSS / PSS (MB) | Memory |
|---|---|---|---|---|---|
| `--headless` (no window, no tray) | 0.42 % (0.36 % rerun) | 0.70 % | 43.8 / 33.5 (46.1 / 35.8) | 37.8 / 27.8 | FAIL by ~6–8 MB |
| In the tray, window never opened (`--background`), **before** f466609 | 0.47 % | 0.68 % | 404.3 / 248.7 | 80.4 / 67.6 | FAIL |
| In the tray, window never opened, **after** f466609 (fixed) | 0.40 % | 0.68 % | 57.5 / 45.4 | 80.4 / 67.6 | PASS |
| Window open on the Faders page | 0.44 % | 0.95 % | 532.3 / 359.3 | 98.9 / 83.0 | FAIL (~4×) |
| In the tray after the window was opened once and closed, **before** b082683 (window kept hidden) | 0.39 % | 0.78 % | 516.6 / 347.1 | 100.1 / 84.0 | FAIL (~4×) |
| Same, **after** b082683 (window let go of 30 s after closing), measured 42 s after closing | 0.32 % | 0.78 % | 200.5 / 135.0 | 100.1 / 84.0 | FAIL (~1.6× PSS) |
| In the tray, never opened, after b082683 | 0.32 % | 0.68 % | 57.4 / 46.4 | 80.4 / 67.6 | PASS |
| Window open, after b082683 | 0.32 % | 0.95 % | 531.8 / 360.1 | 98.9 / 83.0 | FAIL (~4×) |

- **CPU: PASS** in every state (under 0.5 %, lower than the Python app's 0.7–0.95 %).
- **Headless memory:** the Rust process's own (anonymous, private dirty) memory is 11.3 MB
  against the Python app's 21.2 MB; its larger RSS is clean file pages of libraries it is
  linked against even headless (libwebkit2gtk 10.4 MB, its own 7 MB binary). So it uses half
  the memory the Python app writes to, but its RSS/PSS is 6–8 MB higher.
- **What the spec most likely means** is the app as people run it: started at log-in in the
  tray with the window closed. Before the window is first opened that passes (57 vs 80 MB
  RSS). Since b082683 a closed main window (and a hidden flyout) is destroyed 30 s after it
  was hidden, so its WebKitWebProcess ends: in the tray after using the window, 200 MB RSS /
  135 MB PSS instead of 517 / 347, against the Python app's 100 / 84. What stays, per
  process, 33 s after closing: the app itself 105 MB PSS (25 MB anonymous, after
  `malloc_trim`; 40 MB without it; the rest is WebKit, GTK and Mesa library pages no longer
  shared with a web process) and WebKitNetworkProcess 25 MB PSS. WebKit gives no way to end
  its network process while the app runs, so this wasn't chased further. With the window
  open, WebKit is ~4× the Python app's Qt window.
- **Opening times** (Xvfb, from the tray menu click to the window drawn): flyout 0.41–0.90 s
  the first time (a web process starts), 0.06 s while it's kept hidden, 0.33 s when it was let
  go of (more than 30 s since it was last open); main window mapped 0.22 s after a second
  start once let go of, instant (same window) within 30 s. The flyout's let-go was kept: a
  tray click after 30 s idle costs ~0.3 s, and keeping it would hold ~170 MB PSS (a second web
  process) for the rest of the run after a single use (312 MB PSS with the flyout kept vs
  143 MB after it's let go, measured with the main window never opened).
- These are Xvfb numbers (software rendering); a real desktop and WebView2 on Windows will
  differ and must be measured there.

**Item 15: CPU PASS. Memory: PASS in the tray before the window is first opened; headless
accepted by the owner (half the private memory, 6–8 MB more RSS); after the window has been
used, 1.6× the Python app's PSS once it's let go of, ~4× while it's open (WebKit). Decided as
below; check the numbers on Windows and a real desktop.**

## Fixes made during this check

- **f466609** The main window is made when it's first shown (was: made hidden at start, so
  an app started in the tray ran WebKit all the time; 404 → 57 MB RSS in the tray). Windows
  are now made on a thread of their own, because Tauri documents that its window builder can
  deadlock on Windows when it runs inside an event handler, and the tray's click and menu
  handlers are where the flyout was made. The tray's "Update to x.y.z" on a build that can't
  update itself opens a new window straight on the Updates page. UI test for the page address.
- **ca19d94** When the console says `RESTART`, the app drops the link at once and searches
  again after 2 s (then every 3 s): a USB-serial console that reboots quickly is synced
  again (item 2). The connection chip and Console page say "The console is restarting…"
  while it's away.
- **b082683** Closed windows (main window and flyout) are destroyed 30 s after they were
  hidden unless shown again; Tauri doesn't quit when its last window goes; the main window
  comes back on the page it had open; `malloc_trim` afterwards on Linux (item 15).
- **2875fc6** An app shown on a fader before it ever ran (not running, not known yet) had "no
  icon" kept for the whole run, so it never got its icon once it started. A rerun of the
  scripted scenario hit this for Spotify and Discord because the console was found before
  the first audio read. Such an app is now looked up again, once, when it has an icon source.
  (The Python app has the same rule; its slower start hides it.)
- **10c4f7d** The first search for the console waits for the first audio read (2 s at most),
  so the console is no longer first shown an idle master and "not running" apps.
- **28e3f6f** The pretend MPRIS player says `CanControl`/`CanPlay`/… so `playerctl` (and so
  the Python app's media buttons) work against it too.

## Open items

The three items from the first round are decided:

1. **Memory once the window has been opened:** decided: let the window go 30 s after it's
   closed (done in b082683). What remains above the Python app (~135 vs 84 MB PSS after use,
   ~360 MB while the window is open) is WebKit's; re-measure on Windows (WebView2) and a real
   Linux desktop. If the 0.3 s flyout reopen after 30 s idle feels slow on real hardware, keep
   the flyout alive (one line in `hide_flyout`), at ~170 MB PSS more after its first use.
2. **Headless memory:** accepted by the owner.
3. **Quick console reboot on a USB-serial port:** fixed in the app (ca19d94); check on a real
   CH340 board that the console comes back with its faders after switching its main screen
   (hardware list, item 12).

## Known differences from the Python app

Collected from the code, the README and these runs, so they're in one place.

- **New, as the spec asks:** song covers (`ART`, `show_covers` key kept in `config.json`);
  SVG icons always drawn (resvg), so consoles get icons for SVG-only apps that the Python app
  never sent (same id scheme); the window and flyout are the new designs.
- **App identifier** is `io.github.blake-mccullough.fader-console` (Tauri allows only letters,
  digits, `-` and `.`); the Python app's desktop name is
  `io.github.blake_mccullough.fader_console`. The PKGBUILD's desktop file and icon keep the
  Python name; the AppImage's desktop file is `Fader Console.desktop`. WebKit's own data
  folder is named after the new id. `config.json` and the log are in the Python app's folder.
- **Volumes are f64** (the spec's trait says f32; Python floats are f64, so this matches the
  Python app's rounding).
- **Settings of the wrong kind** (e.g. `"knob_step": "7"`) fall back to the default with a
  warning; the Python app would keep the raw value and convert (or fail) later.
- **Linux media buttons** go to the MPRIS player over D-Bus first (playing, else paused,
  else the first by name), then `playerctl`; the Python app only runs `playerctl`, which picks
  its own player and skips players that don't say `CanControl`.
- **D-Bus through the `dbus` crate (libdbus)** instead of `zbus` (MPRIS covers, media
  buttons, tray check, Bluetooth via btleplug/BlueZ).
- **`RESTART` drops the link at once** (since ca19d94) and the console is searched for again
  after 2 s; the Python app keeps the link and relies on the 6 s silence limit, so it never
  re-syncs a console that reboots within 6 s.
- **Closed windows are destroyed after 30 s** (since b082683) and made again when needed, on
  the page they had open; the Python app keeps its hidden Qt window.
- **An app shown before it ever ran gets its icon once it runs** (since 2875fc6); the Python
  app keeps "no icon" for such an app until it restarts.
- **The first search waits for the first audio read** (since 10c4f7d, 2 s at most); the
  Python app starts both at once and its slower start usually puts the audio first.
- **Master slider in the window/flyout** sends `VOL n` again when released on the value it
  already sent (harmless).
- **The main window is made on first show** (since f466609); the Python app does the same
  with its Qt window.
- **`--diagnose`** lists native pieces (audio backend, serial ports, Bluetooth, WebView, song
  covers) instead of Python modules, as the spec asks; first line and "no FAILED" are the same.
- **Version strings**: local/dev builds are `x.y.z-dev+<sha>` (the Python app from source says
  `x.y.z-dev`); release builds are `x.y.z` in both.
- **Shared with the Python app (not differences, but surprising):** `--usb PORT` / `--ble ADDR`
  are saved into `config.json`; the Smart home area list ticks follow `hiddenAreas`, not the
  `AREA` lines' hidden flag.

## Still to check on real hardware

In order: what has never run at all and would block the switch-over first.

### Windows (nothing below has ever run on Windows)

1. **CI on Windows.** Push the branch (or run `app.yml` by hand) and get `windows-latest`
   green: `cargo fmt/clippy/test`, the front-end tests, the `FaderConsole.exe` build, the
   installer build and its silent install/uninstall smoke test. Expect: all green; the
   `app-windows` artifact holds `FaderConsole.exe` and `FaderConsole-Setup-x64.exe`.
2. **Starts at all.** Run `FaderConsole.exe --version`, `--diagnose` (no `FAILED`; audio
   backend, WebView2 ok), then the app itself. Expect the window (WebView2) to open and the tray
   icon to appear; no console window flashes up.
3. **Audio (Core Audio).** `FaderConsole.exe --apps` while Spotify, a browser and a game play:
   expect `master`, `spotify.exe Spotify`, `chrome.exe`/`msedge.exe`, `system System`, volumes
   matching the Windows volume mixer. Then with the console: move faders, change volumes in the
   mixer, switch the default output device (the master must follow within ~3 s), mute from the
   mixer.
4. **Window creation from the tray (deadlock risk).** Start with `--background`, then: left-click
   the tray icon (flyout must open above the icon, right-aligned, inside the work area), click
   "Open Fader Console" in the tray menu, start the exe a second time, click "Update to …" when
   offered. Expect each to open its window within a second and nothing to hang.
5. **Installer over a Python install.** On a PC with the Python app installed (0.2.x, start at
   log-in on, some pages/groups set up): run `FaderConsole-Setup-x64.exe`. Expect: same folder
   (`%LOCALAPPDATA%\Programs\Fader Console`), `_internal` gone, settings and pages kept,
   Run value still `"…\FaderConsole.exe" --background`, the app restarts by itself. Also on a
   PC without the WebView2 Runtime (Windows 10 LTSC / fresh VM): the bootstrapper installs it
   silently first. Uninstall: the running app closes (`--quit`) and the folder is removed.
6. **Self-update on Windows.** Publish two test releases (or point `FADER_CONSOLE_UPDATE_API` at
   a JSON like `try-self-update.sh` makes) and let 0.3.0 update to 0.3.1: download to
   `%LOCALAPPDATA%\FaderConsole\update`, silent install, restart in the tray. Then the real
   path: the last Python release finding the first Rust release on GitHub.
7. **Icons from .exe files.** Expect the same pictures the Python app showed, and no
   `NEEDICON` for apps the console already stored from the Python app (same ids).
8. **Media keys and song covers on Windows.** Buttons 5–8 control Spotify and a browser video;
   covers show for Spotify, Edge/Chrome (YouTube) and Firefox and clear when playback stops.
9. **Single instance and autostart on Windows.** With the Python app running, start the Rust
   app (and the other way round): only one runs, the second start shows the first one's
   window; `--quit` works both ways. Turn start at log-in on/off in each app and check the
   Run value; log out and in.
10. **Memory and CPU on Windows** in the tray (never opened), with the window open, and after
    closing it (Task Manager "Memory" for FaderConsole.exe plus its msedgewebview2 processes).

### The console itself (both systems)

11. **USB probe must not reset boards.** With a CH340/CP210x console and another
    USB-serial board (e.g. an Arduino) plugged in: start the app; neither board may reset (the
    console's screens must not restart); the other board is probed at most 3 times, then left
    alone until unplugged. Then the ESP32-S3's own USB port.
12. **Connect, unplug, plug in, restart.** Unplug and replug USB; switch the main screen in
    the Console page (console restarts): the status shows "The console is restarting…", then
    the faders, names and icons come back within a few seconds, on the ESP32-S3 port and on a
    USB-serial board (where the Python app would leave them blank), and over Bluetooth.
13. **Motor faders and knob.** Move a fader by hand while the app runs (no fighting, the app's
    volume follows); change the volume on the PC (the motor moves); knob turn/press+turn/click,
    both knob modes, buttons 1–4 and 5+.
14. **Icons and covers on the console's screens**: PNG, SVG and Flatpak apps on Linux, .exe
    apps on Windows; covers replace the icon and go back to it when playback stops.
15. **Console settings and smart home** change the real console (brightness, inverts, LEDs,
    encoder steps, Home Assistant URL/token, hidden areas); previews over USB show the real
    screens.

### Bluetooth (both systems; never run)

16. Unplug USB with `use_bluetooth` on: the app finds the console by name/service, connects,
    saves `ble_address`; the log says `Bluetooth connected, N-byte writes` (N should be well
    above 20, or icons will be slow); icons and covers arrive (covers at most one a second);
    plug USB back in: the app switches to USB within ~15 s. Pair the console with another PC
    and check the "couldn't connect (…Pair new PC…)" status. "Forget Bluetooth console" clears
    the address. Turning the console's Bluetooth setting off over Bluetooth asks first.

### Linux desktops

17. GNOME with the AppIndicator extension and KDE Plasma: tray icon (connected/not connected),
    "Quick controls" opens the flyout top right, the notification on first close; GNOME
    without the extension: the window opens at start and a second start shows it.
18. PipeWire (pipewire-pulse) instead of PulseAudio: `--apps`, faders, switching output device.
19. Real players' covers: Spotify (snap/flatpak/deb), Firefox and Chromium videos.
20. Memory on a real desktop (GPU rendering) in the three states of item 15.
