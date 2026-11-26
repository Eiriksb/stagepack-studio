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
    Before, DEMO_ALWAYS_ID, DEMO_ASK_ID, DEMO_FROM_ID, DEMO_NETWORK, DEMO_NO_ID, DEMO_RECIPE_ID, DEMO_SEES_TALK, DEMO_SIZE_ID, DEMO_TITLE, DEMO_TITLE_ID,
    DEMO_YES_ID,
};
use stagepack_studio::demo::engine;
use stagepack_studio::demo::recipe::Recipe;
use stagepack_studio::live_terminal::{Decision, RUN_ASK_ID, RunPermissions};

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

fn ask(typing: &Typing, cx: &mut TestAppContext, recipe: &Recipe, size: Option<u64>, before: Before) -> bool {
    let asked = cx
        .update_window(typing.handle, |_, window, cx| typing.view.update(cx, |view, cx| view.ask_for_demo(recipe, size, before, window, cx)))
        .unwrap();
    typing.settle(cx);
    asked
}

fn decision(typing: &Typing, cx: &mut TestAppContext, recipe: &Recipe) -> Decision {
    cx.read(|cx| typing.view.read(cx).demo_decision(recipe, cx))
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
    assert!(ask(&typing, cx, &recipe, None, Before::Build));
    assert_eq!(label(&typing, cx, DEMO_TITLE_ID).as_deref(), Some(DEMO_TITLE));
    assert_eq!(DEMO_TITLE, "Run this talk's demo?");
    assert_eq!(froms(&typing, cx), vec!["FROM alpine:3.20".to_string(), "FROM scratch AS two".to_string()]);
    assert_eq!(label(&typing, cx, DEMO_RECIPE_ID).as_deref(), Some(RECIPE), "the whole recipe");
    assert!(label(&typing, cx, DEMO_SIZE_ID).is_none());
    assert_eq!(DEMO_NETWORK, "It can use the network.");
    assert_eq!(DEMO_SEES_TALK, "It sees this talk's folder as /talk.");
    let all = typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        (0..30usize).filter_map(|n| window.try_find((stagepack_studio::demo::ask::DEMO_LINE_ID, n)).and_then(|l| l.label().map(str::to_string))).collect::<Vec<_>>()
    });
    assert!(all.contains(&DEMO_NETWORK.to_string()) && all.contains(&DEMO_SEES_TALK.to_string()), "{all:?}");
}

#[gpui_kit::test]
fn the_question_shows_the_size_before_a_load(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, Some(123_456_789), Before::Load));
    // Whole megabytes, as the paste question says them.
    assert_eq!(label(&typing, cx, DEMO_SIZE_ID).as_deref(), Some("The packed image is 123 MB."));
    assert!(label(&typing, cx, DEMO_RECIPE_ID).is_none(), "a load shows the size, not the recipe");
    assert_eq!(froms(&typing, cx).len(), 2);
    click(&typing, cx, DEMO_NO_ID);

    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, None, Before::Start));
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
    assert!(ask(&typing, cx, &recipe, None, Before::Build));
    click(&typing, cx, DEMO_NO_ID);
    assert!(!showing(&typing, cx, DEMO_ASK_ID));
    assert_eq!(decision(&typing, cx, &recipe), Decision::Refused);
    assert_eq!(logged(), "", "not even a version probe");

    // Escape, and Enter on the default, are no too.
    for key in ["escape", "enter"] {
        let (typing, recipe, _kept) = demo_window(cx);
        assert!(ask(&typing, cx, &recipe, None, Before::Start));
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
    assert!(ask(&typing, cx, &recipe, None, Before::Build));
    assert!(!ask(&typing, cx, &recipe, None, Before::Build), "one dialog at a time");
    assert_eq!(decision(&typing, cx, &recipe), Decision::Ask, "nothing was recorded");
    click(&typing, cx, DEMO_YES_ID);
    assert_eq!(decision(&typing, cx, &recipe), Decision::Run);
    assert!(!showing(&typing, cx, RUN_ASK_ID));
}

#[gpui_kit::test]
fn always_is_offered_for_a_folder_only(cx: &mut TestAppContext) {
    let (typing, recipe, _scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, None, Before::Build));
    assert!(showing(&typing, cx, DEMO_ALWAYS_ID));
    click(&typing, cx, DEMO_NO_ID);

    let packed = open_packed(cx, "# T\n");
    assert!(ask(&packed, cx, &recipe, Some(10_000_000), Before::Load));
    assert!(showing(&packed, cx, DEMO_YES_ID));
    assert!(!showing(&packed, cx, DEMO_ALWAYS_ID));
    click(&packed, cx, DEMO_YES_ID);
    assert_eq!(decision(&packed, cx, &recipe), Decision::Run, "this session");
}

#[gpui_kit::test]
fn always_is_remembered_by_folder_and_hash(cx: &mut TestAppContext) {
    let (typing, recipe, scratch) = demo_window(cx);
    assert!(ask(&typing, cx, &recipe, None, Before::Build));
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
    assert!(ask(&typing, cx, &recipe, None, Before::Build));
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
