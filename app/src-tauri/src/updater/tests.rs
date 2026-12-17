//! The Python app's `pc/tests/test_updater.py`, one for one under the same names, plus the
//! environment clean-up and the restart arguments. The downloads run against a small HTTP
//! server on 127.0.0.1.

use super::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;

/// What the server serves: path -> (status, body).
type Files = Arc<Mutex<HashMap<String, (u16, Vec<u8>)>>>;

/// A local HTTP server: path -> (status, body). Bodies go out in `chunk`-byte pieces.
#[derive(Clone)]
pub(crate) struct Server {
    pub files: Files,
    pub base: String,
    /// Every path asked for, in order.
    pub asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub(crate) fn start(chunk: usize, pause: Duration) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let files: Files = Arc::default();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let (f, a) = (files.clone(), asked.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (f, a) = (f.clone(), a.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    if reader.read_line(&mut first).is_err() {
                        return;
                    }
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                    }
                    let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                    a.lock().unwrap().push(path.clone());
                    let (status, body) = f
                        .lock()
                        .unwrap()
                        .get(&path)
                        .cloned()
                        .unwrap_or((404, b"{\"message\":\"Not Found\"}".to_vec()));
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    for piece in body.chunks(chunk.max(1)) {
                        if stream.write_all(piece).is_err() {
                            return;
                        }
                        let _ = stream.flush();
                        std::thread::sleep(pause);
                    }
                });
            }
        });
        Server { files, base, asked }
    }

    pub(crate) fn put(&self, path: &str, status: u16, body: &[u8]) {
        self.files
            .lock()
            .unwrap()
            .insert(path.into(), (status, body.to_vec()));
    }
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn release_json(asset: &str, url: &str, digest: &str, tag: &str) -> Value {
    serde_json::json!({
        "tag_name": tag,
        "html_url": "https://example.invalid/r",
        "assets": [
            {"name": "fader-console-esp32s3.bin", "browser_download_url": "x"},
            {"name": asset, "browser_download_url": url, "digest": digest},
        ],
    })
}

#[test]
fn versions() {
    assert!(is_newer("v0.2.0", "0.1.9"));
    assert!(is_newer("1.0.0", "0.9.9-dev"));
    // a dev build of the same version isn't offered it
    assert!(!is_newer("0.1.0", "0.1.0-dev"));
    assert!(!is_newer("0.1.0", "0.2.0"));
    assert!(!is_newer("garbage", "0.1.0"));
    assert_eq!(parse_version("v12.3.45"), Some((12, 3, 45)));
    // and the edges of Python's regular expression
    assert_eq!(parse_version("  V1.2.3.4-x"), Some((1, 2, 3)));
    assert_eq!(parse_version("0.3.0-dev+919531d"), Some((0, 3, 0)));
    assert_eq!(parse_version("1.2"), None);
    assert_eq!(parse_version("x1.2.3"), None);
    assert_eq!(parse_version("vv1.2.3"), None);
    assert!(is_newer("1.0.0", "unknown"));
    assert!(is_newer("0.10.0", "0.9.0"));
}

#[test]
fn parse_release_picks_this_systems_asset() {
    let data = release_json(LINUX_ASSET, "http://x/bin", "sha256:ABCD", "v0.2.0");
    let info = parse_release(&data, "0.1.0", Some(LINUX_ASSET));
    assert_eq!(info.version, "0.2.0");
    assert!(info.newer);
    assert_eq!(info.download_url, "http://x/bin");
    assert_eq!(info.sha256, "abcd");
    assert_eq!(info.page_url, "https://example.invalid/r");
    // the other system's asset isn't taken
    let info = parse_release(&data, "0.1.0", Some(WINDOWS_ASSET));
    assert_eq!((info.download_url.as_str(), info.sha256.as_str()), ("", ""));
    // this system's name
    if cfg!(windows) {
        assert_eq!(asset_name(), Some("FaderConsole-Setup-x64.exe"));
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        assert_eq!(asset_name(), Some("fader-console-x86_64"));
    }
}

