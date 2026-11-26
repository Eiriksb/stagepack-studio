//! The one question a talk's container needs, "Run this talk's demo?": what it shows, what each
//! answer does, and that nothing reaches the engine before it is answered.
#![cfg(unix)]

#[path = "support/engine.rs"]
mod engine_support;
#[path = "support/typing.rs"]
mod typing;

use std::path::Path;
use std::sync::Mutex;

use typing::*;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use stagepack_studio::demo::ask::{
    Before, DEMO_ALWAYS_ID, DEMO_ASK_ID, DEMO_FROM_ID, DEMO_NETWORK, DEMO_NO_ID, DEMO_RECIPE_ID, DEMO_RECIPE_LINE_ID, DEMO_SEES_TALK, DEMO_SIZE_ID,
    DEMO_TITLE, DEMO_TITLE_ID, DEMO_UNCHECKED, DEMO_YES_ID,
};
use stagepack_studio::demo::engine;
use stagepack_studio::demo::recipe::Recipe;
use stagepack_studio::live_terminal::{Decision, RUN_ASK_ID, RUN_YES_ID, RunPermissions};

/// Tests that set the stand-in engine's environment take turns.
static ENVIRONMENT: Mutex<()> = Mutex::new(());

const RECIPE: &str = "FROM alpine:3.20\nRUN echo one\nFROM scratch AS two\nCOPY a /a\n";

fn write_recipe(folder: &Path, text: &str) -> Recipe {
    std::fs::create_dir_all(folder.join("demo")).unwrap();
    std::fs::write(folder.join("demo/Containerfile"), text).unwrap();
    Recipe::find(folder).unwrap().unwrap()
}

/// A window on a folder talk with a recipe, remembering in a scratch file.
fn demo_window(cx: &mut TestAppContext) -> (Typing, Recipe, tempfile::TempDir) {
    let typing = open(cx, "# T\n");
    let recipe = write_recipe(typing._folder.path(), RECIPE);
    let scratch = tempfile::tempdir().unwrap();
    let permissions = RunPermissions::load(scratch.path().join("terminal-permissions.json"));
    typing.view.update(cx, |view, _| view.set_run_permissions_for_test(permissions));
    (typing, recipe, scratch)
}

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn load(archive: &str) -> Before {
    Before::Load { archive: archive.to_string(), bytes: 123_456_789 }
}

fn ask(typing: &Typing, cx: &mut TestAppContext, recipe: &Recipe, before: Before) -> bool {
    ask_with(typing, cx, recipe, before, None)
}

fn ask_with(typing: &Typing, cx: &mut TestAppContext, recipe: &Recipe, before: Before, in_place: Option<&str>) -> bool {
    let asked = cx
        .update_window(typing.handle, |_, window, cx| typing.view.update(cx, |view, cx| view.ask_for_demo(recipe, before, in_place, window, cx)))
        .unwrap();
    typing.settle(cx);
    asked
}

fn decision(typing: &Typing, cx: &mut TestAppContext, recipe: &Recipe) -> Decision {
    decision_of(typing, cx, recipe, &Before::Start, None)
}

fn decision_of(typing: &Typing, cx: &mut TestAppContext, recipe: &Recipe, before: &Before, in_place: Option<&str>) -> Decision {
    cx.read(|cx| typing.view.read(cx).demo_decision(recipe, before, in_place, cx))
}

fn showing(typing: &Typing, cx: &mut TestAppContext, id: &'static str) -> bool {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|found| found.visible())
    })
}

fn label(typing: &Typing, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).and_then(|found| found.label().map(str::to_string))
    })
}

fn froms(typing: &Typing, cx: &mut TestAppContext) -> Vec<String> {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        (0..20usize).map_while(|n| window.try_find((DEMO_FROM_ID, n)).and_then(|line| line.label().map(str::to_string))).collect()
    })
}

fn lines(typing: &Typing, cx: &mut TestAppContext) -> Vec<String> {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        (0..30usize).filter_map(|n| window.try_find((stagepack_studio::demo::ask::DEMO_LINE_ID, n)).and_then(|l| l.label().map(str::to_string))).collect()
    })
}

fn click(typing: &Typing, cx: &mut TestAppContext, id: &'static str) {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
    typing.settle(cx);
}

#[gpui_kit::test]
fn the_question_shows_from_and_the_recipe_before_a_build(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Before::Build));
    assert_eq!(label(&typing, cx, DEMO_TITLE_ID).as_deref(), Some(DEMO_TITLE));
    assert_eq!(DEMO_TITLE, "Run this talk's demo?");
    assert_eq!(froms(&typing, cx), vec!["FROM alpine:3.20".to_string(), "FROM scratch AS two".to_string()]);
    assert_eq!(label(&typing, cx, DEMO_RECIPE_ID).as_deref(), Some(RECIPE), "the whole recipe");
    assert!(label(&typing, cx, DEMO_SIZE_ID).is_none());
    assert_eq!(DEMO_NETWORK, "It can use the network.");
    assert_eq!(DEMO_SEES_TALK, "It sees this talk's folder as /talk.");
    let all = lines(&typing, cx);
    assert!(!all.contains(&DEMO_UNCHECKED.to_string()), "only a load says it");
    assert!(all.contains(&DEMO_NETWORK.to_string()) && all.contains(&DEMO_SEES_TALK.to_string()), "{all:?}");
}

#[gpui_kit::test]
fn the_question_shows_the_size_before_a_load(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, load(A)));
    // Whole megabytes, as the paste question says them.
    assert_eq!(label(&typing, cx, DEMO_SIZE_ID).as_deref(), Some("The packed image is 123 MB."));
    assert!(label(&typing, cx, DEMO_RECIPE_ID).is_none(), "a load shows the size, not the recipe");
    assert_eq!(DEMO_UNCHECKED, "This image was built on another computer, and can't be checked against its recipe.");
    assert!(lines(&typing, cx).contains(&DEMO_UNCHECKED.to_string()), "the load question says it can't be checked");
    assert_eq!(froms(&typing, cx).len(), 2);
    click(&typing, cx, DEMO_NO_ID);

    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Before::Start));
    assert!(label(&typing, cx, DEMO_RECIPE_ID).is_none());
    assert!(label(&typing, cx, DEMO_SIZE_ID).is_none());
    assert_eq!(froms(&typing, cx).len(), 2);
}

#[gpui_kit::test]
fn dont_run_is_the_default_and_nothing_reaches_the_engine(cx: &mut TestAppContext) {
    let turn = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let log = scratch.path().join("log");
    // SAFETY: tests that set these take their turn on `ENVIRONMENT`.
    unsafe {
        std::env::set_var("FAKE_ENGINE_LOG", &log);
        std::env::set_var("FAKE_ENGINE_STATE", scratch.path().join("state"));
    }
    engine::use_for_tests(Some(engine_support::fake_engine()));
    let logged = || std::fs::read_to_string(&log).unwrap_or_default();

    let (typing, recipe, _kept) = demo_window(cx);
    assert_eq!(decision(&typing, cx, &recipe), Decision::Ask);

    // Don't run, by its button.
    assert!(ask(&typing, cx, &recipe, Before::Build));
    click(&typing, cx, DEMO_NO_ID);
    assert!(!showing(&typing, cx, DEMO_ASK_ID));
    assert_eq!(decision(&typing, cx, &recipe), Decision::Refused);
    assert_eq!(logged(), "", "not even a version probe");

    // Escape, and Enter on the default, are no too.
    for key in ["escape", "enter"] {
        let (typing, recipe, _kept) = demo_window(cx);
        assert!(ask(&typing, cx, &recipe, Before::Start));
        cx.simulate_keystrokes(typing.handle, key);
        cx.run_until_parked();
        typing.settle(cx);
        assert!(!showing(&typing, cx, DEMO_ASK_ID), "{key}");
        assert_eq!(decision(&typing, cx, &recipe), Decision::Refused, "{key}");
    }
    assert_eq!(logged(), "");

    // The log works: a probe of the engine shows in it.
    engine::find(None).unwrap();
    assert!(logged().contains("version"), "{:?}", logged());
    engine::use_for_tests(None);
    drop(turn);
}

