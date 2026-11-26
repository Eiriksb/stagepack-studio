//! A running container of the talk's demo: the engine's `run` of `cat`, held open as a child of
//! the app with its input piped, and for a packed talk the scratch copy of its files it sees as
//! `/talk`. Each live terminal of the talk is an `exec` into it. When the app ends, however it
//! ends, `cat` sees the end of its input, the container stops, and `--rm` removes it.

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use slides_terminal_helper::wire::StartSpec;

use super::engine::Engine;
use super::recipe::{STOPPED, Scratch, unpack_talk};
use crate::document::TalkPlace;
use crate::live_terminal::{TalkFolder, spelled_plainly};

/// Said when `cat` isn't in the image, or the container isn't running in time.
pub const CANT_KEEP_RUNNING: &str = "This demo's image can't be kept running: it needs `cat`. Base it on an image with a shell.";
/// What a terminal shows while the show's container starts.
pub const STARTING_DEMO: &str = "Starting the demo…";
/// Said of a talk folder whose path the engine's `--mount` can't be given plainly.
pub const UNMOUNTABLE: &str = "This talk's folder has a comma, a quote or a line break in its path, which can't be given to Docker or Podman. Rename or move the folder.";
const NO_ROOM: &str = "The demo's copy of the talk couldn't be made: there's no room for it.";

/// How long a container may take to be running.
const READY_WITHIN: Duration = Duration::from_secs(30);
/// How long a removal waits for the engine.
const REMOVE_WITHIN: Duration = Duration::from_secs(10);
/// How long one look at whether it's running may take.
const INSPECT_WITHIN: Duration = Duration::from_secs(10);

/// A container that runs, and what it needs while it does.
pub struct Container {
    engine: Engine,
    name: String,
    /// What it sees as `/talk`.
    talk: PathBuf,
    /// The engine's `run`, whose input is `cat`'s: `None` once it's been taken down.
    run: Option<Child>,
    /// For a packed talk, the folder holding the copy of its files; gone with it.
    scratch: Option<Scratch>,
}

