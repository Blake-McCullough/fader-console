# PC app (Rust + Tauri)

The PC app: a Rust core with a web front end, built with Tauri 2. The releases ship it from
0.4.0; it replaced the Python app in [`pc/`](../pc), which shipped up to 0.3.0. An installed
Python app updates to this one by itself and keeps its settings.
[`PARITY.md`](PARITY.md) says how it was checked against the Python app and what is still to
try on Windows and with a real console.

| Folder | Contents |
|---|---|
| `src-tauri/` | The Rust crate (`fader-console`): command line, engine, console link, audio |
| `ui/` | The windows' front end: Svelte 5 + TypeScript + Vite, tested with Vitest |
| `packaging/` | The Windows installer (Inno Setup) and the Arch Linux `PKGBUILD` |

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
2 s ping, 10 s silence and 15 s USB check are checked exactly. `tests/command_line.rs` also runs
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
Windows and Linux for every change under `app/`, then builds `FaderConsole.exe` and its
installer `FaderConsole-Setup-x64.exe` (artifact `app-windows`) and the AppImage
`fader-console-x86_64` (artifact `app-linux`, built on Ubuntu 22.04 so it runs on older
distros), and checks that `--version` prints the version and `--diagnose` reports nothing as
`FAILED`. The installer is tested too: a silent install (as the self-updater runs it) must write
the start-at-log-in value, start the app again, report the right version from the installed
exe, and uninstall cleanly. Called with `release: true` (the way `release.yml` calls `pc.yml`),
the artifacts hold only the two release assets.

The Windows code can be type-checked on Linux with `RUSTC_BOOTSTRAP=1` and `-Zbuild-std`; ring
(the TLS crypto) compiles C for it, so it needs clang-cl, llvm-lib and stand-ins for three C headers
(`assert.h`, `string.h`, `stdlib.h` with the few declarations ring uses), e.g. in `/tmp/winstub`:

```
rustup component add rust-src
CC_x86_64_pc_windows_msvc=clang-cl AR_x86_64_pc_windows_msvc=llvm-lib \
CFLAGS_x86_64_pc_windows_msvc="/imsvc /tmp/winstub" RUSTC_BOOTSTRAP=1 \
  cargo clippy --all-targets --locked -Zbuild-std=std,panic_abort \
  --target x86_64-pc-windows-msvc --target-dir /tmp/wintarget -- -D warnings
```

## Command line

The same flags as the Python app: `--version`, `--background`, `--no-tray` / `--headless`,
`--usb [PORT]`, `--ble [ADDRESS]`, `--list`, `--apps`, `--diagnose [FILE]`, `--quit`,
`-v` / `--verbose`. Only one copy runs at a time, using the Python app's lock, so a Python
copy and a Rust copy keep each other out too: a second start opens the first one's window
(or just exits, with `--background`), and `--quit` closes the running copy and waits (up to
10 s) until it has ended, so the uninstaller can remove it (exit code 1 if none was running).

`--apps` and `--diagnose` read the system's audio: Windows Core Audio, or PulseAudio (PipeWire
through pipewire-pulse) on Linux. With no sound server or output device, `--apps` says why
and exits with 1, and `--diagnose` says `audio channels: unavailable (…)`, which isn't a
failure. These environment variables are for trying things out:

| Variable | Effect |
|---|---|
| `FADER_CONSOLE_FAKE_AUDIO=1` | Made-up apps (master, Spotify, Discord, Firefox) instead of the system's audio |
| `FADER_CONSOLE_INSTANCE=<name>` | Another single-instance lock (a name on Linux, a port on Windows), so tests don't meet a running copy |
| `FADER_CONSOLE_RESTARTED=1` | Set by the self-updater: wait up to 10 s for the old copy's lock |
| `FADER_CONSOLE_UPDATE_API=<url>` | Ask this address for the latest release instead of GitHub's API (as the Python app does) |
| `FADER_CONSOLE_INSTALL_UPDATE=1` | Install an update as soon as a check finds one, as if "Update to x.y.z" was clicked (for trying the self-update without a window) |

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
  It's made the first time it's shown (an app started in the tray runs no web view until
  then); closing it hides it, and 30 s later it's let go of (made again, on the page it had
  open, when it's next shown); the app keeps running in the tray. The flyout is let go of
  the same way. Without a tray (e.g. GNOME without
  the AppIndicator extension) the window opens at start and starting the app again shows it.
