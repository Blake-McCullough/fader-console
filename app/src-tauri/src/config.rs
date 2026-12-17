//! Settings, stored as JSON in the user's config folder: the same `config.json` the Python app
//! reads and writes, so switching apps keeps every page, group, name and colour.
//!
//! Loading repairs anything a hand edit may have broken (`tidy`), the way the Python app does.
//! Saving writes the same layout the Python app writes (indent 2, non-ASCII as `\uXXXX`) through
//! `config.tmp`, so a crash never leaves half a file. Keys this app doesn't know are dropped.

use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::py;

pub const NUM_FADERS: usize = crate::protocol::NUM_FADERS;

/// Folders games are installed in. A "Games" collection counts any program inside one of these.
pub const DEFAULT_GAME_FOLDERS: [&str; 9] = [
    "steamapps",
    "Epic Games",
    "Riot Games",
    "GOG Galaxy/Games",
    "EA Games",
    "Ubisoft Game Launcher/games",
    "XboxGames",
    "Games/Heroic",
    "lutris",
];

/// What a fader can be set to (the "type" of a slot):
///
/// | type | extra | meaning |
/// |---|---|---|
/// | `master` | | the PC's main volume |
/// | `app` | `app` = key | one program |
/// | `joined` | `id` = group id | several programs on one fader, always at the same volume |
/// | `collection` | `id` = group id | whichever program of the collection is running |
/// | `auto` | | the next program that isn't on any other fader |
/// | `empty` | | nothing |
pub const SLOT_TYPES: [&str; 6] = ["master", "app", "joined", "collection", "auto", "empty"];

/// A new group id: the prefix and 6 random hex digits (`j1a2b3c`).
pub fn new_id(prefix: &str) -> String {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    h.write_u128(now);
    format!("{prefix}{:06x}", h.finish() & 0xFF_FFFF)
}

/// One fader of a page, as stored: `{"type": ..., "app" or "id": ...}`. Kept as the whole JSON
/// object, so nothing in it is lost when the file is saved again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Slot(pub Map<String, Value>);

impl Slot {
    pub fn new(kind: &str) -> Slot {
        let mut m = Map::new();
        m.insert("type".into(), kind.into());
        Slot(m)
    }

    pub fn empty() -> Slot {
        Slot::new("empty")
    }

    pub fn auto() -> Slot {
        Slot::new("auto")
    }

    pub fn master() -> Slot {
        Slot::new("master")
    }

    pub fn app(key: &str) -> Slot {
        Slot::new("app").with("app", key)
    }

    pub fn joined(id: &str) -> Slot {
        Slot::new("joined").with("id", id)
    }

    pub fn collection(id: &str) -> Slot {
        Slot::new("collection").with("id", id)
    }

    fn with(mut self, k: &str, v: &str) -> Slot {
        self.0.insert(k.into(), v.into());
        self
    }

    /// The slot's type; "empty" if it has none, "" if it isn't text.
    pub fn kind(&self) -> &str {
        match self.0.get("type") {
            None => "empty",
            Some(Value::String(s)) => s,
            Some(_) => "",
        }
    }

    /// The app key of an `app` slot, lower case (None if it has none).
    pub fn app_key(&self) -> Option<String> {
        self.0
            .get("app")
            .filter(|v| py::truthy(v))
            .map(|v| py::str_of(v).to_lowercase())
    }

    /// The group id of a `joined` or `collection` slot ("" if it has none).
    pub fn group_id(&self) -> Option<&str> {
        match self.0.get("id") {
            None => Some(""),
            Some(Value::String(s)) => Some(s),
            Some(_) => None, // never equal to a group's id
        }
    }
}

/// A page of 4 faders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub faders: Vec<Slot>,
}

impl Page {
    pub fn new(name: &str, faders: Vec<Slot>) -> Page {
        Page {
            name: name.into(),
            faders,
        }
    }
}

/// Joined apps (`joined`) or a collection (`collections`, which also have folders).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub apps: Vec<String>,
    #[serde(default)]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<Vec<String>>,
}

/// What's remembered about an app seen before: `{"name", "path", "icon"}`, each only if known.
/// Kept as the whole JSON object, like the Python app does.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KnownApp(pub Map<String, Value>);

