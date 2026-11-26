//! Finding Docker or Podman, and running its command line. There is no engine library: the app
//! only ever runs the engine's own program, found through the same rules as a terminal's program.

use crate::live_terminal::resolve_program;
use std::ffi::OsStr;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const NO_ENGINE: &str = "This demo needs Docker or Podman.";
const STOPPED: &str = "Docker or Podman is installed but isn't running. Start it, then try again.";
const TOO_OLD: &str = "This demo needs Docker 20.10 or Podman 4.0 or newer.";

/// How long the engine may take to say its version.
const VERSION_LIMIT: Duration = Duration::from_secs(20);

/// Which engine a program is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    Docker,
    Podman,
}

/// A container engine that is installed, running and new enough.
#[derive(Clone, Debug)]
pub struct Engine {
    /// Its resolved path.
    pub path: PathBuf,
    pub kind: EngineKind,
    /// As it said it, for example `27.1.0` or `20.10.24+dfsg`.
    pub version: String,
}

/// The engine of the `PATH`: `docker`, else `podman`. In a build with `test-hooks`, the `PATH` is
/// never read (the tests must not reach a real engine): the engine is the one given to
/// [`use_for_tests`], and none if there is none. Only `STUDIO_REAL_ENGINE=1` brings the `PATH` back.
pub fn find() -> Result<Engine, String> {
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("STUDIO_REAL_ENGINE").is_none_or(|value| value != "1") {
        let chosen = HOOK.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let path = chosen.ok_or_else(|| NO_ENGINE.to_string())?;
        let kind = if path.file_name().and_then(OsStr::to_str).is_some_and(|name| name.to_lowercase().contains("podman")) {
            EngineKind::Podman
        } else {
            EngineKind::Docker
        };
        return Engine::check(path, kind);
    }
    find_with_path(std::env::var_os("PATH").as_deref())
}

/// Like [`find`], for this `PATH` value, whatever the build.
pub fn find_with_path(path_var: Option<&OsStr>) -> Result<Engine, String> {
    find_in(None, path_var)
}

/// Like [`find_with_path`], for a talk whose canonical folder is `folder`: an engine inside it is
/// refused, as any program that comes with a talk is.
pub fn find_in(folder: Option<&Path>, path_var: Option<&OsStr>) -> Result<Engine, String> {
    for (word, kind) in [("docker", EngineKind::Docker), ("podman", EngineKind::Podman)] {
        match resolve_program(word, folder, path_var) {
            Ok(program) => return Engine::check(program.path, kind),
            // Not there: try the next. Any other refusal (in the talk, on a network folder) stands.
            Err(why) if why.starts_with("There's no program") => {}
            Err(why) => return Err(why),
        }
    }
    Err(NO_ENGINE.to_string())
}

#[cfg(feature = "test-hooks")]
static HOOK: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Makes [`find`] return the engine at `path` (or none, for `None`) in a build with `test-hooks`.
/// It is a Podman if its file name says `podman`, and a Docker otherwise. Its version is asked of
/// it as for any engine.
#[cfg(feature = "test-hooks")]
pub fn use_for_tests(path: Option<PathBuf>) {
    *HOOK.lock().unwrap_or_else(|e| e.into_inner()) = path;
}

/// The numbers at the start of a version: `20.10.24+dfsg` is `[20, 10, 24]`.
fn numbers(version: &str) -> Vec<u64> {
    let lead: String = version.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    lead.split('.').map_while(|part| part.parse().ok()).collect()
}

impl Engine {
    /// Asks the program at `path` for its version, and checks it is running and new enough.
    fn check(path: PathBuf, kind: EngineKind) -> Result<Engine, String> {
        let format = match kind {
            EngineKind::Docker => "{{.Server.Version}}",
            EngineKind::Podman => "{{.Version}}",
        };
        let mut engine = Engine { path, kind, version: String::new() };
        let output = engine
            .run_to_end(&["version", "--format", format], &AtomicBool::new(false), VERSION_LIMIT)
            .map_err(|_| STOPPED.to_string())?;
        if !output.status.success() {
            return Err(STOPPED.to_string());
        }
        engine.version = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let have = numbers(&engine.version);
        let need: [u64; 2] = match kind {
            EngineKind::Docker => [20, 10],
            EngineKind::Podman => [4, 0],
        };
        if have.len() < 2 || have[..2] < need[..] {
            return Err(TOO_OLD.to_string());
        }
        Ok(engine)
    }

    /// The engine's program with `args`, run from the temp folder; the caller sets stdin, stdout
    /// and stderr.
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.path);
        command.args(args).current_dir(std::env::temp_dir());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            // No console window flashes up for a program the owner didn't start from one.
            command.creation_flags(0x0800_0000);
        }
        command
    }

    /// Runs the engine with `args` to its end, with no input, and returns what it printed. The
    /// child is killed, and this returns an error, as soon as `stop` is set or `limit` has passed.
    pub fn run_to_end(&self, args: &[&str], stop: &AtomicBool, limit: Duration) -> Result<Output, String> {
        let mut child = self
            .command(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("The engine couldn't be run: {error}"))?;
        let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let out = drain(child.stdout.take().map(|p| Box::new(p) as _));
        let err = drain(child.stderr.take().map(|p| Box::new(p) as _));
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => return Err(format!("The engine couldn't be waited for: {error}")),
            }
            let why = if stop.load(Ordering::SeqCst) {
                Some("Cancelled.")
            } else if started.elapsed() >= limit {
                Some("The engine took too long.")
            } else {
                None
            };
            if let Some(why) = why {
                let _ = child.kill();
                let _ = child.wait();
                // The pipes close with the child, unless it left a child of its own holding them.
                return Err(why.to_string());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        Ok(Output { status, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
    }
}
