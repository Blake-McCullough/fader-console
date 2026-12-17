//! Updates the PC app from the repository's GitHub releases, like the Python app's `updater.py`,
//! so the Python app's last release and this app update each other through the same path:
//! the same release asset names, checksums, folders and arguments.
//!
//! - Windows: downloads the installer and runs it silently; it closes the app, replaces it and
//!   starts it again with `--background`.
//! - Linux (AppImage): downloads the new AppImage, checks it runs, and swaps it in place of the
//!   running one (asking for the admin password through polkit if it lives in a system folder),
//!   then starts it again.
//! - Other builds (not a release, or not an AppImage on Linux) only say that an update is out and
//!   open the release page.
//!
//! The engine runs the checks and keeps the state the windows and the tray show; this file is
//! the parts that do the work.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::version;

pub const DEFAULT_API: &str =
    "https://api.github.com/repos/Blake-McCullough/fader-console/releases/latest";
/// Ask another address for the latest release (tests).
pub const API_ENV: &str = "FADER_CONSOLE_UPDATE_API";
/// Install an update as soon as a check finds one, as if "Update to x.y.z" was clicked (for
/// trying the self-update without a window).
pub const INSTALL_ENV: &str = "FADER_CONSOLE_INSTALL_UPDATE";
/// Opened when a release has no page address.
pub const RELEASES_PAGE: &str = "https://github.com/Blake-McCullough/fader-console/releases/latest";
pub const WINDOWS_ASSET: &str = "FaderConsole-Setup-x64.exe";
/// The console's firmware in a release (the app slot only: what the console writes to its spare
/// slot when the app sends it, see `docs/protocol.md`).
pub const FIRMWARE_ASSET: &str = "fader-console-esp32s3.bin";
/// The biggest firmware the console's app slot takes (4 MB).
pub const FIRMWARE_MAX: usize = 4 << 20;
pub const LINUX_ASSET: &str = "fader-console-x86_64";
pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
pub const FIRST_CHECK_AFTER: Duration = Duration::from_secs(10);
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// No data for this long: the download failed.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// The new build has this long to print its version.
const RUN_TIMEOUT: Duration = Duration::from_secs(60);
/// The installer's arguments (the same as the Python app's).
pub const INSTALLER_ARGS: [&str; 4] = [
    "/VERYSILENT",
    "/SUPPRESSMSGBOXES",
    "/NORESTART",
    "/CLOSEAPPLICATIONS",
];

pub const NO_BUILD: &str = "This release has no build for this system.";
pub const CHECKSUM_MISMATCH: &str =
    "The download didn't match the published checksum. Nothing was installed.";
pub const DOESNT_RUN: &str = "The downloaded build doesn't run on this system.";
pub const CANCELLED: &str = "Update cancelled: admin permission wasn't given.";
pub const NO_PKEXEC: &str =
    "pkexec isn't available, so the update can't be installed to a system folder.";
pub const INSTALL_FAILED: &str = "Installing the update failed.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateError(pub String);

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

fn err<T>(text: impl Into<String>) -> Result<T, UpdateError> {
    Err(UpdateError(text.into()))
}

// ---------------------------------------------------------------- versions and releases

/// The first three numbers of a version, ignoring a leading `v` and anything after them.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim_start();
    let v = v.strip_prefix(['v', 'V']).unwrap_or(v);
    let mut rest = v;
    let mut numbers = [0u64; 3];
    for (i, n) in numbers.iter_mut().enumerate() {
        if i > 0 {
            rest = rest.strip_prefix('.')?;
        }
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 {
            return None;
        }
        *n = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
    }
    Some((numbers[0], numbers[1], numbers[2]))
}

/// `candidate` is a later version than `current` (a dev build of x.y.z isn't offered x.y.z).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(a), Some(b)) => a > b,
    }
}

/// The release asset for this system, if there is one.
pub fn asset_name() -> Option<&'static str> {
    if cfg!(windows) {
        Some(WINDOWS_ASSET)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(LINUX_ASSET)
    } else {
        None
    }
}

/// Where to ask for the latest release.
pub fn api_url() -> String {
    std::env::var(API_ENV)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_API.into())
}