- **Tray flyout** (design C): the same front end at `index.html?view=flyout`, a frameless
  window fitted to its content. Windows: left-click the tray icon. Linux: "Quick controls"
  in the tray menu. Esc or clicking elsewhere closes it.
- **Volume overlay**: `index.html?view=overlay`, a frameless, transparent window at the top
  centre of the main screen. When the console changes a volume or a mute (a fader moved by
  hand, the knob, a mute button; never a change made on the PC) it shows the app, its level
  and whether it's muted, and goes 1.6 s after the last change. It never takes the focus
  (Windows: shown with `SWP_NOACTIVATE`), so a game keeps the keyboard and mouse; it shows
  over borderless games, not exclusive full screen ones. "Show the volume at the top of the
  screen..." (`volume_overlay`) turns it off. Made when first needed, let go of after 5
  minutes without changes.
- The front end only sends commands (`ui/src/lib/api.ts`) and draws the engine's `state` and
  `screens` events; it never writes `config.json`.
- To work on the windows without the app, `cd ui && npm run dev` and open
  `http://localhost:5173/mock.html` (or `?view=flyout`, `?view=overlay&volume=42`): the windows against
  made-up state (`ui/src/dev/`, not part of the build).

## Audio, icons and media keys

- **Windows:** the default output device's volume is the master; every audio session is one
  app, keyed by its exe (`spotify.exe`, named `Spotify`; the system sounds are `system`). The
  device is looked up again every 3 s and after any error. Icons are the exe's own icon,
  taken at 256x256 and drawn onto black and onto white, which gives its see-through parts back.
  Buttons 5 and up press the media keys.
- **Linux:** the default sink is the master; the playing streams are grouped by program
  (`application.process.binary`, else `application.name`). If the sound server goes away the
  app shows nothing and connects again when it's back. Icons come from the programs'
  `.desktop` files and the icon themes (PNG at 128 or the closest size, SVG drawn at 128, XPM;
  Flatpak and Snap folders too). Buttons 5
  and up go to the playing MPRIS player over D-Bus, or to `playerctl` if no player answers.
- Icons are looked up once per app (and "no icon" is remembered). The console's 64x64 is
  made from the picture exactly like the Python app makes it (fitted onto black, RGB565). The
  window gets the picture itself, up to 128x128 and see-through around the icon, as PNG from
  `icon://<key>` (`iconUrl()` in `ui/src/lib/api.ts`), so icons stay sharp on scaled-up screens.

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

## What's playing

New in this app (the Python one sends none of it): the song, artist and cover of what's playing
show on the console's main screen (the cover inside the master dial). The fader screens keep
their icons. "Show what's playing ... on the console's main screen" (`show_covers`) turns it off;
turning it off takes it off the console.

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
- What's playing is the player that's playing (paused only when nothing plays), the system's
  current session first; one with neither a title nor a cover doesn't count.
- On the console: `NOW <title>|<artist>` (`NOW` when nothing plays) and `NOWART <s> <s> <pixels>`
  (`NOWART`: no cover), each sent when it changes and again to a console that (re)starts. The
  cover is 88x88 for a 240x320 main screen, 128x128 for a 320x480 one (`INFO main`), 64x64 over
  Bluetooth.
- Covers on the fader screens (`ART n`, see the protocol) are still in the controller but off
  (`Controller::fader_covers`); its tests turn them on.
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

The console gets `NOW <title>|<artist>` and `NOWART 88 88 …` for its main screen; `stop` in the
player's terminal sends `NOW` and `NOWART`.

## Notes

- The link: a ping every 2 s; 10 s without a line from the console drops it (the console
  clears its channels after 10 s without one from the PC, and says `SENDALL` when the PC carries
  on, so everything is sent again). Over USB, lines longer than 2 KB go in 2 KB pieces 6 ms apart:
  the console's USB port drops what doesn't fit in its buffer while it's busy. A Bluetooth link the
  console closes within 3 s, three times in a row, rests Bluetooth for a minute in automatic mode.
  The console's `INFO reset` (why it last started) is logged, so a crash or a power dip shows.
- Console firmware: the app updates the console itself (firmware 0.4.7 and newer, over USB):
  it downloads `fader-console-esp32s3.bin` from the newest release (checked against its
  digest) and sends it with `FWBEGIN` / `FWDATA` / `FWEND` (docs/protocol.md), one 4 KB piece
  at a time, nothing else meanwhile. It does so by itself when the console has "Install console
  firmware updates automatically" on and the release is newer (once a run for each version), or
  from the Console page's button. Over Bluetooth, or with older firmware, the button asks the
  console to update itself over Wi-Fi (`UPDATE`). Flashing the `-full.bin` by hand wipes the
  console's settings (it covers the settings area); an update from the app or over Wi-Fi doesn't.