#[gpui_kit::test]
fn a_dialog_already_open_means_nothing_is_asked(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Before::Build));
    assert!(!ask(&typing, cx, &recipe, Before::Build), "one dialog at a time");
    assert_eq!(decision(&typing, cx, &recipe), Decision::Ask, "nothing was recorded");
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(decision(&typing, cx, &recipe), Decision::Run);
    assert!(!showing(&typing, cx, RUN_ASK_ID));
}

#[gpui_kit::test]
fn always_is_offered_for_a_folder_only(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Before::Build));
    assert!(showing(&typing, cx, DEMO_ALWAYS_ID));
    click(&typing, cx, DEMO_NO_ID);

    let packed = open_packed(cx, "# T\n");
    assert!(ask(&packed, cx, &recipe, load(A)));
    assert!(showing(&packed, cx, DEMO_YES_ID));
    assert!(!showing(&packed, cx, DEMO_ALWAYS_ID));
    click(&packed, cx, DEMO_YES_ID);
    assert_eq!(decision_of(&packed, cx, &recipe, &load(A), None), Decision::Run, "this session");
}

#[gpui_kit::test]
fn always_is_remembered_by_folder_and_hash(cx: &mut TestAppContext) {
    let (typing, recipe, scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Before::Build));
    click(&typing, cx, DEMO_ALWAYS_ID);
    assert_eq!(decision(&typing, cx, &recipe), Decision::Run);

    // A new window on the same folder, with the same permissions file, doesn't ask.
    let again = open_folder_of(cx, &typing);
    let permissions = RunPermissions::load(scratch.path().join("terminal-permissions.json"));
    again.view.update(cx, |view, _| view.set_run_permissions_for_test(permissions));
    assert_eq!(decision(&again, cx, &recipe), Decision::Run, "the yes survives a new window");

    // One byte changed in the recipe is another hash: ask again.
    let changed = write_recipe(typing._folder.path(), &RECIPE.replace("one", "onf"));
    assert_ne!(changed.hex(), recipe.hex());
    assert_eq!(decision(&again, cx, &changed), Decision::Ask);

    // Another folder with the same recipe asks too.
    let (other, _same, _s) = demo_window(cx);
    let other_permissions = RunPermissions::load(scratch.path().join("terminal-permissions.json"));
    other.view.update(cx, |view, _| view.set_run_permissions_for_test(other_permissions));
    assert_eq!(decision(&other, cx, &recipe), Decision::Ask);
}

/// A second window on the folder `first` has open.
fn open_folder_of(cx: &mut TestAppContext, first: &Typing) -> Typing {
    let document = stagepack_studio::document::Document::open(first._folder.path(), slides_engine::Fonts::bundled_only()).unwrap();
    open_document(cx, document, tempfile::tempdir().unwrap(), first._folder.path().join("slides.md"), |_, _| {})
}

#[gpui_kit::test]
fn a_yes_for_the_demo_never_covers_a_host_command(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Before::Build));
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(decision(&typing, cx, &recipe), Decision::Run);
    // A host command, even one named like the demo's, still asks G5's question.
    let command = vec!["sh".to_string()];
    assert_eq!(cx.read(|cx| typing.view.read(cx).run_decision(&command, cx)), Decision::Ask);
    let asked = cx
        .update_window(typing.handle, |_, window, cx| typing.view.update(cx, |view, cx| view.ask_to_run(command.clone(), window, cx)))
        .unwrap();
    typing.settle(cx);
    assert!(asked);
    assert!(showing(&typing, cx, RUN_ASK_ID));
    assert!(!showing(&typing, cx, DEMO_ASK_ID));
}

#[gpui_kit::test]
fn a_recipe_yes_does_not_cover_a_load_and_a_load_yes_is_for_one_archive(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Before::Build));
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(decision_of(&typing, cx, &recipe, &Before::Start, None), Decision::Run);
    assert_eq!(decision_of(&typing, cx, &recipe, &load(A), None), Decision::Ask, "a build yes never covers a load");

    assert!(ask(&typing, cx, &recipe, load(A)));
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(decision_of(&typing, cx, &recipe, &load(A), None), Decision::Run);
    // One byte of the archive differs: ask again.
    assert_eq!(decision_of(&typing, cx, &recipe, &load(B), None), Decision::Ask);

    // A start may go on under the load's yes for the archive in place, and not another's.
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, load(A)));
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(decision_of(&typing, cx, &recipe, &Before::Start, Some(A)), Decision::Run);
    assert_eq!(decision_of(&typing, cx, &recipe, &Before::Start, Some(B)), Decision::Ask);
    assert_eq!(decision_of(&typing, cx, &recipe, &Before::Start, None), Decision::Ask, "and not a start of a build");
    assert_eq!(decision_of(&typing, cx, &recipe, &Before::Build, None), Decision::Ask);
}

#[gpui_kit::test]
fn always_for_a_load_is_kept_for_the_archive_too(cx: &mut TestAppContext) {
    let (typing, recipe, scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, load(A)));
    click(&typing, cx, DEMO_ALWAYS_ID);
    let again = open_folder_of(cx, &typing);
    let permissions = RunPermissions::load(scratch.path().join("terminal-permissions.json"));
    again.view.update(cx, |view, _| view.set_run_permissions_for_test(permissions));
    assert_eq!(decision_of(&again, cx, &recipe, &load(A), None), Decision::Run);
    assert_eq!(decision_of(&again, cx, &recipe, &load(B), None), Decision::Ask, "another archive");
    assert_eq!(decision_of(&again, cx, &recipe, &Before::Build, None), Decision::Ask, "a load yes is not a build yes");
    assert_eq!(decision_of(&again, cx, &recipe, &Before::Start, None), Decision::Ask);
}

#[gpui_kit::test]
fn dont_run_has_the_keyboard_and_a_host_yes_is_not_a_demo_yes(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Before::Build));
    let focused = typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.find(DEMO_NO_ID).focused()
    });
    assert_eq!(focused, Some(true), "Don't run has the keyboard");
    click(&typing, cx, DEMO_NO_ID);

    // A yes to a host command, the talk's own `sh`, does not make the demo Run.
    let (typing, recipe, _scratch) = demo_window(cx);
    let command = vec!["sh".to_string()];
    let asked = cx
        .update_window(typing.handle, |_, window, cx| typing.view.update(cx, |view, cx| view.ask_to_run(command.clone(), window, cx)))
        .unwrap();
    typing.settle(cx);
    assert!(asked);
    click(&typing, cx, RUN_YES_ID);
    assert_eq!(cx.read(|cx| typing.view.read(cx).run_decision(&command, cx)), Decision::Run);
    assert_eq!(decision(&typing, cx, &recipe), Decision::Ask);
}

#[gpui_kit::test]
fn long_lines_wrap_and_a_crlf_recipe_shows_plainly(cx: &mut TestAppContext) {
    let long = format!("FROM {}", "x".repeat(195));
    let text = format!("{long}\r\n\r\nRUN echo hi\r\n");
    let typing = open(cx, "# T\n");
    let recipe = write_recipe(typing._folder.path(), &text);
    assert!(ask(&typing, cx, &recipe, Before::Build));
    let (ask_width, from_width, from_height, one_line) = typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        let ask = window.find(DEMO_ASK_ID).bounds();
        let from = window.find((DEMO_FROM_ID, 0usize)).bounds();
        let run = window.find((DEMO_RECIPE_LINE_ID, 2usize)).bounds();
        (f32::from(ask.size.width), f32::from(from.size.width), f32::from(from.size.height), f32::from(run.size.height))
    });
    assert!(from_width <= ask_width, "a long FROM line stays inside the dialog ({from_width} > {ask_width})");
    assert!(from_height > one_line * 1.5, "and wraps ({from_height} vs a line of {one_line})");
    let shown: Vec<String> = typing.with_window(cx, |window, _| {
        (0..10usize).map_while(|n| window.try_find((DEMO_RECIPE_LINE_ID, n)).and_then(|l| l.label().map(str::to_string))).collect()
    });
    assert_eq!(shown, vec![long.clone(), String::new(), "RUN echo hi".to_string(), String::new()], "no \\r on any line, and the blank line is there");
    // The blank line takes room to be seen.
    let blank = typing.with_window(cx, |window, _| f32::from(window.find((DEMO_RECIPE_LINE_ID, 1usize)).bounds().size.height));
    assert!(blank > 0.0);
    // The long line is whole.
    assert_eq!(froms(&typing, cx), vec![long]);
}