/// The AppImage file this copy runs from (Linux), if it's one.
pub fn appimage() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    std::env::var_os("APPIMAGE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The folder an AppImage was started from (its own process starts inside the AppImage).
pub fn callers_folder() -> Option<PathBuf> {
    appimage()?;
    callers_folder_from(std::env::var_os("OWD"), std::env::var_os("PWD"))
}

/// `$OWD`, which the AppImage runtime sets when it mounts the image; else `$PWD`, still the
/// caller's folder when the runtime extracts the image instead (no FUSE, or
/// `APPIMAGE_EXTRACT_AND_RUN=1`): that sets no `OWD`, and the AppImage's launcher changes the
/// folder without changing `PWD`.
pub fn callers_folder_from(
    owd: Option<std::ffi::OsString>,
    pwd: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    [owd, pwd]
        .into_iter()
        .flatten()
        .map(PathBuf::from)
        .find(|p| p.is_absolute())
}

/// Only release builds replace themselves, and on Linux only the AppImage (a distro package or
/// a build from source updates through the package manager or git).
pub fn can_install() -> bool {
    version::this_is_release() && asset_name().is_some() && (cfg!(windows) || appimage().is_some())
}

/// The latest release as far as this app cares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub page_url: String,
    pub download_url: String,
    /// Lower-case hex, from the asset's `digest` (`sha256:…`); empty if it has none.
    pub sha256: String,
    pub newer: bool,
    /// The console's firmware in the release (empty: it has none).
    pub firmware_url: String,
    pub firmware_sha256: String,
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Reads GitHub's answer about a release; `asset` is the file this system wants.
pub fn parse_release(data: &Value, current: &str, asset: Option<&str>) -> UpdateInfo {
    let tag = data.get("tag_name").map(text).unwrap_or_default();
    let mut info = UpdateInfo {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        page_url: data.get("html_url").map(text).unwrap_or_default(),
        ..UpdateInfo::default()
    };
    let assets = data.get("assets").and_then(Value::as_array);
    let sha = |a: &Value| {
        let digest = a.get("digest").map(text).unwrap_or_default();
        digest
            .strip_prefix("sha256:")
            .map(str::to_lowercase)
            .unwrap_or_default()
    };
    for a in assets.into_iter().flatten() {
        let name = a.get("name").and_then(Value::as_str);
        if asset.is_some() && name == asset {
            info.download_url = a.get("browser_download_url").map(text).unwrap_or_default();
            info.sha256 = sha(a);
        }
        if name == Some(FIRMWARE_ASSET) {
            info.firmware_url = a.get("browser_download_url").map(text).unwrap_or_default();
            info.firmware_sha256 = sha(a);
        }
    }
    info.newer = is_newer(&info.version, current);
    info
}

// ---------------------------------------------------------------- talking to GitHub

/// HTTPS with rustls on ring and the system's certificates and proxy settings.
fn client(
    current: &str,
    timeout: Option<Duration>,
    read_timeout: Duration,
) -> Result<reqwest::Client, String> {
    // ring rather than aws-lc-rs (see Cargo.toml); its lack of post-quantum key exchange is
    // why this is marked deprecated, and doesn't matter for downloading public releases
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut b = reqwest::Client::builder()
        .user_agent(format!("fader-console/{current}"))
        .connect_timeout(read_timeout)
        .read_timeout(read_timeout);
    if let Some(t) = timeout {
        b = b.timeout(t);
    }
    b.build().map_err(|e| e.to_string())
}

/// The latest release, or None if the repository has none yet.
pub async fn check(api: &str, current: &str) -> Result<Option<UpdateInfo>, UpdateError> {
    let fail = |e: &dyn std::fmt::Display| UpdateError(format!("Could not check for updates: {e}"));
    let http = client(current, Some(CHECK_TIMEOUT), CHECK_TIMEOUT).map_err(|e| fail(&e))?;
    let response = http
        .get(api)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| fail(&e))?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return err(format!(
            "Could not check for updates: GitHub said {}",
            status.as_u16()
        ));
    }
    let body = response.bytes().await.map_err(|e| fail(&e))?;
    let data: Value = serde_json::from_slice(&body).map_err(|e| fail(&e))?;
    if !data.is_object() {
        return Err(fail(&"not a release"));
    }
    Ok(Some(parse_release(&data, current, asset_name())))
}