- Tauri only accepts letters, digits, `-` and `.` in its app identifier, so `tauri.conf.json`
  uses `io.github.blake-mccullough.fader-console`. The Linux desktop file and icon are meant to
  keep the Python app's name, `io.github.blake_mccullough.fader_console`, when packaging is done.

## Updates and start at log-in

Both work like the Python app's (`updater.py`, `autostart.py`), so either app updates the other
and the start-at-log-in setting carries over.

- **Checks:** GitHub's latest release (`FADER_CONSOLE_UPDATE_API` to ask elsewhere), 10 s after
  start and then every 6 hours while "Check for updates automatically" is on, and on "Check
  now". A version is newer by its first three numbers (`0.3.0-dev+…` isn't offered `0.3.0`).
- **Installing** ("Update to x.y.z" in the tray menu or on the Updates page), only in release
  builds (a plain `x.y.z` version): the release asset for this system
  (`FaderConsole-Setup-x64.exe` / `fader-console-x86_64`) is downloaded, with its progress in the
  tray menu, and refused unless it matches the release's SHA-256 `digest`.
  - **Windows:** to `%LOCALAPPDATA%\FaderConsole\update\FaderConsole-Setup-<v>.exe`, started
    with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS`; the app quits and the
    installer starts the new one with `--background`.
  - **Linux (AppImage only):** to `$XDG_CACHE_HOME/fader-console/update/fader-console-<v>`; it
    must run and print the new version with `--version`; then it's copied next to the AppImage
    file (`$APPIMAGE`, not the binary mounted from it) as `<file>.new` and renamed over it, or
    put there with `pkexec install` when the folder isn't writable. The app quits and starts the
    new file with `--background` and `FADER_CONSOLE_RESTARTED=1`, without the AppImage's own
    variables. A distro package or a build from source only says an update is out.
  - **Other builds** (dev builds, the Arch package): "Open the release page" in the browser.
- **The Python app's last release installs this app** through the same path: its installer has
  the Python installer's AppId, folder and exe name, and the AppImage replaces its PyInstaller
  binary. Started by a PyInstaller build, the app first starts itself again without that
  build's unpacked libraries in `LD_LIBRARY_PATH`.
- **Start at log-in** (Console → This PC): the `HKCU\…\Run` value `FaderConsole` =
  `"<path>\FaderConsole.exe" --background` on Windows (the installer's Start-up task writes the
  same), `$XDG_CONFIG_HOME/autostart/fader-console.desktop` on Linux with `Exec=<AppImage file>
  --background`. Both are byte for byte what the Python app writes (`tests/fixtures/
  autostart_entries.json`, made by `gen_autostart.py` from `autostart.py`), and an entry either
  app made shows as on.

### Trying the self-update (Linux)

[`packaging/try-self-update.sh`](packaging/try-self-update.sh) builds two AppImages (0.3.0 and
0.3.1 by default), serves a pretend GitHub release of the newer one on 127.0.0.1, starts the
older one from a folder of its own with its own settings, lets it update itself
(`FADER_CONSOLE_INSTALL_UPDATE=1`), and checks that the file was replaced and the new version
runs with `--background` and the same settings. `cargo test --lib a_real_update` runs the same
path in the engine with a shell script as the new build.

## Packaging

- **Windows:** [`packaging/fader-console.iss`](packaging/fader-console.iss) (Inno Setup 6), made
  by CI from the built `FaderConsole.exe`:
  `iscc /DAppVersion=<v> /DSourceDir=<folder with FaderConsole.exe> packaging\fader-console.iss`,
  with Microsoft's WebView2 Evergreen bootstrapper (`MicrosoftEdgeWebview2Setup.exe`, from
  https://go.microsoft.com/fwlink/p/?LinkId=2124703) beside the script. The same identity as the
  Python app's installer, so it upgrades a Python install in place (and removes its
  `_internal` folder). If the WebView2 Runtime is missing, setup runs the bootstrapper silently
  before changing anything, and stops (leaving the old version) if that fails.
- **Linux:** the AppImage, published as the single file `fader-console-x86_64`.
- **Arch Linux:** [`packaging/PKGBUILD`](packaging/PKGBUILD) builds from source
  (`cd app/packaging && makepkg -si`) and installs `/usr/bin/fader-console` with the Python
  package's desktop file and icon name (`io.github.blake_mccullough.fader_console`).
