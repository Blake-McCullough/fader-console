//! The windows and the tray: Tauri, its commands (what the windows ask the engine) and events
//! (what the engine tells them: `state` and `screens`).
//!
//! - The main window is made the first time it's shown (an app started in the tray runs no
//!   web view until then) and hides when closed; 30 s later it's let go of, and made again,
//!   on the page it had open, when it's next shown. The app keeps running in the tray (the
//!   first time it's closed, a notification says so). Without a tray it opens at start, and
//!   starting the app again shows it.
//! - The tray flyout is a second window (`?view=flyout`), made the first time it's opened:
//!   frameless, on top, not in the taskbar. Windows: a left click on the tray icon opens and
//!   closes it, above the icon. Linux: "Quick controls" in the tray menu, top right. It closes
//!   on Esc and when it loses focus.
//! - The volume overlay is a third window (`?view=overlay`): when the console changes a volume
//!   or a mute, it shows what and how much at the top of the main screen for a moment, over
//!   other windows (and borderless games), without taking the focus. Made when first needed,
//!   let go of after 5 minutes without changes.

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    Emitter, LogicalSize, Manager, PhysicalPosition, RunEvent, State, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};
use tokio::task::JoinHandle;

use crate::config::Config;
use crate::controller::{Overlay, Snapshot};
use crate::engine::{self, Command, EngineHandle, Events, Options, Screens};
use crate::flyout;
use crate::instance::Instance;
use crate::tray::{self, Entry, TrayState, UpdateEntry};
use crate::version;

const MAIN: &str = "main";
/// The main window is let go of (its web view ends) this long after it was closed, unless it's
/// shown again before: reopening soon after is instant, and an app left in the tray doesn't
/// keep a web view all day.
const LET_GO_AFTER: Duration = Duration::from_secs(30);
/// The pages of the main window, as the front end names them.
const PAGES: [&str; 6] = [
    "faders",
    "collections",
    "joined",
    "apps",
    "console",
    "updates",
];
const FLYOUT: &str = "flyout";
const OVERLAY: &str = "overlay";
/// The overlay's size and its distance from the top of the screen (logical pixels).
const OVERLAY_SIZE: (f64, f64) = (380.0, 92.0);
const OVERLAY_TOP: f64 = 28.0;
/// How long the overlay stays up after the last change (it fades out at the end).
const OVERLAY_FOR: Duration = Duration::from_millis(1600);
/// A hidden overlay is let go of after this long without changes.
const OVERLAY_LET_GO: Duration = Duration::from_secs(300);
const TRAY_ID: &str = "main";
/// Tray icon size (the system scales it).
const TRAY_ICON: u32 = 32;
/// Most Linux trays (AppIndicator) don't report left clicks: the flyout opens from the menu.
const QUICK_CONTROLS: bool = cfg!(target_os = "linux");

/// Why there can't be a window here, if there can't.
pub fn unavailable() -> Option<String> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Some("no display".into());
    }
    None
}

struct TauriEvents(tauri::AppHandle);

impl Events for TauriEvents {
    fn state(&self, snapshot: &Snapshot) {
        let _ = self.0.emit("state", snapshot);
        update_tray(&self.0, snapshot);
    }

    fn screens(&self, screens: &Screens) {
        let _ = self.0.emit("screens", screens);
    }

    fn quit(&self) {
        self.0.exit(0);
    }

    fn overlay(&self, overlay: &Overlay) {
        show_overlay(&self.0, overlay.clone());
    }
}

/// The windows' and the tray's own state (the engine owns everything else).
struct Shell {
    has_tray: bool,
    /// The "still running" notification was shown.
    told_hidden: AtomicBool,
    /// What the tray shows now.
    tray: Mutex<Option<TrayState>>,
    announcer: Mutex<tray::Announcer>,
    flyout: Mutex<FlyoutPlace>,
    /// The page the main window last had open: a window made again opens on it.
    page: Mutex<Option<&'static str>>,
    /// Counts the main window's hides and shows; a pending let-go only acts if it's unchanged.
    shown_count: AtomicU64,
    /// The same for the flyout.
    flyout_count: AtomicU64,
    /// What the overlay shows, and when that came.
    overlay: Mutex<Option<(Overlay, Instant)>>,
    /// Counts the overlay's changes; a pending hide only acts if it's unchanged.
    overlay_count: AtomicU64,
    /// The overlay is up.
    overlay_up: AtomicBool,
}

