//! The Insert tab's Web page tool: a project chosen in the dialog, the ways to start it offered,
//! one put on the slide, and one on a slide changed. Nothing here starts anything.
#![cfg(unix)]

#[path = "support/typing.rs"]
mod typing;

use std::path::Path;

use gpui_kit::{ElementId, Entity, TestAppContext};
use stagepack_studio::insert_tools::INSERT_WEB_PAGE_ID;
use stagepack_studio::inspector::INSPECTOR_WEB_PAGE_ID;
use stagepack_studio::ribbon::TAB_INSERT_ID;
use stagepack_studio::web_page_tool::*;
use typing::*;

/// Presses `id`, which opens the system's dialog, and chooses `path` in it.
fn choose(typing: &Typing, cx: &mut TestAppContext, id: &'static str, path: &Path) {
    click_on(typing, cx, id);
    assert!(cx.did_prompt_for_paths(), "the dialog is asked for");
    let path = path.to_path_buf();
    cx.simulate_path_prompt_response(move |options| {
        assert_eq!((options.files, options.directories, options.multiple), (id == WEB_PAGE_FILE_ID, id == WEB_PAGE_FOLDER_ID, false));
        Some(vec![path])
    });
    cx.run_until_parked();
    typing.settle(cx);
}

fn panel(typing: &Typing, cx: &mut TestAppContext) -> Entity<WebPageTool> {
    typing.view.read_with(cx, |view, cx| view.ribbon().read(cx).web_page().clone())
}

fn shows(typing: &Typing, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
    bounds_of(typing, cx, id).is_some()
}

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("Makefile"), "PORT ?= 8765\nup: ## Start it\ndown:\n").unwrap();
    std::fs::write(folder.path().join("compose.yaml"), "services:\n  web:\n    ports:\n      - 8080:80\n").unwrap();
    folder
}

#[gpui_kit::test]
fn a_projects_folder_gives_ways_to_start_it_and_the_first_is_filled_in(cx: &mut TestAppContext) {
    let folder = project();
    let root = folder.path().display();
    let typing = open(cx, "# One\n\nSome words\n");
    click_on(&typing, cx, TAB_INSERT_ID);
    click_on(&typing, cx, INSERT_WEB_PAGE_ID);
    let tool = panel(&typing, cx);
    assert_eq!(tool.read_with(cx, |tool, cx| tool.problem(cx)), Some(NEEDS_ADDRESS));
    choose(&typing, cx, WEB_PAGE_FOLDER_ID, folder.path());
    assert_eq!(
        tool.read_with(cx, |tool, cx| tool.values(cx)),
        ["http://127.0.0.1:8765/".to_string(), format!("make -C {root} up"), format!("make -C {root} down")]
    );
    assert!(shows(&typing, cx, way_id(1)) && !shows(&typing, cx, way_id(2)));
    assert_eq!(typing.source(cx), "# One\n\nSome words\n", "nothing is written till it's asked for");
    // Another way, then onto the slide.
    click_on(&typing, cx, way_id(1));
    click_on(&typing, cx, WEB_PAGE_DONE_ID);
    let source = typing.source(cx);
    let file = folder.path().join("compose.yaml");
    let commands = format!("run=\"docker compose -f {0} up\" stop=\"docker compose -f {0} down -t 5\" wait=\"300\"", file.display());
    assert!(source.contains(&format!("<Web src=\"http://127.0.0.1:8080/\" {commands} x=\"160\"")), "{source}");
    assert!(selected(&typing, cx).is_some(), "it's selected");
    assert!(!shows(&typing, cx, WEB_PAGE_PANEL_ID));
    typing.document(cx).read_with(cx, |document, _| assert_eq!(document.undo_label(), Some("Insert web page")));
}

#[gpui_kit::test]
fn a_dockerfile_is_put_on_the_slide_whatever_its_path_holds(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let app = folder.path().join("my app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(app.join("Dockerfile"), "FROM x\nEXPOSE 3000\n").unwrap();
    let typing = open(cx, "# One\n");
    click_on(&typing, cx, TAB_INSERT_ID);
    click_on(&typing, cx, INSERT_WEB_PAGE_ID);
    choose(&typing, cx, WEB_PAGE_FILE_ID, &app.join("Dockerfile"));
    let run = panel(&typing, cx).read_with(cx, |tool, cx| tool.values(cx))[1].clone();
    click_on(&typing, cx, WEB_PAGE_DONE_ID);
    let (slide, range) = selected(&typing, cx).expect("it's on the slide");
    typing.document(cx).read_with(cx, |document, _| {
        let tag = slides_format::find_tag(document.talk(), slide, &range).unwrap();
        assert_eq!((tag.name.as_str(), tag.attr("src")), ("Web", Some("http://127.0.0.1:3000/")));
        assert_eq!(tag.attr("run"), Some(run.as_str()), "the command reads back as it was shown");
    });
}

#[gpui_kit::test]
fn a_page_with_no_project_is_written_by_hand_and_checked(cx: &mut TestAppContext) {
    let typing = open(cx, "# One\n");
    click_on(&typing, cx, TAB_INSERT_ID);
    click_on(&typing, cx, INSERT_WEB_PAGE_ID);
    let tool = panel(&typing, cx);
    typing.type_text(cx, "https://example.com/");
    assert_eq!(tool.read_with(cx, |tool, cx| tool.problem(cx)), Some(ONLY_LOCAL), "the address has the keyboard as the panel opens");
    click_on(&typing, cx, WEB_PAGE_DONE_ID);
    assert_eq!(typing.source(cx), "# One\n", "it's off while something is in the way");
    typing.press(cx, "ctrl-a");
    typing.type_text(cx, "http://localhost:5173/");
    assert_eq!(tool.read_with(cx, |tool, cx| tool.problem(cx)), None);
    click_on(&typing, cx, WEB_PAGE_DONE_ID);
    assert!(typing.source(cx).contains("<Web src=\"http://localhost:5173/\" x="), "{}", typing.source(cx));
}

#[gpui_kit::test]
fn a_web_page_on_a_slide_is_changed_from_the_inspector_in_one_step(cx: &mut TestAppContext) {
    let folder = project();
    let root = folder.path().display();
    let before = "# One\n\n<Web src=\"http://localhost:1/\" run=\"old\" poster=\"p.png\" x=\"100\" y=\"200\" w=\"900\" h=\"500\" />\n";
    let typing = open(cx, before);
    let web = thing(&typing, cx, "<Web");
    let at = middle(&typing, cx, &web);
    typing.click(cx, at);
    click_on(&typing, cx, INSPECTOR_WEB_PAGE_ID);
    let tool = panel(&typing, cx);
    assert_eq!(tool.read_with(cx, |tool, cx| tool.values(cx)), ["http://localhost:1/", "old", ""]);
    choose(&typing, cx, WEB_PAGE_FOLDER_ID, folder.path());
    click_on(&typing, cx, WEB_PAGE_DONE_ID);
    let source = typing.source(cx);
    assert_eq!(source.matches("<Web").count(), 1);
    for part in ["src=\"http://127.0.0.1:8765/\"".to_string(), format!("run=\"make -C {root} up\""), format!("stop=\"make -C {root} down\""), "poster=\"p.png\" x=\"100\"".into()] {
        assert!(source.contains(&part), "{part} in {source}");
    }
    typing.document(cx).update(cx, |document, _| document.undo().unwrap());
    assert_eq!(typing.source(cx), before, "one step");
}
