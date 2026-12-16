//! Where the settings live. The file itself (`config.json`, shared with the Python app) is read
//! and written here in a later step; for now this only knows its place.

use std::path::PathBuf;

/// The settings folder, the same one the Python app uses:
/// `%APPDATA%\FaderConsole` on Windows, `$XDG_CONFIG_HOME/fader-console` on Linux.
pub fn config_dir() -> PathBuf {
    config_dir_for(cfg!(windows), |name| {
        std::env::var_os(name).map(PathBuf::from)
    })
}

/// The settings file, `config.json` in [`config_dir`].
pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

/// [`config_dir`] with the platform and the environment passed in, so both can be tested.
/// An empty variable counts as unset, as it does for the Python app.
pub fn config_dir_for(windows: bool, env: impl Fn(&str) -> Option<PathBuf>) -> PathBuf {
    let var = |name: &str| env(name).filter(|p| !p.as_os_str().is_empty());
    if windows {
        let base =
            var("APPDATA").unwrap_or_else(|| home(&var, "USERPROFILE").join(r"AppData\Roaming"));
        base.join("FaderConsole")
    } else {
        let base = var("XDG_CONFIG_HOME").unwrap_or_else(|| home(&var, "HOME").join(".config"));
        base.join("fader-console")
    }
}

/// The home folder from `name`, else the OS's idea of it (like Python's `Path.home()`).
fn home(var: &impl Fn(&str) -> Option<PathBuf>, name: &str) -> PathBuf {
    #[allow(deprecated)] // fine since Rust 1.85; the deprecation note is only historical
    let os_home = std::env::home_dir;
    var(name)
        .or_else(os_home)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<PathBuf> + 'a {
        move |name| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| PathBuf::from(v))
        }
    }

    #[test]
    fn linux_uses_xdg_config_home() {
        let dir = config_dir_for(
            false,
            env(&[("XDG_CONFIG_HOME", "/x/conf"), ("HOME", "/home/b")]),
        );
        assert_eq!(dir, PathBuf::from("/x/conf/fader-console"));
    }

    #[test]
    fn linux_falls_back_to_dot_config() {
        let dir = config_dir_for(false, env(&[("XDG_CONFIG_HOME", ""), ("HOME", "/home/b")]));
        assert_eq!(dir, PathBuf::from("/home/b/.config/fader-console"));
    }

    #[test]
    fn windows_uses_appdata() {
        let dir = config_dir_for(true, env(&[("APPDATA", r"C:\Users\b\AppData\Roaming")]));
        assert_eq!(
            dir,
            PathBuf::from(r"C:\Users\b\AppData\Roaming").join("FaderConsole")
        );
    }

    #[test]
    fn windows_falls_back_to_the_profile() {
        let dir = config_dir_for(true, env(&[("USERPROFILE", r"C:\Users\b")]));
        assert_eq!(
            dir,
            PathBuf::from(r"C:\Users\b")
                .join(r"AppData\Roaming")
                .join("FaderConsole")
        );
    }
}