struct FlyoutPlace {
    /// The tray icon, in physical pixels (Windows).
    anchor: Option<flyout::Rect>,
    /// Logical height the flyout's content asked for.
    height: f64,
    /// When it last hid because it lost focus.
    hidden_at: Option<Instant>,
}

fn engine_send(app: &tauri::AppHandle, cmd: Command) {
    if let Some(engine) = app.try_state::<EngineHandle>() {
        engine.send(cmd);
    }
}

/// Brings up the main window.
fn show_main(app: &tauri::AppHandle) {
    show_main_at(app, None);
}

/// Brings up the main window, on this page if given. The window is made the first time it's
/// needed: like the Python app's, it doesn't exist before then, so an app started in the tray
/// runs no web view.
fn show_main_at(app: &tauri::AppHandle, page: Option<&'static str>) {
    let remembered = app.try_state::<Shell>().and_then(|shell| {
        // a let-go waiting since the window was closed no longer applies
        shell.shown_count.fetch_add(1, Ordering::SeqCst);
        *shell.page.lock().unwrap()
    });
    if let Some(w) = app.get_webview_window(MAIN) {
        reveal_main(app, &w);
        if let Some(page) = page {
            let _ = app.emit_to(MAIN, "navigate", page);
        }
        return;
    }
    let page = page.or(remembered);
    let app = app.clone();
    off_the_handler(&MAKING_MAIN, move || match make_main(&app, page) {
        Ok(w) => reveal_main(&app, &w),
        Err(e) => log::warn!("can't open the window: {e}"),
    });
}

fn reveal_main(app: &tauri::AppHandle, w: &tauri::WebviewWindow) {
    let _ = w.show();
    let _ = w.unminimize();
    let _ = w.set_focus();
    engine_send(app, Command::WindowShown { shown: true });
}

/// Makes the main window from its entry in tauri.conf.json (which Tauri doesn't make at start).
fn make_main(
    app: &tauri::AppHandle,
    page: Option<&'static str>,
) -> tauri::Result<tauri::WebviewWindow> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .cloned()
        .unwrap_or_default();
    config.label = MAIN.into();
    if let Some(page) = page.filter(|p| *p != "faders") {
        config.url = WebviewUrl::App(format!("index.html?page={page}").into());
    }
    let w = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    let handle = app.clone();
    w.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            hide_main(&handle);
        }
    });
    Ok(w)
}

static MAKING_MAIN: AtomicBool = AtomicBool::new(false);
static MAKING_FLYOUT: AtomicBool = AtomicBool::new(false);
static MAKING_OVERLAY: AtomicBool = AtomicBool::new(false);

/// Makes a window on a thread of its own, once at a time (`busy`). Tauri's window builder can
/// deadlock on Windows (WebView2) when it runs inside an event handler such as a tray click.
fn off_the_handler(busy: &'static AtomicBool, make: impl FnOnce() + Send + 'static) {
    if busy.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("make-window".into())
        .spawn(move || {
            make();
            busy.store(false, Ordering::SeqCst);
        });
    if let Err(e) = spawned {
        log::warn!("can't open the window: {e}");
        busy.store(false, Ordering::SeqCst);
    }
}

/// Closing the main window hides it: the app keeps running.
fn hide_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.hide();
    }
    engine_send(app, Command::WindowShown { shown: false });
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    if shell.has_tray && !shell.told_hidden.swap(true, Ordering::SeqCst) {
        tray::notify(tray::STILL_RUNNING);
    }
    let_go_later(app, MAIN, |shell| &shell.shown_count);
}

/// Destroys the hidden window `label` after [`LET_GO_AFTER`], unless it was shown (its
/// `counter` moved on) in the meantime. Its web view ends with it; it's made again when needed.
fn let_go_later(app: &tauri::AppHandle, label: &'static str, counter: fn(&Shell) -> &AtomicU64) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    let count = counter(&shell).fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(LET_GO_AFTER).await;
        let Some(shell) = app.try_state::<Shell>() else {
            return;
        };
        if counter(&shell).load(Ordering::SeqCst) != count {
            return; // shown again (and maybe hidden again) since
        }
        if let Some(w) = app.get_webview_window(label) {
            if !w.is_visible().unwrap_or(false) {
                log::debug!("letting go of the hidden {label} window");
                let _ = w.destroy();
                // hand what the web view's side of this process freed back to the system
                #[cfg(target_os = "linux")]
                {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    // SAFETY: malloc_trim only releases free memory at the top of glibc's heaps
                    unsafe { libc::malloc_trim(0) };
                }
            }
        }
    });
}

