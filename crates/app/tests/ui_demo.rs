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
