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
        // SAFETY: this still holds the turn on `ENVIRONMENT`.
        unsafe { std::env::remove_var(stagepack_studio::live_terminal::HELPER_ENV) };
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
        header[156] = if name.ends_with('/') { b'5' } else { b'0' };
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

/// The names of a packed image's config and layer, as an engine's `save` names them.
const CONFIG: &str = "blobs/sha256/cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const LAYER: &str = "blobs/sha256/dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

/// A manifest.json naming `tags`, for [`CONFIG`] and [`LAYER`].
fn manifest_for(tags: &[&str]) -> Vec<u8> {
    serde_json::json!([{ "Config": CONFIG, "RepoTags": tags, "Layers": [LAYER] }]).to_string().into_bytes()
}

/// A tar holding `manifest`, the config, and a layer of `layer`.
fn good_tar(manifest: &[u8], layer: &[u8]) -> Vec<u8> {
    tar_of(&[("blobs/", b""), ("blobs/sha256/", b""), (CONFIG, br#"{"id":"sha256:loaded"}"#), (LAYER, layer), ("manifest.json", manifest)])
}

/// A packed image, compressed, whose manifest names `tags`.
fn image_archive(tags: &[&str]) -> Vec<u8> {
    compressed(&good_tar(&manifest_for(tags), &[7u8; 2048]))
}

/// The tag the folder talk at `folder`'s packed image loads as, for `recipe`.
fn loaded_tag_in(folder: &Path, recipe: &Recipe) -> String {
    let files = FolderFiles::new(folder.to_path_buf());
    recipe.loaded_tag(&stagepack_studio::demo::archive_digest(&files, &std::sync::atomic::AtomicBool::new(false)).unwrap())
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
    let stand = Stand::new(&[]).with_helper();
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
    // Presenting, and Start (Try) in the editor, prepared or not, run a container and build nothing.
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : n\"", 100));
    for prepared in [false, true] {
        let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
        if !prepared {
            stand.forget_images();
        }
        let show = rehearse(&typing, cx);
        assert!(until_in(cx, &show.windows(), 10, |cx| !panels(&show, cx).iter().any(|said| said == STARTING_DEMO)));
        show.press(cx, "escape");
        press_start(&typing, cx);
        assert!(until(&typing, cx, 10, |t, cx| t.status(cx).is_some() || live_of(t, cx).running() == 1));
        close_and_wait(&typing, cx, &stand);
    }
    assert!(stand.ran("run"), "the prepared one ran: {:?}", stand.logged());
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
    assert_eq!(stand.images(), vec![loaded_tag_in(first._folder.path(), &recipe)], "the loaded tag alone, never the built one");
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
    assert!(jobs::ready(&found, &recipe.loaded_tag(&digest)));
    assert!(!jobs::ready(&found, &recipe.tag()), "a load never makes the built tag");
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
    let tag = recipe.loaded_tag(&digest);
    // A tag not there before is taken away again.
    assert!(jobs::load(&found, &recipe, &files, &digest, &Meter::default()).is_err());
    assert!(stand.ran("load"));
    assert!(!stand.has_image(&tag));
    // One that was there is left: its image is never removed.
    stand.add_image_with_id(&tag, "sha256:the-owners");
    let before = stand.logged().len();
    assert!(jobs::load(&found, &recipe, &files, &digest, &Meter::default()).is_err());
    assert!(!stand.logged()[before..].iter().any(|args| args[0] == "rmi"), "{:?}", stand.logged());
    assert!(stand.has_image(&tag));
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
    let loaded = recipe.loaded_tag(&digest);
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, Some(&digest), &meter), Ok(loaded.clone()));
    assert!(stand.ran("load"));
    // Without the load's yes, only the built image runs: the loaded one isn't it.
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, None, &meter), Err(NOT_PREPARED.to_string()));
    stand.add_image(&recipe.tag());
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, None, &meter), Ok(recipe.tag()));
    // Ready: nothing more is done.
    let before = stand.logged().len();
    assert_eq!(jobs::ensure_image(&found, &recipe, &files, Some(&digest), &meter), Ok(loaded));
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
    let said = jobs::pack(&found, &recipe, None, folder.path(), &Meter::default()).unwrap_err();
    assert_eq!(said, stagepack_studio::demo::recipe::HOLDS_A_LINK);
    assert_eq!(std::fs::read_to_string(outside.path().join("theirs")).unwrap(), "keep");
    assert!(!folder.path().join("demo/image.tar.zst").exists());
    // And a demo folder that is itself a link.
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(other.path().join("real")).unwrap();
    std::os::unix::fs::symlink(other.path().join("real"), other.path().join("demo")).unwrap();
    assert_eq!(jobs::pack(&found, &recipe, None, other.path(), &Meter::default()).unwrap_err(), stagepack_studio::demo::recipe::HOLDS_A_LINK);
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
// The engine never reads the talk's tar: the app reads it, strictly, and writes a fresh one of its
// own into `load`. Each way a tar could make the engine read what the app didn't is refused, by
// its own rule, before anything is loaded, or can't reach the engine at all.

use stagepack_studio::demo::tar::{self as image_tar, Refusal};

/// One tar entry, as written byte for byte.
struct Raw {
    name: String,
    kind: u8,
    data: Vec<u8>,
    link: String,
    /// The eight bytes of magic and version.
    magic: [u8; 8],
    /// What goes in bytes 345..512: a ustar prefix, a GNU header's times, a STAR trailer.
    tail: Vec<(usize, Vec<u8>)>,
}

fn raw(name: &str, kind: u8, data: &[u8]) -> Raw {
    Raw { name: name.to_string(), kind, data: data.to_vec(), link: String::new(), magic: *b"ustar\x0000", tail: Vec::new() }
}

fn link(name: &str, to: &str) -> Raw {
    let mut entry = raw(name, b'2', b"");
    entry.link = to.to_string();
    entry
}

fn header_of(entry: &Raw) -> [u8; 512] {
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
    for (at, bytes) in &entry.tail {
        header[*at..*at + bytes.len()].copy_from_slice(bytes);
    }
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    header
}

fn raw_tar(entries: &[Raw]) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        out.extend_from_slice(&header_of(entry));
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