impl KnownApp {
    /// A text field ("name", "path" or "icon"), if it's there and is text.
    pub fn get(&self, field: &str) -> Option<&str> {
        self.0.get(field).and_then(Value::as_str)
    }
}

pub fn default_pages() -> Vec<Page> {
    // the knob is the master volume, so all four faders start on apps
    vec![Page::new("Main", vec![Slot::auto(); NUM_FADERS])]
}

pub fn default_collections() -> Vec<Group> {
    vec![Group {
        id: "games".into(),
        name: "Games".into(),
        apps: vec![],
        color: String::new(),
        folders: Some(DEFAULT_GAME_FOLDERS.iter().map(|s| s.to_string()).collect()),
    }]
}

fn default_buttons() -> IndexMap<String, String> {
    [
        ("5", "previous"),
        ("6", "play_pause"),
        ("7", "next"),
        ("8", "mute_master"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// Every setting. Field order is the order the Python app writes them in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Config {
    /// How to reach the console: "auto" (USB, then Bluetooth), "usb" or "ble".
    pub transport: String,
    /// In auto mode, fall back to Bluetooth when no USB console is found.
    pub use_bluetooth: bool,
    /// e.g. "COM5" or "/dev/ttyACM0"; empty = find it.
    pub serial_port: String,
    /// Remembered after the first Bluetooth connection.
    pub ble_address: String,

    /// Pages of 4 faders; the knob flips between them.
    pub pages: Vec<Page>,
    /// Apps that aren't on any fader get pages of their own after these.
    pub extra_pages: bool,
    /// `{"id", "name", "apps": [keys], "color"}`
    pub joined: Vec<Group>,
    /// `{"id", "name", "apps", "folders", "color"}`
    pub collections: Vec<Group>,

    /// App keys never put on a fader by themselves.
    pub hidden: Vec<String>,
    /// App key -> name on the console.
    pub names: IndexMap<String, String>,
    /// App key -> "RRGGBB".
    pub colors: IndexMap<String, String>,
    /// Every app seen: key -> {"name", "path", "icon"}.
    pub known_apps: IndexMap<String, KnownApp>,

    /// Buttons 1-4 mute what's on that fader; "5" and up: play_pause, next, previous, stop,
    /// mute_master, page_next, page_previous.
    pub buttons: IndexMap<String, String>,

    /// "master": turning the knob sets the master volume and pressing + turning flips pages;
    /// "pages": the other way round.
    pub knob: String,
    /// Master volume change per click of the knob, in %.
    pub knob_step: i64,

    /// Show what the console's screens show on the Faders page (USB).
    pub show_screens: bool,
    /// Seconds between reads of the PC's volumes.
    pub poll_interval: f64,
    /// Look for new releases on GitHub.
    pub check_updates: bool,
    /// Send song covers to the console (new in this app; the Python app ignores the key).
    pub show_covers: bool,
    /// Show the volume at the top of the screen when the console changes one (new in this app).
    pub volume_overlay: bool,
    /// The Faders page shows the console's screens as they are (USB): its real 80x160 pixels,
    /// in place of the window's own sharp drawing of them. Off unless asked for (new in this app;
    /// `show_screens`, the Python app's key for the same, is kept but no longer used, because it
    /// was on for everyone).
    pub live_screens: bool,

    /// Where it's saved; None = never saved (as in tests).
    #[serde(skip)]
    pub path: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            transport: "auto".into(),
            use_bluetooth: true,
            serial_port: String::new(),
            ble_address: String::new(),
            pages: default_pages(),
            extra_pages: true,
            joined: vec![],
            collections: default_collections(),
            hidden: vec![],
            names: IndexMap::new(),
            colors: IndexMap::new(),
            known_apps: IndexMap::new(),
            buttons: default_buttons(),
            knob: "master".into(),
            knob_step: 2,
            show_screens: true,
            poll_interval: 0.3,
            check_updates: true,
            show_covers: true,
            volume_overlay: true,
            live_screens: false,
            path: None,
        }
    }
}

