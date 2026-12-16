//! Small helpers that copy how the Python app reads text and numbers, so the Rust app treats
//! odd input (hand-edited settings, unusual console lines) the same way.

use serde_json::Value;

/// Python's `str.isspace()` for one character: Unicode whitespace plus the four ASCII
/// separators U+001C..U+001F, which Python counts as whitespace and Rust doesn't.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python's `text.split()`: the words between runs of whitespace.
pub fn split(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|w| !w.is_empty())
}

/// Python's `" ".join(text.split())`.
pub fn collapse(text: &str) -> String {
    split(text).collect::<Vec<_>>().join(" ")
}

/// The digits of a Python integer literal as `int(text, radix)` reads it: surrounding
/// whitespace, an optional sign, for base 16 an optional `0x`, and single `_` between digits.
/// Returns the sign and the digit values, or None if Python would raise `ValueError`.
fn int_digits(text: &str, radix: u32) -> Option<(bool, Vec<u32>)> {
    let t = text.trim_matches(is_space);
    let (negative, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let t = if radix == 16 {
        t.strip_prefix("0x")
            .or_else(|| t.strip_prefix("0X"))
            .map(|rest| rest.strip_prefix('_').unwrap_or(rest))
            .unwrap_or(t)
    } else {
        t
    };
    let mut digits = Vec::new();
    let mut last_underscore = true; // no leading underscore
    for c in t.chars() {
        if c == '_' {
            if last_underscore {
                return None;
            }
            last_underscore = true;
            continue;
        }
        digits.push(c.to_digit(radix)?);
        last_underscore = false;
    }
    if digits.is_empty() || last_underscore {
        return None;
    }
    Some((negative, digits))
}

/// Python's `int(text)`, saturating at the ends of `i64` (Python's ints have no limit, and every
/// caller clamps the value to a small range anyway).
pub fn int(text: &str) -> Option<i64> {
    let (negative, digits) = int_digits(text, 10)?;
    let mut value: i64 = 0;
    for d in digits {
        value = value.saturating_mul(10).saturating_add(d as i64);
    }
    Some(if negative {
        value.saturating_neg()
    } else {
        value
    })
}

/// Python's `int(text, 16) & 0xFFFFFF`: the low 24 bits, right even for long or negative numbers.
pub fn hex24(text: &str) -> Option<u32> {
    let (negative, digits) = int_digits(text, 16)?;
    let mut value: u64 = 0;
    for d in digits {
        value = value.wrapping_mul(16).wrapping_add(d as u64);
    }
    if negative {
        value = value.wrapping_neg();
    }
    Some((value & 0xFF_FFFF) as u32)
}

/// Python's truth value of a JSON value (`if value:`).
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python's `str(value)` of a value read from JSON.
pub fn str_of(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// What a Python `for x in value` loop sees: list items, a string's characters, a dict's keys.
pub fn iter(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::String(s) => s.chars().map(|c| Value::String(c.into())).collect(),
        Value::Object(o) => o.keys().map(|k| Value::String(k.clone())).collect(),
        _ => Vec::new(),
    }
}

/// `value or []` for a JSON value, iterated: nothing for a falsy value.
pub fn iter_or_empty(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(v) if truthy(v) => iter(v),
        _ => Vec::new(),
    }
}

/// Python's `round(x)` for a float: halves go to the even neighbour.
pub fn round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Python's `str.title()`: each run of letters starts upper case, the rest lower case.
pub fn title(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_word = false;
    for c in text.chars() {
        if c.is_alphabetic() {
            if in_word {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            in_word = true;
        } else {
            out.push(c);
            in_word = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_like_python() {
        assert_eq!(title("valorant"), "Valorant");
        assert_eq!(title("my-game2go"), "My-Game2Go");
        assert_eq!(title("OBS64"), "Obs64");
        assert_eq!(title(""), "");
    }

    #[test]
    fn whitespace_like_python() {
        assert_eq!(collapse("  a\tb\u{1c}c\u{a0}d\u{2003}e \n"), "a b c d e");
        assert_eq!(collapse(""), "");
    }

    #[test]
    fn ints_like_python() {
        assert_eq!(int(" 42 "), Some(42));
        assert_eq!(int("+3"), Some(3));
        assert_eq!(int("-7"), Some(-7));
        assert_eq!(int("1_000"), Some(1000));
        assert_eq!(int("1__0"), None);
        assert_eq!(int("_1"), None);
        assert_eq!(int("1_"), None);
        assert_eq!(int("3.0"), None);
        assert_eq!(int(""), None);
        assert_eq!(int("99999999999999999999999"), Some(i64::MAX));
        assert_eq!(hex24("3DA5FF"), Some(0x3DA5FF));
        assert_eq!(hex24("0xff0000"), Some(0xFF0000));
        assert_eq!(hex24("-1"), Some(0xFFFFFF));
        assert_eq!(hex24("123456789"), Some(0x456789));
        assert_eq!(hex24("red"), None);
    }

    #[test]
    fn rounding_like_python() {
        assert_eq!(round(0.5), 0);
        assert_eq!(round(1.5), 2);
        assert_eq!(round(2.5), 2);
        assert_eq!(round(56.4), 56);
    }
}
