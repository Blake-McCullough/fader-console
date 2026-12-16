//! A pretend music player on the D-Bus session bus (Linux MPRIS), for trying song covers
//! without a real player:
//!
//! ```text
//! cargo run --example fake_mpris                       # "spotify", playing, a green cover
//! cargo run --example fake_mpris -- discord cover.png  # another app, another picture
//! ```
//!
//! The player's name is also its `DesktopEntry`, so it matches the app with that key (the fake
//! audio's are spotify, discord and firefox). Type a line to change it:
//! `art <file or http(s) address>`, `noart`, `play`, `pause`, `stop`.

#[cfg(target_os = "linux")]
fn main() {
    use std::io::BufRead;

    use fader_console::covers::fake_player::{FakePlayer, PlayerState};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let name = args.first().cloned().unwrap_or_else(|| "spotify".into());
    let address = |text: &str| {
        if text.contains("://") {
            text.to_string()
        } else {
            let path = std::fs::canonicalize(text).unwrap_or_else(|_| text.into());
            format!("file://{}", path.display())
        }
    };
    let art = match args.get(1) {
        Some(a) => address(a),
        None => {
            let path = std::env::temp_dir().join(format!("fake-mpris-{name}.png"));
            image::RgbaImage::from_fn(300, 300, |x, y| {
                image::Rgba([30, (100 + x / 3) as u8, (60 + y / 3) as u8, 255])
            })
            .save(&path)
            .expect("can't write the test picture");
            format!("file://{}", path.display())
        }
    };
    let player = FakePlayer::start(
        &name,
        PlayerState {
            desktop_entry: Some(name.clone()),
            status: "Playing".into(),
            art_url: Some(art.clone()),
            title: "A song".into(),
        },
    )
    .expect("can't join the session bus");
    println!("org.mpris.MediaPlayer2.{name} playing, cover {art}");
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let line = line.trim();
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        match cmd {
            "art" if !rest.is_empty() => {
                let url = address(rest.trim());
                player.set(|s| s.art_url = Some(url.clone()));
                println!("cover {url}");
            }
            "noart" => player.set(|s| s.art_url = None),
            "play" => player.set(|s| s.status = "Playing".into()),
            "pause" => player.set(|s| s.status = "Paused".into()),
            "stop" => player.set(|s| s.status = "Stopped".into()),
            "" => {}
            other => println!("? {other} (art <file>, noart, play, pause, stop)"),
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("the fake MPRIS player needs Linux");
}
