//! Windows: the game is a window program, so it must not open a console window of its own.
//!
//! `main.rs` marks the program as a Windows-subsystem program (no console is created when it is started from Explorer). That
//! also means a program started from a terminal would lose its output, so [`init`] puts it back where it is wanted:
//!
//! * started from a terminal (cmd, PowerShell): attach to that terminal, so `orbz --help`, errors and `--headless` output
//!   appear there as before;
//! * started from Explorer or a shortcut: write the output to `console.log` next to `orbz.exe` (as the original game does), so
//!   there is something to attach to a bug report;
//! * started with its output already redirected (a pipe or a file): leave that alone.

use std::os::windows::io::IntoRawHandle;

#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(process_id: u32) -> i32;
    fn GetStdHandle(which: u32) -> isize;
    fn SetStdHandle(which: u32, handle: isize) -> i32;
}

const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // (DWORD)-11
const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // (DWORD)-12

/// Call first thing in `main`.
pub fn init() {
    // SAFETY: plain Win32 calls; the handle given to SetStdHandle stays open for the life of the process (into_raw_handle)
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        if out != 0 && out != -1 {
            return; // output already goes somewhere (a pipe, a file)
        }
        let sink = if AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            std::fs::OpenOptions::new().write(true).open("CONOUT$")
        } else {
            let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
            std::fs::File::create(dir.join("console.log"))
        };
        if let Ok(f) = sink {
            let h = f.into_raw_handle() as isize;
            SetStdHandle(STD_OUTPUT_HANDLE, h);
            SetStdHandle(STD_ERROR_HANDLE, h);
        }
    }
}
