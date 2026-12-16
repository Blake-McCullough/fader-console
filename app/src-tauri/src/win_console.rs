//! Lets the windowed Windows build print to the terminal it was started from.

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Console::{
    AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
};

/// Attaches to the parent's console when there's no output handle yet. Output that is already
/// going somewhere (a pipe or a file, e.g. `$(FaderConsole.exe --version)` in CI) is left alone.
/// Does nothing when the parent has no console, as when started from Explorer or at log-in.
pub fn attach_parent_console() {
    // SAFETY: plain Win32 calls with no pointers passed in; failure just leaves things as they are.
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        if out.is_null() || out == INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
