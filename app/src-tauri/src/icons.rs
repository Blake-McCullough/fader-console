//! App icons for the console, as the Python app's `icons.py` makes them: each app's icon is
//! found (the exe's icon on Windows, the desktop file's icon on Linux), fitted into 64x64 on
//! black, turned into RGB565 and given an accent colour. The store the controller asks keeps
//! them by app and by icon id; the window gets a PNG of each through `icon://<key>`: the
//! icon at up to [`WEB_SIZE`] (it shows them at up to 52 px, on screens scaled up to 2x), with
//! its see-through parts kept.

#[cfg(target_os = "linux")]
pub mod linux;
pub mod pil;
#[cfg(windows)]
pub mod windows;
pub mod xpm;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use image::RgbaImage;
use indexmap::IndexMap;
use sha1::{Digest, Sha1};

use crate::controller::IconRequest;

pub const SIZE: usize = 64;
/// The largest the window's PNG of an icon is.
pub const WEB_SIZE: u32 = 128;

/// Accent colours for apps without an icon (and the master channel).
pub const PALETTE: [u32; 8] = [
    0x3DA5FF, 0xFF8A3D, 0x4CD964, 0xC86BFF, 0xFFD23D, 0xFF5A7A, 0x3DE0D0, 0xA0A8FF,
];

/// Short id the console stores the icon under: the first 8 hex characters of the SHA-1 of the
/// app key. Same app -> same id, so it's sent once (and consoles keep the Python app's icons).
pub fn icon_id(key: &str) -> String {
    let digest = Sha1::digest(key.as_bytes());
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// A stable colour for something without an icon colour, picked by its id or name.
pub fn fallback_color(key: &str) -> u32 {
    let n = u32::from_str_radix(&icon_id(key), 16).unwrap_or(0);
    PALETTE[(n % PALETTE.len() as u32) as usize]
}

/// One pixel as the console stores it.
pub fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 & 0xF8) << 8) | ((g as u16 & 0xFC) << 3) | (b as u16 >> 3)
}

/// 64x64 RGB pixels (3 bytes each) -> RGB565 little-endian. None if the size is wrong.
pub fn rgb_to_rgb565(rgb: &[u8]) -> Option<Vec<u8>> {
    if rgb.len() != SIZE * SIZE * 3 {
        return None;
    }
    Some(
        rgb.as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| rgb565(r, g, b).to_le_bytes())
            .collect(),
    )
}

/// Fit `img` into 64x64 on black (the console's background): RGB565 little-endian.
pub fn to_rgb565(img: &RgbaImage) -> Vec<u8> {
    to_rgb565_sized(img, SIZE as u32)
}

/// As [`to_rgb565`], at `size` x `size` (song covers for the main screen are bigger).
pub fn to_rgb565_sized(img: &RgbaImage, size: u32) -> Vec<u8> {
    let thumb = pil::thumbnail(img, size);
    let mut canvas = RgbaImage::from_pixel(size, size, image::Rgba([0, 0, 0, 255]));
    let x = (size - thumb.width()) / 2;
    let y = (size - thumb.height()) / 2;
    pil::alpha_composite(&mut canvas, &thumb, x, y);
    canvas
        .pixels()
        .flat_map(|p| rgb565(p[0], p[1], p[2]).to_le_bytes())
        .collect()
}

/// Python's `colorsys.rgb_to_hsv`.
fn rgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let maxc = r.max(g).max(b);
    let minc = r.min(g).min(b);
    let range = maxc - minc;
    if minc == maxc {
        return (0.0, 0.0, maxc);
    }
    let s = range / maxc;
    let rc = (maxc - r) / range;
    let gc = (maxc - g) / range;
    let bc = (maxc - b) / range;
    let h = if r == maxc {
        bc - gc
    } else if g == maxc {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    ((h / 6.0).rem_euclid(1.0), s, maxc)
}

/// Python's `colorsys.hsv_to_rgb`.
fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (v, v, v);
    }
    let i = (h * 6.0) as i64;
    let f = h * 6.0 - i as f64;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// The icon's main colourful hue, bright enough to read on black. None if it's grey.