#[test]
fn the_release_s_console_firmware_is_found() {
    let data = serde_json::json!({
        "tag_name": "v0.4.7",
        "assets": [
            {"name": FIRMWARE_ASSET, "browser_download_url": "http://x/fw", "digest": "sha256:EF01"},
            {"name": "fader-console-esp32s3-full.bin", "browser_download_url": "http://x/full"}
        ]
    });
    let info = parse_release(&data, "0.4.6", Some(LINUX_ASSET));
    assert_eq!(
        (info.firmware_url.as_str(), info.firmware_sha256.as_str()),
        ("http://x/fw", "ef01")
    );
}

#[tokio::test]
async fn console_firmware_is_downloaded_and_checked() {
    let server = Server::start(64 * 1024, Duration::ZERO);
    let mut image = vec![0xE9u8];
    image.extend((0..5000u32).map(|i| (i * 7) as u8));
    let hash: String = Sha256::digest(&image)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    server.put("/fw", 200, &image);
    server.put("/notfw", 200, &[0u8; 2000]);
    let mut info = UpdateInfo {
        version: "0.4.7".into(),
        firmware_url: format!("{}/fw", server.base),
        firmware_sha256: hash,
        ..UpdateInfo::default()
    };
    let mut last = 0.0;
    let got = download_firmware(&info, "0.4.6", |f| last = f)
        .await
        .unwrap();
    assert_eq!(got, image);
    assert_eq!(last, 1.0);
    // the wrong checksum, or not an image
    info.firmware_sha256 = "00".repeat(32);
    assert_eq!(
        download_firmware(&info, "0.4.6", |_| {})
            .await
            .unwrap_err()
            .0,
        CHECKSUM_MISMATCH
    );
    info.firmware_sha256.clear();
    info.firmware_url = format!("{}/notfw", server.base);
    assert!(download_firmware(&info, "0.4.6", |_| {}).await.is_err());
    // no firmware in the release
    info.firmware_url.clear();
    assert!(download_firmware(&info, "0.4.6", |_| {}).await.is_err());
}

#[tokio::test]
async fn check_no_release_yet() {
    let server = Server::start(64 * 1024, Duration::ZERO);
    assert_eq!(
        check(&format!("{}/latest", server.base), "0.1.0").await,
        Ok(None)
    );
    // other errors are reported
    server.put("/broken", 500, b"oops");
    assert_eq!(
        check(&format!("{}/broken", server.base), "0.1.0").await,
        Err(UpdateError(
            "Could not check for updates: GitHub said 500".into()
        ))
    );
    server.put("/junk", 200, b"<html>");
    let e = check(&format!("{}/junk", server.base), "0.1.0")
        .await
        .unwrap_err();
    assert!(e.0.starts_with("Could not check for updates: "), "{e}");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn download_verify_and_swap_in_place() {
    let server = Server::start(8, Duration::ZERO);
    let new_build = b"#!/bin/sh\necho 0.2.0\n";
    server.put("/bin", 200, new_build);
    let digest = format!("sha256:{}", sha256_hex(new_build));
    let release = release_json(
        LINUX_ASSET,
        &format!("{}/bin", server.base),
        &digest,
        "v0.2.0",
    );
    server.put("/latest", 200, release.to_string().as_bytes());
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp
        .path()
        .join("cache")
        .join("fader-console")
        .join("update");
    let installed = tmp.path().join("bin").join("fader-console");
    std::fs::create_dir(installed.parent().unwrap()).unwrap();
    std::fs::write(&installed, b"old").unwrap();

    let info = check(&format!("{}/latest", server.base), "0.1.0")
        .await
        .unwrap()
        .unwrap();
    assert!(info.newer);
    let mut seen = Vec::new();
    let path = download(&info, &cache, "0.1.0", |f| seen.push(f))
        .await
        .unwrap();
    assert_eq!(path, cache.join("fader-console-0.2.0"));
    assert!(!seen.is_empty() && *seen.last().unwrap() == 1.0, "{seen:?}");
    let after = tokio::task::spawn_blocking(move || {
        install(&path, &info, Some(&installed)).map(|a| (a, path, installed))
    })
    .await
    .unwrap();
    let (after, path, installed) = after.unwrap();
    assert_eq!(after, After::Restart(installed.clone()));
    assert_eq!(std::fs::read(&installed).unwrap(), new_build);
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&installed).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    assert!(!path.exists());
    assert!(!installed.with_file_name("fader-console.new").exists());
}