// ---------------------------------------------------------------------------------------------
// Prepare demo, Pack for travel, and loading a packed image, with the stand-in engine.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::Action;
use slides_engine::{DEMO_IMAGE, FolderFiles, TalkFiles as _};
use stagepack_studio::demo::jobs::{self, NO_RECIPE, NOT_PREPARED, PACKED, PREPARED};
use stagepack_studio::demo::recipe::{NOT_THE_RECIPES_IMAGE, OUT_OF_DATE, Packed, STOPPED};
use stagepack_studio::workspace_view::{
    CANCEL_PROGRESS_ID, DEMO_BAR_ID, DEMO_BAR_SAYS_ID, FILE_MENU_ID, Meter, PACK_DEMO_ITEM_ID, PREPARE_DEMO_ID, PREPARE_DEMO_ITEM_ID,
    PROGRESS_ID, PackDemo, PrepareDemo, RESET_DEMO_ITEM_ID,
};

/// The stand-in engine, a copy of it of this test's own as `docker`, with its log and its state
/// in a scratch folder, for as long as this is held. Tests that use it take turns.
struct Stand {
    dir: tempfile::TempDir,
    engine: PathBuf,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl Stand {
    /// With `settings`, sidecar files beside the copy (`("build-ms", "20000")`).
    fn new(settings: &[(&str, &str)]) -> Stand {
        let turn = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let engine = bin.join("docker");
        std::fs::copy(engine_support::fake_engine(), &engine).unwrap();
        // A copy still open for writing elsewhere can't be run ("text file busy"): wait until it can.
        for _ in 0..200 {
            if std::process::Command::new(&engine).output().is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        for (name, value) in settings {
            std::fs::write(bin.join(format!("fake-engine-{name}")), value).unwrap();
        }
        // SAFETY: tests that set these take their turn on `ENVIRONMENT`.
        unsafe {
            std::env::set_var("FAKE_ENGINE_LOG", dir.path().join("log"));
            std::env::set_var("FAKE_ENGINE_STATE", dir.path().join("state"));
        }
        engine::use_for_tests(Some(engine.clone()));
        std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
        stagepack_studio::demo::recipe::use_scratch_for_tests(Some(dir.path().join("scratch")));
        Stand { dir, engine, _turn: turn }
    }

    /// What the demo's scratch folder still holds.
    fn scratch_left(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.dir.path().join("scratch")).unwrap().map(|entry| entry.unwrap().path()).collect()
    }

    /// The id the engine has for `tag`, if it has it.
    fn id_of(&self, tag: &str) -> Option<String> {
        self.lines().into_iter().find(|(known, _)| known == tag).map(|(_, id)| id)
    }

    fn lines(&self) -> Vec<(String, String)> {
        std::fs::read_to_string(self.dir.path().join("state/images"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.split_once(' ').map(|(tag, id)| (tag.to_string(), id.to_string())))
            .collect()
    }

    /// Each command line the engine was run with, in order.
    fn logged(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.dir.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn ran(&self, word: &str) -> bool {
        self.logged().iter().any(|args| args.first().is_some_and(|first| first == word))
    }

    fn images(&self) -> Vec<String> {
        self.lines().into_iter().map(|(tag, _)| tag).collect()
    }

    fn has_image(&self, tag: &str) -> bool {
        self.images().iter().any(|known| known == tag)
    }

    /// The engine has `tag`, as if it had been built.
    fn add_image(&self, tag: &str) {
        self.add_image_with_id(tag, &format!("sha256:built-{tag}"));
    }

    /// The engine has `tag`, as the image `id`.
    fn add_image_with_id(&self, tag: &str, id: &str) {
        std::fs::create_dir_all(self.dir.path().join("state")).unwrap();
        let mut all = self.lines();
        all.retain(|(known, _)| known != tag);
        all.push((tag.to_string(), id.to_string()));
        let text: String = all.iter().map(|(tag, id)| format!("{tag} {id}\n")).collect();
        std::fs::write(self.dir.path().join("state/images"), text).unwrap();
    }

    fn forget_images(&self) {
        let _ = std::fs::remove_file(self.dir.path().join("state/images"));
    }

    /// What the engine's `save` prints for `tag`, run with no log.
    fn save_bytes(&self, tag: &str) -> Vec<u8> {
        let out = std::process::Command::new(&self.engine)
            .args(["save", tag])
            .env_remove("FAKE_ENGINE_LOG")
            .env("FAKE_ENGINE_SAVE_MS", "0")
            .output()
            .unwrap();
        assert!(out.status.success());
        out.stdout
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        // What a cancelled job tidies away afterwards ends before the next test's engine is set.
        let end = Instant::now() + Duration::from_secs(10);
        while jobs::cleanups_running() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        engine::use_for_tests(None);
        stagepack_studio::demo::recipe::use_scratch_for_tests(None);
    }
}

/// A tar of `entries`, in the ustar form an engine's `save` writes.
fn tar_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, bytes) in entries {
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..108].copy_from_slice(b"0000644\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        header[124..136].copy_from_slice(format!("{:011o}\0", bytes.len()).as_bytes());
        header[136..148].copy_from_slice(b"00000000000\0");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        header[148..156].copy_from_slice(b"        ");
        let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(bytes);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.extend_from_slice(&[0u8; 1024]);
    out
}

/// A packed image, compressed, whose manifest names `tags`.
fn image_archive(tags: &[&str]) -> Vec<u8> {
    let manifest = serde_json::json!([{ "Config": "config.json", "RepoTags": tags, "Layers": ["layer.tar"] }]).to_string();
    compressed(&tar_of(&[("manifest.json", manifest.as_bytes()), ("config.json", br#"{"id":"sha256:loaded"}"#), ("layer.tar", &[7u8; 2048])]))
}

/// Writes `archive` into the folder talk at `folder` as its packed image, for `recipe`.
fn put_image(folder: &Path, recipe: &Recipe, archive: &[u8]) {
    std::fs::write(folder.join("demo/image.tar.zst"), archive).unwrap();
    std::fs::write(folder.join("demo/image.json"), image_json(&recipe.hex(), archive.len())).unwrap();
}

/// A talk folder with `recipe` in it, and its packed image files if given, opened in a window
/// that remembers in a scratch file.
fn talk_with(cx: &mut TestAppContext, recipe: &str, image: Option<(&[u8], &str)>) -> (Typing, Recipe, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), "# T\n").unwrap();
    let found = write_recipe(folder.path(), recipe);
    if let Some((archive, json)) = image {
        std::fs::write(folder.path().join("demo/image.tar.zst"), archive).unwrap();
        std::fs::write(folder.path().join("demo/image.json"), json).unwrap();
    }
    let typing = open_folder(cx, folder, None);
    let scratch = tempfile::tempdir().unwrap();
    let permissions = RunPermissions::load(scratch.path().join("terminal-permissions.json"));
    typing.view.update(cx, |view, _| view.set_run_permissions_for_test(permissions));
    (typing, found, scratch)
}

/// A packed talk, `talk.sptx`, made from a folder with `recipe` in it.
fn packed_with(cx: &mut TestAppContext, recipe: &str) -> (Typing, Recipe) {
    let folder = tempfile::tempdir().unwrap();
    let unpacked = folder.path().join("talk");
    std::fs::create_dir_all(&unpacked).unwrap();
    std::fs::write(unpacked.join("slides.md"), "# Packed\n").unwrap();
    let found = write_recipe(&unpacked, recipe);
    let file = folder.path().join("talk.sptx");
    slides_engine::pack_folder(&unpacked, &file, "test").unwrap();
    let talk = stagepack_studio::document::Document::open_packed(&file, slides_engine::Fonts::bundled_only()).unwrap();
    (open_document(cx, talk, folder, file, |_, _| {}), found)
}

fn image_json(recipe: &str, bytes: usize) -> String {
    format!(r#"{{"recipe":"{recipe}","bytes":{bytes}}}"#)
}

fn compressed(bytes: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
}

fn decompressed(bytes: &[u8]) -> Vec<u8> {
    use std::io::Read as _;
    let mut out = Vec::new();
    ruzstd::decoding::StreamingDecoder::new(bytes).unwrap().read_to_end(&mut out).unwrap();
    out
}

fn dispatch(typing: &Typing, cx: &mut TestAppContext, action: impl Action) {
    typing.with_window(cx, |window, cx| window.dispatch_action(action.boxed_clone(), cx));
    typing.settle(cx);
}

/// Lets real time and the test clock pass, drawing, until `done` or `seconds` run out.
fn until(typing: &Typing, cx: &mut TestAppContext, seconds: u64, mut done: impl FnMut(&Typing, &mut TestAppContext) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        typing.settle(cx);
        if done(typing, cx) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
    }
}

/// Asks for `action`, waits for its question, and answers Run.
fn with_yes(typing: &Typing, cx: &mut TestAppContext, action: impl Action) {
    dispatch(typing, cx, action);
    assert!(until(typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)), "the question is asked; status {:?}", typing.status(cx));
    click(typing, cx, DEMO_YES_ID);
}

/// Waits for the demo's work to end, and says what the status line says then.
fn done(typing: &Typing, cx: &mut TestAppContext) -> String {
    assert!(until(typing, cx, 20, |t, cx| !showing(t, cx, PROGRESS_ID) && t.status(cx).is_some()), "the work ends");
    typing.status(cx).unwrap_or_default()
}

fn bar_says(typing: &Typing, cx: &mut TestAppContext) -> Option<String> {
    showing(typing, cx, DEMO_BAR_ID).then(|| label(typing, cx, DEMO_BAR_SAYS_ID)).flatten()
}

fn item_label(typing: &Typing, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click(FILE_MENU_ID, cx);
        window.render_frame(cx);
        let found = window.try_find(id).and_then(|item| item.label().map(str::to_string));
        window.click(FILE_MENU_ID, cx);
        found
    })
}

#[gpui_kit::test]
fn prepare_builds_after_the_yes_with_the_exact_argv(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
    assert!(until(&typing, cx, 10, |t, cx| bar_says(t, cx).is_some()));
    assert_eq!(bar_says(&typing, cx).as_deref(), Some(NOT_PREPARED));
    assert!(showing(&typing, cx, PREPARE_DEMO_ID), "the bar offers Prepare demo");

    dispatch(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)));
    assert!(label(&typing, cx, DEMO_RECIPE_ID).is_some(), "a build shows the recipe");
    assert_eq!(stand.logged(), Vec::<Vec<String>>::new(), "nothing before the yes");
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(done(&typing, cx), PREPARED);

    let tag = recipe.tag();
    let logged = stand.logged();
    let build = logged.iter().find(|args| args[0] == "build").expect("it built");
    assert_eq!(build.len(), 6, "{build:?}");
    assert_eq!(&build[..2], ["build", "-f"]);
    assert_eq!(&build[3..5], ["-t", tag.as_str()]);
    let context = PathBuf::from(&build[5]);
    assert_eq!(PathBuf::from(&build[2]), context.join("Containerfile"));
    assert!(!context.starts_with(typing._folder.path()), "a scratch copy, not the talk's own folder");
    assert!(!context.exists(), "the scratch copy is gone afterwards");
    // Its version is asked first, and whether the image is there before it's built.
    assert_eq!(logged[0][0], "version");
    assert!(logged.iter().any(|args| args[..] == ["image", "inspect", "--format", "{{.Id}}", tag.as_str()]));
    assert!(stand.has_image(&tag));
    assert!(bar_says(&typing, cx).is_none(), "ready: no bar");
}

