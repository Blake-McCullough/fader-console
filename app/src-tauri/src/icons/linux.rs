//! Linux app icons, found like the Python app finds them: the program's `.desktop` file says
//! which icon it uses, and the icon is looked up in the icon themes (PNG at 128, which the
//! window shows sharp, and the sizes closest to it first, `hicolor` preferred), then the
//! pixmaps folders, then scalable SVGs (drawn at 128). The Python app went for 64 first; the
//! console's 64x64 made from a bigger picture is as good.
//! SVGs are drawn with resvg (the Python app could only when cairosvg happened to be
//! installed).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use image::RgbaImage;

use super::WEB_SIZE;

/// Where desktop files and icons are looked for.
#[derive(Debug, Clone)]
pub struct IconDirs {
    /// Folders of `.desktop` files, in order of preference.
    pub app_dirs: Vec<PathBuf>,
    /// Icon theme folders (each holds themes: `<theme>/<size>x<size>/apps/<name>.png`).
    pub icon_bases: Vec<PathBuf>,
    /// Folders of loose icons (`<name>.png`, `.xpm`, `.svg`).
    pub pixmaps: Vec<PathBuf>,
}

impl IconDirs {
    /// The same folders as the Python app, under this home folder.
    pub fn under(home: &Path) -> IconDirs {
        IconDirs {
            app_dirs: vec![
                home.join(".local/share/applications"),
                "/usr/share/applications".into(),
                "/usr/local/share/applications".into(),
                "/var/lib/flatpak/exports/share/applications".into(),
                home.join(".local/share/flatpak/exports/share/applications"),
                "/var/lib/snapd/desktop/applications".into(),
            ],
            icon_bases: vec![
                home.join(".local/share/icons"),
                home.join(".icons"),
                "/usr/share/icons".into(),
                "/usr/local/share/icons".into(),
                "/var/lib/flatpak/exports/share/icons".into(),
                home.join(".local/share/flatpak/exports/share/icons"),
            ],
            pixmaps: vec![
                "/usr/share/pixmaps".into(),
                "/var/lib/snapd/desktop/icons".into(),
            ],
        }
    }

    /// Every folder made relative to `root` instead of `/` (for tests).
    pub fn rooted(root: &Path, home: &Path) -> IconDirs {
        let re = |p: PathBuf| {
            if p.starts_with(home) {
                p
            } else {
                root.join(p.strip_prefix("/").unwrap_or(&p))
            }
        };
        let d = IconDirs::under(home);
        IconDirs {
            app_dirs: d.app_dirs.into_iter().map(re).collect(),
            icon_bases: d.icon_bases.into_iter().map(re).collect(),
            pixmaps: d.pixmaps.into_iter().map(re).collect(),
        }
    }
}

/// Finds icons; reads the desktop files once, the first time it's asked.
#[derive(Debug)]
pub struct LinuxIcons {
    pub dirs: IconDirs,
    index: OnceLock<HashMap<String, String>>,
}

/// The one the app uses (the desktop files are read once per run, like the Python app).
pub fn system() -> &'static LinuxIcons {
    static ICONS: OnceLock<LinuxIcons> = OnceLock::new();
    ICONS.get_or_init(|| {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        LinuxIcons::new(IconDirs::under(&home))
    })
}

impl LinuxIcons {
    pub fn new(dirs: IconDirs) -> LinuxIcons {
        LinuxIcons {
            dirs,
            index: OnceLock::new(),
        }
    }

    /// Program names and desktop ids (lower case) -> the `Icon=` of their desktop file.
    pub fn index(&self) -> &HashMap<String, String> {
        self.index
            .get_or_init(|| index_desktop_files(&self.dirs.app_dirs))
    }

    /// The picture for an icon source (an icon name, a program's binary or a file path).
    pub fn image(&self, source: &str) -> Option<RgbaImage> {
        let lower = source.to_lowercase();
        let mut candidates = vec![source.to_string(), lower.clone()];
        if let Some(mapped) = self.index().get(&lower).filter(|m| !m.is_empty()) {
            candidates.insert(0, mapped.clone());
        }
        candidates.iter().find_map(|name| {
            let path = find_icon_file(&self.dirs, name)?;
            open_image(&path)
        })
    }
}

// ---------------------------------------------------------------- desktop files

