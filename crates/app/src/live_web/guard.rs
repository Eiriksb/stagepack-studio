//! What ends a show's command trees on Unix if the app dies without ending them (a crash, an
//! abort, SIGKILL): a guard for each tree, the app's own program started again with a hidden
//! argument. It joins the tree's process group and holds a pipe from the app. When the app ends
//! the tree itself, it first sends the guard away (one byte, then the pipe closes), and the guard
//! leaves without ending anything. If the pipe closes with nothing said, the app is gone: the guard
//! sends TERM to the group, waits [`END_GRACE`](super::END_GRACE), then KILL, which ends it too.
//!
//! Being in the group keeps its id from being given out again while the guard lives, so the guard
//! can never signal someone else's group. Windows needs none of this: its Job object ends the tree
//! when the app's handle to it closes, however the app ends.

use std::ffi::OsString;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

/// The hidden argument that makes the app's program a guard: `<program> --web-run-guard <group>`.
pub const GUARD_ARG: &str = "--web-run-guard";

/// What the app says to a guard it sends away.
const SENT_AWAY: u8 = b'd';

/// The name of the app's own program, which is the guard.
const APP_PROGRAM: &str = "stagepack-studio";

static GUARD_PROGRAM: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Has the program at `path`, the app's, guard what's started from now on: for tests, whose own
/// program isn't the app's.
#[cfg(feature = "test-hooks")]
pub fn use_guard_program(path: PathBuf) {
    *GUARD_PROGRAM.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(path);
}

/// The program that guards a tree: the app's own, or the one a test named. None when this program
/// isn't the app (a test's own, that named none): then trees go unguarded.
fn guard_program() -> Option<PathBuf> {
    if let Some(named) = GUARD_PROGRAM.lock().unwrap_or_else(|poison| poison.into_inner()).clone() {
        return Some(named);
    }
    let own = std::env::current_exe().ok()?;
    (own.file_stem()? == APP_PROGRAM).then_some(own)
}

/// A tree's guard, as the app holds it.
pub(super) struct Guard {
    child: Child,
    pipe: Option<ChildStdin>,
}

impl Guard {
    /// Starts the guard of the process group `group`, which has just been started. None when no
    /// program can guard it (see [`guard_program`]); an error when one should and can't start.
    pub(super) fn start(group: u32) -> std::io::Result<Option<Guard>> {
        use std::os::unix::process::CommandExt as _;
        let Some(program) = guard_program() else { return Ok(None) };
        let mut child = Command::new(program)
            .arg(GUARD_ARG)
            .arg(group.to_string())
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(group as libc::pid_t)
            .spawn()?;
        let pipe = child.stdin.take();
        Ok(Some(Guard { child, pipe }))
    }

    /// Sends the guard away, and waits for it to go: for once the app ends the tree itself.
    pub(super) fn send_away(mut self) {
        if let Some(mut pipe) = self.pipe.take() {
            // A guard already gone can't be told, and needn't be.
            let _ = pipe.write_all(&[SENT_AWAY]);
        }
        let _ = self.child.wait();
    }

    /// Lets go of a guard that went with its tree (a KILL to the group ends it too).
    pub(super) fn reap(mut self) {
        self.pipe = None;
        let _ = self.child.wait();
    }
}

/// The guard's whole life, when the app's program is started as one: `args` are the program's
/// own. Returns the status to end with.
pub fn guard_main(args: &[OsString]) -> i32 {
    let Some(group) = args.get(2).and_then(|group| group.to_str()).and_then(|group| group.parse::<libc::pid_t>().ok()).filter(|group| *group > 1) else {
        return 2;
    };
    // SAFETY: plain calls with plain numbers. What's sent to the group (the app's TERM as it ends
    // the tree) or from a terminal doesn't end the guard: only the pipe does.
    unsafe {
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT] {
            libc::signal(signal, libc::SIG_IGN);
        }
    }
    // Only ever a group it's in, so its id is held while it acts on it.
    // SAFETY: getpgrp only reads.
    if unsafe { libc::getpgrp() } != group {
        return 2;
    }
    let mut said = [0u8; 1];
    let mut input = std::io::stdin().lock();
    let sent_away = loop {
        match input.read(&mut said) {
            Ok(0) => break false,
            Ok(_) => break said[0] == SENT_AWAY,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break false,
        }
    };
    if sent_away {
        return 0;
    }
    // The app is gone. SAFETY: killpg only sends a signal, to the guard's own group.
    unsafe { libc::killpg(group, libc::SIGTERM) };
    std::thread::sleep(super::END_GRACE);
    // SAFETY: as above; this ends the guard too.
    unsafe { libc::killpg(group, libc::SIGKILL) };
    0
}
