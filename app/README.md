# PC app, Rust + Tauri version (in progress)

The next version of the PC app: a Rust core with a web front end, built with Tauri 2. It will
replace the Python app in [`pc/`](../pc) once it does everything that one does. Until then the
releases still ship the Python app, and the builds from this folder are test downloads only.

| Folder | Contents |
|---|---|
| `src-tauri/` | The Rust crate (`fader-console`): command line, engine, console link, audio |
| `ui/` | The windows' front end: Svelte 5 + TypeScript + Vite, tested with Vitest |

## What you need

- Rust (stable, 1.88 or newer) and Node.js 22.
- **Linux:** Tauri's system libraries. On Debian/Ubuntu:
  `sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libdbus-1-dev libpulse-dev pkg-config`
  (D-Bus is for Bluetooth and the media buttons, libpulse for the audio)
- **Windows:** the Microsoft C++ build tools and the WebView2 runtime (built into Windows 11).

## Build and run

```
cd app/ui
npm ci                 # once, and after package-lock.json changes
npm run build          # the Rust build embeds ui/dist, so build it first

cd ../src-tauri
cargo build
./target/debug/fader-console --version
./target/debug/fader-console --diagnose
```

A plain `cargo build` loads the window from the Vite dev server, so for the window use
`npx --prefix ../ui tauri dev` (starts the dev server too). A full release build, as CI makes it:

```
cd app/src-tauri
npx --prefix ../ui tauri build --no-bundle               # target/release/fader-console (FaderConsole.exe on Windows)
npx --prefix ../ui tauri build --bundles appimage        # Linux AppImage
```

## Version

The version comes from the repository's [`VERSION`](../VERSION) file and is baked in when the
Rust crate is built (`build.rs`). CI sets `FADER_CONSOLE_VERSION` to `x.y.z` for a release and
to `x.y.z-dev+<7-char sha>` for every other build. A local build is `x.y.z-dev+<sha of HEAD>`.
The version in `Cargo.toml` (0.0.0) isn't used.

## Test