#[tokio::test]
async fn bad_checksum_is_rejected() {
    let server = Server::start(64 * 1024, Duration::ZERO);
    server.put("/bin", 200, b"tampered");
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("cache");
    let info = UpdateInfo {
        version: "0.2.0".into(),
        page_url: String::new(),
        download_url: format!("{}/bin", server.base),
        sha256: "00".repeat(32),
        newer: true,
        ..UpdateInfo::default()
    };
    let e = download(&info, &cache, "0.1.0", |_| {}).await.unwrap_err();
    assert_eq!(e.0, CHECKSUM_MISMATCH);
    assert_eq!(
        e.0,
        "The download didn't match the published checksum. Nothing was installed."
    );
    let left: Vec<_> = std::fs::read_dir(&cache).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    // the right checksum passes
    let good = UpdateInfo {
        sha256: sha256_hex(b"tampered"),
        ..info.clone()
    };
    let path = download(&good, &cache, "0.1.0", |_| {}).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"tampered");
    std::fs::remove_file(path).unwrap();
    // a failed download leaves nothing either
    let gone = UpdateInfo {
        download_url: format!("{}/nothing-here", server.base),
        ..info.clone()
    };
    let e = download(&gone, &cache, "0.1.0", |_| {}).await.unwrap_err();
    assert!(e.0.starts_with("Download failed: "), "{e}");
    assert!(std::fs::read_dir(&cache).unwrap().next().is_none());
    // and a release without this system's build isn't downloaded at all
    let none = UpdateInfo {
        download_url: String::new(),
        ..info
    };
    assert_eq!(
        download(&none, &cache, "0.1.0", |_| {})
            .await
            .unwrap_err()
            .0,
        NO_BUILD
    );
}

#[cfg(target_os = "linux")]
#[test]
fn build_that_doesnt_run_is_not_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let bad = tmp.path().join("new");
    std::fs::write(&bad, b"#!/bin/sh\nexit 1\n").unwrap();
    let installed = tmp.path().join("fader-console");
    std::fs::write(&installed, b"old").unwrap();
    let info = UpdateInfo {
        version: "0.2.0".into(),
        newer: true,
        ..UpdateInfo::default()
    };
    assert_eq!(
        install(&bad, &info, Some(&installed)).unwrap_err().0,
        DOESNT_RUN
    );
    assert_eq!(std::fs::read(&installed).unwrap(), b"old");
    assert!(!bad.exists());
    // nor one that runs but says another version
    std::fs::write(&bad, b"#!/bin/sh\necho 0.1.9\n").unwrap();
    assert_eq!(
        install(&bad, &info, Some(&installed)).unwrap_err().0,
        DOESNT_RUN
    );
    assert_eq!(std::fs::read(&installed).unwrap(), b"old");
    // nor one that isn't a program at all
    std::fs::write(&bad, b"\x7fELF garbage").unwrap();
    let e = install(&bad, &info, Some(&installed)).unwrap_err().0;
    assert!(
        e == DOESNT_RUN || e.starts_with("The downloaded build couldn't be started: "),
        "{e}"
    );
    assert_eq!(std::fs::read(&installed).unwrap(), b"old");
}

#[test]
fn update_api_comes_from_the_environment_or_github() {
    // read only: the variable itself is checked end to end in tests/command_line.rs
    match std::env::var(API_ENV).ok().filter(|v| !v.is_empty()) {
        Some(v) => assert_eq!(api_url(), v),
        None => assert_eq!(
            api_url(),
            "https://api.github.com/repos/Blake-McCullough/fader-console/releases/latest"
        ),
    }
}