/// Repairs pages the way `Config.tidy()` in the Python app does: only objects count as pages,
/// each gets exactly 4 faders (anything that isn't a known slot becomes `empty`), and a page
/// without a name is "Page N". No pages at all gives the default page.
fn tidy_pages(v: &Value) -> Vec<Page> {
    let mut pages = Vec::new();
    if let Value::Array(items) = v {
        for (i, p) in items.iter().enumerate() {
            let Value::Object(p) = p else { continue };
            let mut faders: Vec<Slot> = py::iter_or_empty(p.get("faders"))
                .into_iter()
                .map(|f| match f {
                    Value::Object(m)
                        if m.get("type")
                            .and_then(Value::as_str)
                            .is_some_and(|t| SLOT_TYPES.contains(&t)) =>
                    {
                        Slot(m)
                    }
                    _ => Slot::empty(),
                })
                .take(NUM_FADERS)
                .collect();
            faders.resize(NUM_FADERS, Slot::empty());
            let name = match p.get("name") {
                Some(n) if py::truthy(n) => py::str_of(n),
                _ => format!("Page {}", i + 1),
            };
            pages.push(Page { name, faders });
        }
    }
    if pages.is_empty() {
        default_pages()
    } else {
        pages
    }
}

/// Repairs joined apps or collections: every group gets an id (`prefix` + 6 hex), a name
/// ("Group"), lower-case app keys, a colour string and, for collections, a folder list.
fn tidy_groups(v: &Value, prefix: &str, collections: bool) -> Vec<Group> {
    let Value::Array(items) = v else {
        return vec![];
    };
    let text_or = |g: &Map<String, Value>, k: &str, default: &dyn Fn() -> String| match g.get(k) {
        Some(x) if py::truthy(x) => py::str_of(x),
        _ => default(),
    };
    items
        .iter()
        .filter_map(|g| match g {
            Value::Object(g) => Some(Group {
                id: text_or(g, "id", &|| new_id(prefix)),
                name: text_or(g, "name", &|| "Group".into()),
                apps: py::iter_or_empty(g.get("apps"))
                    .iter()
                    .map(|a| py::str_of(a).to_lowercase())
                    .collect(),
                color: text_or(g, "color", &String::new),
                folders: collections.then(|| {
                    py::iter_or_empty(g.get("folders"))
                        .iter()
                        .map(py::str_of)
                        .collect()
                }),
            }),
            _ => None,
        })
        .collect()
}

/// A map of text values; entries that aren't text are left out.
fn text_map(key: &str, v: &Value) -> Option<IndexMap<String, String>> {
    let Value::Object(m) = v else { return None };
    Some(
        m.iter()
            .filter_map(|(k, v)| match v {
                Value::String(s) => Some((k.clone(), s.clone())),
                _ => {
                    log::warn!("settings: {key}.{k} isn't text, left out");
                    None
                }
            })
            .collect(),
    )
}

impl Config {
    /// Settings from the JSON of `config.json` (already parsed), tidied. Keys it doesn't know
    /// are ignored; a known key with a value of the wrong kind keeps its default.
    pub fn from_value(data: &Value) -> Config {
        let mut cfg = Config::default();
        let Value::Object(data) = data else {
            log::warn!("settings: not a JSON object, using defaults");
            return cfg;
        };
        for (key, v) in data {
            if !cfg.set_value(key, v) {
                log::warn!("settings: {key} has a value of the wrong kind, using the default");
            }
        }
        cfg.tidy();
        cfg
    }

