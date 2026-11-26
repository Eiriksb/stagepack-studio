//! Finding Docker or Podman, and running its command line, with a stand-in engine.

#[path = "support/engine.rs"]
mod engine_support;

use stagepack_studio::demo::engine::{self, EngineKind};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Tests that set the engine the test build looks for take turns.
static HOOK: Mutex<()> = Mutex::new(());

const NO_ENGINE: &str = "This demo needs Docker or Podman.";
const STOPPED: &str = "Docker or Podman is installed but isn't running. Start it, then try again.";
const TOO_OLD: &str = "This demo needs Docker 20.10 or Podman 4.0 or newer.";

/// A folder with a copy of the stand-in engine in it called `name`, reporting `version`.
fn engine_dir(root: &Path, folder: &str, name: &str, version: &str) -> PathBuf {
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(if cfg!(windows) { format!("{name}.exe") } else { name.to_string() });
    std::fs::copy(engine_support::fake_engine(), &file).unwrap();
    // Another test's child may hold the copy's write handle for a moment, and a file open for
    // writing can't be run ("text file busy"): wait until it can.
    for _ in 0..200 {
        if std::process::Command::new(&file).output().is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::write(dir.join("fake-engine-version"), version).unwrap();
    dir
}

fn path_of(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).unwrap()
}

#[test]
fn docker_is_found_before_podman() {
    let root = tempfile::tempdir().unwrap();
    let d = engine_dir(root.path(), "d", "docker", "27.1.0");
    let p = engine_dir(root.path(), "p", "podman", "5.0.0");
    let found = engine::find_with_path(Some(&path_of(&[&p, &d]))).unwrap();
    assert_eq!(found.kind, EngineKind::Docker);
    assert_eq!(found.version, "27.1.0");
    assert_eq!(found.path.parent().unwrap(), d);
}

#[test]
fn podman_is_used_without_docker() {
    let root = tempfile::tempdir().unwrap();
    let p = engine_dir(root.path(), "p", "podman", "5.0.0");
    let found = engine::find_with_path(Some(&path_of(&[&p]))).unwrap();
    assert_eq!(found.kind, EngineKind::Podman);
    assert_eq!(found.version, "5.0.0");
}

#[test]
fn no_engine_says_this_demo_needs_docker_or_podman() {
    let root = tempfile::tempdir().unwrap();
    let empty = root.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert_eq!(engine::find_with_path(Some(&path_of(&[&empty]))).unwrap_err(), NO_ENGINE);
    assert_eq!(engine::find_with_path(None).unwrap_err(), NO_ENGINE);
}

#[test]
fn a_stopped_engine_says_start_it() {
    let root = tempfile::tempdir().unwrap();
    let d = engine_dir(root.path(), "d", "docker", "27.1.0");
    std::fs::write(d.join("fake-engine-down"), "1").unwrap();
    assert_eq!(engine::find_with_path(Some(&path_of(&[&d]))).unwrap_err(), STOPPED);
}

#[test]
fn an_old_engine_says_which_versions() {
    let root = tempfile::tempdir().unwrap();
    for (name, version, ok) in [
        ("docker", "19.03.15", false),
        ("docker", "20.10.0", true),
        ("docker", "20.10.24+dfsg", true),
        ("docker", "20.9.9", false),
        ("podman", "3.4.7", false),
        ("podman", "4.0.0", true),
        ("podman", "4.9.3", true),
    ] {
        let dir = engine_dir(root.path(), &format!("{name}-{version}"), name, version);
        let result = engine::find_with_path(Some(&path_of(&[&dir])));
        if ok {
            assert_eq!(result.unwrap().version, version, "{name} {version}");
        } else {
            assert_eq!(result.unwrap_err(), TOO_OLD, "{name} {version}");
        }
    }
}

#[test]
fn an_engine_inside_the_talk_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let talk = root.path().join("talk");
    let d = engine_dir(&talk, "bin", "docker", "27.1.0");
    let talk = talk.canonicalize().unwrap();
    let err = engine::find_in(Some(&talk), Some(&path_of(&[&d]))).unwrap_err();
    assert!(err.contains("comes with this talk"), "{err}");
    // The same engine is fine for a talk that doesn't hold it.
    let other = root.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    assert!(engine::find_in(Some(&other.canonicalize().unwrap()), Some(&path_of(&[&d]))).is_ok());
}

#[test]
fn a_test_build_never_finds_the_real_engine() {
    let _turn = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    assert!(std::env::var_os("STUDIO_REAL_ENGINE").is_none());
    engine::use_for_tests(None);
    assert_eq!(engine::find(None).unwrap_err(), NO_ENGINE);
}