/// `%LOCALAPPDATA%\FaderConsole\update` or `$XDG_CACHE_HOME/fader-console/update`.
pub fn cache_dir() -> PathBuf {
    let env_dir = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let home = || env_dir("HOME").or_else(|| env_dir("USERPROFILE"));
    let base = if cfg!(windows) {
        env_dir("LOCALAPPDATA")
            .or_else(|| home().map(|h| h.join("AppData").join("Local")))
            .unwrap_or_default()
            .join("FaderConsole")
    } else {
        env_dir("XDG_CACHE_HOME")
            .or_else(|| home().map(|h| h.join(".cache")))
            .unwrap_or_default()
            .join("fader-console")
    };
    base.join("update")
}

/// What the download of version `v` is called.
pub fn download_name(v: &str) -> String {
    if cfg!(windows) {
        format!("FaderConsole-Setup-{v}.exe")
    } else {
        format!("fader-console-{v}")
    }
}

/// Downloads the release's build into `folder`, checking it against the published checksum.
/// `progress` gets the fraction done (when the size is known).
pub async fn download(
    info: &UpdateInfo,
    folder: &Path,
    current: &str,
    mut progress: impl FnMut(f64) + Send,
) -> Result<PathBuf, UpdateError> {
    if !info.newer || info.download_url.is_empty() {
        return err(NO_BUILD);
    }
    std::fs::create_dir_all(folder).map_err(|e| UpdateError(format!("Download failed: {e}")))?;
    let path = folder.join(download_name(&info.version));
    let result = fetch(info, &path, current, &mut progress).await;
    let hash = match result {
        Ok(hash) => hash,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return err(format!("Download failed: {e}"));
        }
    };
    if !info.sha256.is_empty() && hash != info.sha256 {
        let _ = std::fs::remove_file(&path);
        return err(CHECKSUM_MISMATCH);
    }
    Ok(path)
}

/// The release's console firmware, checked against its published checksum.
pub async fn download_firmware(
    info: &UpdateInfo,
    current: &str,
    mut progress: impl FnMut(f64) + Send,
) -> Result<Vec<u8>, UpdateError> {
    if info.firmware_url.is_empty() {
        return err("This release has no console firmware.");
    }
    let fail = |e: &dyn std::fmt::Display| UpdateError(format!("Firmware download failed: {e}"));
    let http = client(current, None, DOWNLOAD_TIMEOUT).map_err(|e| fail(&e))?;
    let mut response = http
        .get(&info.firmware_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| fail(&e))?;
    let total = response.content_length().unwrap_or(0);
    let mut data = Vec::with_capacity(total.min(FIRMWARE_MAX as u64) as usize);
    while let Some(chunk) = response.chunk().await.map_err(|e| fail(&e))? {
        data.extend_from_slice(&chunk);
        if data.len() > FIRMWARE_MAX {
            return Err(fail(&"bigger than the console's app slot"));
        }
        if total > 0 {
            progress(data.len() as f64 / total as f64);
        }
    }
    check_firmware(&data, &info.firmware_sha256)?;
    Ok(data)
}

/// An app image for the ESP32-S3 (it starts with 0xE9) matching its checksum (if published).
pub fn check_firmware(data: &[u8], sha256: &str) -> Result<(), UpdateError> {
    if data.len() < 1024 || data[0] != 0xE9 {
        return err("The firmware download isn't firmware.");
    }
    let hash: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !sha256.is_empty() && hash != sha256 {
        return err(CHECKSUM_MISMATCH);
    }
    Ok(())
}

/// Downloads to `path`; the SHA-256 of what came, in hex.
async fn fetch(
    info: &UpdateInfo,
    path: &Path,
    current: &str,
    progress: &mut (impl FnMut(f64) + Send),
) -> Result<String, String> {
    let http = client(current, None, DOWNLOAD_TIMEOUT)?;
    let mut response = http
        .get(&info.download_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let total = response.content_length().unwrap_or(0);
    let mut file = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| e.to_string())?);
    let mut hash = Sha256::new();
    let mut got = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        hash.update(&chunk);
        got += chunk.len() as u64;
        if total > 0 {
            progress(got as f64 / total as f64);
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    file.into_inner()
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// ---------------------------------------------------------------- installing

/// What to do once the update is in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum After {
    /// Quit: the installer takes over (Windows).
    Quit,
    /// Quit, then start this program (the new build) again.
    Restart(PathBuf),
}

/// The file to replace on Linux: the AppImage file, else this executable (links followed).
pub fn target_exe() -> Option<PathBuf> {
    let exe = appimage().or_else(|| std::env::current_exe().ok())?;
    Some(std::fs::canonicalize(&exe).unwrap_or(exe))
}