    /// Sets one setting from JSON; false if the value doesn't fit (then nothing changes).
    /// Unknown keys are ignored (true).
    pub fn set_value(&mut self, key: &str, v: &Value) -> bool {
        fn text(v: &Value) -> Option<String> {
            v.as_str().map(str::to_string)
        }
        fn flag(v: &Value) -> Option<bool> {
            match v {
                Value::Bool(b) => Some(*b),
                Value::Number(_) => Some(py::truthy(v)),
                _ => None,
            }
        }
        fn set<T>(field: &mut T, value: Option<T>) -> bool {
            match value {
                Some(x) => {
                    *field = x;
                    true
                }
                None => false,
            }
        }
        match key {
            "transport" => set(&mut self.transport, text(v)),
            "use_bluetooth" => set(&mut self.use_bluetooth, flag(v)),
            "serial_port" => set(&mut self.serial_port, text(v)),
            "ble_address" => set(&mut self.ble_address, text(v)),
            "pages" => {
                self.pages = tidy_pages(v);
                true
            }
            "extra_pages" => set(&mut self.extra_pages, flag(v)),
            "joined" => {
                self.joined = tidy_groups(v, "j", false);
                true
            }
            "collections" => {
                self.collections = tidy_groups(v, "c", true);
                true
            }
            "hidden" => set(
                &mut self.hidden,
                v.as_array().map(|a| {
                    a.iter()
                        .filter_map(|h| h.as_str().map(str::to_string))
                        .collect()
                }),
            ),
            "names" => set(&mut self.names, text_map(key, v)),
            "colors" => set(&mut self.colors, text_map(key, v)),
            "buttons" => set(&mut self.buttons, text_map(key, v)),
            "known_apps" => set(
                &mut self.known_apps,
                v.as_object().map(|m| {
                    m.iter()
                        .filter_map(|(k, a)| match a {
                            Value::Object(a) => Some((k.clone(), KnownApp(a.clone()))),
                            _ => None,
                        })
                        .collect()
                }),
            ),
            "knob" => set(&mut self.knob, text(v)),
            // Python reads it with int(), which also takes 2.0 and "2"
            "knob_step" => set(
                &mut self.knob_step,
                match v {
                    Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
                    Value::String(s) => py::int(s),
                    _ => None,
                },
            ),
            "show_screens" => set(&mut self.show_screens, flag(v)),
            "poll_interval" => set(&mut self.poll_interval, v.as_f64()),
            "check_updates" => set(&mut self.check_updates, flag(v)),
            "show_covers" => set(&mut self.show_covers, flag(v)),
            "volume_overlay" => set(&mut self.volume_overlay, flag(v)),
            "live_screens" => set(&mut self.live_screens, flag(v)),
            _ => true,
        }
    }

    /// Repair anything a hand edit may have broken (see `tidy_pages` and `tidy_groups`).
    pub fn tidy(&mut self) {
        self.pages = tidy_pages(&to_value(&self.pages));
        self.joined = tidy_groups(&to_value(&self.joined), "j", false);
        self.collections = tidy_groups(&to_value(&self.collections), "c", true);
    }

    /// Reads the settings file in the user's config folder (see [`Config::load_from`]).
    pub fn load() -> Config {
        Config::load_from(&config_path())
    }