/// The blobs a good manifest needs, as raw entries.
fn blobs() -> Vec<Raw> {
    vec![raw("blobs/", b'5', b""), raw("blobs/sha256/", b'5', b""), raw(CONFIG, b'0', br#"{"id":"sha256:loaded"}"#), raw(LAYER, b'0', &[7u8; 700])]
}

/// The blobs, `extra`, and a good manifest last.
fn with_good(extra: Vec<Raw>) -> Vec<u8> {
    let mut entries = blobs();
    entries.extend(extra);
    entries.push(raw("manifest.json", b'0', &manifest_for(&[&tag_of_recipe()])));
    raw_tar(&entries)
}

/// Loads the packed image `tar` for `recipe` with its own yes, and says what came of it.
fn load_tar(stand: &Stand, tar: &[u8]) -> (Result<(), String>, String) {
    let folder = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    put_image(folder.path(), &recipe, &compressed(tar));
    let files = FolderFiles::new(folder.path().to_path_buf());
    let found = engine::find(None).unwrap();
    let digest = stagepack_studio::demo::archive_digest(&files, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let result = jobs::load(&found, &recipe, &files, &digest, &Meter::default());
    assert!(stand.scratch_left().is_empty());
    (result, recipe.loaded_tag(&digest))
}

/// What the app would write into `load` for `tar`, or which rule refused it.
fn rewritten(tar: &[u8]) -> Result<Vec<u8>, Refusal> {
    let mut out = Vec::new();
    image_tar::rewrite(&mut &tar[..], &tag_of_recipe(), &loaded_of_recipe(), &mut out, &std::sync::atomic::AtomicBool::new(false))?;
    Ok(out)
}

/// `tar` is refused by `rule`, and before the engine's `load` sees it.
fn refused(what: &str, tar: Vec<u8>, rule: Refusal) {
    assert_eq!(rewritten(&tar).err(), Some(rule), "{what}");
    let stand = Stand::new(&[]);
    let (result, _) = load_tar(&stand, &tar);
    assert_eq!(result, Err(NOT_THE_RECIPES_IMAGE.to_string()), "{what}");
    assert!(!stand.ran("load"), "{what}: {:?}", stand.logged());
}

fn tag_of_recipe() -> String {
    let folder = tempfile::tempdir().unwrap();
    write_recipe(folder.path(), RECIPE).tag()
}

/// The tag [`rewritten`] writes: the recipe's, loaded from an archive.
fn loaded_of_recipe() -> String {
    format!("{}-0123456789abcdef", tag_of_recipe())
}

/// The entries of a tar the app wrote: each one's name, kind, mode, link and data, read as plainly
/// as it was written.
fn entries_written(tar: &[u8]) -> Vec<(String, u8, String, String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut at = 0;
    loop {
        let header = &tar[at..at + 512];
        if header.iter().all(|&b| b == 0) {
            assert!(tar[at..].iter().all(|&b| b == 0) && tar.len() - at == 1024, "two zero blocks, then nothing");
            break;
        }
        let text = |field: &[u8]| String::from_utf8(field.iter().copied().take_while(|&b| b != 0).collect()).unwrap();
        assert_eq!(&header[257..265], b"ustar\x0000");
        assert!(header[345..512].iter().all(|&b| b == 0), "no prefix");
        assert_eq!(text(&header[108..116]), "0000000");
        assert_eq!(text(&header[136..148]), "00000000000");
        let size = usize::from_str_radix(&text(&header[124..136]), 8).unwrap();
        found.push((text(&header[..100]), header[156], text(&header[100..108]), text(&header[157..257]), tar[at + 512..at + 512 + size].to_vec()));
        at += 512 + size.div_ceil(512) * 512;
    }
    found
}

#[test]
fn route_a_a_compression_signature_never_reaches_the_engine() {
    // A decompressed stream that starts as another compressed file isn't a tar to the app.
    let mut gzip = vec![0x1f, 0x8b, 0x08, 0x00];
    gzip.extend(with_good(vec![]));
    refused("gzip", gzip, Refusal::Checksum);
    let mut skippable = vec![0x50, 0x2a, 0x4d, 0x18, 0x04, 0, 0, 0, 1, 2, 3, 4];
    skippable.extend(with_good(vec![]));
    refused("a zstd skippable frame", skippable, Refusal::Checksum);
    // A name that reads as one is refused, though the app writes its own first entry anyway.
    refused("BZh", with_good(vec![raw("BZh91AY&SY", b'0', b"x")]), Refusal::Name);
    let written = rewritten(&with_good(vec![])).unwrap();
    assert!(written.starts_with(b"blobs/\0"), "the first thing the engine reads is the app's own folder");
}

#[test]
fn route_b_a_star_or_any_prefix_is_refused() {
    let mut star = raw(LAYER, b'0', b"x");
    star.tail = vec![(508, b"tar\0".to_vec())];
    let mut entries = blobs();
    entries.truncate(3);
    entries.push(star);
    entries.push(raw("manifest.json", b'0', &manifest_for(&[&tag_of_recipe()])));
    refused("STAR", raw_tar(&entries), Refusal::Prefix);
    let mut prefixed = raw("manifest.json", b'0', &manifest_for(&["busybox:latest"]));
    prefixed.tail = vec![(345, b"hidden".to_vec())];
    refused("a ustar prefix", with_good(vec![prefixed]), Refusal::Prefix);
    let mut gnu = raw("manifest.json", b'0', &manifest_for(&["busybox:latest"]));
    gnu.magic = *b"ustar  \0";
    gnu.tail = vec![(345, b"14567012345\0".to_vec())];
    refused("GNU times", with_good(vec![gnu]), Refusal::Prefix);
    let mut odd = raw(LAYER, b'0', b"x");
    odd.magic = *b"posix\x0000";
    refused("other magic", raw_tar(&[odd]), Refusal::Magic);
}

#[test]
fn route_c_a_key_read_any_other_way_is_refused_and_the_manifest_is_written_fresh() {
    let tag = tag_of_recipe();
    let folded = format!(r#"[{{"Config":"{CONFIG}","RepoTags":["{tag}"],"repotags":["busybox:latest"],"Layers":["{LAYER}"]}}]"#);
    let mut entries = blobs();
    entries.push(raw("manifest.json", b'0', folded.as_bytes()));
    refused("repotags beside RepoTags", raw_tar(&entries), Refusal::Manifest);
    let twice = format!(r#"[{{"Config":"{CONFIG}","RepoTags":["{tag}"],"RepoTags":["busybox:latest"],"Layers":["{LAYER}"]}}]"#);
    let mut entries = blobs();
    entries.push(raw("manifest.json", b'0', twice.as_bytes()));
    refused("RepoTags twice", raw_tar(&entries), Refusal::Manifest);
    let mut entries = blobs();
    entries.push(raw("manifest.json", b'0', &manifest_for(&["busybox:latest"])));
    refused("another tag", raw_tar(&entries), Refusal::Manifest);
    let mut entries = blobs();
    entries.push(raw("manifest.json", b'0', &manifest_for(&[&tag, "busybox:latest"])));
    refused("a second tag", raw_tar(&entries), Refusal::Manifest);
    let index = format!(r#"{{"schemaVersion":2,"manifests":[{{"mediaType":"x","digest":"sha256:{}","size":1,"annotations":{{"io.containerd.image.name":"busybox:latest"}}}}]}}"#, "c".repeat(64));
    refused("an index naming another", with_good(vec![raw("index.json", b'0', index.as_bytes())]), Refusal::Index);
    let unknown = r#"{"schemaVersion":2,"manifests":[],"Manifests":[]}"#;
    refused("an index key read another way", with_good(vec![raw("index.json", b'0', unknown.as_bytes())]), Refusal::Index);
    // What is written is the app's own manifest, byte for byte.
    let mut spaced = blobs();
    spaced.push(raw("manifest.json", b'0', format!("[ {{ \"RepoTags\" : [\"{tag}\"], \"Config\":\"{CONFIG}\", \"Layers\":[\"{LAYER}\"] }} ]").as_bytes()));
    let written = entries_written(&rewritten(&raw_tar(&spaced)).unwrap());
    let manifest = written.iter().find(|entry| entry.0 == "manifest.json").unwrap();
    let loaded = loaded_of_recipe();
    assert_eq!(String::from_utf8(manifest.4.clone()).unwrap(), format!(r#"[{{"Config":"{CONFIG}","RepoTags":["{loaded}"],"Layers":["{LAYER}"]}}]"#));
}

#[test]
fn route_d_a_link_through_a_link_is_refused() {
    let hex = "e".repeat(64);
    let other = "f".repeat(64);
    let layer = LAYER.rsplit_once('/').unwrap().1;
    refused(
        "x/y -> .., then z -> x/y/../..",
        with_good(vec![
            raw(&format!("{hex}/"), b'5', b""),
            link(&format!("{hex}/layer.tar"), &format!("../blobs/sha256/{layer}")),
            raw(&format!("{other}/"), b'5', b""),
            link(&format!("{other}/layer.tar"), &format!("../{hex}/layer.tar/../../blobs/sha256/{layer}")),
        ]),
        Refusal::Link,
    );
    refused(
        "a link to a link",
        with_good(vec![
            raw(&format!("{hex}/"), b'5', b""),
            link(&format!("{hex}/layer.tar"), &format!("../blobs/sha256/{layer}")),
            raw(&format!("{other}/"), b'5', b""),
            link(&format!("{other}/layer.tar"), &format!("../{hex}/layer.tar")),
        ]),
        Refusal::Link,
    );
    refused("a link out of the archive", with_good(vec![raw(&format!("{hex}/"), b'5', b""), link(&format!("{hex}/layer.tar"), "../../etc/passwd")]), Refusal::Link);
    refused("a link to nothing", with_good(vec![raw(&format!("{hex}/"), b'5', b""), link(&format!("{hex}/layer.tar"), "../nothing")]), Refusal::Link);
    refused("a link at manifest.json", raw_tar(&[raw(CONFIG, b'0', b"{}"), link("manifest.json", CONFIG)]), Refusal::Link);
    refused("a link at a folder", with_good(vec![link(&hex, "blobs")]), Refusal::Link);
}

#[test]
fn route_e_a_name_an_engine_could_take_for_the_manifest_is_refused() {
    for name in ["Manifest.json", "manifest.json.", "manifest.json ", "INDEX.JSON", "Repositories", "manifest.JSON..  "] {
        refused(name, with_good(vec![raw(name, b'0', &manifest_for(&["busybox:latest"]))]), Refusal::Alias);
    }
}

#[test]
fn only_the_names_an_image_has_are_passed_on() {
    for name in ["config.json", "layer.tar", "blobs/sha512/aa", &format!("blobs/sha256/{}", "C".repeat(64)), "etc/passwd", &format!("{}/other", "e".repeat(64))] {
        refused(name, with_good(vec![raw(name, b'0', b"x")]), Refusal::NotAllowed);
    }
    refused("a name over 100 bytes in its prefix", with_good(vec![raw(&"a".repeat(100), b'0', b"x")]), Refusal::NotAllowed);
    for name in ["blobs/sha256/\u{e9}", "a\u{7f}b"] {
        refused(name, with_good(vec![raw(name, b'0', b"x")]), Refusal::Name);
    }
}

#[test]
fn the_round_two_rules_still_hold() {
    let bad = manifest_for(&["busybox:latest"]);
    refused("a pax path", with_good(vec![raw("PaxHeaders/x", b'x', &pax(&[("path", "manifest.json")])), raw(CONFIG, b'0', &bad)]), Refusal::Pax);
    refused("a pax key twice", with_good(vec![raw("PaxHeaders/m", b'x', &pax(&[("mtime", "1"), ("mtime", "2")])), raw(LAYER, b'0', b"x")]), Refusal::Pax);
    refused("a GNU pax key", with_good(vec![raw("PaxHeaders/m", b'x', &pax(&[("GNU.sparse.name", "manifest.json")])), raw(LAYER, b'0', b"x")]), Refusal::Pax);
    refused("a record that isn't one", with_good(vec![raw("PaxHeaders/m", b'x', b"99 mtime=1\n"), raw(LAYER, b'0', b"x")]), Refusal::Pax);
    refused("GNU L", with_good(vec![raw("././@LongLink", b'L', b"manifest.json\0"), raw(LAYER, b'0', &bad)]), Refusal::Kind);
    let mut hard = raw("h", b'1', b"");
    hard.link = "manifest.json".to_string();
    refused("a hard link", with_good(vec![hard]), Refusal::Kind);
    for kind in *b"3467gKSV" {
        refused(&format!("kind {}", kind as char), with_good(vec![raw("odd", kind, b"")]), Refusal::Kind);
    }
    refused("two manifests", with_good(vec![raw("manifest.json", b'0', &manifest_for(&[&tag_of_recipe()]))]), Refusal::Twice);
    refused("a layer twice", with_good(vec![raw(LAYER, b'0', b"again")]), Refusal::Twice);
    for name in ["blobs/../manifest.json", "/manifest.json", "blobs//sha256", "./blobs/./sha256", "..", "blobs\\sha256"] {
        refused(name, with_good(vec![raw(name, b'0', b"x")]), Refusal::Name);
    }
    let hidden = raw_tar(&[raw("manifest.json", b'0', &bad)]);
    let hidden = hidden[..hidden.len() - 1024].to_vec();
    refused("a folder with data", with_good(vec![raw(&format!("{}/", "e".repeat(64)), b'5', &hidden)]), Refusal::HeaderOnlyData);
    let mut with_data = link(&format!("{}/layer.tar", "e".repeat(64)), "x");
    with_data.data = hidden;
    refused("a link with data", with_good(vec![with_data]), Refusal::HeaderOnlyData);
    refused("a file named like a folder", with_good(vec![raw("blobs/", b'0', b"")]), Refusal::Name);
    refused("no manifest", raw_tar(&blobs()), Refusal::NoManifest);
    let mut missing = blobs();
    missing.truncate(3);
    missing.push(raw("manifest.json", b'0', &manifest_for(&[&tag_of_recipe()])));
    refused("a layer the manifest names that isn't there", raw_tar(&missing), Refusal::Missing);
    let mut broken = with_good(vec![]);
    broken[148] ^= 1;
    refused("a checksum that doesn't hold", broken, Refusal::Checksum);
}

#[test]
fn a_tar_shaped_like_a_docker_save_is_written_fresh_and_loaded() {
    let stand = Stand::new(&[]);
    let tag = tag_of_recipe();
    let id = "e".repeat(64);
    let layer = LAYER.rsplit_once('/').unwrap().1;
    let index = serde_json::json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.index.v1+json",
        "manifests": [{ "mediaType": "application/vnd.oci.image.manifest.v1+json", "digest": format!("sha256:{}", "c".repeat(64)), "size": 2, "annotations": {
            "io.containerd.image.name": format!("docker.io/library/{tag}"),
            "org.opencontainers.image.ref.name": tag.rsplit_once(':').unwrap().1,
        } }],
    })
    .to_string();
    let tar = raw_tar(&[
        raw("blobs/", b'5', b""),
        raw("blobs/sha256/", b'5', b""),
        raw(CONFIG, b'0', br#"{"id":"sha256:loaded"}"#),
        raw(LAYER, b'0', &[7u8; 1500]),
        raw(&format!("{id}/"), b'5', b""),
        link(&format!("{id}/layer.tar"), &format!("../blobs/sha256/{layer}")),
        raw("PaxHeaders/i", b'x', &pax(&[("mtime", "1700000000.5"), ("uname", "root")])),
        raw("index.json", b'0', index.as_bytes()),
        raw("manifest.json", b'0', &manifest_for(&[&tag])),
        raw("oci-layout", b'0', br#"{"imageLayoutVersion":"1.0.0"}"#),
    ]);
    let written = entries_written(&rewritten(&tar).unwrap());
    let names: Vec<&str> = written.iter().map(|entry| entry.0.as_str()).collect();
    assert_eq!(names[0], "blobs/");
    assert!(names.ends_with(&["manifest.json"]) || names.contains(&"manifest.json"), "{names:?}");
    // Folders 0755, files 0644, links 0777; the link last of the blobs, after what it names.
    for (name, kind, mode, linked, _) in &written {
        let want = match kind {
            b'5' => "0000755",
            b'2' => "0000777",
            _ => "0000644",
        };
        assert_eq!(mode, want, "{name}");
        if *kind == b'2' {
            assert_eq!(linked, &format!("../blobs/sha256/{layer}"));
        }
    }
    let layer_at = names.iter().position(|name| *name == LAYER).unwrap();
    let link_at = names.iter().position(|name| *name == format!("{id}/layer.tar")).unwrap();
    assert!(layer_at < link_at);
    let (result, loaded) = load_tar(&stand, &tar);
    assert_eq!(result, Ok(()));
    assert!(stand.ran("load"));
    assert_eq!(stand.images(), vec![loaded], "exactly the loaded tag, never the built one");
}

#[test]
fn a_tar_shaped_like_a_podman_docker_archive_is_loaded_without_its_repositories() {
    let stand = Stand::new(&[]);
    let tag = tag_of_recipe();
    let (config, layer) = ("a".repeat(64), "b".repeat(64));
    let manifest = serde_json::json!([{ "Config": format!("{config}.json"), "RepoTags": [format!("localhost/{tag}")], "Layers": [format!("{layer}.tar")] }]).to_string();
    let repositories = format!(r#"{{"busybox":{{"latest":"{config}"}}}}"#);
    let tar = raw_tar(&[
        raw(&format!("{layer}.tar"), b'0', &[3u8; 900]),
        raw(&format!("{config}.json"), b'0', br#"{"id":"sha256:loaded"}"#),
        raw("manifest.json", b'0', manifest.as_bytes()),
        raw("repositories", b'0', repositories.as_bytes()),
    ]);
    let written = entries_written(&rewritten(&tar).unwrap());
    let names: Vec<&str> = written.iter().map(|entry| entry.0.as_str()).collect();
    assert_eq!(names[0], "blobs/");
    assert!(!names.contains(&"repositories"), "{names:?}");
    let (result, loaded) = load_tar(&stand, &tar);
    assert_eq!(result, Ok(()));
    assert_eq!(stand.images(), vec![loaded], "the tag as written by the app, not busybox");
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
    let other = compressed(&good_tar(&manifest_for(&[&recipe.tag()]), b"another layer"));
    put_image(typing._folder.path(), &recipe, &other);
    dispatch(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)));
    assert!(label(&typing, cx, DEMO_SIZE_ID).is_some(), "the new archive's load is asked about");
}


// ---------------------------------------------------------------------------------------------
// Running inside the container: every live terminal and every button's text of a talk with a
// recipe goes to its container, by `exec`, with the stand-in engine and the real helper.

#[path = "support/helper.rs"]
mod helper;
#[path = "support/show.rs"]
mod show;

use show::{Rehearsal, rehearse, until_in};
use stagepack_studio::demo::container::{CANT_KEEP_RUNNING, Container, STARTING_DEMO};
use stagepack_studio::live_terminal::{HELPER_ENV, LiveTerminals, Session, TYPED_HIDES};
use stagepack_studio::slide_editor::{TERMINAL_KEEP_ID, TERMINAL_START_ID};
use stagepack_studio::workspace_view::{NOTHING_TO_RESET, ResetDemo};

/// A terminal tag running `command` at `x`, with a screen of 40 by 6.
fn terminal(command: &str, x: u32) -> String {
    format!("<Terminal id=\"t\" run='{command}' cols=\"40\" rows=\"6\" x=\"{x}\" y=\"100\" w=\"640\" h=\"360\" />")
}

/// A button that types `text` into the terminal `t`, at (1000, 600) to (1400, 800).
fn typing_button(text: &str) -> String {
    format!("<Button label=\"Type\" run=\"{text}\" in=\"t\" x=\"1000\" y=\"600\" w=\"400\" h=\"200\" />")
}

impl Stand {
    /// The helper is found, for as long as this is held.
    fn with_helper(self) -> Stand {
        // SAFETY: tests that set these take their turn on `ENVIRONMENT`, which this holds.
        unsafe { std::env::set_var(HELPER_ENV, helper::helper_program()) };
        self
    }

    /// The containers the engine has running now, by name, each with its mount's source.
    fn running(&self) -> Vec<(String, PathBuf)> {
        let Ok(entries) = std::fs::read_dir(self.dir.path().join("state/running")) else { return Vec::new() };
        entries
            .flatten()
            .map(|entry| (entry.file_name().to_string_lossy().to_string(), PathBuf::from(std::fs::read_to_string(entry.path()).unwrap_or_default())))
            .collect()
    }

    fn is_running(&self, name: &str) -> bool {
        self.running().iter().any(|(known, _)| known == name)
    }

    /// Each `run` the engine was asked for, in order.
    fn runs(&self) -> Vec<Vec<String>> {
        self.logged().into_iter().filter(|args| args.first().is_some_and(|word| word == "run")).collect()
    }

    fn execs(&self) -> Vec<Vec<String>> {
        self.logged().into_iter().filter(|args| args.first().is_some_and(|word| word == "exec")).collect()
    }
}

/// A folder talk of `slides` with the recipe, whose image the engine has, opened in a window that
/// remembers in a scratch file. With `allowed`, the talk's demo has its yes for this session.
fn container_talk(cx: &mut TestAppContext, stand: &Stand, slides: &str, allowed: bool) -> (Typing, Recipe, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), slides).unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    stand.add_image(&recipe.tag());
    let typing = open_folder(cx, folder, None);
    let scratch = tempfile::tempdir().unwrap();
    let permissions = RunPermissions::load(scratch.path().join("terminal-permissions.json"));
    typing.view.update(cx, |view, _| view.set_run_permissions_for_test(permissions));
    if allowed {
        allow(&typing, cx, &recipe);
    }
    (typing, recipe, scratch)
}

fn allow(typing: &Typing, cx: &mut TestAppContext, recipe: &Recipe) {
    let hex = recipe.hex();
    typing.view.update(cx, |view, cx| view.allow_demo_for_test(&hex, cx));
}

fn live_of(typing: &Typing, cx: &TestAppContext) -> LiveTerminals {
    typing.view.read_with(cx, |view, _| view.live())
}

/// The names of the editor's container and the show's, as the window has them.
fn containers(typing: &Typing, cx: &TestAppContext) -> (Option<String>, Option<String>) {
    typing.view.read_with(cx, |view, _| view.demo_containers())
}

fn screen_text(session: &Session) -> String {
    let screen = session.screen();
    let mut text = String::new();
    for row in screen.rows() {
        let line: String = row.iter().map(|cell| cell.text).collect();
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

/// Selects the terminal on the slide shown and presses *Start*.
fn press_start(typing: &Typing, cx: &mut TestAppContext) {
    let tag = thing(typing, cx, "<Terminal");
    let at = typing.at(cx, tag.rect.x + tag.rect.w / 5., tag.rect.y + tag.rect.h / 5.);
    typing.click(cx, at);
    click_on(typing, cx, TERMINAL_START_ID);
}

/// The sentences shown on plain panels over the show's terminals.
fn panels(show: &Rehearsal, cx: &TestAppContext) -> Vec<String> {
    show.canvas(cx).read_with(cx, |canvas, _| canvas.demo_panels())
}

/// Closes `typing`'s window and waits for every container to be gone.
fn close_and_wait(typing: &Typing, cx: &mut TestAppContext, stand: &Stand) {
    let _ = cx.update_window(typing.handle, |_, window, _| window.remove_window());
    cx.run_until_parked();
    let end = Instant::now() + Duration::from_secs(15);
    while !stand.running().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    assert!(stand.running().is_empty(), "left running: {:?}", stand.running());
}

#[gpui_kit::test]
fn a_terminal_in_a_talk_with_a_container_runs_by_exec(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"echo ready; cat\"", 100));
    let (typing, recipe, _scratch) = container_talk(cx, &stand, &slides, false);
    let live = live_of(&typing, cx);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    press_start(&typing, cx);
    // The demo's own question, and not G5's.
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)), "the demo's question; status {:?}", typing.status(cx));
    assert!(!showing(&typing, cx, RUN_ASK_ID));
    assert_eq!(stand.logged(), Vec::<Vec<String>>::new(), "nothing before the yes");
    click(&typing, cx, DEMO_YES_ID);
    assert!(until(&typing, cx, 20, |_, _| live.running() == 1), "it runs; status {:?}", typing.status(cx));
    let session = live.get(&live.ids()[0]).unwrap();
    assert!(until(&typing, cx, 10, |_, _| screen_text(&session).contains("ready")), "{}", screen_text(&session));
    assert!(!showing(&typing, cx, RUN_ASK_ID), "G5's question is never asked");

    let name = containers(&typing, cx).0.expect("the editor's container");
    assert!(name.starts_with(&format!("stagepack-{}-", std::process::id())), "{name}");
    let folder = typing._folder.path().canonicalize().unwrap();
    let mount = format!("type=bind,source={},target=/talk", folder.display());
    let tag = recipe.tag();
    let want_run: Vec<String> = [
        "run", "--rm", "-i", "--pull=never", "--name", &name, "--label", "io.stagepack-studio=1", "--security-opt", "no-new-privileges", "--mount", &mount, "-w",
        "/talk", "--entrypoint", "cat", &tag,
    ]
    .iter()
    .map(|word| word.to_string())
    .collect();
    assert_eq!(stand.runs(), vec![want_run]);
    let want_exec: Vec<String> =
        ["exec", "-it", "-w", "/talk", "-e", "TERM=xterm-256color", "-e", "COLUMNS=40", "-e", "LINES=6", &name, "sh", "-c", "echo ready; cat"]
            .iter()
            .map(|word| word.to_string())
            .collect();
    assert_eq!(stand.execs(), vec![want_exec]);
    assert!(stand.is_running(&name));
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn a_button_types_into_the_container_terminal_without_asking(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n\n{}\n\n---\n\n# Two\n\n{}\n\n{}\n", terminal("sh -c \"cat; : 1\"", 100), typing_button("hello"), terminal("sh -c \"cat; : 2\"", 100), typing_button("hel\u{200B}lo"));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    let live = live_of(&typing, cx);
    let show = rehearse(&typing, cx);
    assert!(until_in(cx, &show.windows(), 20, |_| live.running() == 1), "the terminal runs; status {:?}", typing.status(cx));
    show.click_slide(cx, 1200., 700.);
    let session = live.get(&live.ids()[0]).unwrap();
    assert!(until_in(cx, &show.windows(), 10, |_| screen_text(&session).lines().filter(|line| line.trim() == "hello").count() == 2), "{}", screen_text(&session));
    for window in show.windows() {
        assert!(!cx.update_window(window, |_, window, cx| { window.render_frame(cx); window.try_find(RUN_ASK_ID).is_some() }).unwrap(), "nothing is asked");
    }
    // Text that hides a character is still refused.
    show.press(cx, "right");
    assert_eq!(show.counter(cx), "2 / 2");
    assert!(until_in(cx, &show.windows(), 20, |_| live.running() >= 1));
    show.click_slide(cx, 1200., 700.);
    assert!(until(&typing, cx, 5, |t, cx| t.status(cx).as_deref() == Some(TYPED_HIDES)), "{:?}", typing.status(cx));
    show.press(cx, "escape");
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn a_hidden_character_in_a_terminal_word_is_refused_before_exec(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"echo\u{200B} hi\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    press_start(&typing, cx);
    assert!(
        until(&typing, cx, 10, |t, cx| t.status(cx).is_some_and(|said| said.contains("a character that can't be seen"))),
        "{:?}",
        typing.status(cx)
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(stand.execs().is_empty(), "{:?}", stand.logged());
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn the_show_starts_its_container_as_it_starts(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n---\n\n# Two\n\n{}\n", terminal("sh -c \"echo two; cat\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    let live = live_of(&typing, cx);
    let show = rehearse(&typing, cx);
    assert!(until_in(cx, &show.windows(), 20, |cx| containers(&typing, cx).1.is_some()), "the show's container; status {:?}", typing.status(cx));
    assert_eq!(show.counter(cx), "1 / 2", "before any slide with a terminal");
    assert_eq!(stand.runs().len(), 1);
    let name = containers(&typing, cx).1.unwrap();
    assert!(stand.is_running(&name));
    assert_eq!(live.sessions(), 0);
    // Coming to the terminal's slide, it runs at once, in it.
    show.press(cx, "right");
    assert!(until_in(cx, &show.windows(), 10, |_| live.running() == 1));
    assert!(stand.execs().iter().all(|exec| exec.contains(&name)), "{:?}", stand.execs());
    show.press(cx, "escape");
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn ending_the_show_removes_its_container_and_keeps_the_editors(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : e\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    let live = live_of(&typing, cx);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    press_start(&typing, cx);
    assert!(until(&typing, cx, 20, |_, _| live.running() == 1), "{:?}", typing.status(cx));
    let editor = containers(&typing, cx).0.expect("the editor's");
    let show = rehearse(&typing, cx);
    assert!(until_in(cx, &show.windows(), 20, |cx| containers(&typing, cx).1.is_some()));
    let shown = containers(&typing, cx).1.unwrap();
    assert_ne!(shown, editor, "a fresh one for the show");
    assert!(until_in(cx, &show.windows(), 10, |_| live.running() == 1 && stand.execs().iter().any(|exec| exec.contains(&shown))), "{:?}", stand.execs());
    show.press(cx, "escape");
    assert!(until(&typing, cx, 15, |_, _| !stand.is_running(&shown)), "the show's is removed");
    assert!(stand.logged().iter().any(|args| args[..] == ["rm", "-f", shown.as_str()]), "{:?}", stand.logged());
    assert_eq!(containers(&typing, cx), (Some(editor.clone()), None));
    assert!(stand.is_running(&editor), "the editor's is left as it is");
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn rehearsing_twice_gives_two_fresh_containers(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : r\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    let mut names = Vec::new();
    for _ in 0..2 {
        let show = rehearse(&typing, cx);
        assert!(until_in(cx, &show.windows(), 20, |cx| containers(&typing, cx).1.is_some()), "{:?}", typing.status(cx));
        names.push(containers(&typing, cx).1.unwrap());
        show.press(cx, "escape");
        let last = names.last().unwrap().clone();
        assert!(until(&typing, cx, 15, |_, _| !stand.is_running(&last)), "removed with its show");
    }
    assert_ne!(names[0], names[1]);
    assert_eq!(stand.runs().len(), 2);
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn reset_demo_starts_a_clean_editor_container(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : z\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    let live = live_of(&typing, cx);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    dispatch(&typing, cx, ResetDemo);
    assert_eq!(typing.status(cx).as_deref(), Some(NOTHING_TO_RESET));
    press_start(&typing, cx);
    assert!(until(&typing, cx, 20, |_, _| live.running() == 1));
    let first = containers(&typing, cx).0.unwrap();
    dispatch(&typing, cx, ResetDemo);
    assert!(until(&typing, cx, 20, |t, cx| containers(t, cx).0.is_some_and(|name| name != first)), "a clean one; {:?}", typing.status(cx));
    let second = containers(&typing, cx).0.unwrap();
    assert!(until(&typing, cx, 15, |_, _| !stand.is_running(&first) && stand.is_running(&second)));
    assert!(until(&typing, cx, 10, |_, _| live.running() == 0), "what ran in the old one ended with it");
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn closing_the_window_removes_every_container(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : w\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    let live = live_of(&typing, cx);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    press_start(&typing, cx);
    assert!(until(&typing, cx, 20, |_, _| live.running() == 1));
    let show = rehearse(&typing, cx);
    assert!(until_in(cx, &show.windows(), 20, |cx| containers(&typing, cx).1.is_some()));
    assert_eq!(stand.running().len(), 2);
    close_and_wait(&typing, cx, &stand);
}

#[test]
fn the_app_dying_leaves_nothing_running() {
    let stand = Stand::new(&[]);
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), "# T\n").unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    stand.add_image(&recipe.tag());
    let found = engine::find(None).unwrap();
    let place = stagepack_studio::document::TalkPlace::Folder(folder.path().to_path_buf());
    let mut container = Container::start(&found, &recipe.tag(), &place, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let name = container.name().to_string();
    assert!(stand.is_running(&name));
    // As when the app ends however it ends: its end of `cat`'s input closes, and nothing else.
    container.close_input_for_tests();
    let end = Instant::now() + Duration::from_secs(10);
    while stand.is_running(&name) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!stand.is_running(&name), "`cat` saw the end of its input, and the container went");
    assert!(!stand.ran("rm"), "nothing else did it: {:?}", stand.logged());
    drop(container);
}

#[gpui_kit::test]
fn a_packed_talk_runs_on_a_scratch_copy(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let folder = tempfile::tempdir().unwrap();
    let unpacked = folder.path().join("talk");
    std::fs::create_dir_all(&unpacked).unwrap();
    std::fs::write(unpacked.join("slides.md"), format!("# Packed\n\n{}\n", terminal("sh -c \"echo made > made.txt; echo done; cat\"", 100))).unwrap();
    let recipe = write_recipe(&unpacked, RECIPE);
    stand.add_image(&recipe.tag());
    let file = folder.path().join("talk.sptx");
    slides_engine::pack_folder(&unpacked, &file, "test").unwrap();
    let talk = stagepack_studio::document::Document::open_packed(&file, slides_engine::Fonts::bundled_only()).unwrap();
    let typing = open_document(cx, talk, folder, file.clone(), |_, _| {});
    allow(&typing, cx, &recipe);
    let live = live_of(&typing, cx);
    let show = rehearse(&typing, cx);
    assert!(until_in(cx, &show.windows(), 20, |_| live.running() == 1), "{:?}", typing.status(cx));
    let session = live.get(&live.ids()[0]).unwrap();
    assert!(until_in(cx, &show.windows(), 10, |_| screen_text(&session).contains("done")), "{}", screen_text(&session));
    let (_, source) = stand.running().into_iter().next().expect("its container");
    assert!(source.join("made.txt").is_file(), "the demo wrote into /talk");
    assert!(source.starts_with(stand.dir.path().join("scratch")), "a scratch copy: {}", source.display());
    assert!(source.join("slides.md").is_file());
    show.press(cx, "escape");
    assert!(until(&typing, cx, 15, |_, _| !source.exists()), "the scratch copy is gone with the show");
    let names = slides_engine::open_packed(&file).unwrap().names();
    assert!(!names.iter().any(|name| name.contains("made.txt")), "{names:?}");
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn no_engine_shows_the_recording_or_the_sentence(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/demo.cast"), "{\"version\": 2, \"width\": 40, \"height\": 6}\n[0.1, \"o\", \"hello\\r\\n\"]\n").unwrap();
    let slides = format!(
        "# One\n\n<Terminal run=\"sh\" src=\"assets/demo.cast\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n\n{}\n",
        terminal("sh", 1000)
    );
    std::fs::write(folder.path().join("slides.md"), &slides).unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    let typing = open_folder(cx, folder, None);
    allow(&typing, cx, &recipe);
    engine::use_for_tests(None);
    let live = live_of(&typing, cx);
    let show = rehearse(&typing, cx);
    assert!(
        until_in(cx, &show.windows(), 10, |cx| panels(&show, cx) == vec!["This demo needs Docker or Podman.".to_string()]),
        "{:?}",
        panels(&show, cx)
    );
    assert!(until_in(cx, &show.windows(), 10, |cx| show.canvas(cx).read_with(cx, |canvas, _| !canvas.playing_recordings().is_empty())), "its recording plays");
    assert_eq!(live.sessions(), 0);
    assert!(stand.logged().is_empty(), "{:?}", stand.logged());
    show.press(cx, "escape");
}

#[gpui_kit::test]
fn not_prepared_says_choose_prepare_demo(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    stand.forget_images();
    let show = rehearse(&typing, cx);
    assert!(until_in(cx, &show.windows(), 10, |cx| panels(&show, cx) == vec![NOT_PREPARED.to_string()]), "{:?}", panels(&show, cx));
    assert!(!stand.ran("build") && !stand.ran("run"), "{:?}", stand.logged());
    show.press(cx, "escape");
    press_start(&typing, cx);
    assert!(until(&typing, cx, 10, |t, cx| t.status(cx).as_deref() == Some(NOT_PREPARED)), "{:?}", typing.status(cx));
    assert!(!stand.ran("build"));
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn an_image_without_cat_says_so(cx: &mut TestAppContext) {
    let stand = Stand::new(&[("no-cat", "1")]).with_helper();
    assert_eq!(CANT_KEEP_RUNNING, "This demo's image can't be kept running: it needs `cat`. Base it on an image with a shell.");
    let slides = format!("# One\n\n{}\n", terminal("sh", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    press_start(&typing, cx);
    assert!(until(&typing, cx, 20, |t, cx| t.status(cx).as_deref() == Some(CANT_KEEP_RUNNING)), "{:?}", typing.status(cx));
    assert!(stand.execs().is_empty());
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn the_show_says_starting_the_demo_while_it_starts(cx: &mut TestAppContext) {
    assert_eq!(STARTING_DEMO, "Starting the demo…");
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : s\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, false);
    let live = live_of(&typing, cx);
    let show = rehearse(&typing, cx);
    // Waiting for its yes, the terminal says the demo is starting.
    assert!(until_in(cx, &show.windows(), 10, |cx| panels(&show, cx) == vec![STARTING_DEMO.to_string()]), "{:?}", panels(&show, cx));
    assert!(until_in(cx, &show.windows(), 10, |cx| cx.update_window(show.presenter, |_, window, cx| { window.render_frame(cx); window.try_find(DEMO_ASK_ID).is_some() }).unwrap()), "the presenter is asked");
    cx.update_window(show.presenter, |_, window, cx| { window.render_frame(cx); window.click(DEMO_YES_ID, cx); }).unwrap();
    assert!(until_in(cx, &show.windows(), 20, |_| live.running() == 1), "it starts as soon as it's ready; {:?}", typing.status(cx));
    assert!(until_in(cx, &show.windows(), 10, |cx| panels(&show, cx).is_empty()));
    show.press(cx, "escape");
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn keep_as_recording_works_in_a_container(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("printf hello", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    let live = live_of(&typing, cx);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    press_start(&typing, cx);
    assert!(until(&typing, cx, 20, |_, _| live.sessions() == 1 && live.running() == 0), "the program ended; {:?}", typing.status(cx));
    assert!(stand.execs().len() == 1, "{:?}", stand.logged());
    let session = live.get(&live.ids()[0]).unwrap();
    assert!(screen_text(&session).contains("hello"));
    assert!(session.can_keep());
    click_on(&typing, cx, TERMINAL_KEEP_ID);
    assert!(typing.source(cx).contains("src=\"assets/printf.cast\""), "{}", typing.source(cx));
    drop(session);
    close_and_wait(&typing, cx, &stand);
}

// ---------------------------------------------------------------------------------------------
// The final review's fixes: an image loaded for one talk is that talk's alone, each container
// waits for its own yes, a move or a Save As leaves nothing on the old place, and Cancel is quick
// even while the engine is still starting.

use stagepack_studio::workspace_view::{PACKING_IN_PLACE, SAVE_AS_FOLDER_ID};

/// A folder talk of `slides` with the recipe, and the packed image `archive` if given, opened in
/// a window that remembers in a scratch file. The engine has no image of it.
fn folder_talk(cx: &mut TestAppContext, slides: &str, archive: Option<&[u8]>) -> (Typing, Recipe, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), slides).unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    if let Some(archive) = archive {
        put_image(folder.path(), &recipe, archive);
    }
    let typing = open_folder(cx, folder, None);
    let scratch = tempfile::tempdir().unwrap();
    let permissions = RunPermissions::load(scratch.path().join("terminal-permissions.json"));
    typing.view.update(cx, |view, _| view.set_run_permissions_for_test(permissions));
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    (typing, recipe, scratch)
}

/// The packed image of the recipe, as a Pack for travel of the built image writes it.
fn recipes_archive() -> Vec<u8> {
    image_archive(&[&tag_of_recipe()])
}

#[gpui_kit::test]
fn an_image_loaded_for_one_talk_is_never_another_talks(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let archive = recipes_archive();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : l\"", 100));
    // Talk A loads its packed image, with the yes to load it.
    let (a, _recipe, _sa) = folder_talk(cx, &slides, Some(&archive));
    with_yes(&a, cx, PrepareDemo);
    assert_eq!(done(&a, cx), PREPARED);
    assert!(stand.ran("load") && !stand.ran("build"), "{:?}", stand.logged());
    // Talk B, another folder with the same recipe and its own yes to it, has no image of its own.
    let (b, recipe, _sb) = folder_talk(cx, &slides, None);
    allow(&b, cx, &recipe);
    press_start(&b, cx);
    assert!(until(&b, cx, 10, |t, cx| t.status(cx).as_deref() == Some(NOT_PREPARED)), "{:?}", b.status(cx));
    assert!(stand.runs().is_empty(), "A's image is never started for B: {:?}", stand.runs());
    // Prepare demo on B builds, though an image loaded for A is there.
    dispatch(&b, cx, PrepareDemo);
    assert_eq!(done(&b, cx), PREPARED);
    assert!(stand.ran("build"), "{:?}", stand.logged());
    // Talk C carries the same archive: it is asked its own load question.
    let (c, _recipe, _sc) = folder_talk(cx, &slides, Some(&archive));
    press_start(&c, cx);
    assert!(until(&c, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)), "{:?}", c.status(cx));
    assert!(label(&c, cx, DEMO_SIZE_ID).is_some(), "the load is asked about");
    assert!(lines(&c, cx).contains(&DEMO_UNCHECKED.to_string()));
    click(&c, cx, DEMO_NO_ID);
    assert!(stand.runs().is_empty(), "{:?}", stand.runs());
    for typing in [&a, &b, &c] {
        close_and_wait(typing, cx, &stand);
    }
}

#[gpui_kit::test]
fn pack_for_travel_after_a_load_is_not_asked_again(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let (typing, _recipe, _scratch) = folder_talk(cx, "# T\n", Some(&recipes_archive()));
    with_yes(&typing, cx, PrepareDemo);
    assert_eq!(done(&typing, cx), PREPARED);
    dispatch(&typing, cx, PackDemo);
    assert!(
        until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID) || t.status(cx).as_deref() == Some(PACKED)),
        "{:?}",
        typing.status(cx)
    );
    assert!(!showing(&typing, cx, DEMO_ASK_ID), "the load's yes covers it");
    assert!(stand.ran("save"), "{:?}", stand.logged());
}

#[gpui_kit::test]
fn the_editors_container_and_the_shows_each_wait_for_their_own_yes(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : y\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, false);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    press_start(&typing, cx);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)), "the editor's question");
    // A show starts while the editor's container waits for its yes.
    typing.view.update(cx, |view, cx| view.rehearse_for_test(cx));
    cx.run_until_parked();
    let show = show::the_show(&typing, cx);
    assert!(until_in(cx, &show.windows(), 10, |cx| panels(&show, cx) == vec![STARTING_DEMO.to_string()]), "{:?}", panels(&show, cx));
    click(&typing, cx, DEMO_YES_ID);
    assert!(until_in(cx, &show.windows(), 20, |cx| containers(&typing, cx).0.is_some()), "the editor's container starts; {:?}", typing.status(cx));
    assert!(until_in(cx, &show.windows(), 20, |cx| containers(&typing, cx).1.is_some()), "and the show's");
    show.press(cx, "escape");
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn save_as_waits_while_pack_for_travel_asks_about_a_packed_talk(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]);
    let (typing, recipe) = packed_with(cx, RECIPE);
    assert!(until(&typing, cx, 10, |t, cx| bar_says(t, cx).is_some()));
    stand.add_image(&recipe.tag());
    // While it looks at the talk, before anything is asked (keys don't reach the window while
    // its question is open), a Save As waits.
    typing.with_window(cx, |window, cx| {
        window.dispatch_action(PackDemo.boxed_clone(), cx);
        window.dispatch_action(stagepack_studio::workspace_view::SaveAs.boxed_clone(), cx);
    });
    typing.settle(cx);
    assert_eq!(typing.status(cx).as_deref(), Some(PACKING_IN_PLACE));
    assert!(!showing(&typing, cx, SAVE_AS_FOLDER_ID), "no Save As is offered");
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID)));
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(done(&typing, cx), PACKED);
    // Done, it can be saved as anything again.
    typing.press(cx, "ctrl-shift-s");
    typing.settle(cx);
    assert!(showing(&typing, cx, SAVE_AS_FOLDER_ID));
}

