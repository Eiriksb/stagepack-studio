//! What a show started, when the app that started it is killed. The app is played by this test's
//! own program, copied under the app's name and started again, so it can be replaced while it runs
//! and killed for real; that is why it has a `main` of its own and no test harness.

#[cfg(not(unix))]
fn main() {}

#[cfg(unix)]
fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|arg| arg == stagepack_studio::live_web::GUARD_ARG) {
        std::process::exit(stagepack_studio::live_web::guard_main(&args));
    }
    match std::env::var("WEB_RUN_GUARD_SCENE") {
        Ok(scene) => unix::play_the_app(&scene),
        Err(_) => unix::run_scenes(),
    }
}

#[cfg(unix)]
mod unix {
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};

    use slides_engine::{Deck, Fonts, TalkFiles};
    use stagepack_studio::document::TalkPlace;
    use stagepack_studio::live_terminal::{RunAnswer, RunPermissions, SessionYes};
    use stagepack_studio::live_web::WebRuns;

    struct NoFiles;

    impl TalkFiles for NoFiles {
        fn read(&self, _path: &str) -> Option<Vec<u8>> {
            None
        }
    }

    const RUN: &str = "sh -c \"echo $$ > run.pid; exec sleep 600\"";

    /// The app: it starts the scene's `run` in the folder it's in, and for a scene about `stop`
    /// ends the show. Then it stays until it's killed.
    pub fn play_the_app(scene: &str) {
        let folder = std::env::current_dir().unwrap();
        let stop = match scene {
            "replaced" => {
                // As a reinstall does: the program's file goes, and another is put in its place.
                let own = std::env::current_exe().unwrap();
                std::fs::remove_file(&own).unwrap();
                std::fs::write(&own, "a newer version").unwrap();
                ""
            }
            "stop" => "stop='sh -c \"echo $$ > stop.pid; sleep 5; echo done > stopped.txt\"'",
            "endless stop" => "stop='sh -c \"echo $$ > stop.pid; exec sleep 600\"'",
            other => panic!("no scene {other}"),
        };
        // Nothing answers at port 1.
        let source = format!("<Web src=\"http://127.0.0.1:1/\" run='{RUN}' {stop} x=\"100\" y=\"100\" w=\"1000\" h=\"560\" />\n\n");
        let mut deck = Deck::open(Box::new(NoFiles), Fonts::bundled_only(), source);
        let mut runs = WebRuns::of(&mut deck, &TalkPlace::Folder(folder.clone()));
        let (mut yes, mut perms) = (SessionYes::new(), RunPermissions::load(folder.join("permissions.json")));
        runs.answered(RunAnswer::Run, &mut yes, &mut perms);
        runs.begin(Instant::now(), &yes, &perms);
        while pid_in(&folder.join("run.pid")).is_none() {
            runs.step(Instant::now());
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::write(folder.join("started"), "").unwrap();
        if scene != "replaced" {
            runs.end();
        }
        std::thread::sleep(Duration::from_secs(60));
    }

    fn pid_in(file: &Path) -> Option<u32> {
        std::fs::read_to_string(file).ok()?.trim().parse().ok()
    }

    /// Whether the process `pid` still runs (one that has ended but isn't reaped doesn't).
    fn runs(pid: u32) -> bool {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        stat.rsplit(')').next().and_then(|rest| rest.trim_start().chars().next()).is_some_and(|state| state != 'Z')
    }

    fn within(long: Duration, done: impl Fn() -> bool) -> bool {
        let end = Instant::now() + long;
        while !done() {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// A scene's folder, with the app's program in it.
    struct Scene {
        name: &'static str,
        folder: tempfile::TempDir,
        program: PathBuf,
    }

    impl Scene {
        fn new(name: &'static str) -> Scene {
            let folder = tempfile::tempdir().unwrap();
            let program = folder.path().join("stagepack-studio");
            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
            Scene { name, folder, program }
        }

        fn start(&self) -> Child {
            Command::new(&self.program).env("WEB_RUN_GUARD_SCENE", self.name).current_dir(self.folder.path()).spawn().unwrap()
        }

        /// Starts the app, kills it (SIGKILL) once `file` is there and names a process, and says
        /// which process.
        fn killed_once(&self, file: &str) -> u32 {
            let mut app = self.start();
            let file = self.folder.path().join(file);
            let there = within(Duration::from_secs(30), || pid_in(&file).is_some() && self.folder.path().join("started").exists());
            // A moment for the guard, started just after the command, to be listening.
            std::thread::sleep(Duration::from_millis(300));
            app.kill().unwrap();
            app.wait().unwrap();
            assert!(there, "{}: the app started it", self.name);
            pid_in(&file).unwrap()
        }
    }

    /// Ends what a failing scene left, so a failure leaves nothing behind.
    fn gone_within(long: Duration, pid: u32) -> bool {
        let gone = within(long, || !runs(pid));
        if !gone {
            // SAFETY: only sends a signal, to the group of a command this scene started, which
            // still runs.
            unsafe { libc::killpg(pid as libc::pid_t, libc::SIGKILL) };
        }
        gone
    }

    fn a_run_is_guarded_after_the_app_is_replaced(scene: &Scene) {
        let run = scene.killed_once("run.pid");
        assert!(gone_within(Duration::from_secs(10), run), "the run ended with the app, though its program was replaced");
    }

    fn a_stop_finishes_though_the_app_is_gone(scene: &Scene) {
        let stop = scene.killed_once("stop.pid");
        assert!(gone_within(Duration::from_secs(20), stop));
        assert!(scene.folder.path().join("stopped.txt").exists(), "the stop was left to finish");
    }

    fn a_stop_that_never_finishes_is_ended(scene: &Scene) {
        let stop = scene.killed_once("stop.pid");
        std::thread::sleep(Duration::from_secs(6));
        assert!(runs(stop), "it's given its time");
        assert!(gone_within(Duration::from_secs(15), stop), "it's ended when that is up");
    }

    pub fn run_scenes() {
        // Every program is written before any is started: one being written can't be.
        let scenes = [
            (Scene::new("replaced"), a_run_is_guarded_after_the_app_is_replaced as fn(&Scene)),
            (Scene::new("stop"), a_stop_finishes_though_the_app_is_gone),
            (Scene::new("endless stop"), a_stop_that_never_finishes_is_ended),
        ];
        std::thread::scope(|scope| {
            for (scene, test) in &scenes {
                scope.spawn(move || test(scene));
            }
        });
        println!("web_run_guard: {} scenes ok", scenes.len());
    }
}