    /// Reads `path`. A file that can't be read or parsed is logged and the defaults are used;
    /// a missing file is created.
    pub fn load_from(path: &Path) -> Config {
        let mut cfg = match fs::read(path) {
            Ok(bytes) => {
                let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
                match serde_json::from_slice::<Value>(bytes) {
                    Ok(data) => Config::from_value(&data),
                    Err(e) => {
                        log::warn!("couldn't read {} ({e}), using defaults", path.display());
                        Config::default()
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Config::default(),
            Err(e) => {
                log::warn!("couldn't read {} ({e}), using defaults", path.display());
                Config::default()
            }
        };
        cfg.path = Some(path.to_path_buf());
        if !path.exists() {
            cfg.save();
        }
        cfg
    }

    /// The settings as the Python app writes them: JSON, indent 2, non-ASCII as `\uXXXX`.
    pub fn to_json(&self) -> String {
        let mut out = Vec::new();
        let mut ser = serde_json::Serializer::with_formatter(&mut out, PyFormatter::new());
        self.serialize(&mut ser).expect("settings always serialize");
        String::from_utf8(out).expect("JSON is UTF-8")
    }

    /// Writes the settings to their file (through `config.tmp`), if they have one. Failures are
    /// logged, not returned, like the Python app.
    pub fn save(&self) {
        if let Some(path) = &self.path {
            if let Err(e) = self.save_to(path) {
                log::warn!("couldn't save settings: {e}");
            }
        }
    }

    /// Writes `path` atomically: `config.tmp` beside it, then renamed over it.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, self.to_json())?;
        fs::rename(&tmp, path)
    }

    // -------------------------------------------------- lookups

    /// A joined group (`kind` "joined") or a collection (`kind` "collection") by id.
    pub fn group(&self, kind: &str, id: &str) -> Option<&Group> {
        let groups = if kind == "collection" {
            &self.collections
        } else {
            &self.joined
        };
        groups.iter().find(|g| g.id == id)
    }

    /// The name shown for an app: its custom name, else the name it was seen with, else
    /// `fallback`, else the key.
    pub fn app_name(&self, key: &str, fallback: &str) -> String {
        let known = self
            .known_apps
            .get(key)
            .and_then(|a| a.get("name"))
            .unwrap_or("");
        [
            self.names.get(key).map_or("", String::as_str),
            known,
            fallback,
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or(key)
        .to_string()
    }
}

fn to_value<T: Serialize>(x: &T) -> Value {
    serde_json::to_value(x).expect("settings always serialize")
}

/// `json.dumps(data, indent=2)`: serde_json's pretty layout, plus Python's `ensure_ascii`
/// (every character outside printable ASCII written as `\uXXXX`).
struct PyFormatter(serde_json::ser::PrettyFormatter<'static>);

impl PyFormatter {
    fn new() -> Self {
        PyFormatter(serde_json::ser::PrettyFormatter::with_indent(b"  "))
    }
}

impl serde_json::ser::Formatter for PyFormatter {
    fn begin_array<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.0.begin_array(w)
    }
    fn end_array<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.0.end_array(w)
    }
    fn begin_array_value<W: ?Sized + io::Write>(
        &mut self,
        w: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.0.begin_array_value(w, first)
    }
    fn end_array_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.0.end_array_value(w)
    }
    fn begin_object<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.0.begin_object(w)
    }
    fn end_object<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.0.end_object(w)
    }
    fn begin_object_key<W: ?Sized + io::Write>(
        &mut self,
        w: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.0.begin_object_key(w, first)
    }
    fn begin_object_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.0.begin_object_value(w)
    }
    fn end_object_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.0.end_object_value(w)
    }
    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        w: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        let mut start = 0;
        for (i, c) in fragment.char_indices() {
            if (' '..='~').contains(&c) {
                continue;
            }
            w.write_all(&fragment.as_bytes()[start..i])?;
            let mut units = [0u16; 2];
            for u in c.encode_utf16(&mut units) {
                write!(w, "\\u{u:04x}")?;
            }
            start = i + c.len_utf8();
        }
        w.write_all(&fragment.as_bytes()[start..])
    }
}

