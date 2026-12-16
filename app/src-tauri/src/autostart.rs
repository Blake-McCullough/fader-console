//! Start the app when the user logs in, with exactly the entries the Python app's `autostart.py`
//! makes, so the setting carries over in both directions:
//!
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `FaderConsole` =
//!   `"<path>\FaderConsole.exe" --background` (quoted the way Python's `list2cmdline` does; the
//!   installer's Start-up task writes the same value).
//! - Linux: `$XDG_CONFIG_HOME/autostart/fader-console.desktop`. In an AppImage the program is the
//!   AppImage file (`$APPIMAGE`), not the binary inside it, which only exists while it runs.
//!
//! "On" means the entry is there, whoever made it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The Run key's value name.
pub const NAME: &str = "FaderConsole";
/// Started at log-in: tray only, no window.
pub const BACKGROUND: &str = "--background";

/// Where the entry lives and what it starts.
#[derive(Debug, Clone)]
pub struct Autostart {
    /// The program to start (the AppImage file in an AppImage).
    pub program: PathBuf,
    /// The `.desktop` file (Linux).
    pub file: PathBuf,
}

impl Autostart {
    /// This system's entry for the running program.
    pub fn system() -> Option<Autostart> {
        Some(Autostart {
            program: program()?,
            file: desktop_file(),
        })
    }

    pub fn enabled(&self) -> bool {
        #[cfg(windows)]
        {
            registry::exists()
        }
        #[cfg(not(windows))]
        {
            self.file.exists()
        }
    }

    pub fn set_enabled(&self, on: bool) -> Result<(), String> {
        #[cfg(windows)]
        {
            if on {
                registry::set(&run_value(&self.program))
            } else {
                registry::delete()
            }
        }
        #[cfg(not(windows))]
        {
            if on {
                if let Some(dir) = self.file.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                std::fs::write(&self.file, desktop_entry(&self.program)).map_err(|e| e.to_string())
            } else if self.file.exists() {
                std::fs::remove_file(&self.file).map_err(|e| e.to_string())
            } else {
                Ok(())
            }
        }
    }
}

/// The program the entry starts: the AppImage file, else this executable.
pub fn program() -> Option<PathBuf> {
    if let Some(appimage) = crate::updater::appimage() {
        return Some(appimage);
    }
    std::env::current_exe().ok()
}

/// `$XDG_CONFIG_HOME/autostart/fader-console.desktop` (default `~/.config`).
pub fn desktop_file() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"));
    base.join("autostart").join("fader-console.desktop")
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// The Linux autostart file, as `autostart.py` writes it.
pub fn desktop_entry(program: &Path) -> String {
    let exec = [program.as_os_str().to_owned(), OsString::from(BACKGROUND)]
        .iter()
        .map(|a| shlex_quote(&a.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "[Desktop Entry]\nType=Application\nName=Fader Console\nExec={exec}\n\
         X-GNOME-Autostart-enabled=true\nNoDisplay=true\n"
    )
}

/// The Windows Run value, as `autostart.py` writes it (`subprocess.list2cmdline`).
pub fn run_value(program: &Path) -> String {
    list2cmdline(&[&program.to_string_lossy(), BACKGROUND])
}

/// Python's `shlex.quote`.
pub fn shlex_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".into();
    }
    let safe = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if s.chars().all(safe) {
        return s.into();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

/// Python's `subprocess.list2cmdline`: the Windows command line for these arguments.
pub fn list2cmdline(args: &[&str]) -> String {
    let mut out = String::new();
    for arg in args {
        if !out.is_empty() {
            out.push(' ');
        }
        let quote = arg.contains(' ') || arg.contains('\t') || arg.is_empty();
        if quote {
            out.push('"');
        }
        let mut backslashes = 0usize;
        for c in arg.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    out.push_str(&"\\".repeat(backslashes * 2));
                    backslashes = 0;
                    out.push_str("\\\"");
                }
                _ => {
                    out.push_str(&"\\".repeat(backslashes));
                    backslashes = 0;
                    out.push(c);
                }
            }
        }
        out.push_str(&"\\".repeat(backslashes));
        if quote {
            out.push_str(&"\\".repeat(backslashes));
            out.push('"');
        }
    }
    out
}