/// Installs the downloaded build. Blocks (runs programs).
pub fn install(
    path: &Path,
    info: &UpdateInfo,
    target: Option<&Path>,
) -> Result<After, UpdateError> {
    if cfg!(windows) {
        return start_installer(path).map(|()| After::Quit);
    }
    let target = match target {
        Some(t) => t.to_path_buf(),
        None => target_exe().ok_or_else(|| UpdateError("Can't tell where this app is.".into()))?,
    };
    install_binary(path, &info.version, &target)?;
    Ok(After::Restart(target))
}

/// Windows: starts the installer on its own, so it outlives this app.
fn start_installer(path: &Path) -> Result<(), UpdateError> {
    let mut cmd = Command::new(path);
    cmd.args(INSTALLER_ARGS)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
        .map(drop)
        .map_err(|e| UpdateError(format!("The installer couldn't be started: {e}")))
}

/// Linux: checks the new build runs and says `version`, then puts it in place of `target`
/// (copy next to it as `<target>.new`, then rename over it, so a running copy keeps its file).
pub fn install_binary(path: &Path, version: &str, target: &Path) -> Result<(), UpdateError> {
    set_mode(path, 0o755);
    // make sure the new build runs on this system before replacing anything
    let mut cmd = Command::new(path);
    cmd.arg("--version");
    clean_env(&mut cmd);
    let out = match run_with_timeout(cmd, RUN_TIMEOUT) {
        Ok(out) => out,
        Err(e) => {
            let _ = std::fs::remove_file(path);
            return err(format!("The downloaded build couldn't be started: {e}"));
        }
    };
    if !out.0 || !out.1.contains(version) {
        let _ = std::fs::remove_file(path);
        return err(DOESNT_RUN);
    }

    let folder = target.parent().unwrap_or(Path::new("/"));
    if writable(folder) {
        let mut staged = target.as_os_str().to_owned();
        staged.push(".new");
        let staged = PathBuf::from(staged);
        let replaced = std::fs::copy(path, &staged)
            .map(drop)
            .map(|()| set_mode(&staged, 0o755))
            .and_then(|()| std::fs::rename(&staged, target));
        if let Err(e) = replaced {
            let _ = std::fs::remove_file(&staged);
            return err(format!("Couldn't replace {}: {e}", target.display()));
        }
    } else {
        let status = Command::new("pkexec")
            .arg("install")
            .arg("-m")
            .arg("755")
            .arg(path)
            .arg(target)
            .status();
        match status {
            Err(_) => return err(NO_PKEXEC),
            Ok(s) if matches!(s.code(), Some(126 | 127)) => return err(CANCELLED),
            Ok(s) if !s.success() => return err(INSTALL_FAILED),
            Ok(_) => {}
        }
    }
    let _ = std::fs::remove_file(path);
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(unix)]
fn writable(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a valid, NUL-terminated path
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(not(unix))]
fn writable(folder: &Path) -> bool {
    !std::fs::metadata(folder).is_ok_and(|m| m.permissions().readonly())
}

/// Runs `cmd`; (exited with 0, what it printed). Killed after `timeout`.
fn run_with_timeout(mut cmd: Command, timeout: Duration) -> std::io::Result<(bool, String)> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(out) = stdout.as_mut() {
            let _ = out.read_to_end(&mut text);
        }
        String::from_utf8_lossy(&text).into_owned()
    });
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("no answer in {} s", timeout.as_secs()),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let text = reader.join().unwrap_or_default();
    Ok((status.success(), text))
}

// ---------------------------------------------------------------- the environment

/// Sets `cmd`'s environment to this one without what the AppImage (or a PyInstaller build that
/// started this one) added for itself, so the other program starts as its own.
pub fn clean_env(cmd: &mut Command) {
    let vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    cmd.env_clear();
    cmd.envs(cleaned(&vars));
}

/// Variables only an AppImage's own programs need.
const APPIMAGE_VARS: [&str; 5] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "APPIMAGE_UUID"];