#[test]
fn download_names_and_folders_like_the_python_app() {
    if cfg!(windows) {
        assert_eq!(download_name("0.4.0"), "FaderConsole-Setup-0.4.0.exe");
        assert!(cache_dir().ends_with("FaderConsole\\update"));
    } else {
        assert_eq!(download_name("0.4.0"), "fader-console-0.4.0");
        assert!(cache_dir().ends_with("fader-console/update"));
    }
    assert_eq!(
        INSTALLER_ARGS.join(" "),
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS"
    );
}

fn vars(list: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    list.iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

// AppImages only exist on Linux, and these are Unix paths (not absolute on Windows)
#[cfg(unix)]
#[test]
fn the_callers_folder_with_and_without_fuse() {
    let os = |s: &str| Some(std::ffi::OsString::from(s));
    // mounted: the runtime says OWD
    assert_eq!(
        callers_folder_from(os("/home/sam"), os("/home/sam")),
        Some(PathBuf::from("/home/sam"))
    );
    // extracted (no FUSE, APPIMAGE_EXTRACT_AND_RUN=1): no OWD, PWD is still the caller's
    assert_eq!(
        callers_folder_from(None, os("/home/sam/build")),
        Some(PathBuf::from("/home/sam/build"))
    );
    assert_eq!(callers_folder_from(os(""), os("relative")), None);
    assert_eq!(callers_folder_from(None, None), None);
}

#[test]
fn the_new_copy_starts_without_the_appimages_or_pyinstallers_paths() {
    let out = cleaned(&vars(&[
        ("HOME", "/home/sam"),
        ("APPDIR", "/tmp/.mount_faderXY"),
        ("APPIMAGE", "/home/sam/fader-console-x86_64"),
        ("ARGV0", "./fader-console-x86_64"),
        ("OWD", "/home/sam"),
        ("PATH", "/tmp/.mount_faderXY/usr/bin:/usr/bin:/bin"),
        ("XDG_DATA_DIRS", "/tmp/.mount_faderXY/usr/share:/usr/share"),
        (
            "GDK_PIXBUF_MODULE_FILE",
            "/tmp/.mount_faderXY/usr/lib/loaders.cache",
        ),
        ("GTK_THEME", "Adwaita"),
    ]));
    assert_eq!(
        out,
        vars(&[
            ("HOME", "/home/sam"),
            ("PATH", "/usr/bin:/bin"),
            ("XDG_DATA_DIRS", "/usr/share"),
            ("GTK_THEME", "Adwaita"),
        ])
    );
    // started by the Python app's PyInstaller build
    let out = cleaned(&vars(&[
        ("LD_LIBRARY_PATH", "/tmp/_MEIabc123:/opt/lib"),
        ("LD_LIBRARY_PATH_ORIG", "/opt/lib"),
        ("PYINSTALLER_RESET_ENVIRONMENT", "1"),
        ("_PYI_APPLICATION_HOME_DIR", "/tmp/_MEIabc123"),
        ("SSL_CERT_FILE", "/tmp/_MEIabc123/certifi/cacert.pem"),
        ("QT_PLUGIN_PATH", "/tmp/_MEIabc123/PySide6/plugins"),
        ("FADER_CONSOLE_RESTARTED", "1"),
    ]));
    assert_eq!(
        out,
        vars(&[
            ("LD_LIBRARY_PATH", "/opt/lib"),
            ("FADER_CONSOLE_RESTARTED", "1"),
        ])
    );
    // without a saved value the folder is just taken out
    let out = cleaned(&vars(&[("LD_LIBRARY_PATH", "/tmp/_MEIabc123")]));
    assert!(out.is_empty());
    // nothing to clean: everything stays
    let plain = vars(&[("LD_LIBRARY_PATH", "/opt/lib"), ("PATH", "/usr/bin")]);
    assert_eq!(cleaned(&plain), plain);
}

#[test]
fn the_new_copy_starts_in_the_background() {
    let args = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
    assert_eq!(restart_args(args(&[])), args(&["--background"]));
    assert_eq!(
        restart_args(args(&["--background", "-v", "--usb", "COM3"])),
        args(&["-v", "--usb", "COM3", "--background"])
    );
}