#[cfg(windows)]
mod registry {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SAM_FLAGS, REG_SZ,
    };

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("FaderConsole");

    fn with_key<T>(access: REG_SAM_FLAGS, f: impl FnOnce(HKEY) -> T) -> Result<T, String> {
        unsafe {
            let mut key = HKEY::default();
            let r = RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, access, &mut key);
            if r != ERROR_SUCCESS {
                return Err(format!("can't open the Run key ({})", r.0));
            }
            let out = f(key);
            let _ = RegCloseKey(key);
            Ok(out)
        }
    }

    pub fn exists() -> bool {
        with_key(KEY_QUERY_VALUE, |key| unsafe {
            RegQueryValueExW(key, NAME, None, None, None, None) == ERROR_SUCCESS
        })
        .unwrap_or(false)
    }

    pub fn set(value: &str) -> Result<(), String> {
        let data: Vec<u8> = value
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        let r = with_key(KEY_SET_VALUE, |key| unsafe {
            RegSetValueExW(key, NAME, None, REG_SZ, Some(&data))
        })?;
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("can't write the Run value ({})", r.0))
        }
    }

    pub fn delete() -> Result<(), String> {
        let r = with_key(KEY_SET_VALUE, |key| unsafe { RegDeleteValueW(key, NAME) })?;
        if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("can't remove the Run value ({})", r.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// What the Python app's autostart.py writes (tests/fixtures/gen_autostart.py).
    fn python_entries() -> Vec<Value> {
        let text = include_str!("../tests/fixtures/autostart_entries.json");
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn linux_entry_is_byte_for_byte_the_python_apps() {
        for e in python_entries() {
            let exe = Path::new(e["exe"].as_str().unwrap());
            assert_eq!(
                desktop_entry(exe),
                e["desktop"].as_str().unwrap(),
                "{exe:?}"
            );
        }
    }

    #[test]
    fn windows_run_value_is_byte_for_byte_the_python_apps() {
        for e in python_entries() {
            let exe = e["exe"].as_str().unwrap();
            assert_eq!(
                run_value(Path::new(exe)),
                e["windows_run"].as_str().unwrap(),
                "{exe}"
            );
        }
        // and what the installer's Start-up task writes for the usual install folder
        assert_eq!(
            run_value(Path::new(
                r"C:\Users\Sam\AppData\Local\Programs\Fader Console\FaderConsole.exe"
            )),
            r#""C:\Users\Sam\AppData\Local\Programs\Fader Console\FaderConsole.exe" --background"#
        );
    }

    #[test]
    fn quoting_like_python() {
        assert_eq!(shlex_quote(""), "''");
        assert_eq!(shlex_quote("a b"), "'a b'");
        assert_eq!(shlex_quote("it's"), "'it'\"'\"'s'");
        assert_eq!(shlex_quote("/x/y-z_1.AppImage"), "/x/y-z_1.AppImage");
        assert_eq!(shlex_quote("é"), "'é'");
        assert_eq!(list2cmdline(&["", "a"]), "\"\" a");
        assert_eq!(list2cmdline(&[r"a\b c\"]), r#""a\b c\\""#);
        assert_eq!(list2cmdline(&[r#"a\"b"#]), r#"a\\\"b"#);
        assert_eq!(list2cmdline(&["a\tb"]), "\"a\tb\"");
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_entry_on_and_off() {
        let dir = tempfile::tempdir().unwrap();
        let a = Autostart {
            program: PathBuf::from("/home/sam/My Apps/fader-console-x86_64"),
            file: dir.path().join("autostart").join("fader-console.desktop"),
        };
        assert!(!a.enabled());
        a.set_enabled(true).unwrap();
        assert!(a.enabled());
        assert_eq!(
            std::fs::read_to_string(&a.file).unwrap(),
            python_entries()[1]["desktop"].as_str().unwrap()
        );
        a.set_enabled(false).unwrap();
        assert!(!a.enabled());
        assert!(!a.file.exists());
        a.set_enabled(false).unwrap(); // already off: fine
    }

    #[cfg(not(windows))]
    #[test]
    fn an_entry_the_python_app_made_shows_as_on() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("autostart").join("fader-console.desktop");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        // the Python app's entry, pointing at its own (PyInstaller) build
        std::fs::write(&file, python_entries()[0]["desktop"].as_str().unwrap()).unwrap();
        let a = Autostart {
            program: PathBuf::from("/somewhere/else/fader-console"),
            file: file.clone(),
        };
        assert!(a.enabled());
        // turning it off removes the Python app's entry too
        a.set_enabled(false).unwrap();
        assert!(!file.exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn desktop_file_follows_xdg_config_home() {
        // read only: no other test changes these variables
        let expected = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            Some(base) => PathBuf::from(base),
            None => home().join(".config"),
        };
        assert_eq!(
            desktop_file(),
            expected.join("autostart").join("fader-console.desktop")
        );
    }
}