/// The `[Desktop Entry]` keys of a desktop file (lower case), read like Python's configparser
/// reads it: a file it would refuse gives None.
pub fn desktop_entry(text: &str) -> Option<HashMap<String, String>> {
    let mut section: Option<String> = None;
    let mut entry: HashMap<String, String> = HashMap::new();
    let mut last_key: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            last_key = None;
            continue;
        }
        let indented = raw.starts_with([' ', '\t']);
        if indented && section.is_some() && last_key.is_some() {
            // a continuation of the last value
            if section.as_deref() == Some("Desktop Entry") {
                if let Some(v) = last_key.as_ref().and_then(|k| entry.get_mut(k)) {
                    v.push('\n');
                    v.push_str(line);
                }
            }
            continue;
        }
        if line.starts_with('[') {
            if let Some(end) = line.rfind(']').filter(|&e| e > 1) {
                section = Some(line[1..end].to_string());
                last_key = None;
                continue;
            }
        }
        section.as_ref()?; // text before the first section: configparser refuses the file
        let at = line.find(['=', ':'])?; // a line that isn't "key = value": refused too
        let key = line[..at].trim_end().to_lowercase();
        let value = line[at + 1..].trim_start().to_string();
        if section.as_deref() == Some("Desktop Entry") {
            entry.insert(key.clone(), value);
        }
        last_key = Some(key);
    }
    section?;
    Some(entry)
}

/// Python's `shlex.split()`: words with shell quoting. None where shlex raises (an unclosed
/// quote, a backslash at the end).
pub fn shell_words(text: &str) -> Option<Vec<String>> {
    let mut words = vec![];
    let mut word: Option<String> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' => {
                if let Some(w) = word.take() {
                    words.push(w);
                }
            }
            '\'' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => w.push(c),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\') => w.push(c),
                            c => {
                                w.push('\\');
                                w.push(c);
                            }
                        },
                        c => w.push(c),
                    }
                }
            }
            '\\' => word.get_or_insert_with(String::new).push(chars.next()?),
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    if let Some(w) = word {
        words.push(w);
    }
    Some(words)
}

/// The names a desktop file is known by: its file name (and the last dot-part of it, for ids
/// like `org.gnome.Nautilus`), its `StartupWMClass` and the program its `Exec=` runs.
fn desktop_names(stem: &str, entry: &HashMap<String, String>) -> Vec<String> {
    let mut names = vec![
        stem.to_lowercase(),
        stem.rsplit('.').next().unwrap_or(stem).to_lowercase(),
    ];
    if let Some(class) = entry.get("startupwmclass").filter(|c| !c.is_empty()) {
        names.push(class.to_lowercase());
    }
    if let Some(first) = entry
        .get("exec")
        .and_then(|e| shell_words(e))
        .and_then(|w| w.into_iter().next())
    {
        // os.path.basename
        names.push(first.rsplit('/').next().unwrap_or("").to_lowercase());
    }
    names
}

/// Reads every `*.desktop` file in the folders (in order, files sorted by name); the first file
/// to claim a name wins.
pub fn index_desktop_files(dirs: &[PathBuf]) -> HashMap<String, String> {
    let mut index = HashMap::new();
    for dir in dirs {
        let Ok(read) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "desktop"))
            .filter(|p| p.file_stem().is_some_and(|s| !s.is_empty()))
            .collect();
        files.sort();
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let Some(entry) = desktop_entry(&text) else {
                continue;
            };
            let Some(icon) = entry.get("icon").filter(|i| !i.is_empty()) else {
                continue;
            };
            let stem = file.file_stem().unwrap_or_default().to_string_lossy();
            for name in desktop_names(&stem, &entry) {
                index.entry(name).or_insert_with(|| icon.clone());
            }
        }
    }
    index
}

// ---------------------------------------------------------------- icon files

/// The theme folders in a base (sorted), as `glob("<base>/*")` finds them.
fn themes(base: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(base) else {
        return vec![];
    };
    let mut themes: Vec<PathBuf> = read
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    themes.sort();
    themes
}

fn exists(p: &Path) -> bool {
    p.symlink_metadata().is_ok()
}

