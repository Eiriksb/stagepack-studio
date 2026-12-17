//! The Insert tab's Terminal tool: a live terminal put on the slide from a command written by hand
//! or suggested from a project, and one on a slide changed. Nothing here runs anything.
#![cfg(unix)]

#[path = "support/typing.rs"]
mod typing;

use std::path::Path;

use gpui_kit::{Entity, TestAppContext};
use stagepack_studio::insert_tools::{INSERT_LIVE_TERMINAL_ID, INSERT_TERMINAL_ID};
use stagepack_studio::inspector::INSPECTOR_LIVE_TERMINAL_ID;
use stagepack_studio::live_terminal_tool::*;
use stagepack_studio::ribbon::TAB_INSERT_ID;
use typing::*;

fn choose(typing: &Typing, cx: &mut TestAppContext, id: &'static str, path: &Path) {
    click_on(typing, cx, id);
    assert!(cx.did_prompt_for_paths(), "the dialog is asked for");
    let path = path.to_path_buf();
    cx.simulate_path_prompt_response(move |_| Some(vec![path]));
    cx.run_until_parked();
    typing.settle(cx);
}

fn panel(typing: &Typing, cx: &mut TestAppContext) -> Entity<LiveTerminalTool> {
    typing.view.read_with(cx, |view, cx| view.ribbon().read(cx).live_terminal().clone())
}

fn open_panel(typing: &Typing, cx: &mut TestAppContext) -> Entity<LiveTerminalTool> {
    click_on(typing, cx, TAB_INSERT_ID);
    click_on(typing, cx, INSERT_LIVE_TERMINAL_ID);
    panel(typing, cx)
}

#[gpui_kit::test]
fn a_shell_is_ready_to_go_on_the_slide_as_the_panel_opens(cx: &mut TestAppContext) {
    let typing = open(cx, "# One\n");
    let tool = open_panel(&typing, cx);
    let command = tool.read_with(cx, |tool, cx| tool.command(cx));
    assert!(command == "bash" || command == "sh", "{command}");
    assert_eq!(typing.source(cx), "# One\n", "nothing is written till it's asked for");
    click_on(&typing, cx, LIVE_TERMINAL_DONE_ID);
    let source = typing.source(cx);
    assert!(source.contains(&format!("<Terminal run=\"{command}\" cols=\"80\" rows=\"24\" x=\"")), "{source}");
    assert!(selected(&typing, cx).is_some(), "it's selected, so Start is there to try it");
    assert!(bounds_of(&typing, cx, LIVE_TERMINAL_PANEL_ID).is_none());
    typing.document(cx).read_with(cx, |document, _| assert_eq!(document.undo_label(), Some("Insert live terminal")));
}

#[gpui_kit::test]
fn a_projects_containers_are_suggested_and_the_command_reads_back(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let app = folder.path().join("my app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(app.join("compose.yaml"), "services:\n  web:\n    ports:\n      - 8080:80\n  db:\n    image: x\n").unwrap();
    let typing = open(cx, "# One\n");
    let tool = open_panel(&typing, cx);
    choose(&typing, cx, LIVE_TERMINAL_FOLDER_ID, &app);
    let first = tool.read_with(cx, |tool, cx| tool.command(cx));
    assert!(first.contains("exec web sh"), "{first}");
    click_on(&typing, cx, way_id(1));
    let command = tool.read_with(cx, |tool, cx| tool.command(cx));
    assert!(command.contains("exec db sh"), "{command}");
    click_on(&typing, cx, LIVE_TERMINAL_DONE_ID);
    let (slide, range) = selected(&typing, cx).expect("it's on the slide");
    typing.document(cx).read_with(cx, |document, _| {
        let tag = slides_format::find_tag(document.talk(), slide, &range).unwrap();
        assert_eq!((tag.name.as_str(), tag.attr("run")), ("Terminal", Some(command.as_str())));
    });
}

#[gpui_kit::test]
fn a_command_that_cant_run_is_said_and_not_put_on(cx: &mut TestAppContext) {
    let typing = open(cx, "# One\n");
    let tool = open_panel(&typing, cx);
    typing.press(cx, "ctrl-a");
    typing.press(cx, "backspace");
    assert_eq!(tool.read_with(cx, |tool, cx| tool.problem(cx)), Some(NEEDS_COMMAND));
    typing.type_text(cx, "echo \"one");
    assert_eq!(tool.read_with(cx, |tool, cx| tool.problem(cx)), Some(BAD_COMMAND));
    click_on(&typing, cx, LIVE_TERMINAL_DONE_ID);
    assert_eq!(typing.source(cx), "# One\n");
}

#[gpui_kit::test]
fn a_recording_on_a_slide_is_made_live_from_the_inspector_in_one_step(cx: &mut TestAppContext) {
    let before = "# One\n\n<Terminal src=\"assets/a.cast\" x=\"100\" y=\"200\" w=\"900\" h=\"500\" />\n";
    let typing = open(cx, before);
    let terminal = thing(&typing, cx, "<Terminal");
    let at = middle(&typing, cx, &terminal);
    typing.click(cx, at);
    click_on(&typing, cx, INSPECTOR_LIVE_TERMINAL_ID);
    assert!(bounds_of(&typing, cx, INSERT_TERMINAL_ID).is_none(), "a recording isn't offered while one is changed");
    typing.press(cx, "ctrl-a");
    typing.type_text(cx, "htop");
    click_on(&typing, cx, LIVE_TERMINAL_DONE_ID);
    let source = typing.source(cx);
    assert_eq!(source.matches("<Terminal").count(), 1);
    assert!(source.contains("run=\"htop\"") && source.contains("src=\"assets/a.cast\""), "{source}");
    typing.document(cx).update(cx, |document, _| document.undo().unwrap());
    assert_eq!(typing.source(cx), before, "one step");
}

#[gpui_kit::test]
fn every_way_offered_for_a_dockerfile_reads_back_from_the_slide_as_it_was_shown(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("Dockerfile"), "FROM x\n").unwrap();
    let typing = open(cx, "# One\n");
    for index in 0..3 {
        let tool = open_panel(&typing, cx);
        choose(&typing, cx, LIVE_TERMINAL_FOLDER_ID, folder.path());
        click_on(&typing, cx, way_id(index));
        let command = tool.read_with(cx, |tool, cx| tool.command(cx));
        click_on(&typing, cx, LIVE_TERMINAL_DONE_ID);
        let (slide, range) = selected(&typing, cx).expect("it's on the slide");
        typing.document(cx).read_with(cx, |document, _| {
            let tag = slides_format::find_tag(document.talk(), slide, &range).unwrap();
            assert_eq!(tag.attr("run"), Some(command.as_str()));
        });
    }
}
