//! A pretend console on a pseudo-terminal (Linux), for running the app without the hardware:
//!
//! ```text
//! cargo run --example fake_console            # prints the port, e.g. /dev/pts/7
//! cargo run -- --no-tray --usb /dev/pts/7 -v  # in another terminal
//! ```
//!
//! Prints every line the app sends; type a line (e.g. `FADER 1 40`, `ENC 2`, `BTN 1 1`) to send
//! it to the app as the console.

#[cfg(target_os = "linux")]
fn main() {
    use std::io::BufRead;
    use std::time::Duration;

    use fader_console::transport::pty::PtyConsole;

    let console = std::sync::Arc::new(PtyConsole::start("0.3.0").expect("can't open a pty"));
    println!("fake console on {}", console.path);
    println!("run: fader-console --no-tray --usb {} -v", console.path);
    let typed = console.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if !line.trim().is_empty() {
                let _ = typed.send(line.trim());
            }
        }
    });
    loop {
        if let Some(line) = console.recv_timeout(Duration::from_secs(3600)) {
            let shown: String = line.chars().take(160).collect();
            println!("< {shown}");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("the fake console needs Linux (it uses a pseudo-terminal)");
}