/// Finds the file of an icon name, in the Python app's order.
pub fn find_icon_file(dirs: &IconDirs, name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.starts_with('/') {
        let p = PathBuf::from(name);
        return p.exists().then_some(p);
    }
    let file = format!("{name}.png");
    let theme_lists: Vec<Vec<PathBuf>> = dirs.icon_bases.iter().map(|b| themes(b)).collect();
    for size in [128, 256, 96, 512, 64, 48, 32] {
        let sub = format!("{size}x{size}");
        for themes in &theme_lists {
            let mut hits: Vec<PathBuf> = themes
                .iter()
                .map(|t| t.join(&sub).join("apps").join(&file))
                .filter(|p| exists(p))
                .collect();
            // prefer hicolor (the app's own icon) over themed ones
            hits.sort_by_key(|p| !p.to_string_lossy().contains("/hicolor/"));
            if let Some(hit) = hits.into_iter().next() {
                return Some(hit);
            }
        }
    }
    for base in &dirs.pixmaps {
        for ext in ["png", "xpm", "svg"] {
            let p = base.join(format!("{name}.{ext}"));
            if p.exists() {
                return Some(p);
            }
        }
    }
    let svg = format!("{name}.svg");
    for themes in &theme_lists {
        if let Some(hit) = themes
            .iter()
            .map(|t| t.join("scalable").join("apps").join(&svg))
            .find(|p| exists(p))
        {
            return Some(hit);
        }
    }
    None
}

/// Biggest icon file read (a program's own file can end up here as its "icon": it's only
/// looked at if it starts like a picture).
const MAX_ICON_FILE: u64 = 32 << 20;

/// The file's bytes if it can be a picture: an SVG, an XPM or a format the image crate knows.
fn read_picture(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut head = [0u8; 64];
    let n = file.read(&mut head)?;
    let head = &head[..n];
    let svg = path.to_string_lossy().ends_with(".svg");
    if !svg && !head.starts_with(b"/* XPM */") && image::guess_format(head).is_err() {
        return Ok(None);
    }
    let mut data = head.to_vec();
    file.take(MAX_ICON_FILE).read_to_end(&mut data)?;
    Ok(Some(data))
}

/// Opens an icon file: SVG (drawn at 128x128), XPM, or anything the image crate reads.
pub fn open_image(path: &Path) -> Option<RgbaImage> {
    let data = match read_picture(path) {
        Ok(Some(d)) => d,
        Ok(None) => {
            log::debug!("{} isn't a picture", path.display());
            return None;
        }
        Err(e) => {
            log::debug!("can't open icon {}: {e}", path.display());
            return None;
        }
    };
    let img = if path.to_string_lossy().ends_with(".svg") {
        render_svg(&data)
    } else if data.starts_with(b"/* XPM */") {
        super::xpm::decode(&data)
    } else {
        image::load_from_memory(&data).ok().map(|i| i.to_rgba8())
    };
    if img.is_none() {
        log::debug!("can't open icon {}", path.display());
    }
    img.filter(|i| i.width() > 0 && i.height() > 0)
}

