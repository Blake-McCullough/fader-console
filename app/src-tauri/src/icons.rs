//! App icons for the console: ids, RGB565 pixels, fallback colours and the store the controller
//! asks. Finding icons on Windows and Linux, scaling and accent colours come later; for now an
//! icon can be made from 64x64 RGB pixels.

use indexmap::IndexMap;
use sha1::{Digest, Sha1};

pub const SIZE: usize = 64;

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
        rgb.chunks_exact(3)
            .flat_map(|p| rgb565(p[0], p[1], p[2]).to_le_bytes())
            .collect(),
    )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_ids_match_the_python_app() {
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
            assert_eq!(fallback_color(key), color, "{key}");
        }
    }

    #[test]
    fn rgb565_little_endian() {
        assert_eq!(rgb565(255, 0, 0), 0xF800);
        assert_eq!(rgb565(0, 255, 0), 0x07E0);
        assert_eq!(rgb565(0, 0, 255), 0x001F);
        let px = rgb_to_rgb565(&[255, 0, 0].repeat(64 * 64)).unwrap();
        assert_eq!(&px[..2], &[0x00, 0xF8]);
        assert_eq!(px.len(), 64 * 64 * 2);
        assert_eq!(rgb_to_rgb565(&[0; 10]), None);
    }

    #[test]
    fn store_serves_pixels_by_id() {
        let mut store = MemoryIconStore::new();
        store.insert("none.exe", None);
        assert!(store.known("none.exe") && store.get("none.exe").is_none());
        let info = IconInfo::from_rgb("a.exe", &[1, 2, 3].repeat(64 * 64), None).unwrap();
        store.insert("a.exe", Some(info.clone()));
        assert_eq!(store.get("a.exe"), Some(&info));
        assert_eq!(store.pixels(&info.id), Some(info.pixels.as_slice()));
        assert_eq!(store.pixels("nope"), None);
    }
}