// ---------------------------------------------------------------- the tray

fn tray_icon(connected: bool) -> tauri::image::Image<'static> {
    tauri::image::Image::new_owned(tray::icon_rgba(connected, TRAY_ICON), TRAY_ICON, TRAY_ICON)
}

fn tray_menu(app: &tauri::AppHandle, state: &TrayState) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for entry in tray::menu(state, QUICK_CONTROLS) {
        match entry {
            Entry::Item { id, text, enabled } => {
                menu.append(&MenuItem::with_id(app, id, text, enabled, None::<&str>)?)?
            }
            Entry::Separator => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(menu)
}

fn make_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    let state = TrayState {
        status: engine::LOOKING.into(),
        connected: false,
        update: UpdateEntry::None,
        can_install: false,
    };
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tray_icon(false))
        .tooltip(state.tooltip())
        .menu(&tray_menu(app, &state)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| tray_clicked(app, event.id().as_ref()))
        .on_tray_icon_event(|icon, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                let scale = icon
                    .app_handle()
                    .primary_monitor()
                    .ok()
                    .flatten()
                    .map_or(1.0, |m| m.scale_factor());
                let p = rect.position.to_physical::<f64>(scale);
                let size = rect.size.to_physical::<f64>(scale);
                let anchor = flyout::Rect {
                    x: p.x,
                    y: p.y,
                    w: size.width,
                    h: size.height,
                };
                toggle_flyout(icon.app_handle(), Some(anchor));
            }
        })
        .build(app)?;
    if let Some(shell) = app.try_state::<Shell>() {
        *shell.tray.lock().unwrap() = Some(state);
    }
    Ok(())
}

fn tray_clicked(app: &tauri::AppHandle, id: &str) {
    match id {
        tray::QUICK => show_flyout(app, None),
        tray::OPEN => show_main(app),
        tray::UPDATE => {
            let can_install = app
                .try_state::<Shell>()
                .and_then(|s| s.tray.lock().unwrap().as_ref().map(|t| t.can_install))
                .unwrap_or(false);
            if can_install {
                engine_send(app, Command::InstallUpdate);
            } else {
                // this build can't update itself: the Updates page offers the release page
                show_main_at(app, Some("updates"));
            }
        }
        tray::QUIT => engine_send(app, Command::Quit),
        _ => {}
    }
}

/// Redraws the tray when what it shows changed (and says when a new version is out).
fn update_tray(app: &tauri::AppHandle, snap: &Snapshot) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    let state = TrayState::from_snapshot(snap);
    if let Some(text) = shell.announcer.lock().unwrap().check(&state) {
        if shell.has_tray {
            tray::notify(&text);
        }
    }
    {
        let mut shown = shell.tray.lock().unwrap();
        if shown.as_ref() == Some(&state) {
            return;
        }
        *shown = Some(state.clone());
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(icon) = handle.tray_by_id(TRAY_ID) else {
            return;
        };
        match tray_menu(&handle, &state) {
            Ok(menu) => {
                let _ = icon.set_menu(Some(menu));
            }
            Err(e) => log::warn!("can't make the tray menu: {e}"),
        }
        let _ = icon.set_tooltip(Some(state.tooltip()));
        let _ = icon.set_icon(Some(tray_icon(state.connected)));
    });
}

// ---------------------------------------------------------------- the flyout

fn make_flyout(app: &tauri::AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    let height = app
        .try_state::<Shell>()
        .map_or(flyout::MAX_HEIGHT, |s| s.flyout.lock().unwrap().height);
    let w = WebviewWindowBuilder::new(
        app,
        FLYOUT,
        WebviewUrl::App("index.html?view=flyout".into()),
    )
    .title("Fader Console")
    .inner_size(flyout::WIDTH, height)
    // the size is held by min = max; a window that isn't resizable can't be fitted on Linux
    .resizable(true)
    .min_inner_size(flyout::WIDTH, height)
    .max_inner_size(flyout::WIDTH, height)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .build()?;
    let handle = app.clone();
    w.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event {
            hide_flyout(&handle);
        }
    });
    Ok(w)
}

fn hide_flyout(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window(FLYOUT) {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
            if let Some(shell) = app.try_state::<Shell>() {
                shell.flyout.lock().unwrap().hidden_at = Some(Instant::now());
            }
            let_go_later(app, FLYOUT, |shell| &shell.flyout_count);
        }
    }
}

