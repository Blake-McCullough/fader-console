// The Windows release build is a windowed program (no terminal window pops up with it), like
// the Python app's FaderConsole.exe; debug builds keep the console for their output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    fader_console::main()
}