```
cd app/ui && npm run check && npm test
cd app/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

`cargo test` also runs the built binary with `--version` and `--diagnose`, with no display,
the way CI's smoke test and the self-updater do.

The engine's tests run against fake consoles and fake audio in tokio's paused time, so the
2 s ping, 6 s silence and 15 s USB check are checked exactly. `tests/command_line.rs` also runs
the whole app headless against the pretend console below (Linux).

The Rust tests carry over the Python app's tests (`pc/tests/test_protocol.py`,
`test_layout.py`, `test_controller.py`, `test_icons.py`) one for one, under the same names. Some tests check
against output of the Python app itself, kept in `src-tauri/tests/fixtures/`:

- `python_config_*.json`: settings files as the Python app reads and saves them. The Rust app
  must save the same bytes (plus its own `show_covers` key).
- `controller_trace.json`: random runs of the Python controller with every line it sent. The
  Rust controller replays them and must send the same lines. Remake it, after a change to the
  Python controller, with `python3 app/src-tauri/tests/fixtures/gen_controller_trace.py` from
  the repository root.
- `icon_pixels.json`: what the Python app's `icons.py` (Pillow) makes of a set of test
  pictures: the console's RGB565 pixels, the accent colour and the window's thumbnail, and an
  XPM file decoded. The Rust icon code must give the same bytes. Remake it with
  `python3 app/src-tauri/tests/fixtures/gen_icon_pixels.py`.

The workflow [`.github/workflows/app.yml`](../.github/workflows/app.yml) runs all of this on
Windows and Linux for every change under `app/`, then builds `FaderConsole.exe` (artifact
`app-windows`) and the AppImage `fader-console-x86_64` (artifact `app-linux`, built on
Ubuntu 22.04 so it runs on older distros), and checks that `--version` prints the version and
`--diagnose` reports nothing as `FAILED`.

## Command line

The same flags as the Python app: `--version`, `--background`, `--no-tray` / `--headless`,
`--usb [PORT]`, `--ble [ADDRESS]`, `--list`, `--apps`, `--diagnose [FILE]`, `--quit`,
`-v` / `--verbose`. Only one copy runs at a time, using the Python app's lock, so a Python
copy and a Rust copy keep each other out too: a second start opens the first one's window
(or just exits, with `--background`), and `--quit` closes the running copy (exit code 1 if
none was running).

`--apps` and `--diagnose` read the system's audio: Windows Core Audio, or PulseAudio (PipeWire
through pipewire-pulse) on Linux. With no sound server or output device, `--apps` says why
and exits with 1, and `--diagnose` says `audio channels: unavailable (…)`, which isn't a
failure. These environment variables are for trying things out:

| Variable | Effect |
|---|---|
| `FADER_CONSOLE_FAKE_AUDIO=1` | Made-up apps (master, Spotify, Discord, Firefox) instead of the system's audio |
| `FADER_CONSOLE_INSTANCE=<name>` | Another single-instance lock (a name on Linux, a port on Windows), so tests don't meet a running copy |
| `FADER_CONSOLE_RESTARTED=1` | Set by the self-updater: wait up to 10 s for the old copy's lock |

## Trying it without a console (Linux)

A pretend console on a pseudo-terminal answers `HELLO`, `PING`, `GETSET` and `GETAREAS` and
prints every line the app sends; type a line (`FADER 1 40`, `ENC 2`, `BTN 1 1`…) to send it
to the app.

```
cd app/src-tauri
cargo run --example fake_console                  # prints e.g. "fake console on /dev/pts/3"
FADER_CONSOLE_FAKE_AUDIO=1 cargo run -- --no-tray -v --usb /dev/pts/3   # another terminal
cargo run -- --quit                               # a third: stops it
```

## The windows and the tray

- **Main window** (design A): Faders, Collections, Joined apps, Apps, Console, Updates.
  Closing it hides it; the app keeps running in the tray. Without a tray (e.g. GNOME without
  the AppIndicator extension) the window opens at start and starting the app again shows it.
- **Tray flyout** (design C): the same front end at `index.html?view=flyout`, a frameless
  window fitted to its content. Windows: left-click the tray icon. Linux: "Quick controls"
  in the tray menu. Esc or clicking elsewhere closes it.
- The front end only sends commands (`ui/src/lib/api.ts`) and draws the engine's `state` and
  `screens` events; it never writes `config.json`.
- To work on the windows without the app, `cd ui && npm run dev` and open
  `http://localhost:5173/mock.html` (or `/mock.html?view=flyout`): the windows against
  made-up state (`ui/src/dev/`, not part of the build).

## Audio, icons and media keys

- **Windows:** the default output device's volume is the master; every audio session is one
  app, keyed by its exe (`spotify.exe`, named `Spotify`; the system sounds are `system`). The
  device is looked up again every 3 s and after any error. Icons are the exe's own icon.
  Buttons 5 and up press the media keys.
- **Linux:** the default sink is the master; the playing streams are grouped by program
  (`application.process.binary`, else `application.name`). If the sound server goes away the
  app shows nothing and connects again when it's back. Icons come from the programs'
  `.desktop` files and the icon themes (PNG, SVG, XPM; Flatpak and Snap folders too). Buttons 5
  and up go to the playing MPRIS player over D-Bus, or to `playerctl` if no player answers.
- Icons are looked up once per app (and "no icon" is remembered) and made exactly like the
  Python app makes them, so the console's stored icons stay valid. The window gets them as PNG
  from `icon://<key>` (`iconUrl()` in `ui/src/lib/api.ts`).

### Trying the Linux audio without a desktop

A PulseAudio server with two pretend outputs and some pretend apps playing:

