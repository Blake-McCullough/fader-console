//! The text protocol shared with the console firmware (see `docs/protocol.md`): builds the lines
//! the app sends and reads the lines the console sends.

use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine as _;
use unicode_normalization::UnicodeNormalization;

use crate::py;

pub const APP_NAME: &str = "FaderConsoleApp";
pub const NUM_FADERS: usize = 4;

// Bluetooth LE: Nordic UART service
pub const NUS_SERVICE: &str = "6e400001-b5a3-f393-e0a9-e50e24dcca9e";
/// The app writes here.
pub const NUS_RX: &str = "6e400002-b5a3-f393-e0a9-e50e24dcca9e";
/// The console notifies here.
pub const NUS_TX: &str = "6e400003-b5a3-f393-e0a9-e50e24dcca9e";
pub const BLE_NAME: &str = "Fader Console";

/// Base64 as Python reads it with `b64decode(..., validate=True)`: the standard alphabet with
/// its padding, and unused bits at the end allowed to be anything.
const B64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireCanonical),
);

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

/// One line of plain ASCII (the console's fonts have no accents or symbols): Unicode NFKD with
/// everything non-ASCII dropped, `|` turned into `/`, whitespace runs made one space, 40 chars.
pub fn clean(text: &str) -> String {
    let ascii: String = text
        .nfkd()
        .filter(char::is_ascii)
        .map(|c| if c == '|' { '/' } else { c })
        .collect();
    let mut out = py::collapse(&ascii);
    out.truncate(40); // ASCII only, so bytes are characters
    out
}

pub fn hello(version: &str) -> String {
    format!("HELLO {APP_NAME} {version}")
}

pub fn ping() -> String {
    "PING".into()
}

pub fn page(title: &str, subtitle: &str) -> String {
    format!("PAGE {}|{}", clean(title), clean(subtitle))
}

/// `volume` None: the fader is set up but has nothing to control right now (it stays where it is).
pub fn channel(
    n: usize,
    icon_id: Option<&str>,
    volume: Option<i64>,
    muted: bool,
    name: &str,
) -> String {
    let vol = volume.map_or_else(|| "-".to_string(), |v| v.to_string());
    let icon = icon_id.filter(|i| !i.is_empty()).unwrap_or("-");
    let mut name = clean(name);
    if name.is_empty() {
        name = "?".into();
    }
    format!("CH {n} {icon} {vol} {} {name}", u8::from(muted))
}

pub fn note(n: usize, text: &str) -> String {
    let mut text = clean(text);
    text.truncate(13);
    format!("NOTE {n} {text}")
        .trim_end_matches(py::is_space)
        .to_string()
}

pub fn clear(n: usize) -> String {
    format!("CLR {n}")
}

pub fn volume(n: usize, value: i64) -> String {
    format!("VOL {n} {value}")
}

pub fn mute(n: usize, muted: bool) -> String {
    format!("MUTE {n} {}", u8::from(muted))
}

pub fn color(n: usize, rgb: u32) -> String {
    format!("COLOR {n} {:06X}", rgb & 0xFF_FFFF)
}

/// The pixels of an icon or picture don't fill `size` x `size`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrongSize;

impl std::fmt::Display for WrongSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("icon must be size*size RGB565 pixels")
    }
}

impl std::error::Error for WrongSize {}

/// A 64x64 icon (RGB565 little-endian) for the console to keep under `icon_id`.
pub fn icon(icon_id: &str, rgb565: &[u8]) -> Result<String, WrongSize> {
    icon_sized(icon_id, rgb565, 64)
}

pub fn icon_sized(icon_id: &str, rgb565: &[u8], size: usize) -> Result<String, WrongSize> {
    if rgb565.len() != size * size * 2 {
        return Err(WrongSize);
    }
    Ok(format!("ICON {icon_id} {size} {size} {}", b64(rgb565)))
}

/// The master volume for the main screen's dial; None stops the dial.
pub fn master(volume: Option<i64>, muted: bool) -> String {
    match volume {
        None => "MASTER -".into(),
        Some(v) => format!("MASTER {} {}", v.clamp(0, 100), u8::from(muted)),
    }
}

/// A picture for fader n instead of its icon (e.g. the song's cover); None or nothing clears it.
pub fn art(n: usize, rgb565: Option<&[u8]>) -> String {
    match rgb565 {
        Some(px) if !px.is_empty() => format!("ART {n} 64 64 {}", b64(px)),
        _ => format!("ART {n}"),
    }
}