/// The environment without the AppImage's folder (`$APPDIR`) and a PyInstaller build's
/// unpacked folder (`/tmp/_MEIxxxx`) in it: those paths are taken out of every variable, and a
/// variable left empty goes. `LD_LIBRARY_PATH` gets back the value PyInstaller saved.
pub fn cleaned(vars: &[(OsString, OsString)]) -> Vec<(OsString, OsString)> {
    let get = |name: &str| {
        vars.iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.to_string_lossy().into_owned())
    };
    let mut gone: Vec<String> = Vec::new();
    if let Some(appdir) = get("APPDIR").filter(|d| !d.is_empty()) {
        gone.push(appdir.trim_end_matches('/').to_string());
    }
    gone.extend(pyinstaller_dirs(vars));
    let saved_ld = get("LD_LIBRARY_PATH_ORIG");
    let inside = |part: &str| {
        gone.iter()
            .any(|d| part == d || part.starts_with(&format!("{d}/")))
    };
    let mut out = Vec::new();
    for (k, v) in vars {
        let name = k.to_string_lossy();
        if APPIMAGE_VARS.contains(&name.as_ref())
            || name == "LD_LIBRARY_PATH_ORIG"
            || name == "PYINSTALLER_RESET_ENVIRONMENT"
            || name == "_MEIPASS2"
            || name.starts_with("_PYI_")
        {
            continue;
        }
        if name == "LD_LIBRARY_PATH" && !gone.is_empty() {
            if let Some(saved) = &saved_ld {
                if !saved.is_empty() {
                    out.push((k.clone(), OsString::from(saved)));
                }
                continue;
            }
        }
        let value = v.to_string_lossy();
        if gone.is_empty() || !gone.iter().any(|d| value.contains(d.as_str())) {
            out.push((k.clone(), v.clone()));
            continue;
        }
        let kept: Vec<&str> = value.split(':').filter(|p| !inside(p)).collect();
        let kept = kept.join(":");
        if !kept.is_empty() {
            out.push((k.clone(), OsString::from(kept)));
        }
    }
    out
}

/// The unpacked folders of a PyInstaller one-file build in `LD_LIBRARY_PATH` (set when the
/// Python app's updater starts this one).
fn pyinstaller_dirs(vars: &[(OsString, OsString)]) -> Vec<String> {
    let Some((_, ld)) = vars.iter().find(|(k, _)| k == "LD_LIBRARY_PATH") else {
        return vec![];
    };
    ld.to_string_lossy()
        .split(':')
        .filter(|p| {
            Path::new(p)
                .file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|n| n.starts_with("_MEI") && n.len() > 4)
        })
        .map(|p| p.trim_end_matches('/').to_string())
        .collect()
}

/// Started by the Python app's updater (a PyInstaller build): start again without its
/// libraries in the way. Call first thing, before any thread starts. Linux only.
pub fn leave_pyinstaller_env() {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        if pyinstaller_dirs(&vars).is_empty() {
            return;
        }
        let Some(exe) = appimage().or_else(|| std::env::current_exe().ok()) else {
            return;
        };
        // keep the AppImage's own variables: the runtime sets them again anyway
        let mut cmd = Command::new(&exe);
        cmd.args(std::env::args_os().skip(1));
        cmd.env_clear();
        cmd.envs(cleaned(&vars));
        let e = cmd.exec();
        eprintln!("fader-console: can't start again in a clean environment: {e}");
    }
}

// ---------------------------------------------------------------- restarting

static RESTART: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Start `exe` again once this copy has quit.
pub fn restart_after_quit(exe: PathBuf) {
    *RESTART.lock().unwrap() = Some(exe);
}

/// The program to start again after quitting, if an update asked for it.
pub fn take_restart() -> Option<PathBuf> {
    RESTART.lock().unwrap().take()
}

/// The arguments the new copy gets: this copy's, with `--background` (once).
pub fn restart_args(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut out: Vec<OsString> = args
        .into_iter()
        .filter(|a| a != crate::autostart::BACKGROUND)
        .collect();
    out.push(crate::autostart::BACKGROUND.into());
    out
}