#[gpui_kit::test]
fn a_failed_build_says_the_engines_last_line(cx: &mut TestAppContext) {
    let stand = Stand::new(&[("build-says", "Step 3/4 : RUN false: exit code 1")]);
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
    with_yes(&typing, cx, PrepareDemo);
    assert_eq!(done(&typing, cx), "The demo couldn't be prepared: Step 3/4 : RUN false: exit code 1.");
    assert!(!stand.has_image(&recipe.tag()));
}

#[gpui_kit::test]
fn prepare_is_the_only_thing_that_builds(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let (folder, recipe, _scratch) = talk_with(cx, RECIPE, None);
    let (packed, packed_recipe) = packed_with(cx, RECIPE);
    for typing in [&folder, &packed] {
        assert!(until(typing, cx, 10, |t, cx| bar_says(t, cx).is_some()));
    }
    // Opening a talk asks nothing of the engine.
    assert_eq!(stand.logged(), Vec::<Vec<String>>::new(), "opening runs nothing");
    // Pack for travel, of an image already there, saves it and builds nothing.
    stand.add_image(&recipe.tag());
    with_yes(&folder, cx, PackDemo);
    assert_eq!(done(&folder, cx), PACKED);
    stand.add_image(&packed_recipe.tag());
    with_yes(&packed, cx, PackDemo);
    assert_eq!(done(&packed, cx), PACKED);
    assert!(stand.ran("save"));
    assert!(!stand.ran("build") && !stand.ran("pull"), "{:?}", stand.logged());
    // Pack for travel with no image there says so, and builds nothing.
    stand.forget_images();
    dispatch(&folder, cx, PackDemo);
    assert_eq!(done(&folder, cx), NOT_PREPARED);
    assert!(!stand.ran("build") && !stand.ran("pull"), "{:?}", stand.logged());
}

#[gpui_kit::test]
fn cancel_during_a_build_stops_within_a_second(cx: &mut TestAppContext) {
    let stand = Stand::new(&[("build-ms", "20000")]);
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
    with_yes(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |_, _| stand.ran("build")));
    // The engine's latest line shows meanwhile.
    assert!(until(&typing, cx, 10, |t, cx| label(t, cx, PROGRESS_ID).is_some_and(|said| said.contains("building"))), "{:?}", label(&typing, cx, PROGRESS_ID));
    let started = Instant::now();
    click(&typing, cx, CANCEL_PROGRESS_ID);
    assert!(until(&typing, cx, 5, |t, cx| !showing(t, cx, PROGRESS_ID)));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(1), "stopped in {took:?}");
    assert_eq!(typing.status(cx).as_deref(), Some(STOPPED));
    assert!(!stand.has_image(&recipe.tag()), "no new tag");
}

#[gpui_kit::test]
fn pack_writes_the_image_and_its_hash(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
    stand.add_image(&recipe.tag());
    with_yes(&typing, cx, PackDemo);
    assert_eq!(done(&typing, cx), PACKED);
    let demo = typing._folder.path().join("demo");
    let archive = std::fs::read(demo.join("image.tar.zst")).unwrap();
    assert_eq!(decompressed(&archive), stand.save_bytes(&recipe.tag()));
    let packed = Packed::read(typing._folder.path()).unwrap().expect("an image.json");
    assert_eq!(packed, Packed { recipe: recipe.hex(), bytes: archive.len() as u64 });
    assert!(!demo.join("image.tar.zst.part").exists());
    assert!(stand.logged().iter().any(|args| args[..] == ["save", recipe.tag().as_str()]));
    // The packed image doesn't change the recipe.
    assert_eq!(Recipe::find(typing._folder.path()).unwrap().unwrap().hex(), recipe.hex());
    assert!(until(&typing, cx, 5, |_, _| stand.scratch_left().is_empty()), "{:?}", stand.scratch_left());
}