#[gpui_kit::test]
fn save_as_ends_the_editors_container_on_the_old_folder(cx: &mut TestAppContext) {
    let stand = Stand::new(&[]).with_helper();
    let slides = format!("# One\n\n{}\n", terminal("sh -c \"cat; : m\"", 100));
    let (typing, _recipe, _scratch) = container_talk(cx, &stand, &slides, true);
    let live = live_of(&typing, cx);
    assert!(until(&typing, cx, 10, |t, cx| t.view.read_with(cx, |view, _| view.has_demo_recipe_for_test())));
    press_start(&typing, cx);
    assert!(until(&typing, cx, 20, |_, _| live.running() == 1), "{:?}", typing.status(cx));
    let old = containers(&typing, cx).0.expect("the editor's container");
    let elsewhere = tempfile::tempdir().unwrap();
    let out = elsewhere.path().join("moved");
    typing.press(cx, "ctrl-shift-s");
    click(&typing, cx, SAVE_AS_FOLDER_ID);
    let chosen = out.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert!(until(&typing, cx, 10, |_, _| out.join("slides.md").is_file()));
    assert!(until(&typing, cx, 15, |t, cx| containers(t, cx).0.is_none() && !stand.is_running(&old)), "the old folder's container ends");
    assert!(until(&typing, cx, 10, |_, _| live.running() == 0));
    // The next Start mounts the new place, after its own yes.
    press_start(&typing, cx);
    if until(&typing, cx, 10, |t, cx| showing(t, cx, DEMO_ASK_ID) || live.running() == 1) && showing(&typing, cx, DEMO_ASK_ID) {
        click(&typing, cx, DEMO_YES_ID);
    }
    assert!(until(&typing, cx, 20, |_, _| live.running() == 1), "{:?}", typing.status(cx));
    let mount = stand.runs().last().and_then(|run| run.iter().find(|word| word.starts_with("type=bind")).cloned()).unwrap();
    assert_eq!(mount, format!("type=bind,source={},target=/talk", out.canonicalize().unwrap().display()));
    close_and_wait(&typing, cx, &stand);
}