#[test]
fn the_test_hook_names_the_engine_find_returns() {
    let _turn = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    let root = tempfile::tempdir().unwrap();
    let d = engine_dir(root.path(), "d", "docker", "27.1.0");
    let p = engine_dir(root.path(), "p", "podman", "5.0.0");
    engine::use_for_tests(Some(d.join(if cfg!(windows) { "docker.exe" } else { "docker" })));
    assert_eq!(engine::find(None).unwrap().kind, EngineKind::Docker);
    engine::use_for_tests(Some(p.join(if cfg!(windows) { "podman.exe" } else { "podman" })));
    assert_eq!(engine::find(None).unwrap().kind, EngineKind::Podman);
    engine::use_for_tests(None);
}

#[test]
fn run_to_end_stops_within_a_second_on_cancel() {
    let root = tempfile::tempdir().unwrap();
    let d = engine_dir(root.path(), "d", "docker", "27.1.0");
    std::fs::write(d.join("fake-engine-build-ms"), "20000").unwrap();
    let found = engine::find_with_path(Some(&path_of(&[&d]))).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let result = found.run_to_end(&["build", "-t", "x", "."], &stop, Duration::from_secs(60));
    canceller.join().unwrap();
    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_millis(1200), "took {:?}", started.elapsed());
}

#[test]
fn run_to_end_stops_at_the_limit_and_otherwise_returns_the_output() {
    let root = tempfile::tempdir().unwrap();
    let d = engine_dir(root.path(), "d", "docker", "27.1.0");
    let found = engine::find_with_path(Some(&path_of(&[&d]))).unwrap();
    let stop = AtomicBool::new(false);
    let output = found.run_to_end(&["version"], &stop, Duration::from_secs(10)).unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "27.1.0");
    std::fs::write(d.join("fake-engine-build-ms"), "20000").unwrap();
    let started = Instant::now();
    assert!(found.run_to_end(&["build", "-t", "x", "."], &stop, Duration::from_millis(300)).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn the_stand_in_runs_exec_in_the_mounted_folder() {
    let root = tempfile::tempdir().unwrap();
    let d = engine_dir(root.path(), "d", "docker", "27.1.0");
    let talk = root.path().join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    std::fs::write(talk.join("hello.txt"), "hi").unwrap();
    let state = root.path().join("state");
    let log = root.path().join("log");
    let found = engine::find_with_path(Some(&path_of(&[&d]))).unwrap();
    let mut run = found.command(&["run", "--rm", "-i", "--name", "c1", "--mount", &format!("type=bind,source={},target=/talk", talk.display()), "-w", "/talk", "--entrypoint", "cat", "img"]);
    run.env("FAKE_ENGINE_STATE", &state).env("FAKE_ENGINE_LOG", &log).stdin(std::process::Stdio::piped());
    let mut child = run.spawn().unwrap();
    let inspect = |expected: &str| {
        let mut waited = 0;
        loop {
            let out = found.command(&["inspect", "-f", "{{.State.Running}}", "c1"]).env("FAKE_ENGINE_STATE", &state).output().unwrap();
            if String::from_utf8_lossy(&out.stdout).trim() == expected || waited > 100 {
                return String::from_utf8_lossy(&out.stdout).trim().to_string();
            }
            waited += 1;
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    assert_eq!(inspect("true"), "true");
    let out = found.command(&["exec", "-it", "-w", "/talk", "-e", "TERM=xterm-256color", "-e", "FOO=bar", "c1", "sh", "-c", "cat hello.txt; echo $FOO"]).env("FAKE_ENGINE_STATE", &state).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "hibar\n");
    drop(child.stdin.take());
    child.wait().unwrap();
    assert_eq!(inspect("false"), "false");
    let log = std::fs::read_to_string(&log).unwrap();
    assert!(log.lines().next().unwrap().starts_with("[\"run\",\"--rm\""));
}

#[test]
fn a_hooked_engine_inside_the_talk_is_refused() {
    let _turn = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    let root = tempfile::tempdir().unwrap();
    let talk = root.path().join("talk");
    let d = engine_dir(&talk, "bin", "docker", "27.1.0");
    let outside = engine_dir(root.path(), "out", "docker", "27.1.0");
    let name = if cfg!(windows) { "docker.exe" } else { "docker" };
    let talk = talk.canonicalize().unwrap();
    engine::use_for_tests(Some(d.join(name)));
    let err = engine::find(Some(&talk)).unwrap_err();
    assert!(err.contains("comes with this talk"), "{err}");
    assert!(engine::find(None).is_ok());
    engine::use_for_tests(Some(outside.join(name)));
    assert!(engine::find(Some(&talk)).is_ok());
    engine::use_for_tests(None);
}

#[cfg(unix)]
#[test]
fn run_to_end_stops_on_cancel_when_a_grandchild_holds_the_pipes() {
    let root = tempfile::tempdir().unwrap();
    let d = engine_dir(root.path(), "d", "docker", "27.1.0");
    let found = engine::find_with_path(Some(&path_of(&[&d]))).unwrap();
    std::fs::write(d.join("fake-engine-linger"), "1").unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let result = found.run_to_end(&["image", "inspect", "x"], &stop, Duration::from_secs(60));
    canceller.join().unwrap();
    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(1), "took {:?}", started.elapsed());
}
