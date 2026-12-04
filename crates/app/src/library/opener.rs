//! Opening one of your library's files in the program the system opens such files with.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

/// Opens a file of the library's own: one in its `components` folder, whose name passed
/// `safe_stem`. An error says no program opened it.
pub type Opener = Arc<dyn Fn(&Path) -> io::Result<()> + Send + Sync>;

/// Opens a file with what the system opens it with: `xdg-open` on Linux, `start` on Windows,
/// `open` on macOS. It's waited for, which those are quick to end, so that one that finds no
/// program for the file is an error. Call it off the window's thread.
pub fn system_opener() -> Opener {
    Arc::new(|path: &Path| {
        let mut command = opening(path);
        let status = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
        if status.success() { Ok(()) } else { Err(io::Error::other(format!("it ended with {status}"))) }
    })
}

#[cfg(target_os = "windows")]
fn opening(path: &Path) -> Command {
    let mut command = Command::new("cmd");
    command.arg("/C").arg("start").arg("").arg(path);
    command
}

#[cfg(target_os = "macos")]
fn opening(path: &Path) -> Command {
    let mut command = Command::new("open");
    command.arg(path);
    command
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn opening(path: &Path) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(path);
    command
}