/// Puts the flyout next to the tray icon (or top right) at its current height.
fn place_flyout(app: &tauri::AppHandle, w: &tauri::WebviewWindow) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    let (anchor, height) = {
        let f = shell.flyout.lock().unwrap();
        (f.anchor, f.height)
    };
    let monitor = match anchor {
        Some(a) => app.monitor_from_point(a.x, a.y).ok().flatten(),
        None => app
            .cursor_position()
            .ok()
            .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten()),
    }
    .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let work = flyout::Rect {
        x: area.position.x as f64,
        y: area.position.y as f64,
        w: area.size.width as f64,
        h: area.size.height as f64,
    };
    let size = (flyout::WIDTH * scale, height * scale);
    let (x, y) = flyout::place(anchor, work, size, flyout::GAP * scale);
    let _ = w.set_position(PhysicalPosition::new(x as i32, y as i32));
}

fn show_flyout(app: &tauri::AppHandle, anchor: Option<flyout::Rect>) {
    if let Some(shell) = app.try_state::<Shell>() {
        shell.flyout_count.fetch_add(1, Ordering::SeqCst);
        let mut f = shell.flyout.lock().unwrap();
        if anchor.is_some() {
            f.anchor = anchor;
        }
    }
    let reveal = |app: &tauri::AppHandle, w: &tauri::WebviewWindow| {
        place_flyout(app, w);
        let _ = w.show();
        let _ = w.set_focus();
    };
    match app.get_webview_window(FLYOUT) {
        Some(w) => reveal(app, &w),
        None => {
            let app = app.clone();
            off_the_handler(&MAKING_FLYOUT, move || match make_flyout(&app) {
                Ok(w) => reveal(&app, &w),
                Err(e) => log::warn!("can't open the tray flyout: {e}"),
            });
        }
    }
}

/// A left click on the tray icon: open the flyout, or close it if it's open.
fn toggle_flyout(app: &tauri::AppHandle, anchor: Option<flyout::Rect>) {
    if let Some(w) = app.get_webview_window(FLYOUT) {
        if w.is_visible().unwrap_or(false) {
            hide_flyout(app);
            return;
        }
    }
    // the click on the icon took the focus away from the flyout, which hid it: leave it shut
    let just_hidden = app.try_state::<Shell>().is_some_and(|s| {
        s.flyout
            .lock()
            .unwrap()
            .hidden_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(300))
    });
    if !just_hidden {
        show_flyout(app, anchor);
    }
}

// ---------------------------------------------------------------- the volume overlay

fn make_overlay(app: &tauri::AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    let (w, h) = OVERLAY_SIZE;
    WebviewWindowBuilder::new(
        app,
        OVERLAY,
        WebviewUrl::App("index.html?view=overlay".into()),
    )
    .title("Fader Console volume")
    .inner_size(w, h)
    // held by min = max, as the flyout's
    .resizable(true)
    .min_inner_size(w, h)
    .max_inner_size(w, h)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .focused(false)
    .focusable(false)
    .visible(false)
    .build()
}

/// Top centre of the main screen's work area.
fn place_overlay(app: &tauri::AppHandle, w: &tauri::WebviewWindow) {
    let monitor = app
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| w.current_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let x = area.position.x as f64 + (area.size.width as f64 - OVERLAY_SIZE.0 * scale) / 2.0;
    let y = area.position.y as f64 + OVERLAY_TOP * scale;
    let _ = w.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
}

/// Shows the overlay on top without activating it (a game keeps the keyboard and mouse).
fn overlay_up(w: &tauri::WebviewWindow) {
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        };
        // tao's show activates the window once it exists
        // SAFETY: a window handle of this process, still open
        unsafe {
            let _ = SetWindowPos(
                HWND(hwnd.0),
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
        return;
    }
    let _ = w.show();
}

fn overlay_down(w: &tauri::WebviewWindow) {
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        // SAFETY: a window handle of this process, still open
        unsafe {
            let _ = ShowWindow(HWND(hwnd.0), SW_HIDE);
        }
        return;
    }
    let _ = w.hide();
}

