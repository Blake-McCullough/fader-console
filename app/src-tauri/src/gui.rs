//! The windows: Tauri, its commands (what the windows ask the engine) and events (what the
//! engine tells them: `state` and `screens`).

use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tauri::{Emitter, Manager, RunEvent, State};
use tokio::task::JoinHandle;

use crate::config::Config;
use crate::controller::Snapshot;
use crate::engine::{self, Command, EngineHandle, Events, Options, Screens};
use crate::instance::Instance;
use crate::version;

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
    }

    fn screens(&self, screens: &Screens) {
        let _ = self.0.emit("screens", screens);
    }

    fn quit(&self) {
        self.0.exit(0);
    }
}

/// Brings up the main window.
fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

struct EngineTask(Mutex<Option<JoinHandle<()>>>);
struct Lock(Mutex<Option<Instance>>);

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
    let app = tauri::Builder::default()
        .register_uri_scheme_protocol("icon", |_ctx, request| icon_response(request.uri()))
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
            set_preview,
            reconnect,
            forget_ble,
            set_autostart,
            check_updates,
            install_update,
            open_window,
            open_flyout,
            quit,
        ])
        .setup(move |app| {
            let events = Arc::new(TauriEvents(app.handle().clone()));
            let (engine, task) = {
                let _enter = handle.enter();
                engine::start(options(cfg, events))
            };
            let mut lock = lock;
            let shown = app.handle().clone();
            crate::app::serve_instance(&mut lock, engine.clone(), move |_| show_main(&shown));
            app.manage(engine);
            app.manage(EngineTask(Mutex::new(Some(task))));
            app.manage(Lock(Mutex::new(Some(lock))));
            if !background {
                show_main(app.handle());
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
        if let RunEvent::Exit = event {
            // stop the engine (it lets go of the console) and the lock before the process ends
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
            if let Some(lock) = app
                .try_state::<Lock>()
                .and_then(|l| l.0.lock().unwrap().take())
            {
                drop(lock);
            }
        }
    });
    rt.shutdown_timeout(Duration::from_secs(1));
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
    let png = icon_key(uri).and_then(|k| crate::icons::web_icon(&k));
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
async fn set_preview(engine: State<'_, EngineHandle>, on: bool) -> Answer {
    engine.call(Command::SetPreview { on }).await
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
fn open_flyout() {
    log::info!("the tray popup isn't in this build yet");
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
}
