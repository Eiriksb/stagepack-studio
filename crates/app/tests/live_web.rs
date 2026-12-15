//! A talk's live web pages: what serves them is started only after the owner's yes, asked once, a
//! page that is already up is left alone, and what the talk started is ended and stopped after.

#[path = "support/server.rs"]
mod server;

use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use server::{Reply, Server, ok};
use slides_engine::{Deck, Fonts, TalkFiles};
use stagepack_studio::document::TalkPlace;
use stagepack_studio::live_terminal::{RunAnswer, RunPermissions, SessionYes};
use stagepack_studio::live_web::{PageState, WebRuns, page_answers};
#[cfg(unix)]
use stagepack_studio::live_web::{GUARD_ARG, use_guard_program};

/// The app's own program, which guards each tree a show starts.
#[cfg(unix)]
const APP: &str = env!("CARGO_BIN_EXE_stagepack-studio");

struct NoFiles;

impl TalkFiles for NoFiles {
    fn read(&self, _path: &str) -> Option<Vec<u8>> {
        None
    }
}

fn deck_of(source: &str) -> Deck {
    // What the show starts is guarded by the app's program, as in the app.
    #[cfg(unix)]
    use_guard_program(APP.into());
    Deck::open(Box::new(NoFiles), Fonts::bundled_only(), source.to_string())
}

/// A `<Web>` tag on lines of its own, with `attrs` written as they are.
fn web(attrs: &str) -> String {
    format!("<Web {attrs} x=\"100\" y=\"100\" w=\"1000\" h=\"560\" />\n\n")
}

fn permissions_in(dir: &Path) -> RunPermissions {
    RunPermissions::load(dir.join("terminal-permissions.json"))
}

/// An address on this computer where nothing listens.
fn nowhere() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{port}/")
}

/// The runs of `source` for a talk in `folder`, with every question answered `answer`.
fn runs_answered(source: &str, folder: &Path, answer: RunAnswer, yes: &mut SessionYes, perms: &mut RunPermissions) -> WebRuns {
    let mut deck = deck_of(source);
    let mut runs = WebRuns::of(&mut deck, &TalkPlace::Folder(folder.to_path_buf()));
    runs.answered(answer, yes, perms);
    runs
}

