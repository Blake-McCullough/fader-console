//! X11 pixmaps (`.xpm`, still found in `/usr/share/pixmaps`), read the way Pillow reads them:
//! colours given as `c #RRGGBB` or `c None` (see-through); any other colour, or a pixel with
//! an unknown key, and the file can't be read.

use image::RgbaImage;

/// The quoted strings of an XPM file, in order.
fn strings(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        out.push(&after[..end]);
        rest = &after[end + 1..];
    }
    out
}

pub fn decode(data: &[u8]) -> Option<RgbaImage> {
    if !data.starts_with(b"/* XPM */") {
        return None;
    }
    let text = std::str::from_utf8(data).ok()?;
    // skip the C comments so quotes in them don't count
    let mut plain = String::with_capacity(text.len());
    let mut rest = &text[9..];
    while let Some(start) = rest.find("/*") {
        plain.push_str(&rest[..start]);
        match rest[start..].find("*/") {
            Some(end) => rest = &rest[start + end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    plain.push_str(rest);
    let strings = strings(&plain);
    let header: Vec<usize> = strings
        .first()?
        .split_whitespace()
        .take(4)
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    let [w, h, colours, cpp] = header[..] else {
        return None;
    };
    if w == 0 || h == 0 || cpp == 0 || w * h > 4096 * 4096 {
        return None;
    }
    let mut palette = std::collections::HashMap::new();
    for line in strings.get(1..1 + colours)? {
        let key = line.get(..cpp)?;
        let words: Vec<&str> = line.get(cpp..)?.split_whitespace().collect();
        let mut colour = None;
        for pair in words.chunks(2) {
            if pair[0] == "c" {
                let value = *pair.get(1)?;
                colour = Some(if value == "None" {
                    [0, 0, 0, 0]
                } else {
                    let v = u64::from_str_radix(value.strip_prefix('#')?, 16).ok()?;
                    [(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]
                });
                break;
            }
        }
        palette.insert(key.as_bytes(), colour?);
    }
    let mut img = RgbaImage::new(w as u32, h as u32);
    let rows = strings.get(1 + colours..1 + colours + h)?;
    for (y, row) in rows.iter().enumerate() {
        let row = row.as_bytes();
        for x in 0..w {
            let key = row.get(x * cpp..(x + 1) * cpp)?;
            img.put_pixel(x as u32, y as u32, image::Rgba(*palette.get(key)?));
        }
    }
    Some(img)
}