/// What the PC is playing, for the console's main screen; None: nothing.
pub fn now(playing: Option<(&str, &str)>) -> String {
    match playing {
        Some((title, artist)) => {
            let (title, artist) = (clean(title), clean(artist));
            if title.is_empty() && artist.is_empty() {
                "NOW".into()
            } else {
                format!("NOW {title}|{artist}")
            }
        }
        None => "NOW".into(),
    }
}

/// The cover of what's playing (size x size RGB565) for the main screen; None clears it.
pub fn now_art(size: usize, rgb565: Option<&[u8]>) -> String {
    match rgb565 {
        Some(px) if !px.is_empty() && px.len() == size * size * 2 => {
            format!("NOWART {size} {size} {}", b64(px))
        }
        _ => "NOWART".into(),
    }
}

/// Ask the console to check for new firmware now (and install it).
pub fn update() -> String {
    "UPDATE".into()
}

// ---------------------------------------------------------------- firmware from the PC

/// The most firmware one `FWDATA` line carries (one flash sector).
pub const FW_CHUNK: usize = 4096;

/// CRC-32 as zip computes it (the console checks each piece with the same).
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
    }
    !c
}

/// Start a firmware update of `size` bytes (the console answers `FW READY`).
pub fn fw_begin(size: usize, version: &str) -> String {
    let version = clean(version).replace(' ', "");
    format!("FWBEGIN {size} {version}").trim_end().to_string()
}

/// One piece of the firmware at `offset` (the console answers `FW ACK <bytes so far>`, or
/// `FW NAK <bytes so far>` to have it again).
pub fn fw_data(offset: usize, piece: &[u8]) -> String {
    format!(
        "FWDATA {offset} {} {:08x} {}",
        piece.len(),
        crc32(piece),
        b64(piece)
    )
}

/// All sent: install it and restart (`FW DONE`, then `RESTART`).
pub fn fw_end() -> String {
    "FWEND".into()
}

pub fn fw_abort() -> String {
    "FWABORT".into()
}

pub fn get_settings() -> String {
    "GETSET".into()
}

/// A console setting's value as it goes on the wire.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    Int(i64),
    Text(String),
}

impl SettingValue {
    /// Python's `str(value)`, with booleans as `1` / `0` the way `set_setting` sends them.
    pub fn as_text(&self) -> String {
        match self {
            SettingValue::Bool(b) => u8::from(*b).to_string(),
            SettingValue::Int(i) => i.to_string(),
            SettingValue::Text(s) => s.clone(),
        }
    }

    /// A value from the window (JSON): true/false, a number or text.
    pub fn from_json(v: &serde_json::Value) -> SettingValue {
        match v {
            serde_json::Value::Bool(b) => SettingValue::Bool(*b),
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(i) => SettingValue::Int(i),
                None => SettingValue::Text(n.to_string()),
            },
            serde_json::Value::String(s) => SettingValue::Text(s.clone()),
            serde_json::Value::Null => SettingValue::Text(String::new()),
            other => SettingValue::Text(other.to_string()),
        }
    }
}

impl From<bool> for SettingValue {
    fn from(b: bool) -> Self {
        SettingValue::Bool(b)
    }
}

impl From<i64> for SettingValue {
    fn from(i: i64) -> Self {
        SettingValue::Int(i)
    }
}

impl From<&str> for SettingValue {
    fn from(s: &str) -> Self {
        SettingValue::Text(s.into())
    }
}

impl From<String> for SettingValue {
    fn from(s: String) -> Self {
        SettingValue::Text(s)
    }
}

/// One console setting (docs/protocol.md lists the keys). Booleans go as 0/1.
pub fn set_setting(key: &str, value: &SettingValue) -> String {
    let raw = value.as_text();
    // a Wi-Fi name or password keeps its spaces (but stays on one line)
    let text = if matches!(key, "wifiSsid" | "wifiPass") {
        raw.chars().filter(|c| !c.is_control()).collect()
    } else {
        py::collapse(&raw)
    };
    format!("SET {key} {text}")
        .trim_end_matches(py::is_space)
        .to_string()
}

pub fn get_areas() -> String {
    "GETAREAS".into()
}

pub fn preview(on: bool) -> String {
    format!("PREVIEW {}", u8::from(on))
}

/// `SCR` pixels -> raw RGB565 (little-endian), width*height*2 bytes. None if it doesn't add up.
///
/// The console run-length codes them: a byte h, then if h < 128, h+1 pixels as they are;
/// if h >= 128, one pixel repeated (h & 127) + 2 times.
pub fn decode_screen(width: i64, height: i64, data: &str) -> Option<Vec<u8>> {
    let raw = B64.decode(data.as_bytes()).ok()?;
    let mut out = Vec::new();
    let (mut i, n) = (0usize, raw.len());
    while i < n {
        let h = raw[i];
        i += 1;
        if h < 128 {
            let k = (h as usize + 1) * 2;
            out.extend_from_slice(&raw[i..(i + k).min(n)]);
            i += k;
        } else {
            let px = &raw[i..(i + 2).min(n)];
            for _ in 0..(h & 127) as usize + 2 {
                out.extend_from_slice(px);
            }
            i += 2;
        }
    }
    let want = (width as i128) * (height as i128) * 2;
    (out.len() as i128 == want).then_some(out)
}