/// Draws an SVG into 128x128 (keeping its aspect, centred, see-through around it).
pub fn render_svg(data: &[u8]) -> Option<RgbaImage> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(data, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let side = WEB_SIZE as f32;
    let scale = (side / size.width()).min(side / size.height());
    let mut pixmap = tiny_skia::Pixmap::new(WEB_SIZE, WEB_SIZE)?;
    let dx = (side - size.width() * scale) / 2.0;
    let dy = (side - size.height() * scale) / 2.0;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(dx, dy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    RgbaImage::from_raw(WEB_SIZE, WEB_SIZE, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, data: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        super::super::png(&RgbaImage::from_pixel(w, h, image::Rgba(rgba)))
    }

    const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">
        <rect x="0" y="0" width="16" height="16" fill="#ff0000"/></svg>"##;

    struct Tree {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        home: PathBuf,
    }

    impl Tree {
        fn new() -> Tree {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().to_path_buf();
            let home = root.join("home/me");
            Tree {
                _tmp: tmp,
                root,
                home,
            }
        }
        fn at(&self, p: &str) -> PathBuf {
            match p.strip_prefix("~/") {
                Some(rest) => self.home.join(rest),
                None => self.root.join(p.trim_start_matches('/')),
            }
        }
        fn put(&self, p: &str, data: &[u8]) {
            write(&self.at(p), data);
        }
        fn icons(&self) -> LinuxIcons {
            LinuxIcons::new(IconDirs::rooted(&self.root, &self.home))
        }
    }

    #[test]
    fn desktop_index_maps_every_name_to_the_icon() {
        let t = Tree::new();
        t.put(
            "/usr/share/applications/org.gnome.Rhythmbox3.desktop",
            b"[Desktop Entry]\nName=Rhythmbox\nIcon=org.gnome.Rhythmbox3\nExec=rhythmbox %U\n",
        );
        t.put(
            "/usr/share/applications/spotify.desktop",
            b"# comment\n[Desktop Entry]\nIcon=spotify-client\nExec=\"/opt/spotify/spotify\" --uri=%U\nStartupWMClass=Spotify\n[Desktop Action x]\nIcon=other\n",
        );
        // flatpak export: the id is the file name; Exec is flatpak itself
        t.put(
            "/var/lib/flatpak/exports/share/applications/com.discordapp.Discord.desktop",
            b"[Desktop Entry]\nIcon=com.discordapp.Discord\nExec=/usr/bin/flatpak run --branch=stable com.discordapp.Discord\n",
        );
        // the user's own file comes first
        t.put(
            "~/.local/share/applications/rhythmbox.desktop",
            b"[Desktop Entry]\nIcon=my-rhythmbox\n",
        );
        // refused like configparser refuses them / no icon
        t.put(
            "/usr/share/applications/broken.desktop",
            b"Icon=nope\n[Desktop Entry]\n",
        );
        t.put(
            "/usr/share/applications/noicon.desktop",
            b"[Desktop Entry]\nExec=noicon\n",
        );
        t.put(
            "/usr/share/applications/quote.desktop",
            b"[Desktop Entry]\nIcon=q\nExec=\"unclosed\n",
        );
        let icons = t.icons();
        let index = icons.index();
        assert_eq!(index["org.gnome.rhythmbox3"], "org.gnome.Rhythmbox3");
        assert_eq!(index["rhythmbox3"], "org.gnome.Rhythmbox3");
        assert_eq!(index["rhythmbox"], "my-rhythmbox"); // the user's file wins
        assert_eq!(index["spotify"], "spotify-client"); // file name, WM class and exec
        assert_eq!(index["com.discordapp.discord"], "com.discordapp.Discord");
        assert_eq!(index["discord"], "com.discordapp.Discord");
        assert_eq!(index["flatpak"], "com.discordapp.Discord");
        assert_eq!(index["quote"], "q"); // a bad Exec only loses that name
        assert!(!index.contains_key("unclosed"));
        assert!(!index.contains_key("broken") && !index.contains_key("noicon"));
        assert!(!index.values().any(|v| v == "other"));
    }

    #[test]
    fn shell_words_like_shlex() {
        let w = |s: &str| shell_words(s);
        assert_eq!(
            w("a 'b c' \"d\\\"e\" f\\ g").unwrap(),
            ["a", "b c", "d\"e", "f g"]
        );
        assert_eq!(w("\"x\\y\"").unwrap(), ["x\\y"]);
        assert_eq!(w("  ").unwrap(), Vec::<String>::new());
        assert_eq!(w("''").unwrap(), [""]);
        assert!(w("a \"b").is_none());
        assert!(w("a\\").is_none());
    }

    #[test]
    fn icon_search_order() {
        let t = Tree::new();
        let red = png(48, 48, [255, 0, 0, 255]);
        t.put("/usr/share/icons/Adwaita/48x48/apps/app.png", &red);
        t.put("/usr/share/icons/hicolor/48x48/apps/app.png", &red);
        t.put("/usr/share/icons/hicolor/256x256/apps/app.png", &red);
        let d = t.icons().dirs;
        // 256 comes before 48 (bigger is sharper in the window)
        assert_eq!(
            find_icon_file(&d, "app"),
            Some(t.at("/usr/share/icons/hicolor/256x256/apps/app.png"))
        );
        t.put("/usr/share/icons/Adwaita/48x48/apps/old.png", &red);
        t.put("/usr/share/icons/hicolor/48x48/apps/old.png", &red);
        // hicolor before other themes
        assert_eq!(
            find_icon_file(&d, "old"),
            Some(t.at("/usr/share/icons/hicolor/48x48/apps/old.png"))
        );
        // 128 is the best size; ~/.local comes before /usr
        t.put("/usr/share/icons/Papirus/128x128/apps/app.png", &red);
        assert_eq!(
            find_icon_file(&d, "app"),
            Some(t.at("/usr/share/icons/Papirus/128x128/apps/app.png"))
        );
        t.put("~/.local/share/icons/hicolor/128x128/apps/app.png", &red);
        assert_eq!(
            find_icon_file(&d, "app"),
            Some(t.at("~/.local/share/icons/hicolor/128x128/apps/app.png"))
        );
        // pixmaps (png, xpm, svg) before scalable SVGs; PNG sizes before pixmaps
        t.put("/usr/share/icons/hicolor/scalable/apps/tool.svg", SVG);
        assert_eq!(
            find_icon_file(&d, "tool"),
            Some(t.at("/usr/share/icons/hicolor/scalable/apps/tool.svg"))
        );
        t.put("/usr/share/pixmaps/tool.xpm", b"/* XPM */");
        assert_eq!(
            find_icon_file(&d, "tool"),
            Some(t.at("/usr/share/pixmaps/tool.xpm"))
        );
        t.put("/var/lib/snapd/desktop/icons/snapapp.png", &red);
        assert_eq!(
            find_icon_file(&d, "snapapp"),
            Some(t.at("/var/lib/snapd/desktop/icons/snapapp.png"))
        );
        // flatpak icon exports
        t.put(
            "/var/lib/flatpak/exports/share/icons/hicolor/128x128/apps/com.x.Y.png",
            &red,
        );
        assert_eq!(
            find_icon_file(&d, "com.x.Y"),
            Some(t.at("/var/lib/flatpak/exports/share/icons/hicolor/128x128/apps/com.x.Y.png"))
        );
        t.put(
            "~/.local/share/flatpak/exports/share/icons/hicolor/32x32/apps/com.u.V.png",
            &red,
        );
        assert!(find_icon_file(&d, "com.u.V").is_some());
        // absolute paths are used as they are
        let abs = t.at("/opt/x/icon.png");
        t.put("/opt/x/icon.png", &red);
        assert_eq!(find_icon_file(&d, abs.to_str().unwrap()), Some(abs.clone()));
        assert_eq!(find_icon_file(&d, "/no/such/file.png"), None);
        assert_eq!(find_icon_file(&d, "missing"), None);
    }

    #[test]
    fn icons_found_through_desktop_files_png_and_svg() {
        let t = Tree::new();
        t.put(
            "/usr/share/applications/spotify.desktop",
            b"[Desktop Entry]\nIcon=spotify-client\nExec=spotify %U\n",
        );
        t.put(
            "/usr/share/icons/hicolor/128x128/apps/spotify-client.png",
            &png(128, 128, [30, 215, 96, 255]),
        );
        t.put(
            "/var/lib/flatpak/exports/share/applications/org.mozilla.firefox.desktop",
            b"[Desktop Entry]\nIcon=org.mozilla.firefox\nExec=/usr/bin/flatpak run org.mozilla.firefox\nStartupWMClass=firefox\n",
        );
        t.put(
            "/var/lib/flatpak/exports/share/icons/hicolor/scalable/apps/org.mozilla.firefox.svg",
            SVG,
        );
        let icons = t.icons();
        // a binary name, through the desktop file, to a PNG
        let img = icons.image("spotify").unwrap();
        assert_eq!(img.dimensions(), (128, 128));
        assert_eq!(img.get_pixel(5, 5).0, [30, 215, 96, 255]);
        // a flatpak through its StartupWMClass, to an SVG drawn at 128x128
        let svg = icons.image("Firefox").unwrap();
        assert_eq!(svg.dimensions(), (128, 128));
        assert_eq!(svg.get_pixel(64, 64).0, [255, 0, 0, 255]);
        // an icon name straight from the stream
        t.put(
            "/usr/share/pixmaps/vlc.png",
            &png(32, 32, [255, 128, 0, 255]),
        );
        assert_eq!(icons.image("vlc").unwrap().dimensions(), (32, 32));
        assert!(icons.image("nothing").is_none());
        // a broken file gives no icon
        t.put("/usr/share/pixmaps/broken.png", b"not a png");
        assert!(icons.image("broken").is_none());
        // nor does a program's own file given as its icon
        let exe = std::env::current_exe().unwrap();
        assert!(icons.image(exe.to_str().unwrap()).is_none());
    }

    #[test]
    fn svg_keeps_its_aspect() {
        let wide = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16"><rect width="32" height="16" fill="#00f"/></svg>"##;
        let img = render_svg(wide).unwrap();
        assert_eq!(img.dimensions(), (128, 128));
        assert_eq!(img.get_pixel(64, 64).0, [0, 0, 255, 255]);
        assert_eq!(img.get_pixel(64, 10).0[3], 0); // see-through above
        assert!(render_svg(b"<nope").is_none());
    }
}