#[gpui_kit::test]
fn cancel_during_pack_leaves_no_part_file(cx: &mut TestAppContext) {
    let stand = Stand::new(&[("save-ms", "20000")]);
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
    stand.add_image(&recipe.tag());
    with_yes(&typing, cx, PackDemo);
    let demo = typing._folder.path().join("demo");
    assert!(until(&typing, cx, 10, |_, _| stand.ran("save")));
    // The part is written in the demo's own scratch, never in the talk's folder.
    assert!(until(&typing, cx, 10, |_, _| !stand.scratch_left().is_empty()));
    assert!(!demo.join("image.tar.zst.part").exists());
    let started = Instant::now();
    click(&typing, cx, CANCEL_PROGRESS_ID);
    assert!(until(&typing, cx, 5, |t, cx| !showing(t, cx, PROGRESS_ID)));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(1), "stopped in {took:?}");
    assert_eq!(typing.status(cx).as_deref(), Some(STOPPED));
    let mut left: Vec<String> = std::fs::read_dir(&demo).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left, ["Containerfile"], "nothing written into the talk");
    assert!(stand.scratch_left().is_empty(), "the scratch is gone: {:?}", stand.scratch_left());
}

#[gpui_kit::test]
fn cancel_during_a_load_stops_within_a_second(cx: &mut TestAppContext) {
    let stand = Stand::new(&[("load-ms", "20000")]);
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
    put_image(typing._folder.path(), &recipe, &image_archive(&[&recipe.tag()]));
    with_yes(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |_, _| stand.ran("load")));
    std::thread::sleep(Duration::from_millis(200));
    let started = Instant::now();
    click(&typing, cx, CANCEL_PROGRESS_ID);
    assert!(until(&typing, cx, 5, |t, cx| !showing(t, cx, PROGRESS_ID)));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(1), "stopped in {took:?}");
    assert_eq!(typing.status(cx).as_deref(), Some(STOPPED));
    assert!(until(&typing, cx, 5, |_, _| jobs::cleanups_running() == 0 && stand.scratch_left().is_empty()));
}

#[gpui_kit::test]
fn cancel_after_the_build_made_its_tag_takes_the_tag_away(cx: &mut TestAppContext) {
    let stand = Stand::new(&[("build-ms", "20000"), ("build-tags-first", "1")]);
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
    with_yes(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |_, _| stand.has_image(&recipe.tag())));
    let started = Instant::now();
    click(&typing, cx, CANCEL_PROGRESS_ID);
    assert!(until(&typing, cx, 5, |t, cx| !showing(t, cx, PROGRESS_ID)));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(1), "stopped in {took:?}");
    assert_eq!(typing.status(cx).as_deref(), Some(STOPPED));
    // Tidied away after the job has ended.
    assert!(until(&typing, cx, 10, |_, _| !stand.has_image(&recipe.tag())), "{:?}", stand.images());
}

#[gpui_kit::test]
fn a_current_packed_image_is_loaded_instead_of_built(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let (first, recipe, _scratch) = talk_with(cx, RECIPE, None);
    stand.add_image(&recipe.tag());
    with_yes(&first, cx, PackDemo);
    assert_eq!(done(&first, cx), PACKED);
    // On another computer, so to speak: the engine hasn't the image, and a new window asks again.
    stand.forget_images();
    let again = open_folder_of(cx, &first);
    let scratch = tempfile::tempdir().unwrap();
    again.view.update(cx, |view, _| view.set_run_permissions_for_test(RunPermissions::load(scratch.path().join("p.json"))));
    assert!(until(&again, cx, 10, |t, cx| t.status(cx).is_none() && !showing(t, cx, PROGRESS_ID)));
    assert!(bar_says(&again, cx).is_none(), "a current packed image isn't nagged about");
    let before = stand.logged().len();
    dispatch(&again, cx, PrepareDemo);
    assert!(until(&again, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)));
    assert!(label(&again, cx, DEMO_SIZE_ID).is_some(), "a load shows the image's size");
    assert!(label(&again, cx, DEMO_RECIPE_ID).is_none());
    click(&again, cx, DEMO_YES_ID);
    assert_eq!(done(&again, cx), PREPARED);
    let after: Vec<Vec<String>> = stand.logged()[before..].to_vec();
    assert!(after.iter().any(|args| args[..] == ["load"]), "{after:?}");
    assert!(!after.iter().any(|args| args[0] == "build"), "{after:?}");
    assert!(stand.has_image(&recipe.tag()));
}

#[gpui_kit::test]
fn an_out_of_date_packed_image_is_never_loaded(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let archive = image_archive(&["stagepack-demo:0123456789abcdef"]);
    let json = image_json(&"a".repeat(64), archive.len());
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, Some((&archive, &json)));
    assert!(until(&typing, cx, 10, |t, cx| bar_says(t, cx).is_some()));
    assert_eq!(bar_says(&typing, cx).as_deref(), Some(OUT_OF_DATE));
    assert!(showing(&typing, cx, PREPARE_DEMO_ID));
    with_yes(&typing, cx, PrepareDemo);
    assert_eq!(done(&typing, cx), PREPARED);
    assert!(!stand.ran("load"), "{:?}", stand.logged());
    assert!(stand.ran("build"));
    assert!(stand.has_image(&recipe.tag()));
}

#[gpui_kit::test]
fn a_load_that_doesnt_make_the_tag_is_refused(cx: &mut TestAppContext) {
    let other = "stagepack-demo:0000000000000000";
    {
        // An archive of another image: refused from its manifest, before the engine loads it.
        let stand = Stand::new(&[]);
        let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
        put_image(typing._folder.path(), &recipe, &image_archive(&[other]));
        with_yes(&typing, cx, PrepareDemo);
        assert_eq!(done(&typing, cx), NOT_THE_RECIPES_IMAGE);
        assert!(!stand.ran("load") && !stand.ran("rmi") && !stand.ran("build"), "{:?}", stand.logged());
        assert!(!stand.has_image(other) && !stand.has_image(&recipe.tag()));
        assert!(stand.scratch_left().is_empty());
    }
    {
        // The recipe's own, and one of the owner's besides, which keeps its own image.
        let stand = Stand::new(&[]);
        stand.add_image_with_id("busybox:latest", "sha256:the-owners");
        let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
        put_image(typing._folder.path(), &recipe, &image_archive(&[&recipe.tag(), "busybox:latest"]));
        with_yes(&typing, cx, PrepareDemo);
        assert_eq!(done(&typing, cx), NOT_THE_RECIPES_IMAGE);
        assert!(!stand.ran("load") && !stand.ran("rmi"), "{:?}", stand.logged());
        assert_eq!(stand.id_of("busybox:latest").as_deref(), Some("sha256:the-owners"));
    }
    {
        // An image with no tag at all.
        let stand = Stand::new(&[]);
        let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
        put_image(typing._folder.path(), &recipe, &image_archive(&[]));
        with_yes(&typing, cx, PrepareDemo);
        assert_eq!(done(&typing, cx), NOT_THE_RECIPES_IMAGE);
        assert!(!stand.ran("load"));
    }
}

#[gpui_kit::test]
fn dont_run_on_the_load_offers_the_build(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    // The packed image is there before the window opens.
    let same = tempfile::tempdir().unwrap();
    let tag = write_recipe(same.path(), RECIPE);
    let archive = image_archive(&[&tag.tag()]);
    let json = image_json(&tag.hex(), archive.len());
    let (typing, _recipe, _scratch) = talk_with(cx, RECIPE, Some((&archive, &json)));
    assert!(until(&typing, cx, 10, |t, cx| t.status(cx).is_none() && !showing(t, cx, PROGRESS_ID)));
    assert!(bar_says(&typing, cx).is_none());
    dispatch(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)));
    assert!(label(&typing, cx, DEMO_SIZE_ID).is_some(), "the load is asked first");
    click(&typing, cx, DEMO_NO_ID);
    // The bar offers Prepare demo again, and it asks to build.
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, PREPARE_DEMO_ID)));
    with_yes(&typing, cx, PrepareDemo);
    assert_eq!(done(&typing, cx), PREPARED);
    assert!(stand.ran("build") && !stand.ran("load"), "{:?}", stand.logged());
}

