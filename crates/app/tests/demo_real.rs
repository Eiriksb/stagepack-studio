//! The example talk's demo, run by a real Docker or Podman. It is ignored: the owner runs it by
//! hand, with `STUDIO_REAL_ENGINE=1`, and it reads the `PATH` for an engine only then.
//!
//! `STUDIO_REAL_ENGINE=1 scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test demo_real -- --ignored`
//!
//! It builds `fixtures/demo/demo/Containerfile` (which needs to reach `alpine:3.20`, online the
//! first time), starts a container, runs `echo hi` in it, and removes the container and the
//! image tag it made, whatever happens (a tag that was there before it is left).

use stagepack_studio::demo::container::Container;
use stagepack_studio::demo::engine::{self, Engine};
use stagepack_studio::demo::jobs;
use stagepack_studio::demo::recipe::Recipe;
use stagepack_studio::document::TalkPlace;
use stagepack_studio::workspace_view::Meter;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Takes the tag away when the test ends, as it ends, unless it was there before the test: the
/// owner's own *Prepare demo* of `fixtures/demo` makes the same tag, which is left as it was.
struct Tag<'a> {
    engine: &'a Engine,
    tag: String,
    there_before: bool,
}

impl<'a> Tag<'a> {
    fn new(engine: &'a Engine, tag: String) -> Tag<'a> {
        let there_before = jobs::ready(engine, &tag);
        Tag { engine, tag, there_before }
    }
}

impl Drop for Tag<'_> {
    fn drop(&mut self) {
        if !self.there_before {
            let _ = self.engine.run_to_end(&["rmi", "-f", &self.tag], &AtomicBool::new(false), Duration::from_secs(60));
        }
    }
}

#[test]
#[ignore = "runs a real Docker or Podman: STUDIO_REAL_ENGINE=1, by hand"]
fn a_real_engine_runs_the_example_demo() {
    assert_eq!(std::env::var("STUDIO_REAL_ENGINE").as_deref(), Ok("1"), "set STUDIO_REAL_ENGINE=1 to run this test");
    let talk = tempfile::tempdir().unwrap();
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/demo"), talk.path());
    let folder = talk.path().canonicalize().unwrap();
    let engine = engine::find(Some(&folder)).expect("Docker or Podman, running");
    let recipe = Recipe::find(&folder).unwrap().expect("the example has a recipe");
    let _tag = Tag::new(&engine, recipe.tag());
    jobs::prepare(&engine, &recipe, &Meter::default()).expect("the build");
    assert!(jobs::ready(&engine, &recipe.tag()), "the image is there after the build");
    let place = TalkPlace::Folder(folder);
    let container = Container::start(&engine, &recipe.tag(), &place, &AtomicBool::new(false)).expect("the container starts");
    let name = container.name().to_string();
    let said = engine.run_to_end(&["exec", &name, "echo", "hi"], &AtomicBool::new(false), Duration::from_secs(60));
    // Taken away before anything is asserted.
    let removed = container.remove();
    let said = said.expect("exec ran");
    assert!(said.status.success(), "echo hi ran in the container");
    assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), "hi");
    removed.expect("the container is removed");
    let listed = engine.run_to_end(&["ps", "-a", "-q", "--filter", &format!("name={name}")], &AtomicBool::new(false), Duration::from_secs(60)).unwrap();
    assert!(String::from_utf8_lossy(&listed.stdout).trim().is_empty(), "no container is left");
}

fn copy(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
