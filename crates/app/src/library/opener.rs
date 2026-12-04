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

/// `cmd /C start "" "<path>"`. The line is passed as it is, not escaped the way a program's
/// arguments are, as cmd reads its own: the path in double quotes, so that `& ^ | < >` in a
/// folder's name are taken as they are. Two limits remain: `%` within the quotes can still be
/// expanded by cmd, and `start` usually ends with success even when no program opens the file.
/// A path can't hold `"` on Windows, so the quotes can't be closed early.
#[cfg(target_os = "windows")]
fn opening(path: &Path) -> Command {
    use std::os::windows::process::CommandExt as _;
    let mut command = Command::new("cmd");
    // One piece: each `raw_arg` is put after the last with a space between.
    let mut line = std::ffi::OsString::from("/C start \"\" \"");
    line.push(path.as_os_str());
    line.push("\"");
    command.raw_arg(line);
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