/// Starts the (new) program again. Call after this copy has let go of the console and the lock.
pub fn restart(exe: &Path) {
    let mut cmd = Command::new(exe);
    cmd.args(restart_args(std::env::args_os().skip(1)));
    clean_env(&mut cmd);
    // the new copy waits for this one to let go
    cmd.env(crate::app::RESTARTED_ENV, "1");
    // not inside this AppImage, which goes away when this copy ends
    if let Some(owd) = callers_folder() {
        cmd.current_dir(owd);
    }
    cmd.stdin(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    match cmd.spawn() {
        Ok(_) => log::info!("started the updated version: {}", exe.display()),
        Err(e) => log::error!("can't start the updated version {}: {e}", exe.display()),
    }
}

// ---------------------------------------------------------------- what the engine uses

/// Opens a web page in the browser.
pub type Opener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// How the engine checks for and installs updates (a fake in tests).
pub trait UpdateBackend: Send + Sync + 'static {
    /// The latest release (None: there's none yet).
    fn check(&self) -> BoxFuture<'static, Result<Option<UpdateInfo>, UpdateError>>;
    /// Downloads and installs `info`; `progress` gets the fraction downloaded.
    fn install(
        &self,
        info: UpdateInfo,
        progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> BoxFuture<'static, Result<After, UpdateError>>;
    /// This build can install updates itself (else it opens the release page).
    fn can_install(&self) -> bool;
    /// Opens the release page.
    fn open_page(&self, url: &str) -> Result<(), String>;
    /// Install an update as soon as a check finds it (`FADER_CONSOLE_INSTALL_UPDATE`; only in
    /// a build that can install updates).
    fn install_when_found(&self) -> bool {
        false
    }
    /// Downloads the console firmware in `info`; `progress` gets the fraction downloaded.
    fn firmware(
        &self,
        info: UpdateInfo,
        progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> BoxFuture<'static, Result<Vec<u8>, UpdateError>> {
        let _ = (info, progress);
        Box::pin(async { err("Console firmware updates aren't available here.") })
    }
}

/// The real thing: GitHub's releases.
pub struct GitHub {
    pub api: String,
    pub current: String,
    pub can_install: bool,
    pub cache: PathBuf,
    /// The file to replace on Linux (None: this program).
    pub target: Option<PathBuf>,
    pub opener: Opener,
    /// Install an update as soon as a check finds it.
    pub install_when_found: bool,
}

impl GitHub {
    /// This app: `FADER_CONSOLE_UPDATE_API` or GitHub, this version, the system's folders.
    pub fn system() -> GitHub {
        GitHub {
            api: api_url(),
            current: version::VERSION.into(),
            can_install: can_install(),
            cache: cache_dir(),
            target: None,
            opener: Arc::new(open_in_browser),
            install_when_found: std::env::var_os(INSTALL_ENV).is_some_and(|v| !v.is_empty()),
        }
    }
}

impl UpdateBackend for GitHub {
    fn check(&self) -> BoxFuture<'static, Result<Option<UpdateInfo>, UpdateError>> {
        let (api, current) = (self.api.clone(), self.current.clone());
        Box::pin(async move { check(&api, &current).await })
    }

    fn install(
        &self,
        info: UpdateInfo,
        progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> BoxFuture<'static, Result<After, UpdateError>> {
        let (cache, current, target) = (
            self.cache.clone(),
            self.current.clone(),
            self.target.clone(),
        );
        Box::pin(async move {
            let path = download(&info, &cache, &current, &progress).await?;
            tokio::task::spawn_blocking(move || install(&path, &info, target.as_deref()))
                .await
                .map_err(|e| UpdateError(format!("Update failed: {e}")))?
        })
    }

    fn can_install(&self) -> bool {
        self.can_install
    }

    fn open_page(&self, url: &str) -> Result<(), String> {
        (self.opener)(url)
    }

    fn install_when_found(&self) -> bool {
        self.install_when_found
    }

    fn firmware(
        &self,
        info: UpdateInfo,
        progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> BoxFuture<'static, Result<Vec<u8>, UpdateError>> {
        let current = self.current.clone();
        Box::pin(async move { download_firmware(&info, &current, &progress).await })
    }
}

/// Opens `url` in the default browser. In an AppImage, `xdg-open` gets an environment without
/// the AppImage's libraries, so the browser starts as it normally would.
pub fn open_in_browser(url: &str) -> Result<(), String> {
    if appimage().is_some() {
        let mut cmd = Command::new("xdg-open");
        if let Some(owd) = callers_folder() {
            cmd.current_dir(owd);
        }
        cmd.arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        clean_env(&mut cmd);
        return cmd
            .spawn()
            .map(drop)
            .map_err(|e| format!("Couldn't open the release page: {e}"));
    }
    tauri_plugin_opener::open_url(url, None::<&str>)
        .map_err(|e| format!("Couldn't open the release page: {e}"))
}

#[cfg(test)]
pub(crate) mod tests;