#[gpui_kit::test]
fn a_failed_load_offers_the_build(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, None);
    put_image(typing._folder.path(), &recipe, &image_archive(&["stagepack-demo:0000000000000000"]));
    with_yes(&typing, cx, PrepareDemo);
    assert_eq!(done(&typing, cx), NOT_THE_RECIPES_IMAGE);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, PREPARE_DEMO_ID)));
    dispatch(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)));
    assert!(label(&typing, cx, DEMO_RECIPE_ID).is_some(), "now the build is asked");
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(done(&typing, cx), PREPARED);
    assert!(stand.ran("build"));
    assert!(stand.has_image(&recipe.tag()));
}

#[gpui_kit::test]
fn the_menu_items_are_disabled_without_a_recipe(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let typing = open(cx, "# T\n");
    assert_eq!(NO_RECIPE, "This talk has no demo/Containerfile.");
    for (id, words) in [(PREPARE_DEMO_ITEM_ID, "Prepare demo"), (PACK_DEMO_ITEM_ID, "Pack for travel"), (RESET_DEMO_ITEM_ID, "Reset demo")] {
        assert_eq!(item_label(&typing, cx, id), Some(format!("{words} ({NO_RECIPE})")), "{id}");
    }
    dispatch(&typing, cx, PrepareDemo);
    assert_eq!(typing.status(cx).as_deref(), Some(NO_RECIPE));
    dispatch(&typing, cx, PackDemo);
    assert_eq!(typing.status(cx).as_deref(), Some(NO_RECIPE));
    assert!(bar_says(&typing, cx).is_none());
    assert_eq!(stand.logged(), Vec::<Vec<String>>::new());

    // With one, they're on.
    let (typing, _recipe, _scratch) = talk_with(cx, RECIPE, None);
    assert!(until(&typing, cx, 10, |t, cx| bar_says(t, cx).is_some()));
    for (id, words) in [(PREPARE_DEMO_ITEM_ID, "Prepare demo"), (PACK_DEMO_ITEM_ID, "Pack for travel"), (RESET_DEMO_ITEM_ID, "Reset demo")] {
        assert_eq!(item_label(&typing, cx, id).as_deref(), Some(words), "{id}");
    }
}

#[gpui_kit::test]
fn pack_for_travel_on_a_packed_talk_keeps_it_openable(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let (typing, recipe) = packed_with(cx, RECIPE);
    assert!(until(&typing, cx, 10, |t, cx| bar_says(t, cx).is_some()));
    assert_eq!(bar_says(&typing, cx).as_deref(), Some(NOT_PREPARED));
    stand.add_image(&recipe.tag());
    // Twice: the second time, the image packed the first time is replaced.
    for time in 0..2 {
        if time == 0 {
            with_yes(&typing, cx, PackDemo);
        } else {
            // The yes is for the session: not asked again.
            dispatch(&typing, cx, PackDemo);
            assert!(!showing(&typing, cx, DEMO_ASK_ID));
        }
        assert_eq!(done(&typing, cx), PACKED);
        let files = slides_engine::open_packed(&typing.file).expect("the talk still opens");
        assert_eq!(files.slides().unwrap(), "# Packed\n");
        let archive = files.read(DEMO_IMAGE).expect("the image is in the pack");
        assert_eq!(decompressed(&archive), stand.save_bytes(&recipe.tag()));
        assert_eq!(Packed::from_files(&files).unwrap(), Some(Packed { recipe: recipe.hex(), bytes: archive.len() as u64 }));
        assert_eq!(files.names().iter().filter(|name| name.starts_with("demo/image")).count(), 2, "{:?}", files.names());
        stagepack_studio::document::Document::open_packed(&typing.file, slides_engine::Fonts::bundled_only()).expect("and as a talk");
        assert_eq!(typing.source(cx), "# Packed\n");
        assert!(bar_says(&typing, cx).is_none(), "the window sees the image now");
    }
}

#[test]
fn a_load_of_other_bytes_than_were_allowed_is_refused_before_loading() {
    let stand = Stand::new(&[]);
    let folder = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    put_image(folder.path(), &recipe, &image_archive(&[&recipe.tag()]));
    let files = FolderFiles::new(folder.path().to_path_buf());
    let found = engine::find(None).unwrap();
    let meter = Meter::default();
    // The yes was for other bytes.
    assert_eq!(jobs::load(&found, &recipe, &files, &"0".repeat(64), &meter), Err(NOT_THE_RECIPES_IMAGE.to_string()));
    assert!(!stand.ran("load"), "nothing reaches the engine's load");
    assert!(!stand.has_image(&recipe.tag()));
    assert!(stand.scratch_left().is_empty());
    // The yes for these bytes loads them.
    let digest = stagepack_studio::demo::archive_digest(&files, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    assert_eq!(jobs::load(&found, &recipe, &files, &digest, &meter), Ok(()));
    assert!(jobs::ready(&found, &recipe));
    assert!(files.len(DEMO_IMAGE).is_some());
    assert!(stand.scratch_left().is_empty());
}

#[test]
fn a_load_that_fails_leaves_the_owners_tag_as_it_was() {
    let stand = Stand::new(&[("load-fails", "1")]);
    let folder = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    put_image(folder.path(), &recipe, &image_archive(&[&recipe.tag()]));
    let files = FolderFiles::new(folder.path().to_path_buf());
    let found = engine::find(None).unwrap();
    let digest = stagepack_studio::demo::archive_digest(&files, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    // A tag not there before is taken away again.
    assert!(jobs::load(&found, &recipe, &files, &digest, &Meter::default()).is_err());
    assert!(stand.ran("load"));
    assert!(!stand.has_image(&recipe.tag()));
    // One that was there is left: its image is never removed.
    stand.add_image_with_id(&recipe.tag(), "sha256:the-owners");
    let before = stand.logged().len();
    assert!(jobs::load(&found, &recipe, &files, &digest, &Meter::default()).is_err());
    assert!(!stand.logged()[before..].iter().any(|args| args[0] == "rmi"), "{:?}", stand.logged());
    assert!(stand.has_image(&recipe.tag()));
}

#[test]
fn ensure_image_never_builds() {
    let stand = Stand::new(&[]);
    let folder = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    let files = FolderFiles::new(folder.path().to_path_buf());
    let found = engine::find(None).unwrap();
    let meter = Meter::default();
    // No image, no packed image.
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, None, &meter), Err(NOT_PREPARED.to_string()));
    // A packed image, without the yes to load it.
    put_image(folder.path(), &recipe, &image_archive(&[&recipe.tag()]));
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, None, &meter), Err(NOT_PREPARED.to_string()));
    assert!(!stand.ran("load"));
    // An out-of-date one, even with a yes.
    let digest = stagepack_studio::demo::archive_digest(&files, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let archive = std::fs::read(folder.path().join("demo/image.tar.zst")).unwrap();
    std::fs::write(folder.path().join("demo/image.json"), image_json(&"a".repeat(64), archive.len())).unwrap();
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, Some(&digest), &meter), Err(NOT_PREPARED.to_string()));
    assert!(!stand.ran("load"));
    // A current one with its yes: loaded.
    std::fs::write(folder.path().join("demo/image.json"), image_json(&recipe.hex(), archive.len())).unwrap();
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, Some(&digest), &meter), Ok(()));
    assert!(stand.ran("load"));
    // Ready: nothing more is done.
    let before = stand.logged().len();
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, Some(&digest), &meter), Ok(()));
    assert!(stand.logged()[before..].iter().all(|args| args[0] == "image"), "{:?}", &stand.logged()[before..]);
    assert!(!stand.ran("build"));
}