/// Steps `runs` until `src` is in a state `done` likes, or `within` has gone; says the state.
fn step_until(runs: &mut WebRuns, src: &str, within: Duration, done: impl Fn(&PageState) -> bool) -> PageState {
    let start = Instant::now();
    loop {
        runs.step(Instant::now());
        let state = runs.state_of(src);
        if done(&state) || start.elapsed() > within {
            return state;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Steps `runs` for `long`.
fn step_for(runs: &mut WebRuns, long: Duration) {
    let start = Instant::now();
    while start.elapsed() < long {
        runs.step(Instant::now());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(unix)]
fn processes_with(needle: &str) -> Vec<u32> {
    let Ok(listing) = std::fs::read_dir("/proc") else { return Vec::new() };
    listing
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let line = std::fs::read(entry.path().join("cmdline")).ok()?;
            // The program itself, not a shell that names it.
            if !String::from_utf8_lossy(&line).replace('\0', " ").starts_with(needle) {
                return None;
            }
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            let state = stat.rsplit(')').next()?.trim_start().chars().next()?;
            (state != 'Z').then_some(pid)
        })
        .collect()
}

fn marker_lines(folder: &Path) -> usize {
    std::fs::read_to_string(folder.join("stopped.txt")).map_or(0, |text| text.lines().count())
}

const STOP: &str = "stop='sh -c \"echo stopped >> stopped.txt\"'";

#[cfg(unix)]
#[test]
fn the_same_run_twice_is_asked_and_started_once() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (a, b) = (nowhere(), nowhere());
    let run = "run='sh -c \"sleep 31401\"'";
    let source = format!("{}{}", web(&format!("src=\"{a}\" {run}")), web(&format!("src=\"{b}\" {run}")));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut deck = deck_of(&source);
    let mut runs = WebRuns::of(&mut deck, &TalkPlace::Folder(folder.path().to_path_buf()));
    let lines = runs.needs_asking(&yes, &perms);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Runs "), "{lines:?}");
    assert!(lines[0].ends_with(" -c \"sleep 31401\""), "{lines:?}");
    runs.answered(RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    step_for(&mut runs, Duration::from_millis(1600));
    assert_eq!(runs.started(), 1);
    assert_eq!(processes_with("sleep 31401").len(), 1);
    runs.end();
    assert!(processes_with("sleep 31401").is_empty());
}

#[cfg(unix)]
#[test]
fn a_page_already_up_is_not_started_or_stopped() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let page = Server::start(|_| ok("up"));
    let src = page.url("/");
    let source = web(&format!("src=\"{src}\" run='sh -c \"sleep 31402\"' {STOP}"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    assert_eq!(step_until(&mut runs, &src, Duration::from_secs(5), |state| *state == PageState::Up), PageState::Up);
    step_for(&mut runs, Duration::from_millis(500));
    assert_eq!(runs.started(), 0);
    assert!(processes_with("sleep 31402").is_empty());
    runs.end();
    assert_eq!(marker_lines(folder.path()), 0);
}

#[cfg(unix)]
#[test]
fn run_exiting_0_keeps_waiting_and_stop_runs_at_the_end() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let opened = Instant::now();
    let page = Server::start(move |_| if opened.elapsed() > Duration::from_secs(1) { ok("up") } else { Reply::Close });
    let src = page.url("/");
    let source = web(&format!("src=\"{src}\" run=\"true\" {STOP}"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    assert_eq!(runs.state_of(&src), PageState::Starting);
    assert_eq!(step_until(&mut runs, &src, Duration::from_secs(6), |state| *state != PageState::Starting), PageState::Up);
    assert_eq!(runs.started(), 1);
    runs.end();
    assert_eq!(marker_lines(folder.path()), 1);
}

#[cfg(unix)]
#[test]
fn run_failing_says_so_with_its_last_line() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let src = nowhere();
    let run = "sh -c \"echo boom; echo; exit 1\"";
    let source = web(&format!("src=\"{src}\" run='{run}'"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    let state = step_until(&mut runs, &src, Duration::from_secs(5), |state| matches!(state, PageState::Failed { .. }));
    assert_eq!(state, PageState::Failed { command: run.to_string(), last_line: Some("boom".to_string()) });
    runs.end();
}

#[test]
fn no_answer_within_wait_times_out() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let src = nowhere();
    let source = web(&format!("src=\"{src}\" wait=\"1\""));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    let start = Instant::now();
    runs.begin(start, &yes, &perms);
    step_for(&mut runs, Duration::from_millis(800));
    assert_eq!(runs.state_of(&src), PageState::Starting);
    step_for(&mut runs, Duration::from_millis(800));
    assert_eq!(runs.state_of(&src), PageState::TimedOut { secs: 1 });
    runs.end();
}

#[cfg(unix)]
#[test]
fn ending_while_waiting_ends_run_then_stops() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let src = nowhere();
    let source = web(&format!("src=\"{src}\" run='sh -c \"sleep 31406 & sleep 31416; wait\"' {STOP}"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    step_for(&mut runs, Duration::from_millis(1600));
    assert_eq!(runs.started(), 1);
    assert_eq!(processes_with("sleep 31406").len(), 1);
    assert_eq!(processes_with("sleep 31416").len(), 1);
    assert_eq!(runs.state_of(&src), PageState::Starting);
    runs.end();
    assert!(processes_with("sleep 31406").is_empty());
    assert!(processes_with("sleep 31416").is_empty());
    assert_eq!(marker_lines(folder.path()), 1);
    // Ending again does nothing more.
    runs.end();
    assert_eq!(marker_lines(folder.path()), 1);
}

#[cfg(unix)]
#[test]
fn dont_run_starts_nothing_but_still_shows_a_page_that_is_up() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let opened = Instant::now();
    let page = Server::start(move |_| if opened.elapsed() > Duration::from_millis(700) { ok("up") } else { Reply::Close });
    let src = page.url("/");
    let source = web(&format!("src=\"{src}\" run='sh -c \"sleep 31407\"' {STOP}"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::DontRun, &mut yes, &mut perms);
    assert!(runs.needs_asking(&yes, &perms).is_empty());
    runs.begin(Instant::now(), &yes, &perms);
    assert_eq!(step_until(&mut runs, &src, Duration::from_secs(5), |state| *state == PageState::Up), PageState::Up);
    assert_eq!(runs.started(), 0);
    assert!(processes_with("sleep 31407").is_empty());
    runs.end();
    assert_eq!(marker_lines(folder.path()), 0);
}

#[cfg(unix)]
#[test]
fn always_is_remembered_for_the_folder_and_a_changed_stop_asks_again() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let place = TalkPlace::Folder(folder.path().to_path_buf());
    let src = nowhere();
    let first = web(&format!("src=\"{src}\" run='sh -c \"sleep 31408\"' stop=\"true\""));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = WebRuns::of(&mut deck_of(&first), &place);
    let lines = runs.needs_asking(&yes, &perms);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("Runs "), "{lines:?}");
    assert!(lines[1].starts_with("Stops with ") && lines[1].ends_with("/true"), "{lines:?}");
    assert!(runs.answered(RunAnswer::Always, &mut yes, &mut perms));

    // Another session, the same folder: nothing is asked.
    let (yes, perms) = (SessionYes::new(), permissions_in(data.path()));
    let again = WebRuns::of(&mut deck_of(&first), &place);
    assert_eq!(again.needs_asking(&yes, &perms), Vec::<String>::new());

    // A changed stop is another command.
    let changed = web(&format!("src=\"{src}\" run='sh -c \"sleep 31408\"' stop=\"false\""));
    let changed = WebRuns::of(&mut deck_of(&changed), &place);
    let lines = changed.needs_asking(&yes, &perms);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Stops with ") && lines[0].ends_with("/false"), "{lines:?}");

    // A packed talk can't keep an always: its yes is for now only.
    let packed = TalkPlace::Packed(folder.path().join("t.sptx"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = WebRuns::of(&mut deck_of(&first), &packed);
    assert!(!runs.can_always());
    assert_eq!(runs.needs_asking(&yes, &perms).len(), 2);
    runs.answered(RunAnswer::Run, &mut yes, &mut perms);
    assert!(runs.needs_asking(&yes, &perms).is_empty());
}

#[test]
fn a_lookalike_src_is_a_card_and_never_probed() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let page = Server::start(|_| ok("up"));
    let port = page.base.rsplit(':').next().unwrap().to_string();
    let lookalike = format!("http://127.0.0.1.example.com:{port}/");
    let source = web(&format!("src=\"{lookalike}\" run=\"true\""));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut deck = deck_of(&source);
    let mut runs = WebRuns::of(&mut deck, &TalkPlace::Folder(folder.path().to_path_buf()));
    // A card never starts anything, so nothing is asked for it.
    assert!(runs.needs_asking(&yes, &perms).is_empty());
    runs.answered(RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    step_for(&mut runs, Duration::from_millis(1200));
    assert_eq!(runs.state_of(""), PageState::Card);
    assert_eq!(runs.state_of(&lookalike), PageState::Card);
    assert_eq!(runs.started(), 0);
    assert_eq!(page.hits.load(std::sync::atomic::Ordering::SeqCst), 0);
    runs.end();
}

#[cfg(unix)]
#[test]
fn an_unrunnable_run_is_never_asked_and_fails_without_starting() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let src = nowhere();
    let run = "no-such-program-31410 --serve";
    let source = web(&format!("src=\"{src}\" run=\"{run}\" {STOP}"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut deck = deck_of(&source);
    let mut runs = WebRuns::of(&mut deck, &TalkPlace::Folder(folder.path().to_path_buf()));
    assert!(runs.needs_asking(&yes, &perms).is_empty());
    runs.answered(RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    let state = step_until(&mut runs, &src, Duration::from_secs(4), |state| matches!(state, PageState::Failed { .. }));
    assert_eq!(state, PageState::Failed { command: run.to_string(), last_line: None });
    assert_eq!(runs.started(), 0);
    runs.end();
    assert_eq!(marker_lines(folder.path()), 0);
}

#[test]
fn any_status_line_is_up_and_nothing_else_is() {
    let page = Server::start(|_| Reply::Fixed(500, Vec::new(), b"no".to_vec()));
    assert!(page_answers(&page.url("/some/path?q=1#here"), Duration::from_secs(1)));
    assert_eq!(page.heads.lock().unwrap()[0][0], "GET /some/path?q=1 HTTP/1.1");
    let moved = Server::start(|_| server::redirect("http://example.com/"));
    assert!(page_answers(&moved.url("/"), Duration::from_secs(1)));
    assert_eq!(moved.hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    let closed = Server::start(|_| Reply::Close);
    assert!(!page_answers(&closed.url("/"), Duration::from_secs(1)));
    let silent = Server::start(|_| Reply::Silent);
    let start = Instant::now();
    assert!(!page_answers(&silent.url("/"), Duration::from_secs(1)));
    assert!(start.elapsed() < Duration::from_millis(1500));
    assert!(!page_answers(&nowhere(), Duration::from_secs(1)));
}

#[test]
fn https_is_up_when_a_tls_server_answers_the_hello() {
    use std::io::{Read as _, Write as _};
    // Something that answers a hello as a TLS server does: with a record of its own (an alert).
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(2) {
            let Ok(mut stream) = stream else { continue };
            let mut hello = [0u8; 5];
            if stream.read_exact(&mut hello).is_ok() && hello[0] == 0x16 {
                let _ = stream.write_all(&[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x28]);
            } else {
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            }
        }
    });
    assert!(page_answers(&format!("https://127.0.0.1:{port}/"), Duration::from_secs(1)));
    // A plain HTTP server is not a TLS one.
    let plain = Server::start(|_| ok("up"));
    assert!(!page_answers(&plain.url("/").replace("http://", "https://"), Duration::from_secs(1)));
}

#[test]
fn an_address_with_a_line_break_is_never_asked() {
    let page = Server::start(|_| ok("up"));
    for injected in [page.url("/a\r\nX-Injected: yes"), page.url("/a\nX-Injected: yes"), page.url("/a b"), page.url("/a\tb")] {
        assert!(!page_answers(&injected, Duration::from_secs(1)), "{injected:?}");
    }
    assert_eq!(page.hits.load(std::sync::atomic::Ordering::SeqCst), 0);
    // An encoded line break is sent as it is written, never decoded.
    assert!(page_answers(&page.url("/a%0d%0aX-Injected:%20yes"), Duration::from_secs(1)));
    let heads = page.heads.lock().unwrap();
    assert_eq!(heads[0][0], "GET /a%0d%0aX-Injected:%20yes HTTP/1.1");
    assert!(heads[0].iter().all(|line| !line.starts_with("X-Injected")), "{heads:?}");
}

#[cfg(unix)]
#[test]
fn a_service_left_by_a_run_lives_until_the_end_of_the_show() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    // Its page answers only once the first check is back, so the run is the show's own.
    let first = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let late = Server::start({
        let first = first.clone();
        move |_| if first.swap(false, std::sync::atomic::Ordering::SeqCst) { Reply::Close } else { ok("up") }
    });
    let late_src = late.url("/");
    let source = web(&format!("src=\"{late_src}\" run='sh -c \"sleep 31419 & exit 0\"'"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    assert_eq!(step_until(&mut runs, &late_src, Duration::from_secs(5), |state| *state == PageState::Up), PageState::Up);
    assert_eq!(runs.started(), 1);
    // Well after its first process has exited 0, what it left is still there.
    step_for(&mut runs, Duration::from_millis(1500));
    assert_eq!(runs.state_of(&late_src), PageState::Up);
    assert_eq!(processes_with("sleep 31419").len(), 1);
    runs.end();
    assert!(processes_with("sleep 31419").is_empty());
}

#[cfg(unix)]
#[test]
fn a_shared_run_doesnt_stop_a_page_that_was_already_up() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let up = Server::start(|_| ok("up"));
    let down = nowhere();
    let run = "run='sh -c \"sleep 31421\"'";
    let source = format!(
        "{}{}",
        web(&format!("src=\"{}\" {run} stop='sh -c \"echo up >> up.txt\"'", up.url("/"))),
        web(&format!("src=\"{down}\" {run} {STOP}"))
    );
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    step_for(&mut runs, Duration::from_millis(1600));
    assert_eq!(runs.started(), 1);
    runs.end();
    assert_eq!(marker_lines(folder.path()), 1);
    assert!(!folder.path().join("up.txt").exists());
}

#[cfg(unix)]
#[test]
fn a_run_that_wont_end_when_asked_is_made_to() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let src = nowhere();
    let source = web(&format!("src=\"{src}\" run='sh -c \"trap \\\"\\\" TERM; sleep 31420; sleep 31420\"' {STOP}"));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    // A busy computer can take a while to start it.
    let start = Instant::now();
    while processes_with("sleep 31420").is_empty() && start.elapsed() < Duration::from_secs(15) {
        step_for(&mut runs, Duration::from_millis(50));
    }
    assert_eq!(processes_with("sleep 31420").len(), 1);
    let ending = Instant::now();
    runs.end();
    assert!(ending.elapsed() < Duration::from_millis(3800), "{:?}", ending.elapsed());
    assert!(processes_with("sleep 31420").is_empty());
    assert_eq!(marker_lines(folder.path()), 1);
}

#[cfg(unix)]
#[test]
fn begun_without_an_answer_nothing_starts() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let src = nowhere();
    let source = web(&format!("src=\"{src}\" run='sh -c \"sleep 31422\"' {STOP}"));
    let (yes, perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = WebRuns::of(&mut deck_of(&source), &TalkPlace::Folder(folder.path().to_path_buf()));
    assert_eq!(runs.needs_asking(&yes, &perms).len(), 2);
    runs.begin(Instant::now(), &yes, &perms);
    step_for(&mut runs, Duration::from_millis(1300));
    assert_eq!(runs.started(), 0);
    assert!(processes_with("sleep 31422").is_empty());
    runs.end();
    assert_eq!(marker_lines(folder.path()), 0);
}

/// Waits up to `long` for `done`.
#[cfg(unix)]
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

/// A tree in a group of its own, as a run's is, and its guard as the app starts it: the app's own
/// program in the tree's group, its input a pipe from whoever started it.
#[cfg(unix)]
fn guarded_tree(tag: u32) -> (std::process::Child, std::process::Child) {
    use std::os::unix::process::CommandExt as _;
    let tree = std::process::Command::new("sh").args(["-c", &format!("sleep {tag}1 & exec sleep {tag}2")]).process_group(0).spawn().unwrap();
    let group = tree.id();
    let guard = std::process::Command::new(APP)
        .args([GUARD_ARG, &group.to_string()])
        .process_group(group as i32)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    assert!(within(Duration::from_secs(5), || processes_with(&format!("sleep {tag}")).len() == 2), "the tree started");
    (tree, guard)
}

#[cfg(unix)]
#[test]
fn a_tree_is_ended_when_the_app_that_started_it_is_gone() {
    let (mut tree, mut guard) = guarded_tree(3168);
    // The app is gone however it went (a crash, SIGKILL): its end of the pipe is closed.
    drop(guard.stdin.take());
    let gone = within(Duration::from_secs(10), || processes_with("sleep 3168").is_empty());
    let _ = tree.wait();
    let _ = guard.wait();
    assert!(gone, "the guard ended the whole tree: {:?}", processes_with("sleep 3168"));
}

#[cfg(unix)]
#[test]
fn a_guard_sent_away_ends_nothing() {
    use std::io::Write as _;
    let (mut tree, mut guard) = guarded_tree(3169);
    // The show ended the tree itself, as it does: its guard is sent away first, and goes.
    let mut pipe = guard.stdin.take().unwrap();
    pipe.write_all(b"d").unwrap();
    drop(pipe);
    assert!(guard.wait().unwrap().success());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(processes_with("sleep 3169").len(), 2, "it ended nothing");
    // SAFETY: the tree's leader is held unreaped, so its group is still its own.
    unsafe { libc::killpg(tree.id() as libc::pid_t, libc::SIGKILL) };
    let _ = tree.wait();
}

#[cfg(unix)]
#[test]
fn each_run_has_a_guard_until_the_end_of_the_show() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let source = web(&format!("src=\"{}\" run='sh -c \"sleep 31431\"' {STOP}", nowhere()));
    let (mut yes, mut perms) = (SessionYes::new(), permissions_in(data.path()));
    let mut runs = runs_answered(&source, folder.path(), RunAnswer::Run, &mut yes, &mut perms);
    runs.begin(Instant::now(), &yes, &perms);
    step_for(&mut runs, Duration::from_millis(1600));
    assert_eq!(runs.started(), 1);
    let group = processes_with("sleep 31431");
    assert_eq!(group.len(), 1);
    let pgid = |pid: u32| std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|stat| stat.rsplit(')').next()?.split_whitespace().nth(2)?.parse::<u32>().ok());
    let guards: Vec<u32> = processes_with(&format!("{APP} {GUARD_ARG}")).into_iter().filter(|guard| pgid(*guard) == pgid(group[0])).collect();
    assert_eq!(guards.len(), 1, "the run's guard is in its group");
    runs.end();
    assert!(processes_with("sleep 31431").is_empty());
    assert_eq!(marker_lines(folder.path()), 1, "the stop ran");
    assert!(within(Duration::from_secs(2), || !guards.iter().any(|guard| std::path::Path::new(&format!("/proc/{guard}")).exists())), "the guard went with the show");
}