/// The console changed a volume: show it, and hide it again once nothing changed for a while.
fn show_overlay(app: &tauri::AppHandle, overlay: Overlay) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    *shell.overlay.lock().unwrap() = Some((overlay.clone(), Instant::now()));
    let count = shell.overlay_count.fetch_add(1, Ordering::SeqCst) + 1;
    match app.get_webview_window(OVERLAY) {
        Some(w) => {
            let _ = app.emit_to(OVERLAY, "overlay", &overlay);
            if !shell.overlay_up.swap(true, Ordering::SeqCst) {
                place_overlay(app, &w);
                overlay_up(&w);
            }
        }
        None => {
            let app = app.clone();
            // its page asks for what to show (`last_overlay`) once it's loaded
            off_the_handler(&MAKING_OVERLAY, move || match make_overlay(&app) {
                Ok(w) => {
                    let Some(shell) = app.try_state::<Shell>() else {
                        return;
                    };
                    let recent = shell
                        .overlay
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|(_, at)| at.elapsed() < OVERLAY_FOR);
                    if recent && !shell.overlay_up.swap(true, Ordering::SeqCst) {
                        place_overlay(&app, &w);
                        overlay_up(&w);
                    }
                }
                Err(e) => log::warn!("can't open the volume overlay: {e}"),
            });
        }
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let unchanged = |app: &tauri::AppHandle| {
            app.try_state::<Shell>()
                .is_some_and(|s| s.overlay_count.load(Ordering::SeqCst) == count)
        };
        tokio::time::sleep(OVERLAY_FOR).await;
        if !unchanged(&app) {
            return;
        }
        if let (Some(w), Some(shell)) = (app.get_webview_window(OVERLAY), app.try_state::<Shell>())
        {
            shell.overlay_up.store(false, Ordering::SeqCst);
            overlay_down(&w);
        }
        tokio::time::sleep(OVERLAY_LET_GO).await;
        if !unchanged(&app) {
            return;
        }
        if let Some(w) = app.get_webview_window(OVERLAY) {
            log::debug!("letting go of the volume overlay");
            let _ = w.destroy();
        }
    });
}

/// What the overlay shows now (None once it's gone): for its page, when it has just loaded.
#[tauri::command]
fn last_overlay(app: tauri::AppHandle) -> Option<Overlay> {
    let shell = app.try_state::<Shell>()?;
    let last = shell.overlay.lock().unwrap();
    last.as_ref()
        .filter(|(_, at)| at.elapsed() < OVERLAY_FOR)
        .map(|(o, _)| o.clone())
}

struct EngineTask(Mutex<Option<JoinHandle<()>>>);

/// Runs the app with its window (hidden at first with `background`).
pub fn run(
    rt: tokio::runtime::Runtime,
    cfg: Config,
    lock: Instance,
    background: bool,
    options: fn(Config, Arc<dyn Events>) -> Options,
) -> ExitCode {
    tauri::async_runtime::set(rt.handle().clone());
    let handle = rt.handle().clone();
    // held until the very end: `--quit` (and the uninstaller after it) waits for it to go
    let lock = Arc::new(Mutex::new(Some(lock)));
    let held = lock.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_uri_scheme_protocol("icon", |_ctx, request| icon_response(request.uri()))
        .register_uri_scheme_protocol("cover", |_ctx, request| cover_response(request.uri()))
        .invoke_handler(tauri::generate_handler![
            app_version,
            get_state,
            set_slot,
            add_page,
            rename_page,
            remove_page,
            move_page,
            go_to_page,
            set_from_window,
            set_master,
            toggle_mute,
            set_config,
            create_group,
            update_group,
            delete_group,
            set_app_name,
            set_app_color,
            set_hidden,
            add_program,
            forget_apps,
            change_setting,
            reload_console_settings,
            check_console_updates,
            update_console,
            set_preview,
            want_icons,
            reconnect,
            forget_ble,
            set_autostart,
            check_updates,
            install_update,
            open_window,
            window_page,
            open_flyout,
            close_flyout,
            fit_flyout,
            last_overlay,
            quit,
        ])
        .setup(move |app| {
            let has_tray = tray::available();
            if !has_tray {
                log::info!(
                    "no system tray here: closing the window leaves Fader Console running; \
                     start it again to reopen"
                );
            }
            app.manage(Shell {
                has_tray,
                told_hidden: AtomicBool::new(false),
                tray: Mutex::new(None),
                announcer: Mutex::new(tray::Announcer::default()),
                flyout: Mutex::new(FlyoutPlace {
                    anchor: None,
                    height: flyout::MAX_HEIGHT,
                    hidden_at: None,
                }),
                page: Mutex::new(None),
                shown_count: AtomicU64::new(0),
                flyout_count: AtomicU64::new(0),
                overlay: Mutex::new(None),
                overlay_count: AtomicU64::new(0),
                overlay_up: AtomicBool::new(false),
            });
            if let Err(e) = make_tray(app.handle()) {
                log::warn!("can't make the tray icon: {e}");
            }
            let events = Arc::new(TauriEvents(app.handle().clone()));
            let (engine, task) = {
                let _enter = handle.enter();
                engine::start(options(cfg, events))
            };
            let shown = app.handle().clone();
            if let Some(lock) = held.lock().unwrap().as_mut() {
                crate::app::serve_instance(lock, engine.clone(), move |_| show_main(&shown));
            }
            app.manage(engine);
            app.manage(EngineTask(Mutex::new(Some(task))));
            if !background || !has_tray {
                show_main(app.handle());
            } else {
                engine_send(app.handle(), Command::WindowShown { shown: false });
            }
            Ok(())
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            log::error!("can't open the window: {e}");
            return ExitCode::FAILURE;
        }
    };
    let code = app.run_return(|app, event| {
        // the main window is let go of a while after it's closed: that's no reason to quit
        // (quitting from the tray, the engine or `--quit` asks with an exit code)
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = &event
        {
            api.prevent_exit();
        }
        if let RunEvent::Exit = event {
            // stop the engine (it lets go of the console) before the process ends
            if let Some(engine) = app.try_state::<EngineHandle>() {
                engine.send(Command::Quit);
            }
            if let Some(task) = app
                .try_state::<EngineTask>()
                .and_then(|t| t.0.lock().unwrap().take())
            {
                tauri::async_runtime::block_on(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
                });
            }
        }
    });
    rt.shutdown_timeout(Duration::from_secs(1));
    drop(lock.lock().unwrap().take());
    ExitCode::from(code.clamp(0, 255) as u8)
}