#[cfg(unix)]
#[test]
fn pack_for_travel_never_writes_through_a_link() {
    let stand = Stand::new(&[]);
    let folder = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    stand.add_image(&recipe.tag());
    let found = engine::find(None).unwrap();
    // A link put where image.json goes after the recipe was looked at.
    std::fs::write(outside.path().join("theirs"), "keep").unwrap();
    std::os::unix::fs::symlink(outside.path().join("theirs"), folder.path().join("demo/image.json")).unwrap();
    let said = jobs::pack(&found, &recipe, folder.path(), &Meter::default()).unwrap_err();
    assert_eq!(said, stagepack_studio::demo::recipe::HOLDS_A_LINK);
    assert_eq!(std::fs::read_to_string(outside.path().join("theirs")).unwrap(), "keep");
    assert!(!folder.path().join("demo/image.tar.zst").exists());
    // And a demo folder that is itself a link.
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(other.path().join("real")).unwrap();
    std::os::unix::fs::symlink(other.path().join("real"), other.path().join("demo")).unwrap();
    assert_eq!(jobs::pack(&found, &recipe, other.path(), &Meter::default()).unwrap_err(), stagepack_studio::demo::recipe::HOLDS_A_LINK);
    assert_eq!(std::fs::read_dir(other.path().join("real")).unwrap().count(), 0);
    assert!(stand.scratch_left().is_empty());
}

#[test]
fn a_recipe_changed_after_its_yes_is_not_built() {
    let stand = Stand::new(&[]);
    let folder = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    std::fs::write(folder.path().join("demo/Containerfile"), RECIPE.replace("one", "two")).unwrap();
    let found = engine::find(None).unwrap();
    let said = jobs::prepare(&found, &recipe, &Meter::default()).unwrap_err();
    assert_eq!(said, jobs::RECIPE_CHANGED);
    assert!(!stand.ran("build"));
}

// ---------------------------------------------------------------------------------------------
// The packed image's tar is read more strictly than the engine reads it: what the engine could
// read as a manifest.json the scan didn't is refused, before anything is loaded.

/// One tar entry, as written byte for byte.
struct Raw {
    name: String,
    kind: u8,
    data: Vec<u8>,
    link: String,
    /// The eight bytes of magic and version.
    magic: [u8; 8],
    /// What goes in bytes 345..500: a ustar prefix, or a GNU header's times.
    prefix: Vec<u8>,
}

fn raw(name: &str, kind: u8, data: &[u8]) -> Raw {
    Raw { name: name.to_string(), kind, data: data.to_vec(), link: String::new(), magic: *b"ustar\x0000", prefix: Vec::new() }
}