pub fn accent_color(img: &RgbaImage) -> Option<u32> {
    let small = pil::resize(img, (24, 24), pil::Filter::Bicubic, None);
    let (mut rs, mut gs, mut bs, mut n) = (0.0, 0.0, 0.0, 0.0);
    for p in small.pixels() {
        let [r, g, b, a] = p.0;
        if a < 128 {
            continue;
        }
        let (_, s, v) = rgb_to_hsv(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
        if s < 0.35 || v < 0.25 {
            continue;
        }
        let w = s * v;
        rs += r as f64 * w;
        gs += g as f64 * w;
        bs += b as f64 * w;
        n += w;
    }
    if n < 3.0 {
        return None;
    }
    let (h, s, v) = rgb_to_hsv(rs / n / 255.0, gs / n / 255.0, bs / n / 255.0);
    let (r, g, b) = hsv_to_rgb(h, s.max(0.55), v.max(0.85));
    Some((((r * 255.0) as u32) << 16) | (((g * 255.0) as u32) << 8) | (b * 255.0) as u32)
}

/// An app's icon, ready for the console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconInfo {
    pub id: String,
    /// 64x64 RGB565 little-endian.
    pub pixels: Vec<u8>,
    /// Accent taken from the icon.
    pub color: Option<u32>,
}

impl IconInfo {
    /// The icon of app `key` from a picture of any size (with its PNG for the window).
    pub fn from_image(key: &str, img: &RgbaImage) -> (IconInfo, Vec<u8>) {
        let info = IconInfo {
            id: icon_id(key),
            pixels: to_rgb565(img),
            color: accent_color(img),
        };
        (info, png(&pil::thumbnail(img, WEB_SIZE)))
    }

    /// The icon of app `key` from 64x64 RGB pixels.
    pub fn from_rgb(key: &str, rgb: &[u8], color: Option<u32>) -> Option<IconInfo> {
        Some(IconInfo {
            id: icon_id(key),
            pixels: rgb_to_rgb565(rgb)?,
            color,
        })
    }
}

/// Where the controller gets icons. Lookups run elsewhere; their results are put in here.
pub trait IconStore: Send {
    /// A lookup for this app has finished (found or not).
    fn known(&self, key: &str) -> bool;
    fn get(&self, key: &str) -> Option<&IconInfo>;
    /// The pixels stored under an icon id, for `NEEDICON`.
    fn pixels(&self, icon_id: &str) -> Option<&[u8]>;
    /// The result of a lookup: the icon, or None for "this app has no icon".
    fn insert(&mut self, key: &str, info: Option<IconInfo>);
}

/// Icons kept in memory.
#[derive(Debug, Default)]
pub struct MemoryIconStore {
    by_key: IndexMap<String, Option<IconInfo>>,
    by_id: IndexMap<String, IconInfo>,
}

impl MemoryIconStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl IconStore for MemoryIconStore {
    fn known(&self, key: &str) -> bool {
        self.by_key.contains_key(key)
    }

    fn get(&self, key: &str) -> Option<&IconInfo> {
        self.by_key.get(key).and_then(Option::as_ref)
    }

    fn pixels(&self, icon_id: &str) -> Option<&[u8]> {
        self.by_id.get(icon_id).map(|i| i.pixels.as_slice())
    }

    fn insert(&mut self, key: &str, info: Option<IconInfo>) {
        if let Some(info) = &info {
            self.by_id.insert(info.id.clone(), info.clone());
        }
        self.by_key.insert(key.to_string(), info);
    }
}