// ---------------------------------------------------------------- icon://<key>

/// The app key an `icon:` address asks for: `icon://localhost/<key>` (WebKitGTK),
/// `http://icon.localhost/<key>` (WebView2) or `icon://<key>`; percent-encoded.
pub fn icon_key(uri: &tauri::http::Uri) -> Option<String> {
    let path = uri.path().trim_start_matches('/');
    let raw = if path.is_empty() {
        uri.host().unwrap_or("")
    } else {
        path
    };
    let key = percent_decode(raw)?;
    (!key.is_empty()).then_some(key)
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The app's icon as a PNG, or 404 when it has none (yet).
fn icon_response(uri: &tauri::http::Uri) -> tauri::http::Response<Vec<u8>> {
    png_response(icon_key(uri).and_then(|k| crate::icons::web_icon(&k)))
}

fn png_response(png: Option<Arc<Vec<u8>>>) -> tauri::http::Response<Vec<u8>> {
    let builder = tauri::http::Response::builder().header("Access-Control-Allow-Origin", "*");
    let response = match png {
        Some(png) => builder
            .status(200)
            .header("Content-Type", "image/png")
            .header("Cache-Control", "no-cache")
            .body(png.as_ref().clone()),
        None => builder.status(404).body(Vec::new()),
    };
    response.unwrap_or_default()
}

/// An app's song cover as a PNG (`cover://<key>#<cover id>`, see [`crate::covers::web_name`];
/// the id only makes the address change with the picture), or 404 when it has none.
fn cover_response(uri: &tauri::http::Uri) -> tauri::http::Response<Vec<u8>> {
    let png = icon_key(uri)
        .and_then(|name| crate::covers::web_cover(crate::covers::key_of_web_name(&name)));
    png_response(png)
}

// ---------------------------------------------------------------- commands

type Answer = Result<Value, String>;

/// The app's version for the window (x.y.z, or x.y.z-dev+sha).
#[tauri::command]
fn app_version() -> &'static str {
    version::VERSION
}

#[tauri::command]
async fn get_state(engine: State<'_, EngineHandle>) -> Answer {
    engine.state().await
}

#[tauri::command]
async fn set_slot(
    engine: State<'_, EngineHandle>,
    page: usize,
    fader: usize,
    slot: Value,
) -> Answer {
    engine.call(Command::SetSlot { page, fader, slot }).await
}

#[tauri::command]
async fn add_page(engine: State<'_, EngineHandle>, name: String) -> Answer {
    engine.call(Command::AddPage { name }).await
}