fn raw_tar(entries: &[Raw]) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        let mut header = [0u8; 512];
        header[..entry.name.len()].copy_from_slice(entry.name.as_bytes());
        header[100..108].copy_from_slice(b"0000644\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        header[124..136].copy_from_slice(format!("{:011o}\0", entry.data.len()).as_bytes());
        header[136..148].copy_from_slice(b"00000000000\0");
        header[156] = entry.kind;
        header[157..157 + entry.link.len()].copy_from_slice(entry.link.as_bytes());
        header[257..265].copy_from_slice(&entry.magic);
        header[345..345 + entry.prefix.len()].copy_from_slice(&entry.prefix);
        header[148..156].copy_from_slice(b"        ");
        let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(&entry.data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.extend_from_slice(&[0u8; 1024]);
    out
}

/// Pax records, each length-prefixed as the format has it.
fn pax(records: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (key, value) in records {
        let body = format!(" {key}={value}\n");
        let mut len = body.len() + 1;
        while format!("{len}{body}").len() != len {
            len += 1;
        }
        out.extend_from_slice(format!("{len}{body}").as_bytes());
    }
    out
}

fn manifest_for(tags: &[&str]) -> Vec<u8> {
    serde_json::json!([{ "Config": "blobs/sha256/c0", "RepoTags": tags, "Layers": ["blobs/sha256/l0"] }]).to_string().into_bytes()
}

/// Loads the packed image `tar` for `recipe` with its own yes, and says what came of it.
fn load_tar(stand: &Stand, tar: &[u8]) -> (Result<(), String>, Recipe) {
    let folder = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    put_image(folder.path(), &recipe, &compressed(tar));
    let files = FolderFiles::new(folder.path().to_path_buf());
    let found = engine::find(None).unwrap();
    let digest = stagepack_studio::demo::archive_digest(&files, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let result = jobs::load(&found, &recipe, &files, &digest, &Meter::default());
    assert!(stand.scratch_left().is_empty());
    (result, recipe)
}

/// `tar` is refused before the engine's `load` sees it.
fn refused(what: &str, tar: Vec<u8>) {
    let stand = Stand::new(&[]);
    let (result, _) = load_tar(&stand, &tar);
    assert_eq!(result, Err(NOT_THE_RECIPES_IMAGE.to_string()), "{what}");
    assert!(!stand.ran("load"), "{what}: {:?}", stand.logged());
}

fn tag_of_recipe() -> String {
    let folder = tempfile::tempdir().unwrap();
    write_recipe(folder.path(), RECIPE).tag()
}

#[test]
fn a_pax_path_is_refused_duplicated_or_not() {
    let good = manifest_for(&[&tag_of_recipe()]);
    let bad = manifest_for(&["busybox:latest"]);
    refused(
        "a pax path, twice",
        raw_tar(&[
            raw("manifest.json", b'0', &good),
            raw("PaxHeaders/x", b'x', &pax(&[("path", "elsewhere"), ("path", "manifest.json")])),
            raw("x", b'0', &bad),
        ]),
    );
    refused("a pax path at all", raw_tar(&[raw("manifest.json", b'0', &good), raw("PaxHeaders/x", b'x', &pax(&[("path", "other")])), raw("x", b'0', b"{}")]));
    refused("a key twice", raw_tar(&[raw("PaxHeaders/m", b'x', &pax(&[("mtime", "1"), ("mtime", "2")])), raw("manifest.json", b'0', &good)]));
    refused("a GNU key", raw_tar(&[raw("PaxHeaders/m", b'x', &pax(&[("GNU.sparse.name", "manifest.json")])), raw("x", b'0', &bad), raw("manifest.json", b'0', &good)]));
    refused("a record that isn't one", raw_tar(&[raw("PaxHeaders/m", b'x', b"99 mtime=1\n"), raw("manifest.json", b'0', &good)]));
}

#[test]
fn a_gnu_long_name_is_refused() {
    let good = manifest_for(&[&tag_of_recipe()]);
    let bad = manifest_for(&["busybox:latest"]);
    refused("GNU L", raw_tar(&[raw("manifest.json", b'0', &good), raw("././@LongLink", b'L', b"manifest.json\0"), raw("x", b'0', &bad)]));
}

#[test]
fn a_gnu_header_has_no_prefix() {
    let good = manifest_for(&[&tag_of_recipe()]);
    let bad = manifest_for(&["busybox:latest"]);
    // Read with its times as a prefix, it would be "14567012345/manifest.json"; the engine reads
    // "manifest.json", a second one.
    let mut gnu = raw("manifest.json", b'0', &bad);
    gnu.magic = *b"ustar  \0";
    gnu.prefix = b"14567012345\0".to_vec();
    refused("GNU magic", raw_tar(&[raw("manifest.json", b'0', &good), gnu]));
    // Any other magic at all.
    let mut odd = raw("manifest.json", b'0', &good);
    odd.magic = *b"posix\x0000";
    refused("other magic", raw_tar(&[odd]));
}

#[test]
fn a_path_through_a_link_is_refused() {
    let good = manifest_for(&[&tag_of_recipe()]);
    let bad = manifest_for(&["busybox:latest"]);
    let mut here = raw("d", b'2', b"");
    here.link = ".".to_string();
    refused("d -> . then d/manifest.json", raw_tar(&[here, raw("d/manifest.json", b'0', &bad), raw("manifest.json", b'0', &good)]));
    let mut out = raw("e", b'2', b"");
    out.link = "../..".to_string();
    refused("a link out of the archive", raw_tar(&[out, raw("manifest.json", b'0', &good)]));
    let mut at_manifest = raw("manifest.json", b'2', b"");
    at_manifest.link = "m.json".to_string();
    refused("a link at manifest.json", raw_tar(&[raw("m.json", b'0', &good), at_manifest]));
}

#[test]
fn a_hard_link_and_other_kinds_are_refused() {
    let good = manifest_for(&[&tag_of_recipe()]);
    let mut hard = raw("h", b'1', b"");
    hard.link = "manifest.json".to_string();
    refused("a hard link", raw_tar(&[raw("manifest.json", b'0', &good), hard]));
    for kind in *b"3467gKSV" {
        refused(&format!("kind {}", kind as char), raw_tar(&[raw("manifest.json", b'0', &good), raw("odd", kind, b"")]));
    }
}

#[test]
fn a_second_manifest_and_odd_names_are_refused() {
    let good = manifest_for(&[&tag_of_recipe()]);
    refused("two manifests", raw_tar(&[raw("manifest.json", b'0', &good), raw("manifest.json", b'0', &good)]));
    refused("two indexes", raw_tar(&[raw("manifest.json", b'0', &good), raw("index.json", b'0', b"{}"), raw("./index.json", b'0', b"{}")]));
    for name in ["a/../manifest.json", "/manifest.json", "a//b", "./a/./b", "..", "a\\b"] {
        refused(name, raw_tar(&[raw(name, b'0', b"x"), raw("manifest.json", b'0', &good)]));
    }
}

#[test]
fn a_tar_shaped_like_a_docker_save_is_loaded() {
    let stand = Stand::new(&[]);
    let tag = tag_of_recipe();
    let (config, layer) = ("c".repeat(64), "d".repeat(64));
    let manifest = serde_json::json!([{ "Config": format!("blobs/sha256/{config}"), "RepoTags": [tag], "Layers": [format!("blobs/sha256/{layer}")] }]).to_string();
    let index = serde_json::json!({
        "schemaVersion": 2,
        "manifests": [{ "mediaType": "application/vnd.oci.image.manifest.v1+json", "annotations": {
            "io.containerd.image.name": format!("docker.io/library/{tag}"),
            "org.opencontainers.image.ref.name": tag.rsplit_once(':').unwrap().1,
        } }],
    })
    .to_string();
    let mut legacy = raw("abc/layer.tar", b'2', b"");
    legacy.link = format!("../blobs/sha256/{layer}");
    let tar = raw_tar(&[
        raw("blobs/", b'5', b""),
        raw("blobs/sha256/", b'5', b""),
        raw(&format!("blobs/sha256/{config}"), b'0', br#"{"id":"sha256:loaded"}"#),
        raw(&format!("blobs/sha256/{layer}"), b'0', &[7u8; 1500]),
        raw("abc/", b'5', b""),
        legacy,
        raw("PaxHeaders/i", b'x', &pax(&[("mtime", "1700000000.5"), ("uname", "root")])),
        raw("index.json", b'0', index.as_bytes()),
        raw("manifest.json", b'0', manifest.as_bytes()),
        raw("oci-layout", b'0', br#"{"imageLayoutVersion":"1.0.0"}"#),
    ]);
    let (result, recipe) = load_tar(&stand, &tar);
    assert_eq!(result, Ok(()));
    assert!(stand.ran("load"));
    assert!(stand.has_image(&recipe.tag()));
}

#[test]
fn a_tidying_after_cancel_leaves_a_tag_a_later_job_made() {
    let stand = Stand::new(&[("build-ms", "300"), ("build-tags-first", "1")]);
    let folder = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    let found = engine::find(None).unwrap();
    jobs::delay_tidying_for_tests(Duration::from_millis(1500));
    // Cancelled once the build has made its tag.
    let meter = std::sync::Arc::new(Meter::default());
    let cancelled = {
        let (found, recipe, meter) = (found.clone(), recipe.clone(), meter.clone());
        std::thread::spawn(move || jobs::prepare(&found, &recipe, &meter))
    };
    let end = Instant::now() + Duration::from_secs(10);
    while !stand.has_image(&recipe.tag()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    meter.stop().store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(cancelled.join().unwrap(), Err(STOPPED.to_string()));
    // Prepared again before the tidying comes round.
    assert_eq!(jobs::prepare(&found, &recipe, &Meter::default()), Ok(()));
    let end = Instant::now() + Duration::from_secs(10);
    while jobs::cleanups_running() > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    jobs::delay_tidying_for_tests(Duration::ZERO);
    assert!(stand.has_image(&recipe.tag()), "the later job's image stays");
}

#[gpui_kit::test]
fn a_load_that_couldnt_start_is_tried_again_and_a_new_archive_is_asked_about(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let same = tempfile::tempdir().unwrap();
    let tag = write_recipe(same.path(), RECIPE);
    let archive = image_archive(&[&tag.tag()]);
    let json = image_json(&tag.hex(), archive.len());
    let (typing, recipe, _scratch) = talk_with(cx, RECIPE, Some((&archive, &json)));
    assert!(until(&typing, cx, 10, |t, cx| t.status(cx).is_none() && !showing(t, cx, PROGRESS_ID)));
    // No engine: the load can't start, which isn't the archive's fault.
    engine::use_for_tests(None);
    with_yes(&typing, cx, PrepareDemo);
    assert_eq!(done(&typing, cx), "This demo needs Docker or Podman.");
    engine::use_for_tests(Some(stand.engine.clone()));
    dispatch(&typing, cx, PrepareDemo);
    assert_eq!(done(&typing, cx), PREPARED);
    assert!(stand.ran("load") && !stand.ran("build"), "{:?}", stand.logged());

    // Said no to, an archive is built past; a newly packed one is asked about.
    let (typing, recipe2, _scratch2) = talk_with(cx, RECIPE, Some((&archive, &json)));
    assert_eq!(recipe2.hex(), recipe.hex());
    assert!(until(&typing, cx, 10, |t, cx| t.status(cx).is_none() && !showing(t, cx, PROGRESS_ID)));
    dispatch(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)));
    assert!(label(&typing, cx, DEMO_SIZE_ID).is_some());
    click(&typing, cx, DEMO_NO_ID);
    let other = compressed(&tar_of(&[("manifest.json", manifest_for(&[&recipe.tag()]).as_slice()), ("blobs/sha256/c0", b"{}")]));
    put_image(typing._folder.path(), &recipe, &other);
    dispatch(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)));
    assert!(label(&typing, cx, DEMO_SIZE_ID).is_some(), "the new archive's load is asked about");
}

#[test]
fn a_folder_or_link_that_says_it_holds_data_is_refused() {
    let good = manifest_for(&[&tag_of_recipe()]);
    let bad = manifest_for(&["busybox:latest"]);
    // The engine reads no data after a folder's header, so its "data" is the next header: a
    // second manifest.json that a scan skipping the data would never see.
    let hidden = raw_tar(&[raw("manifest.json", b'0', &bad)]);
    let hidden = hidden[..hidden.len() - 1024].to_vec();
    refused("a folder with data", raw_tar(&[raw("manifest.json", b'0', &good), raw("d/", b'5', &hidden)]));
    let mut link = raw("l", b'2', &hidden);
    link.link = "manifest.json.bak".to_string();
    refused("a link with data", raw_tar(&[raw("manifest.json", b'0', &good), link]));
    refused("a file named like a folder", raw_tar(&[raw("manifest.json", b'0', &good), raw("f/", b'0', b"")]));
    refused("one with no kind, named like a folder", raw_tar(&[raw("manifest.json", b'0', &good), raw("f/", 0, b"")]));
}
