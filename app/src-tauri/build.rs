//! Bakes the app's version into the binary and runs Tauri's build step.
//!
//! The version comes from the repository's `VERSION` file. CI decides what kind of build it is
//! and passes the full version in `FADER_CONSOLE_VERSION`: `x.y.z` for a release,
//! `x.y.z-dev+<7-char sha>` for everything else. Without it (a local build) the version is
//! `x.y.z-dev+<sha of HEAD>`, or `x.y.z-dev` outside a git checkout.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo = manifest_dir.join("..").join("..");
    let version_file = repo.join("VERSION");
    println!("cargo:rerun-if-changed={}", version_file.display());
    println!("cargo:rerun-if-env-changed=FADER_CONSOLE_VERSION");

    let version = match env::var("FADER_CONSOLE_VERSION") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => {
            let base = std::fs::read_to_string(&version_file)
                .unwrap_or_else(|e| panic!("can't read {}: {e}", version_file.display()));
            let base = base.trim();
            match git_sha(&repo) {
                Some(sha) => format!("{base}-dev+{sha}"),
                None => format!("{base}-dev"),
            }
        }
    };
    assert!(
        starts_with_three_numbers(&version),
        "the version must start with x.y.z, not '{version}'"
    );
    println!("cargo:rustc-env=FC_VERSION={version}");
    println!("cargo:rustc-env=FC_RUSTC={}", rustc_version());
    println!(
        "cargo:rustc-env=FC_TARGET={}",
        env::var("TARGET").unwrap_or_default()
    );

    tauri_build::build();
}

fn starts_with_three_numbers(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The 7-character sha of HEAD, and tells cargo to build again when HEAD moves.
fn git_sha(repo: &Path) -> Option<String> {
    let run = |args: &[&str]| -> Option<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8(out.stdout).ok()?.trim().to_string())
    };
    let sha = run(&["rev-parse", "--short=7", "HEAD"])?;
    if let Some(git_dir) = run(&["rev-parse", "--absolute-git-dir"]) {
        let git_dir = PathBuf::from(git_dir);
        let mut watch = vec![git_dir.join("HEAD"), git_dir.join("packed-refs")];
        if let Some(branch) = run(&["symbolic-ref", "-q", "HEAD"]) {
            watch.push(git_dir.join(branch));
        }
        // only files that exist: cargo reruns every time for a missing one
        for path in watch.iter().filter(|p| p.is_file()) {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    Some(sha.chars().take(7).collect())
}

fn rustc_version() -> String {
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    Command::new(rustc)
        .arg("-V")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.split_whitespace().nth(1).map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}