/// A picture drawn onto black and onto white (`size` x `size`, BGRX bytes, as Windows draws
/// icons) back to the picture itself, see-through parts and all: where it lets a background
/// show, the two differ by how much it lets through. None if nothing was drawn.
pub fn unblend(on_black: &[u8], on_white: &[u8], size: u32) -> Option<RgbaImage> {
    let n = (size * size) as usize;
    if on_black.len() != n * 4 || on_white.len() != n * 4 {
        return None;
    }
    let mut img = RgbaImage::new(size, size);
    let mut any = false;
    for ((px, b), w) in img
        .pixels_mut()
        .zip(on_black.as_chunks::<4>().0)
        .zip(on_white.as_chunks::<4>().0)
    {
        let through: u32 = (0..3).map(|c| w[c].saturating_sub(b[c]) as u32).sum();
        let alpha = 255 - (through as f32 / 3.0).round().min(255.0) as u8;
        if alpha == 0 {
            continue;
        }
        any = true;
        // on black, each colour is the picture's times its alpha
        let colour =
            |c: usize| ((b[c] as u32 * 255 + alpha as u32 / 2) / alpha as u32).min(255) as u8;
        *px = image::Rgba([colour(2), colour(1), colour(0), alpha]);
    }
    any.then_some(img)
}

/// A PNG of an RGBA picture.
pub fn png(img: &RgbaImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    match img.write_to(&mut out, image::ImageFormat::Png) {
        Ok(()) => out.into_inner(),
        Err(e) => {
            log::debug!("can't make a PNG: {e}");
            vec![]
        }
    }
}

// ---------------------------------------------------------------- for the window

fn web_icons() -> &'static Mutex<HashMap<String, Arc<Vec<u8>>>> {
    static WEB: OnceLock<Mutex<HashMap<String, Arc<Vec<u8>>>>> = OnceLock::new();
    WEB.get_or_init(Default::default)
}

/// The PNG the window shows for an app (`icon://<key>`), once its icon was found.
pub fn web_icon(key: &str) -> Option<Arc<Vec<u8>>> {
    web_icons().lock().ok()?.get(key).cloned()
}

fn set_web_icon(key: &str, png: Vec<u8>) {
    if let Ok(mut map) = web_icons().lock() {
        if png.is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), Arc::new(png));
        }
    }
}

// ---------------------------------------------------------------- finding icons

/// Finds the picture for an app from its icon source (exe path on Windows, icon name or binary
/// on Linux). Slow-ish: runs on the icon thread.
pub fn find_image(source: &str) -> Option<RgbaImage> {
    #[cfg(windows)]
    return windows::exe_icon(source);
    #[cfg(target_os = "linux")]
    return linux::system().image(source);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = source;
        None
    }
}

/// The icon lookup the app uses: finds the picture, makes the console's pixels and the
/// window's PNG. None means "this app has no icon" (remembered by the store).
pub fn lookup(req: &IconRequest) -> Option<IconInfo> {
    let source = req.source.as_deref().filter(|s| !s.is_empty())?;
    let img = find_image(source);
    let Some(img) = img else {
        log::debug!("no icon for {} ({source})", req.key);
        return None;
    };
    let (info, png) = IconInfo::from_image(&req.key, &img);
    set_web_icon(&req.key, png);
    log::debug!("icon for {} from {source}", req.key);
    Some(info)
}

