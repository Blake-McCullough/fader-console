//! The app's version, baked in at build time by `build.rs` from the repository's `VERSION` file.

/// `x.y.z` for a release build, `x.y.z-dev+<sha>` (or `x.y.z-dev`) for any other build.
pub const VERSION: &str = env!("FC_VERSION");

/// The compiler that built this binary, e.g. `1.97.0`.
pub const RUSTC: &str = env!("FC_RUSTC");

/// The target triple this binary was built for, e.g. `x86_64-pc-windows-msvc`.
pub const TARGET: &str = env!("FC_TARGET");

/// A release build has a plain `x.y.z` version; only those may update themselves.
pub fn is_release(version: &str) -> bool {
    !version.contains(['-', '+'])
}

/// True when this binary is a release build.
pub fn this_is_release() -> bool {
    is_release(VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comes_from_the_version_file() {
        let file = include_str!("../../../VERSION").trim();
        assert!(
            VERSION == file || VERSION.starts_with(&format!("{file}-dev")),
            "{VERSION} doesn't match VERSION {file}"
        );
    }

    #[test]
    fn version_looks_like_a_release_or_a_dev_build() {
        let (core, rest) = match VERSION.split_once('-') {
            Some((core, rest)) => (core, Some(rest)),
            None => (VERSION, None),
        };
        let numbers: Vec<&str> = core.split('.').collect();
        assert_eq!(numbers.len(), 3, "{VERSION}");
        assert!(
            numbers.iter().all(|n| n.parse::<u32>().is_ok()),
            "{VERSION}"
        );
        if let Some(rest) = rest {
            assert!(rest == "dev" || rest.starts_with("dev+"), "{VERSION}");
            if let Some(sha) = rest.strip_prefix("dev+") {
                assert_eq!(sha.len(), 7, "{VERSION}");
                assert!(sha.chars().all(|c| c.is_ascii_hexdigit()), "{VERSION}");
            }
        }
    }

    #[test]
    fn release_and_dev_builds() {
        assert!(is_release("0.3.0"));
        assert!(is_release("10.20.30"));
        assert!(!is_release("0.3.0-dev+919531d"));
        assert!(!is_release("0.3.0-dev"));
    }
}
