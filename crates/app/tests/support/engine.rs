//! Finding the stand-in engine for the tests that use a container engine.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The stand-in engine, found in the target folder beside the test's own program, or built there once.
pub fn fake_engine() -> PathBuf {
    static ENGINE: OnceLock<PathBuf> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let exe = std::env::current_exe().unwrap();
            let target = exe.parent().and_then(Path::parent).unwrap().to_path_buf();
            let engine = target.join(if cfg!(windows) { "fake-engine.exe" } else { "fake-engine" });
            let release = target.file_name().is_some_and(|name| name == "release");
            let mut build = std::process::Command::new(std::env!("CARGO"));
            build.args(["build", "-p", "fake-engine"]);
            if release {
                build.arg("--release");
            }
            let status = build.status().expect("cargo can be run");
            assert!(status.success(), "the stand-in engine couldn't be built");
            assert!(engine.is_file(), "no stand-in engine at {}", engine.display());
            engine
        })
        .clone()
}