#[tauri::command]
async fn rename_page(engine: State<'_, EngineHandle>, page: usize, name: String) -> Answer {
    engine.call(Command::RenamePage { page, name }).await
}

#[tauri::command]
async fn remove_page(engine: State<'_, EngineHandle>, page: usize) -> Answer {
    engine.call(Command::RemovePage { page }).await
}

#[tauri::command]
async fn move_page(engine: State<'_, EngineHandle>, from: usize, to: usize) -> Answer {
    engine.call(Command::MovePage { from, to }).await
}

#[tauri::command]
async fn go_to_page(engine: State<'_, EngineHandle>, page: i64) -> Answer {
    engine.call(Command::GoToPage { page }).await
}

#[tauri::command]
async fn set_from_window(
    engine: State<'_, EngineHandle>,
    page: i64,
    fader: i64,
    value: i64,
) -> Answer {
    engine
        .call(Command::SetFromWindow { page, fader, value })
        .await
}

#[tauri::command]
async fn set_master(engine: State<'_, EngineHandle>, value: i64) -> Answer {
    engine.call(Command::SetMaster { value }).await
}

#[tauri::command]
async fn toggle_mute(engine: State<'_, EngineHandle>, keys: Vec<String>) -> Answer {
    engine.call(Command::ToggleMute { keys }).await
}

#[tauri::command]
async fn set_config(engine: State<'_, EngineHandle>, key: String, value: Value) -> Answer {
    engine.call(Command::SetConfig { key, value }).await
}

#[tauri::command]
async fn create_group(engine: State<'_, EngineHandle>, kind: String, name: String) -> Answer {
    engine.call(Command::CreateGroup { kind, name }).await
}

#[tauri::command]
async fn update_group(
    engine: State<'_, EngineHandle>,
    kind: String,
    id: String,
    changes: Value,
) -> Answer {
    engine
        .call(Command::UpdateGroup { kind, id, changes })
        .await
}

#[tauri::command]
async fn delete_group(engine: State<'_, EngineHandle>, kind: String, id: String) -> Answer {
    engine.call(Command::DeleteGroup { kind, id }).await
}

#[tauri::command]
async fn set_app_name(engine: State<'_, EngineHandle>, key: String, name: String) -> Answer {
    engine.call(Command::SetAppName { key, name }).await
}

#[tauri::command]
async fn set_app_color(engine: State<'_, EngineHandle>, key: String, color: String) -> Answer {
    engine.call(Command::SetAppColor { key, color }).await
}

#[tauri::command]
async fn set_hidden(engine: State<'_, EngineHandle>, key: String, hidden: bool) -> Answer {
    engine.call(Command::SetHidden { key, hidden }).await
}

#[tauri::command]
async fn add_program(engine: State<'_, EngineHandle>, name: String) -> Answer {
    engine.call(Command::AddProgram { name }).await
}

#[tauri::command]
async fn forget_apps(engine: State<'_, EngineHandle>, keys: Vec<String>) -> Answer {
    engine.call(Command::ForgetApps { keys }).await
}

#[tauri::command]
async fn change_setting(engine: State<'_, EngineHandle>, key: String, value: Value) -> Answer {
    engine.call(Command::ChangeSetting { key, value }).await
}

#[tauri::command]
async fn reload_console_settings(engine: State<'_, EngineHandle>) -> Answer {
    engine.call(Command::ReloadConsoleSettings).await
}

#[tauri::command]
async fn check_console_updates(engine: State<'_, EngineHandle>) -> Answer {
    engine.call(Command::CheckConsoleUpdates).await
}

#[tauri::command]
async fn update_console(engine: State<'_, EngineHandle>) -> Answer {
    engine.call(Command::UpdateConsole).await
}

#[tauri::command]
async fn set_preview(engine: State<'_, EngineHandle>, on: bool) -> Answer {
    engine.call(Command::SetPreview { on }).await
}

#[tauri::command]
async fn want_icons(engine: State<'_, EngineHandle>, keys: Vec<String>) -> Answer {
    engine.call(Command::WantIcons { keys }).await
}

#[tauri::command]
async fn reconnect(engine: State<'_, EngineHandle>) -> Answer {
    engine.call(Command::Reconnect).await
}

#[tauri::command]
async fn forget_ble(engine: State<'_, EngineHandle>) -> Answer {
    engine.call(Command::ForgetBle).await
}