```
sudo apt install pulseaudio pulseaudio-utils
export XDG_RUNTIME_DIR=/tmp/pa && mkdir -p -m 700 $XDG_RUNTIME_DIR
printf 'load-module module-native-protocol-unix\nload-module module-null-sink sink_name=speakers\n' > /tmp/pa.pa
pulseaudio -n -F /tmp/pa.pa --daemonize=yes --exit-idle-time=-1
pacat --playback /dev/zero --property=application.name=Spotify --property=application.process.binary=spotify &
pacat --playback /dev/zero --property=application.name=Firefox --property=application.process.binary=firefox &
pacat --playback /dev/zero --property=application.name=Firefox --property=application.process.binary=firefox --channels=1 &

cd app/src-tauri
cargo run -- --apps                                        # master, spotify, firefox
cargo test --lib live_pulseaudio -- --ignored --nocapture  # sets and mutes, checked with pactl
```

## Song covers

New in this app (the Python one never sends `ART`): the cover of what an app is playing shows on
its fader screen in place of its icon, and on its fader card and tray row in the windows.
"Show song covers on the console" (`show_covers`) turns it off; turning it off takes the
covers off the console.

- **Windows:** the system's media sessions (what the volume flyout's media controls show). A
  session belongs to the app whose exe name matches its id, with or without `.exe` (`Spotify.exe`,
  `Chrome`, `MSEdge`); a Store app's to the running exes of its package; Firefox's (a hash) is
  looked up under `HKCU`/`HKLM\Software\Mozilla\Firefox\TaskBarIDs`.
- **Linux:** every MPRIS player on the session bus. A player belongs to the app named by its
  `DesktopEntry`, else by the program that owns its bus name (`/proc/<pid>/exe`, as the audio
  keys apps), else by its bus name (`org.mpris.MediaPlayer2.<name>`). `file://` covers are read,
  `http(s)://` ones downloaded (5 s to connect, 10 s in all, at most 8 MB).
- Only players that are playing or paused have a cover: it goes when playback stops or the
  player closes. Both watchers wake on the system's change events; neither polls.
- On the console: `ART n 64 64 <pixels>` after the fader's `CH` (made exactly like icons), `ART n`
  when the app has no cover any more, and again after any `CH` that changes the name or icon
  (the console drops the cover then). A fader shows the cover of the app whose icon it shows,
  else of another app it controls (a joined group's members in order, the app a collection
  controls); never on the master fader. Over Bluetooth at most one picture a second: faders
  take turns and the latest cover is the one that goes.
- The window loads covers from `cover://<key>#<cover id>` (the id only changes the address when
  the picture changes).
- `--diagnose` says `song covers: ok (MPRIS, 1 player(s) running)` or `unavailable (why)`.

### Trying covers without a player (Linux)

A pretend MPRIS player (`cargo run --example fake_mpris -- <name> [picture]`; type `art <file>`,
`noart`, `play`, `pause`, `stop`) on a session bus of its own, with the pretend console and the
made-up audio (whose apps are spotify, discord and firefox):

```
cd app/src-tauri && cargo build --examples
export DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/fc-bus
dbus-daemon --session --nofork --address $DBUS_SESSION_BUS_ADDRESS &
cargo run --example fake_console                                    # terminal 1: note the port
cargo run --example fake_mpris -- spotify                           # terminal 2
FADER_CONSOLE_FAKE_AUDIO=1 cargo run -- --no-tray -v --usb /dev/pts/N   # terminal 3
cargo test --lib live_mpris -- --ignored                            # the watcher against it, by itself
```

The console gets `CH 1 - 80 0 Spotify`, then `ART 1 64 64 …`; `stop` in the player's terminal
sends `ART 1`.

## Notes

- Tauri only accepts letters, digits, `-` and `.` in its app identifier, so `tauri.conf.json`
  uses `io.github.blake-mccullough.fader-console`. The Linux desktop file and icon are meant to
  keep the Python app's name, `io.github.blake_mccullough.fader_console`, when packaging is done.