/// One line from the console, split into its kind (upper case) and arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub kind: String,
    pub args: Vec<String>,
}

impl Message {
    /// Argument i as a whole number, or `default` if it's missing or not a number.
    pub fn int_arg(&self, i: usize, default: i64) -> i64 {
        self.args.get(i).and_then(|a| py::int(a)).unwrap_or(default)
    }
}

pub fn parse(line: &str) -> Option<Message> {
    let mut parts = py::split(line);
    let kind = parts.next()?.to_uppercase();
    Some(Message {
        kind,
        args: parts.map(str::to_string).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels() -> Vec<u8> {
        (0..32).flat_map(|_| 0..=255u8).collect()
    }

    #[test]
    fn whats_playing_lines() {
        assert_eq!(
            now(Some(("Song | Live", "Café Band"))),
            "NOW Song / Live|Cafe Band"
        );
        assert_eq!(now(Some(("Song", ""))), "NOW Song|");
        assert_eq!(now(Some((" ", ""))), "NOW");
        assert_eq!(now(None), "NOW");
        let px = vec![7u8; 16 * 16 * 2];
        assert_eq!(now_art(16, Some(&px)), format!("NOWART 16 16 {}", b64(&px)));
        assert_eq!(now_art(32, Some(&px)), "NOWART"); // the wrong size: nothing
        assert_eq!(now_art(16, None), "NOWART");
        assert_eq!(update(), "UPDATE");
    }

    #[test]
    fn firmware_lines() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926); // the standard check value
        assert_eq!(crc32(b""), 0);
        assert_eq!(fw_begin(1_234_567, "0.4.7"), "FWBEGIN 1234567 0.4.7");
        assert_eq!(fw_begin(10, ""), "FWBEGIN 10");
        assert_eq!(
            fw_data(4096, b"abc"),
            format!("FWDATA 4096 3 352441c2 {}", b64(b"abc"))
        );
        assert_eq!(fw_end(), "FWEND");
    }

    #[test]
    fn wifi_names_and_passwords_keep_their_spaces() {
        let text = |t: &str| SettingValue::Text(t.into());
        assert_eq!(
            set_setting("wifiSsid", &text("My  Home\nNet")),
            "SET wifiSsid My  HomeNet"
        );
        assert_eq!(set_setting("wifiPass", &text("a  b")), "SET wifiPass a  b");
        assert_eq!(set_setting("haUrl", &text("a  b")), "SET haUrl a b");
    }

    #[test]
    fn test_channel_line() {
        assert_eq!(
            channel(2, Some("a1b2c3d4"), Some(57), false, "Spotify"),
            "CH 2 a1b2c3d4 57 0 Spotify"
        );
        assert_eq!(
            channel(1, None, Some(100), true, "Master"),
            "CH 1 - 100 1 Master"
        );
    }

    #[test]
    fn test_names_are_one_clean_line() {
        let line = channel(3, None, Some(10), false, "  Two\nlines  |  pipe ");
        assert_eq!(line, "CH 3 - 10 0 Two lines / pipe");
        assert!(channel(3, None, Some(10), false, "").ends_with(" ?"));
        assert!(channel(1, None, Some(0), false, &"x".repeat(100)).len() < 60);
        assert_eq!(
            channel(1, None, Some(0), false, "Músic · Ünit"),
            "CH 1 - 0 0 Music Unit"
        );
        // the same as Python's unicodedata + str.split() for odd characters
        assert_eq!(
            channel(
                1,
                None,
                Some(0),
                false,
                "Ⅻ ﬁ café\u{1c}x\u{a0}y\u{2003}z\u{0}w"
            ),
            "CH 1 - 0 0 XII fi cafe x y z\u{0}w"
        );
    }

    #[test]
    fn test_page_and_simple_messages() {
        assert_eq!(page("Volume", "1-4 of 7"), "PAGE Volume|1-4 of 7");
        assert_eq!(clear(4), "CLR 4");
        assert_eq!(volume(1, 33), "VOL 1 33");
        assert_eq!(mute(2, true), "MUTE 2 1");
        assert_eq!(color(1, 0x3DA5FF), "COLOR 1 3DA5FF");
    }

    #[test]
    fn test_icon_line_round_trip() {
        let px = pixels();
        let line = icon("abc123", &px).unwrap();
        let parts: Vec<&str> = line.split(' ').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(&parts[..4], &["ICON", "abc123", "64", "64"]);
        assert_eq!(B64.decode(parts[4]).unwrap(), px);
        assert!(line.len() < 16384); // fits the console's line buffer
    }

    #[test]
    fn test_icon_size_checked() {
        assert_eq!(icon("x", &[0u8; 10]), Err(WrongSize));
    }

    #[test]
    fn test_parse() {
        let m = parse("FADER 3 42\r\n").unwrap();
        assert!(m.kind == "FADER" && m.int_arg(0, 0) == 3 && m.int_arg(1, 0) == 42);
        assert_eq!(m.int_arg(5, -1), -1);
        assert_eq!(parse("   "), None);
        assert_eq!(parse("enc -2").unwrap().kind, "ENC");
    }

    #[test]
    fn test_idle_channel_and_note() {
        assert_eq!(
            channel(1, Some("abc"), None, false, "Games"),
            "CH 1 abc - 0 Games"
        );
        assert_eq!(note(2, "none running"), "NOTE 2 none running");
        assert_eq!(note(3, ""), "NOTE 3");
        assert_eq!(note(1, &"x".repeat(40)).len(), "NOTE 1 ".len() + 13);
        assert_eq!(note(1, "abcdefghijkl x"), "NOTE 1 abcdefghijkl");
    }

    /// The console's run-length coding (PcSettings.cpp), for the tests.
    pub(crate) fn rle(pixels: &[u16]) -> Vec<u8> {
        let (mut out, mut i, n) = (Vec::new(), 0usize, pixels.len());
        while i < n {
            let mut run = 1;
            while i + run < n && run < 129 && pixels[i + run] == pixels[i] {
                run += 1;
            }
            if run >= 3 {
                out.push(0x80 | (run - 2) as u8);
                out.extend_from_slice(&pixels[i].to_le_bytes());
                i += run;
                continue;
            }
            let (start, mut lit) = (i, 0usize);
            while i < n && lit < 128 {
                if i + 2 < n && pixels[i] == pixels[i + 1] && pixels[i + 1] == pixels[i + 2] {
                    break;
                }
                i += 1;
                lit += 1;
            }
            out.push((lit - 1) as u8);
            for p in &pixels[start..start + lit] {
                out.extend_from_slice(&p.to_le_bytes());
            }
        }
        out
    }

    #[test]
    fn test_settings_messages() {
        assert_eq!(get_settings(), "GETSET");
        assert_eq!(set_setting("backlight", &200.into()), "SET backlight 200");
        assert_eq!(set_setting("mainFlip", &true.into()), "SET mainFlip 1");
        assert_eq!(set_setting("haUrl", &"".into()), "SET haUrl");
        assert_eq!(
            set_setting("hiddenAreas", &"a,b\nc".into()),
            "SET hiddenAreas a,b c"
        );
        assert_eq!(get_areas(), "GETAREAS");
        assert!(preview(true) == "PREVIEW 1" && preview(false) == "PREVIEW 0");
    }

    #[test]
    fn test_screen_decode_round_trip() {
        // a small fixed pseudo-random sequence in place of Python's random.seed(3)
        let mut seed: u32 = 3;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) & 0xFFFF
        };
        let (w, h) = (80i64, 160i64);
        let mut px: Vec<u16> = vec![0; 300];
        px.extend((0..500).map(|_| next() as u16));
        px.extend(std::iter::repeat_n(0xF800u16, 1000));
        while px.len() < (w * h) as usize {
            px.push(1 + (next() & 1) as u16);
        }
        let data = base64::engine::general_purpose::STANDARD.encode(rle(&px));
        let raw = decode_screen(w, h, &data).unwrap();
        let want: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
        assert_eq!(raw, want);
        assert_eq!(decode_screen(w, h + 1, &data), None); // wrong size
        assert_eq!(decode_screen(w, h, "not base64!"), None);
    }

    #[test]
    fn test_master_and_art_messages() {
        assert_eq!(master(Some(56), false), "MASTER 56 0");
        assert_eq!(master(Some(140), true), "MASTER 100 1");
        assert_eq!(master(None, false), "MASTER -");
        assert_eq!(art(2, None), "ART 2");
        let px = pixels(); // 64x64x2 bytes
        let line = art(3, Some(&px));
        assert!(line.starts_with("ART 3 64 64 "));
        assert_eq!(
            B64.decode(line.split(' ').next_back().unwrap()).unwrap(),
            px
        );
    }
}