#[tauri::command]
async fn set_autostart(engine: State<'_, EngineHandle>, on: bool) -> Answer {
    engine.call(Command::SetAutostart { on }).await
}

#[tauri::command]
async fn check_updates(engine: State<'_, EngineHandle>) -> Answer {
    engine.call(Command::CheckUpdates).await
}

#[tauri::command]
async fn install_update(engine: State<'_, EngineHandle>) -> Answer {
    engine.call(Command::InstallUpdate).await
}

#[tauri::command]
fn open_window(app: tauri::AppHandle) {
    show_main(&app);
}

#[tauri::command]
fn window_page(app: tauri::AppHandle, page: String) {
    if let Some(shell) = app.try_state::<Shell>() {
        if let Some(p) = PAGES.iter().find(|p| **p == page) {
            *shell.page.lock().unwrap() = Some(p);
        }
    }
}

#[tauri::command]
fn open_flyout(app: tauri::AppHandle) {
    toggle_flyout(&app, None);
}

#[tauri::command]
fn close_flyout(app: tauri::AppHandle) {
    hide_flyout(&app);
}

/// The flyout's content is `height` (logical pixels) tall: fit the window to it.
#[tauri::command]
fn fit_flyout(app: tauri::AppHandle, height: f64) {
    let height = flyout::height(height);
    if let Some(shell) = app.try_state::<Shell>() {
        shell.flyout.lock().unwrap().height = height;
    }
    if let Some(w) = app.get_webview_window(FLYOUT) {
        let size = LogicalSize::new(flyout::WIDTH, height);
        // min first when growing, max first when shrinking, so min <= max all along
        let _ = w.set_max_size(Some(LogicalSize::new(flyout::WIDTH, flyout::MAX_HEIGHT)));
        let _ = w.set_min_size(Some(size));
        let _ = w.set_max_size(Some(size));
        let _ = w.set_size(size);
        place_flyout(&app, &w);
    }
}

#[tauri::command]
async fn quit(engine: State<'_, EngineHandle>) -> Answer {
    engine.call(Command::Quit).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_addresses_give_the_app_key() {
        let key = |s: &str| icon_key(&s.parse().unwrap());
        assert_eq!(key("icon://localhost/spotify").as_deref(), Some("spotify"));
        assert_eq!(
            key("http://icon.localhost/spotify.exe").as_deref(),
            Some("spotify.exe")
        );
        assert_eq!(key("icon://firefox").as_deref(), Some("firefox"));
        assert_eq!(
            key("icon://localhost/alsa%20plug-in%20%5Bmpv%5D").as_deref(),
            Some("alsa plug-in [mpv]")
        );
        assert_eq!(
            key("icon://localhost/M%C3%BAsica.exe").as_deref(),
            Some("Música.exe")
        );
        assert_eq!(key("icon://localhost/bad%zz"), None);
    }

    #[test]
    fn unknown_icons_are_not_found() {
        let r = icon_response(&"icon://localhost/no-such-app".parse().unwrap());
        assert_eq!(r.status(), 404);
    }

    #[test]
    fn covers_are_served_as_png() {
        let r = cover_response(&"cover://localhost/no-such-app".parse().unwrap());
        assert_eq!(r.status(), 404);
        let r = cover_response(&"http://cover.localhost/no-such-app.exe".parse().unwrap());
        assert_eq!(r.status(), 404);
        let cover = crate::covers::Cover::from_image(&image::RgbaImage::from_pixel(
            300,
            300,
            image::Rgba([30, 215, 96, 255]),
        ));
        crate::covers::set_web_cover("gui-test player", Some(&cover));
        // the window asks for convertFileSrc(cover, "cover"): the name, percent-encoded
        let name = crate::covers::web_name("gui-test player", &cover).replace(' ', "%20");
        for uri in [
            format!("cover://localhost/{}", name.replace('#', "%23")),
            format!("http://cover.localhost/{}", name.replace('#', "%23")),
            "cover://localhost/gui-test%20player".to_string(),
        ] {
            let r = cover_response(&uri.parse().unwrap());
            assert_eq!(r.status(), 200, "{uri}");
            assert_eq!(r.headers()["Content-Type"], "image/png");
            assert_eq!(r.body(), &*cover.png);
            assert!(r.body().starts_with(b"\x89PNG"));
        }
        crate::covers::set_web_cover("gui-test player", None);
        let r = cover_response(&"cover://localhost/gui-test%20player".parse().unwrap());
        assert_eq!(r.status(), 404);
    }
}