#[gpui_kit::test]
fn cancel_while_the_engine_is_still_starting_stops_within_a_second(cx: &mut TestAppContext) {
    let stand = Stand::new(&[("version-ms", "30000")]);
    let (typing, _recipe, _scratch) = talk_with(cx, RECIPE, None);
    with_yes(&typing, cx, PrepareDemo);
    assert!(until(&typing, cx, 10, |_, _| stand.ran("version")));
    std::thread::sleep(Duration::from_millis(200));
    let started = Instant::now();
    click(&typing, cx, CANCEL_PROGRESS_ID);
    assert!(until(&typing, cx, 5, |t, cx| !showing(t, cx, PROGRESS_ID)));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(1), "stopped in {took:?}");
    assert_eq!(typing.status(cx).as_deref(), Some(STOPPED));
    assert!(!stand.ran("build"));
}

#[test]
fn a_failed_loads_undo_leaves_a_tag_a_later_job_made() {
    let stand = Stand::new(&[("load-fails", "1"), ("load-ms", "1500")]);
    let folder = tempfile::tempdir().unwrap();
    let recipe = write_recipe(folder.path(), RECIPE);
    put_image(folder.path(), &recipe, &recipes_archive());
    let files = FolderFiles::new(folder.path().to_path_buf());
    let found = engine::find(None).unwrap();
    let digest = stagepack_studio::demo::archive_digest(&files, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let tag = recipe.loaded_tag(&digest);
    let loading = {
        let (found, recipe, digest, root) = (found.clone(), recipe.clone(), digest.clone(), folder.path().to_path_buf());
        std::thread::spawn(move || jobs::load(&found, &recipe, &FolderFiles::new(root), &digest, &Meter::default()))
    };
    // While the load runs, another job begins for the tag and makes it.
    let end = Instant::now() + Duration::from_secs(10);
    while !stand.ran("load") && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(300));
    let _ = jobs::ready(&found, &tag);
    stand.add_image(&tag);
    assert!(loading.join().unwrap().is_err());
    assert!(!stand.ran("rmi"), "{:?}", stand.logged());
    assert!(stand.has_image(&tag), "the later job's image stays");
}