/// A name of its own for each container: `stagepack-<pid>-<n>`.
fn next_name() -> String {
    static MADE: AtomicU64 = AtomicU64::new(0);
    format!("stagepack-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::SeqCst) + 1)
}

impl Container {
    /// Starts a container of the image `tag`, which must be there already, for the talk kept at
    /// `talk`, and waits up to 30 s for it to be running. A folder talk is seen as `/talk` itself,
    /// read-write; a packed one as a scratch copy of its files, made here. `stop` ends the wait,
    /// and the container is taken away.
    /// The engine is told never to pull it: if it's gone meanwhile, the start fails rather than
    /// goes online.
    pub fn start(engine: &Engine, tag: &str, talk: &TalkPlace, stop: &AtomicBool) -> Result<Container, String> {
        let (source, scratch) = match talk {
            TalkPlace::Folder(_) => {
                let folder = TalkFolder::of(talk).ok_or("This talk's folder can't be found, so nothing is run.")?;
                (spelled_plainly(folder.path()), None)
            }
            TalkPlace::Packed(file) => {
                let scratch = Scratch::make().ok_or(NO_ROOM)?;
                let copy = scratch.path().join("talk");
                unpack_talk(file, &copy, stop)?;
                (copy, Some(scratch))
            }
            TalkPlace::Untitled(_) => return Err(super::jobs::NO_RECIPE.to_string()),
        };
        // A comma would start another of the mount's settings.
        let plain = source.to_str().filter(|path| !path.contains([',', '"', '\n', '\r'])).ok_or(UNMOUNTABLE)?;
        let name = next_name();
        let mount = format!("type=bind,source={plain},target=/talk");
        let args = [
            "run", "--rm", "-i", "--pull=never", "--name", &name, "--label", "io.stagepack-studio=1", "--security-opt", "no-new-privileges", "--mount", &mount, "-w",
            "/talk", "--entrypoint", "cat", tag,
        ];
        let run = engine
            .command(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("The engine couldn't be run: {error}"))?;
        let mut container = Container { engine: engine.clone(), name, talk: source, run: Some(run), scratch };
        match container.wait_until_running(stop) {
            Ok(()) => Ok(container),
            Err(why) => {
                let _ = container.take_down(true);
                Err(why)
            }
        }
    }

    /// Waits for the engine to say it's running, while its `run` hasn't ended.
    fn wait_until_running(&mut self, stop: &AtomicBool) -> Result<(), String> {
        let started = Instant::now();
        loop {
            if stop.load(Ordering::SeqCst) {
                return Err(STOPPED.to_string());
            }
            // `cat` isn't there, or the engine refused to run it.
            if self.run.as_mut().is_none_or(|run| run.try_wait().is_ok_and(|ended| ended.is_some())) {
                return Err(CANT_KEEP_RUNNING.to_string());
            }
            let said = self.engine.run_to_end(&["inspect", "-f", "{{.State.Running}}", &self.name], stop, INSPECT_WITHIN);
            if let Ok(out) = said
                && out.status.success()
                && String::from_utf8_lossy(&out.stdout).trim() == "true"
            {
                return Ok(());
            }
            if started.elapsed() >= READY_WITHIN {
                return Err(CANT_KEEP_RUNNING.to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Its name, as the engine knows it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The folder it sees as `/talk`.
    pub fn talk_folder(&self) -> &Path {
        &self.talk
    }

    /// What runs `words`, a terminal's command split as ever and never looked for on this
    /// computer, in a terminal of `cols` by `rows` inside it: the engine's `exec`, run from the
    /// temp folder.
    pub fn exec_spec(&self, words: &[String], (cols, rows): (u16, u16)) -> StartSpec {
        let mut args: Vec<String> = ["exec", "-it", "-w", "/talk", "-e", "TERM=xterm-256color", "-e"].iter().map(|word| word.to_string()).collect();
        args.push(format!("COLUMNS={cols}"));
        args.push("-e".to_string());
        args.push(format!("LINES={rows}"));
        args.push(self.name.clone());
        args.extend(words.iter().cloned());
        StartSpec {
            program: self.engine.path.display().to_string(),
            args,
            cwd: std::env::temp_dir(),
            cols,
            rows,
            env: vec![
                ("TERM".to_string(), "xterm-256color".to_string()),
                ("COLUMNS".to_string(), cols.to_string()),
                ("LINES".to_string(), rows.to_string()),
            ],
        }
    }

    /// Takes it away: `cat`'s input is closed, the engine's `rm -f` is run, and this waits at most
    /// 10 s for both. The scratch copy goes too.
    pub fn remove(mut self) -> Result<(), String> {
        self.take_down(true)
    }

    /// Closes `cat`'s input and nothing more, as the app ending does.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn close_input_for_tests(&mut self) {
        if let Some(run) = &mut self.run {
            drop(run.stdin.take());
        }
    }

    fn take_down(&mut self, wait: bool) -> Result<(), String> {
        let Some(mut run) = self.run.take() else {
            return Ok(());
        };
        drop(run.stdin.take());
        let said = if wait {
            let begun = Instant::now();
            let removed = self.engine.run_to_end(&["rm", "-f", &self.name], &AtomicBool::new(false), REMOVE_WITHIN);
            // Its `run` ends as the container does.
            while begun.elapsed() < REMOVE_WITHIN && run.try_wait().is_ok_and(|ended| ended.is_none()) {
                std::thread::sleep(Duration::from_millis(20));
            }
            if run.try_wait().is_ok_and(|ended| ended.is_none()) {
                let _ = run.kill();
            }
            let _ = run.wait();
            match removed {
                Ok(out) if out.status.success() => Ok(()),
                Ok(out) => Err(format!("The demo's container couldn't be removed: {}", String::from_utf8_lossy(&out.stderr).trim())),
                Err(why) => Err(why),
            }
        } else {
            // Nothing is waited for here: what was started is waited for aside.
            let rm = self.engine.command(&["rm", "-f", &self.name]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            let _ = std::thread::Builder::new().name("stagepack-demo-rm".into()).spawn(move || {
                if let Ok(mut rm) = rm {
                    let _ = rm.wait();
                }
                let _ = run.wait();
            });
            Ok(())
        };
        self.scratch = None;
        said
    }
}

impl Drop for Container {
    /// Closes `cat`'s input and starts the engine's `rm -f`, waiting for neither.
    fn drop(&mut self) {
        let _ = self.take_down(false);
    }
}

/// Takes `container` away on a thread of its own.
pub fn remove_aside(container: Container) {
    let _ = std::thread::Builder::new().name("stagepack-demo-remove".into()).spawn(move || {
        let _ = container.remove();
    });
}

/// The containers of an open talk: at most one for the editor, kept while the talk is open, and
/// one for the show, fresh each time it starts.
#[derive(Default)]
pub struct Demos {
    pub editor: Option<Container>,
    pub show: Option<Container>,
    /// Set once the talk or its window has closed: a container started after is taken away.
    closed: std::sync::Arc<AtomicBool>,
}

impl Demos {
    /// Takes the editor's container away, in the background: *Reset demo* starts a clean one.
    pub fn reset_editor(&mut self) {
        if let Some(container) = self.editor.take() {
            remove_aside(container);
        }
    }

    /// Takes the show's container away, in the background, as the show ends.
    pub fn end_show(&mut self) {
        if let Some(container) = self.show.take() {
            remove_aside(container);
        }
    }

    /// Takes both away, in the background, as the talk or its window closes. One still being
    /// started is taken away once it is.
    pub fn end_all(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        self.reset_editor();
        self.end_show();
    }

    /// What says the talk or its window has closed, for a start under way to look at.
    pub fn closed(&self) -> std::sync::Arc<AtomicBool> {
        self.closed.clone()
    }
}