#[cfg(test)]
/// The test pictures of `tests/fixtures/gen_icon_pixels.py`.
pub(crate) fn test_picture(w: u32, h: u32, seed: u32, alpha: &str) -> RgbaImage {
    let mut state = seed;
    let mut rand = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 24) as u8
    };
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (mut r, mut g, mut b, mut a) = (rand(), rand(), rand(), rand());
            match alpha {
                "opaque" => a = 255,
                "mask" | "smooth" => {
                    let inside = (w / 4..w - w / 4).contains(&x) && (h / 4..h - h / 4).contains(&y);
                    a = if inside { 255 } else { 0 };
                    if alpha == "smooth" {
                        (r, g, b) = (
                            (x * 255 / w) as u8,
                            (y * 255 / h) as u8,
                            (seed * 40 % 256) as u8,
                        );
                    }
                }
                _ => {}
            }
            img.put_pixel(x, y, image::Rgba([r, g, b, a]));
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    fn pixel(data: &[u8], x: usize, y: usize) -> u16 {
        let i = 2 * (y * SIZE + x);
        u16::from_le_bytes([data[i], data[i + 1]])
    }

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, image::Rgba(rgba))
    }

    // ------------------------------------------------ pc/tests/test_icons.py

    #[test]
    fn rgb565_colours_little_endian() {
        for (rgb, expected) in [
            ([255, 0, 0], 0xF800),
            ([0, 255, 0], 0x07E0),
            ([0, 0, 255], 0x001F),
            ([255, 255, 255], 0xFFFF),
            ([0, 0, 0], 0x0000),
        ] {
            let data = to_rgb565(&solid(64, 64, [rgb[0], rgb[1], rgb[2], 255]));
            assert_eq!(data.len(), 64 * 64 * 2);
            assert_eq!(pixel(&data, 10, 10), expected);
        }
        assert_eq!(
            &to_rgb565(&solid(64, 64, [255, 0, 0, 255]))[..2],
            b"\x00\xf8"
        );
        // and from raw 64x64 RGB, as the Windows exe icons come
        assert_eq!(rgb565(255, 0, 0), 0xF800);
        let px = rgb_to_rgb565(&[255, 0, 0].repeat(64 * 64)).unwrap();
        assert_eq!(&px[..2], &[0x00, 0xF8]);
        assert_eq!(rgb_to_rgb565(&[0; 10]), None);
    }

    #[test]
    fn transparent_parts_become_black_and_image_is_centred() {
        // wide image -> letterboxed
        let data = to_rgb565(&solid(128, 64, [255, 255, 255, 255]));
        assert_eq!(pixel(&data, 32, 32), 0xFFFF);
        assert_eq!(pixel(&data, 32, 2), 0x0000); // bar above the image
        let clear = to_rgb565(&solid(64, 64, [255, 0, 0, 0]));
        assert_eq!(pixel(&clear, 5, 5), 0);
    }

    #[test]
    fn a_picture_comes_back_from_drawings_on_black_and_white() {
        let pic = test_picture(16, 16, 7, "random");
        let onto = |level: f32| -> Vec<u8> {
            pic.pixels()
                .flat_map(|p| {
                    let a = p[3] as f32 / 255.0;
                    let c = |v: u8| (v as f32 * a + level * (1.0 - a)).round() as u8;
                    [c(p[2]), c(p[1]), c(p[0]), 0]
                })
                .collect()
        };
        let back = unblend(&onto(0.0), &onto(255.0), 16).unwrap();
        for (got, want) in back.pixels().zip(pic.pixels()) {
            let a = want[3];
            assert!(got[3].abs_diff(a) <= 1, "alpha {got:?} {want:?}");
            if a >= 64 {
                // colours of nearly see-through pixels can't come back exactly (and don't show)
                for c in 0..3 {
                    assert!(got[c].abs_diff(want[c]) <= 4, "{got:?} {want:?}");
                }
            } else if a == 0 {
                assert_eq!(got[3], 0);
            }
        }
        // nothing drawn: no icon
        assert!(unblend(&[0; 16 * 16 * 4], &[255; 16 * 16 * 4], 16).is_none());
        assert!(unblend(&[0; 4], &[255; 8], 1).is_none());
    }

    #[test]
    fn icon_id_stable_and_short() {
        assert_eq!(icon_id("spotify.exe"), icon_id("spotify.exe"));
        assert_ne!(icon_id("spotify.exe"), icon_id("discord.exe"));
        assert_eq!(icon_id("x").len(), 8);
        // hashlib.sha1(key.encode()).hexdigest()[:8] and fallback_color() from icons.py
        let cases = [
            ("spotify.exe", "d560db69", 0xFF8A3D),
            ("discord.exe", "90bab6f9", 0xFF8A3D),
            ("master", "4f26aeaf", 0xA0A8FF),
            ("system", "317f1e76", 0x3DE0D0),
            ("firefox", "acb943ac", 0xFFD23D),
            ("games", "dd272045", 0xFF5A7A),
            ("Música.exe", "a7ad7597", 0xA0A8FF),
            ("", "da39a3ee", 0x3DE0D0),
        ];
        for (key, id, color) in cases {
            assert_eq!(icon_id(key), id, "{key}");
            assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
            assert_eq!(fallback_color(key), color, "{key}");
        }
    }

    #[test]
    fn accent_colour() {
        let red = accent_color(&solid(32, 32, [200, 20, 20, 255])).unwrap();
        assert!((red >> 16) > 200 && (red & 0xFF) < 80, "{red:06X}");
        assert_eq!(accent_color(&solid(32, 32, [128, 128, 128, 255])), None);
    }

    #[test]
    fn store_serves_pixels_by_id() {
        let mut store = MemoryIconStore::new();
        let (info, png) = IconInfo::from_image("app", &solid(16, 16, [0, 128, 255, 255]));
        store.insert("app", Some(info.clone()));
        assert!(store.known("app") && store.get("app") == Some(&info));
        assert_eq!(store.pixels(&info.id), Some(info.pixels.as_slice()));
        store.insert("none", None);
        assert!(store.known("none") && store.get("none").is_none());
        assert_eq!(store.pixels("nope"), None);
        // the window's copy: a 16x16 PNG
        let back = image::load_from_memory(&png).unwrap();
        assert_eq!((back.width(), back.height()), (16, 16));
    }

    // ------------------------------------------------ against Pillow

    #[test]
    fn same_pixels_as_the_python_app() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/icon_pixels.json")).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut checked = 0;
        for case in fixture["cases"].as_array().unwrap() {
            let accent = case["accent"].as_u64().map(|c| c as u32);
            if let Some(rgb) = case.get("solid") {
                let c: Vec<u8> = rgb
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_u64().unwrap() as u8)
                    .collect();
                assert_eq!(
                    accent_color(&solid(32, 32, [c[0], c[1], c[2], 255])),
                    accent,
                    "{c:?}"
                );
                continue;
            }
            let n = |k: &str| case[k].as_u64().unwrap() as u32;
            let (w, h) = (n("width"), n("height"));
            let img = test_picture(w, h, n("seed"), case["alpha"].as_str().unwrap());
            let what = format!("{w}x{h} {}", case["alpha"]);
            let expected = b64.decode(case["rgb565"].as_str().unwrap()).unwrap();
            let got = to_rgb565(&img);
            // the biggest difference per colour channel, to say how far off a mismatch is
            let channels = |d: &[u8]| -> Vec<[i32; 3]> {
                d.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&p| {
                        let v = u16::from_le_bytes(p) as i32;
                        [v >> 11, (v >> 5) & 0x3F, v & 0x1F]
                    })
                    .collect()
            };
            let worst = channels(&got)
                .iter()
                .zip(channels(&expected))
                .flat_map(|(a, b)| (0..3).map(move |i| (a[i] - b[i]).abs()))
                .max()
                .unwrap();
            assert!(
                got == expected,
                "{what}: pixels differ (by up to {worst} steps of RGB565)"
            );
            assert_eq!(accent_color(&img), accent, "{what}: accent");
            let thumb = pil::thumbnail(&img, SIZE as u32);
            let size = case["thumb_size"].as_array().unwrap();
            assert_eq!(thumb.width() as u64, size[0].as_u64().unwrap(), "{what}");
            assert_eq!(thumb.height() as u64, size[1].as_u64().unwrap(), "{what}");
            let sha: String = Sha1::digest(thumb.as_raw())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(
                sha,
                case["thumb_sha1"].as_str().unwrap(),
                "{what}: thumbnail"
            );
            checked += 1;
        }
        assert_eq!(checked, 20);
    }

    #[test]
    fn xpm_pictures_read_like_pillow() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/icon_pixels.json")).unwrap();
        let expected = base64::engine::general_purpose::STANDARD
            .decode(fixture["xpm"]["rgba"].as_str().unwrap())
            .unwrap();
        let img = xpm::decode(include_bytes!("../tests/fixtures/test.xpm")).unwrap();
        assert_eq!(img.dimensions(), (6, 4));
        assert_eq!(img.as_raw(), &expected);
        assert!(xpm::decode(b"/* XPM */ \"1 1 1 1\", \"a c white\", \"a\"").is_none());
        assert!(xpm::decode(b"not an xpm").is_none());
    }

    #[test]
    fn lookup_makes_the_window_png_and_remembers_nothing_without_a_source() {
        assert_eq!(
            lookup(&IconRequest {
                key: "nothing".into(),
                source: None
            }),
            None
        );
        assert!(web_icon("nothing").is_none());
    }
}