#[test]
fn a_fresh_index_names_the_whole_tag() {
    let tag = tag_of_recipe();
    let index = serde_json::json!({
        "schemaVersion": 2,
        "manifests": [{ "mediaType": "application/vnd.oci.image.manifest.v1+json", "digest": format!("sha256:{}", "c".repeat(64)), "size": 2, "annotations": {
            "io.containerd.image.name": format!("docker.io/library/{tag}"),
            "org.opencontainers.image.ref.name": tag.rsplit_once(':').unwrap().1,
            "org.example.kept": "as it was",
        } }],
    })
    .to_string();
    let tar = raw_tar(&[
        raw("blobs/", b'5', b""),
        raw("blobs/sha256/", b'5', b""),
        raw(CONFIG, b'0', br#"{"id":"sha256:loaded"}"#),
        raw(LAYER, b'0', &[7u8; 100]),
        raw("index.json", b'0', index.as_bytes()),
        raw("manifest.json", b'0', &manifest_for(&[&tag])),
    ]);
    let written = entries_written(&rewritten(&tar).unwrap());
    let json = |name: &str| -> serde_json::Value { serde_json::from_slice(&written.iter().find(|entry| entry.0 == name).unwrap().4).unwrap() };
    let loaded = loaded_of_recipe();
    let annotations = json("index.json")["manifests"][0]["annotations"].clone();
    assert_eq!(
        annotations,
        serde_json::json!({
            "io.containerd.image.name": format!("docker.io/library/{loaded}"),
            "org.opencontainers.image.ref.name": loaded,
            "org.example.kept": "as it was",
        })
    );
    assert_eq!(json("manifest.json")[0]["RepoTags"], serde_json::json!([loaded]), "the loaded tag alone");
    // An archive packed from a loaded image is the recipe's too, and is written as the new load.
    let again = raw_tar(&[
        raw("blobs/", b'5', b""),
        raw("blobs/sha256/", b'5', b""),
        raw(CONFIG, b'0', br#"{"id":"sha256:loaded"}"#),
        raw(LAYER, b'0', &[7u8; 100]),
        raw("manifest.json", b'0', &manifest_for(&[&format!("{tag}-fedcba9876543210")])),
    ]);
    let written = entries_written(&rewritten(&again).unwrap());
    let manifest: serde_json::Value = serde_json::from_slice(&written.iter().find(|entry| entry.0 == "manifest.json").unwrap().4).unwrap();
    assert_eq!(manifest[0]["RepoTags"], serde_json::json!([loaded]));
    // Anything else after the recipe's tag isn't.
    let other = raw_tar(&[
        raw("blobs/", b'5', b""),
        raw("blobs/sha256/", b'5', b""),
        raw(CONFIG, b'0', br#"{"id":"sha256:loaded"}"#),
        raw(LAYER, b'0', &[7u8; 100]),
        raw("manifest.json", b'0', &manifest_for(&[&format!("{tag}-evil")])),
    ]);
    assert_eq!(rewritten(&other).err(), Some(Refusal::Manifest));
}
