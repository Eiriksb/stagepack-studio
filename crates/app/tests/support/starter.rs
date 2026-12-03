//! The starter talk of `fixtures/starter`, copied with the starter set's components, and the
//! program run on it with permission to build them.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The starter set, as kept in `fixtures/components`, which the guide quotes.
const STARTER_SET: [&str; 4] = ["kicker.rs", "chip.rs", "card.rs", "steps.rs"];

/// A copy of the starter talk in `dir/starter`, with the starter set in its `components` folder.
pub fn starter_talk(dir: &Path) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let talk = dir.join("starter");
    std::fs::create_dir_all(talk.join("components")).unwrap();
    std::fs::copy(fixtures.join("starter/slides.md"), talk.join("slides.md")).unwrap();
    for file in STARTER_SET {
        std::fs::copy(fixtures.join("components/components").join(file), talk.join("components").join(file)).unwrap();
    }
    talk
}

/// Says, in the app's own file inside `home`, that `talk` is always built.
pub fn always_build(home: &Path, talk: &Path) {
    let kept = home.join("data/stagepack-studio");
    std::fs::create_dir_all(&kept).unwrap();
    let canonical = talk.canonicalize().unwrap();
    std::fs::write(kept.join("build-permissions.json"), serde_json::json!({ "always_build": [canonical] }).to_string()).unwrap();
}

/// Whether this run has the compiler bundle, as the program finds it.
pub fn bundled() -> bool {
    std::env::var_os("STUDIO_BUNDLE").is_some() && slides_components::Bundle::find().is_some()
}

/// Runs the program with `args`, its folders for data, cache and settings inside `home`, and no
/// display to open a window on.
pub fn run(args: &[&str], home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_stagepack-studio"))
        .args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("the program runs")
}