// -------------------------------------------------- where the file lives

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

    // ---------------------------------------------- config.json, the same as the Python app

    const PY_IN: &str = include_str!("../tests/fixtures/python_config_in.json");
    const PY_SAVED: &str = include_str!("../tests/fixtures/python_config_saved.json");
    const PY_DEFAULT: &str = include_str!("../tests/fixtures/python_config_default.json");
    const PY_BROKEN_IN: &str = include_str!("../tests/fixtures/python_config_broken_in.json");
    const PY_BROKEN_SAVED: &str = include_str!("../tests/fixtures/python_config_broken_saved.json");

    /// The Python app's output with the keys it drops and this app keeps: `show_covers` (here
    /// `value`), `volume_overlay` (true) and `live_screens` (false).
    fn with_show_covers(python: &str, value: bool) -> String {
        let body = python.strip_suffix("\n}").expect("ends with }");
        format!(
            "{body},\n  \"show_covers\": {value},\n  \"volume_overlay\": true,\n  \"live_screens\": false\n}}"
        )
    }

    fn load_text(text: &str) -> (tempfile::TempDir, PathBuf, Config) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, text).unwrap();
        let cfg = Config::load_from(&path);
        (dir, path, cfg)
    }

    /// The fixtures come from the Python app: `python_config_in.json` is a config.json after
    /// some use (pages, groups, names, colours, known apps, buttons) plus keys the Python app
    /// doesn't know, and `python_config_saved.json` is what `Config.load(...).save()` made of it.
    #[test]
    fn config_round_trip() {
        let (_dir, path, cfg) = load_text(PY_IN);
        assert_eq!(cfg.transport, "usb");
        assert_eq!(cfg.pages[1].name, "Música y más");
        assert_eq!(cfg.names["firefox.exe"], "Fírefox 🦊");
        assert_eq!(cfg.knob_step, 5);
        assert!(!cfg.show_covers);
        assert_eq!(cfg.pages[0].faders[1].0["note"], "kept inside a slot");
        cfg.save();
        let saved = fs::read_to_string(&path).unwrap();
        // byte for byte what the Python app writes, plus show_covers
        assert_eq!(saved, with_show_covers(PY_SAVED, false));
        assert!(!path.with_extension("tmp").exists());
        // and loading that again changes nothing
        let again = Config::load_from(&path);
        assert_eq!(
            Config {
                path: None,
                ..again
            },
            Config { path: None, ..cfg }
        );
        // nothing the Python app keeps is lost
        let python: Value = serde_json::from_str(PY_SAVED).unwrap();
        let ours: Value = serde_json::from_str(&saved).unwrap();
        for (k, v) in python.as_object().unwrap() {
            assert_eq!(&ours[k], v, "{k}");
        }
    }

    #[test]
    fn missing_file_is_created_with_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("config.json");
        let cfg = Config::load_from(&path);
        assert_eq!(Config { path: None, ..cfg }, Config::default());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            with_show_covers(PY_DEFAULT, true)
        );
    }

    #[test]
    fn hand_edits_are_tidied_like_the_python_app() {
        let (_dir, path, cfg) = load_text(PY_BROKEN_IN);
        cfg.save();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            with_show_covers(PY_BROKEN_SAVED, true)
        );
    }

    #[test]
    fn groups_without_an_id_get_one() {
        let cfg = Config::from_value(&serde_json::json!({
            "joined": [{"name": "A"}],
            "collections": [{"apps": ["X.exe"]}],
            "pages": []
        }));
        let j = &cfg.joined[0];
        assert!(j.id.len() == 7 && j.id.starts_with('j'), "{}", j.id);
        assert!(j.id[1..].chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(j.folders, None);
        let c = &cfg.collections[0];
        assert!(c.id.len() == 7 && c.id.starts_with('c'), "{}", c.id);
        assert_eq!((c.name.as_str(), c.apps[0].as_str()), ("Group", "x.exe"));
        assert_eq!(c.folders, Some(vec![]));
        assert_eq!(cfg.pages, default_pages()); // no pages -> the default page
    }

    #[test]
    fn unreadable_file_gives_defaults_and_is_left_alone() {
        let (_dir, path, cfg) = load_text("{ not json");
        assert_eq!(Config { path: None, ..cfg }, Config::default());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json");
        let (_dir, _path, cfg) = load_text("[1, 2]");
        assert_eq!(Config { path: None, ..cfg }, Config::default());
    }

    #[test]
    fn wrong_kinds_keep_their_defaults() {
        let cfg = Config::from_value(&serde_json::json!({
            "transport": 5,
            "use_bluetooth": 0,
            "knob_step": "7",
            "poll_interval": 1,
            "names": {"a.exe": "A", "b.exe": 3},
            "hidden": "system",
            "unknown": true
        }));
        assert_eq!(cfg.transport, "auto");
        assert!(!cfg.use_bluetooth); // Python reads 0 as false
        assert_eq!(cfg.knob_step, 7); // int("7")
        assert_eq!(cfg.poll_interval, 1.0);
        assert_eq!(cfg.names.len(), 1);
        assert!(cfg.hidden.is_empty());
    }

    #[test]
    fn utf8_bom_is_accepted() {
        let (_dir, _path, cfg) = load_text("\u{feff}{\"knob\": \"pages\"}");
        assert_eq!(cfg.knob, "pages");
    }

    #[test]
    fn app_names() {
        let mut cfg = Config::default();
        assert_eq!(cfg.app_name("a.exe", ""), "a.exe");
        assert_eq!(cfg.app_name("a.exe", "A"), "A");
        cfg.known_apps.insert(
            "a.exe".into(),
            KnownApp(
                serde_json::json!({"name": "Known"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        );
        assert_eq!(cfg.app_name("a.exe", "A"), "Known");
        cfg.names.insert("a.exe".into(), "Mine".into());
        assert_eq!(cfg.app_name("a.exe", "A"), "Mine");
        assert!(cfg.group("collection", "games").is_some());
        assert!(cfg.group("joined", "games").is_none());
    }
}
