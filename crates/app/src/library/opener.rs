//! Opening one of your library's files in the program the system opens such files with.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long opening a file waits to hear whether the program found nothing to open it with.
/// One still running after that has opened it, and is left to run.
const OPENER_WAIT: Duration = Duration::from_secs(2);

/// Opens a file of the library's own: one in its `components` folder, whose name passed
/// `safe_stem`. An error says no program opened it.
pub type Opener = Arc<dyn Fn(&Path) -> io::Result<()> + Send + Sync>;

/// Opens a file with what the system opens it with: `xdg-open` on Linux, `start` on Windows,
/// `open` on macOS. It's waited for a moment, `OPENER_WAIT`, so that one that finds no program
/// for the file and ends is an error; one that goes on running, as `xdg-open` does while a
/// terminal editor is open, has opened it. Call it off the window's thread.
pub fn system_opener() -> Opener {
    opener_from(opening)
}

/// An opener that runs the command `make` gives for a file.
pub fn opener_from(make: fn(&Path) -> Command) -> Opener {
    Arc::new(move |path: &Path| {
        let mut command = make(path);
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        let started = Instant::now();
        while started.elapsed() < OPENER_WAIT {
            if let Some(status) = child.try_wait()? {
                return if status.success() { Ok(()) } else { Err(io::Error::other(format!("it ended with {status}"))) };
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Still running: it's waited for on a thread of its own, so it isn't left a zombie.
        std::thread::Builder::new().name("opened file".into()).spawn(move || child.wait()).ok();
        Ok(())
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
