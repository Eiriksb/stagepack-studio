//! A component in a line of text, in the editor: the caret through its words, a click on it, its
//! form, and Insert at the caret.

use std::path::{Path, PathBuf};

#[path = "support/typing.rs"]
mod typing;
#[path = "support/components.rs"]
mod components;
#[path = "support/compiler.rs"]
mod compiler;

use typing::*;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, px};
use slides_components::source_hash;
use slides_engine::{Hit, TextLayout};
use stagepack_studio::inspector::{Inspector, field_id};
use stagepack_studio::insert_tools::INSERT_COMPONENT_ID;
use stagepack_studio::palette::entry_id;
use stagepack_studio::ribbon::{MORE_RIGHT_ID, TAB_INSERT_ID};
use toolkit::{Color, Element, ShapeKind};

/// A sentence with a chip in it: `Uses ` is 0..5 of its paragraph, the chip's opening marker
/// 5..8, `AGPL` 8..12, its closing marker 12..15, and ` here.` 15..21.
const SENTENCE: &str = "# T\n\nUses <Chip kind=\"warn\">AGPL</Chip> here.\n";
const CHIP: &str = "<Chip kind=\"warn\">AGPL</Chip>";
/// A sentence a chip can be put in.
const PLAIN: &str = "# T\n\nUses here.\n";

/// The test `Chip`: its words in a rounded pill, and a `kind` that's one of four.
fn chip_module() -> Vec<u8> {
    let schema = r#"{"name":"Chip","props":[{"name":"kind","kind":{"Choice":["neutral","ok","warn","no"]},"optional":false}],"children":true}"#;
    let pill = toolkit::shape(ShapeKind::Rounded, 0.0, 0.0).radius(999.0).padding(12.0).outline(Color::rgb(0xb4, 0x53, 0x09)).outline_width(2.0).child(Element::Children);
    let element = serde_json::to_string(&toolkit::row_of(vec![pill])).unwrap();
    components::module(schema, &[], &element)
}

/// A talk of `source` with the test `Chip` and the fixture's interactive `Counter`, both built.
fn chip_talk(source: &str) -> tempfile::TempDir {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/components/components");
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("components")).unwrap();
    std::fs::create_dir(dir.path().join("build")).unwrap();
    std::fs::write(dir.path().join("slides.md"), source).unwrap();
    let counter = components::interactive_module(r#"{"name":"Counter","props":[],"children":false,"interactive":true}"#, &components::words("0"), None, false);
    let mut entries = Vec::new();
    for (file, tag, wasm) in [("chip", "Chip", chip_module()), ("counter", "Counter", counter)] {
        let source = std::fs::read(fixture.join(format!("{file}.rs"))).unwrap();
        std::fs::write(dir.path().join(format!("components/{file}.rs")), &source).unwrap();
        std::fs::write(dir.path().join(format!("build/{file}.wasm")), wasm).unwrap();
        entries.push(format!(r#"{{"tag":"{tag}","file":"{file}","source_hash":"{}"}}"#, source_hash(&source)));
    }
    std::fs::write(dir.path().join("build/index.json"), format!(r#"{{"format":1,"components":[{}]}}"#, entries.join(","))).unwrap();
    dir
}

fn inspector(typing: &Typing, cx: &TestAppContext) -> Entity<Inspector> {
    cx.read(|cx| typing.view.read(cx).inspector().clone())
}

fn labels(typing: &Typing, cx: &mut TestAppContext) -> Vec<String> {
    typing.settle(cx);
    let inspector = inspector(typing, cx);
    cx.read(|cx| inspector.read(cx).labels())
}

fn shown(typing: &Typing, cx: &mut TestAppContext, name: &str) -> Option<String> {
    typing.settle(cx);
    let inspector = inspector(typing, cx);
    cx.read(|cx| inspector.read(cx).shown(name, cx))
}

fn choose(typing: &Typing, cx: &mut TestAppContext, name: &str, value: &str) {
    let inspector = inspector(typing, cx);
    typing.with_window(cx, |window, cx| inspector.update(cx, |inspector, cx| inspector.choose(name, value, window, cx)));
    typing.settle(cx);
}

/// A point of the slide on the chip's word at `offset`, a little before its gap.
fn on_word(layout: &TextLayout, offset: usize) -> (f32, f32) {
    let (here, next) = (layout.caret(1, pos(0, offset)).unwrap(), layout.caret(1, pos(0, offset + 1)).unwrap());
    let x = (here.x + next.x) / 2.0 - 0.5;
    // The middle of the run of heights there that land on it, well clear of its edges.
    let ys: Vec<f32> = (0..here.height as usize).map(|down| here.top + down as f32).filter(|&y| layout.hit(x, y) == Some(Hit::Text { flow: 1, pos: pos(0, offset) })).collect();
    assert!(!ys.is_empty(), "a point on the chip's word");
    (x, ys[ys.len() / 2])
}

/// A point of the slide on the chip, away from its words: just inside its left edge.
fn on_edge(layout: &TextLayout) -> (f32, f32) {
    let left = layout.caret(1, pos(0, 5)).unwrap();
    let x = left.x + 2.0;
    let ys: Vec<f32> = (0..left.height as usize).map(|down| left.top + down as f32).filter(|&y| matches!(layout.hit(x, y), Some(Hit::Inline { .. }))).collect();
    assert!(!ys.is_empty(), "a point on the chip's edge");
    (x, ys[ys.len() / 2])
}

fn click_on_slide(typing: &Typing, cx: &mut TestAppContext, (x, y): (f32, f32)) {
    let at = typing.at(cx, x, y);
    typing.click(cx, at);
}

fn sentence(cx: &TestAppContext, typing: &Typing) -> String {
    typing.source(cx)
}

fn undo(typing: &Typing, cx: &mut TestAppContext) {
    typing.press(cx, "ctrl-z");
}

/// Picks `tag` from the Insert tab's list of components.
fn insert_component(typing: &Typing, cx: &mut TestAppContext, tag: &str) {
    click_on(typing, cx, TAB_INSERT_ID);
    for _ in 0..10 {
        let in_view = typing.with_window(cx, |window, cx| {
            window.render_frame(cx);
            let tool = window.try_find(INSERT_COMPONENT_ID).map(|found| found.bounds());
            tool.is_some_and(|bounds| bounds.origin.x + bounds.size.width <= px(1280.))
        });
        if in_view {
            break;
        }
        click_on(typing, cx, MORE_RIGHT_ID);
    }
    click_on(typing, cx, INSERT_COMPONENT_ID);
    typing.settle(cx);
    click_on(typing, cx, entry_id(tag));
}

fn selected_text(typing: &Typing, cx: &TestAppContext) -> Option<String> {
    let source = typing.source(cx);
    selected(typing, cx).map(|(_, range)| source[range].to_string())
}

fn folder_of(typing: &Typing) -> PathBuf {
    typing.file.parent().unwrap().to_path_buf()
}

#[gpui_kit::test]
fn clicking_a_chips_word_puts_the_caret_there_and_shows_its_form(cx: &mut TestAppContext) {
    let typing = open_folder(cx, chip_talk(SENTENCE), None);
    let layout = typing.layout(cx);
    click_on_slide(&typing, cx, on_word(&layout, 9));
    assert_eq!(typing.selection(cx), caret_at(pos(0, 9)));
    assert_eq!(labels(&typing, cx), ["Kind"]);
    assert!(shown(&typing, cx, "kind").is_some_and(|shown| !shown.is_empty()));

    // Its field takes the keyboard, as a click on it does, and `ok` is chosen: only `kind`'s bytes
    // change, and typing goes on where it was.
    let field = gpui_kit::SharedString::from(field_id("kind"));
    click_on(&typing, cx, field);
    choose(&typing, cx, "kind", "ok");
    assert_eq!(sentence(cx, &typing), SENTENCE.replace("warn", "ok"));
    assert_eq!(typing.selection(cx), caret_at(pos(0, 9)));
    typing.type_text(cx, "z");
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"ok\">AzGPL</Chip> here.\n");
}

#[gpui_kit::test]
fn the_form_follows_the_caret_while_typing_goes_on(cx: &mut TestAppContext) {
    let typing = open_folder(cx, chip_talk(SENTENCE), None);
    let layout = typing.layout(cx);
    click_on_slide(&typing, cx, on_word(&layout, 9));
    // Chosen with typing still going on: it goes on, in the text as it now reads.
    choose(&typing, cx, "kind", "no");
    assert_eq!(sentence(cx, &typing), SENTENCE.replace("warn", "no"));
    assert_eq!(typing.selection(cx), caret_at(pos(0, 9)));
    typing.type_text(cx, "y");
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"no\">AyGPL</Chip> here.\n");
    // Out of its words, the form is no longer the chip's.
    typing.press(cx, "end");
    assert_eq!(labels(&typing, cx), Vec::<String>::new());
}

#[gpui_kit::test]
fn clicking_its_edge_selects_it_whole_and_delete_removes_it(cx: &mut TestAppContext) {
    let typing = open_folder(cx, chip_talk(SENTENCE), None);
    let layout = typing.layout(cx);
    click_on_slide(&typing, cx, on_edge(&layout));
    let selection = typing.selection(cx);
    assert_eq!((selection.start(), selection.end()), (pos(0, 5), pos(0, 15)));
    assert_eq!(labels(&typing, cx), ["Kind"], "its form shows");
    typing.press(cx, "delete");
    assert_eq!(sentence(cx, &typing), SENTENCE.replace(CHIP, ""));
    undo(&typing, cx);
    assert_eq!(sentence(cx, &typing), SENTENCE);
}

#[gpui_kit::test]
fn arrows_and_backspace_at_the_edges(cx: &mut TestAppContext) {
    let typing = open_folder(cx, chip_talk(SENTENCE), None);
    // Before its opening marker.
    typing.click_text(cx, 1, pos(0, 3));
    typing.press(cx, "right");
    typing.press(cx, "right");
    assert_eq!(typing.selection(cx), caret_at(pos(0, 5)));
    // Into its words, as one step; Backspace just after its opening marker does nothing.
    typing.press(cx, "right");
    assert_eq!(typing.selection(cx), caret_at(pos(0, 8)));
    typing.press(cx, "backspace");
    assert_eq!(sentence(cx, &typing), SENTENCE);
    assert_eq!(typing.selection(cx), caret_at(pos(0, 8)));
    // Delete just before its closing marker does nothing.
    for _ in 0..4 {
        typing.press(cx, "right");
    }
    assert_eq!(typing.selection(cx), caret_at(pos(0, 12)));
    typing.press(cx, "delete");
    assert_eq!(sentence(cx, &typing), SENTENCE);
    // Out of its words; Backspace just after its closing marker selects it whole, and again
    // takes it away.
    typing.press(cx, "right");
    assert_eq!(typing.selection(cx), caret_at(pos(0, 15)));
    typing.press(cx, "backspace");
    assert_eq!(sentence(cx, &typing), SENTENCE);
    let selection = typing.selection(cx);
    assert_eq!((selection.start(), selection.end()), (pos(0, 5), pos(0, 15)));
    typing.press(cx, "backspace");
    assert_eq!(sentence(cx, &typing), SENTENCE.replace(CHIP, ""));
    undo(&typing, cx);
    assert_eq!(sentence(cx, &typing), SENTENCE);
    // Delete just before its opening marker selects it whole.
    typing.click_text(cx, 1, pos(0, 3));
    typing.press(cx, "right");
    typing.press(cx, "right");
    typing.press(cx, "delete");
    let selection = typing.selection(cx);
    assert_eq!((selection.start(), selection.end()), (pos(0, 5), pos(0, 15)));
    assert_eq!(sentence(cx, &typing), SENTENCE);
    // Typed just after its closing marker, text is outside it; between its markers, its words.
    typing.press(cx, "right");
    assert_eq!(typing.selection(cx), caret_at(pos(0, 15)));
    typing.type_text(cx, "x");
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"warn\">AGPL</Chip>x here.\n");
    for _ in 0..3 {
        typing.press(cx, "left");
    }
    assert_eq!(typing.selection(cx), caret_at(pos(0, 11)));
    typing.type_text(cx, "y");
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"warn\">AGPyL</Chip>x here.\n");
    // Enter in its words does nothing.
    typing.press(cx, "enter");
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"warn\">AGPyL</Chip>x here.\n");

    // A chip with no words is one step, and Backspace just after it takes it away.
    let alone = "# T\n\nA <Chip kind=\"ok\" /> b\n";
    let typing = open_folder(cx, chip_talk(alone), None);
    typing.click_text(cx, 1, pos(0, 1));
    typing.press(cx, "right");
    typing.press(cx, "right");
    assert_eq!(typing.selection(cx), caret_at(pos(0, 5)));
    typing.press(cx, "backspace");
    assert_eq!(sentence(cx, &typing), "# T\n\nA  b\n");
    undo(&typing, cx);
    assert_eq!(sentence(cx, &typing), alone);
}

#[gpui_kit::test]
fn insert_at_the_caret(cx: &mut TestAppContext) {
    let typing = open_folder(cx, chip_talk(PLAIN), None);
    typing.click_text(cx, 1, pos(0, 5));
    insert_component(&typing, cx, "Chip");
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"neutral\"></Chip>here.\n");
    assert_eq!(typing.selection(cx), caret_at(pos(0, 8)), "the caret is in its words");
    typing.type_text(cx, "AGPL");
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"neutral\">AGPL</Chip>here.\n");
    undo(&typing, cx);
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"neutral\"></Chip>here.\n");
    undo(&typing, cx);
    assert_eq!(sentence(cx, &typing), PLAIN);

    // With words selected, it wraps them.
    let typing = open_folder(cx, chip_talk(PLAIN), None);
    typing.click_text(cx, 1, pos(0, 5));
    for _ in 0..4 {
        typing.press(cx, "shift-right");
    }
    insert_component(&typing, cx, "Chip");
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip kind=\"neutral\">here</Chip>.\n");

    // With no caret, it's put on the slide as a block, as ever.
    let typing = open_folder(cx, chip_talk(PLAIN), None);
    insert_component(&typing, cx, "Chip");
    let inserted = selected_text(&typing, cx).expect("the chip is selected");
    assert!(inserted.starts_with("<Chip kind=\"neutral\" x="), "{inserted}");
    assert!(sentence(cx, &typing).starts_with(PLAIN), "{}", sentence(cx, &typing));
}

#[gpui_kit::test]
fn an_interactive_component_is_placed_as_a_block_even_with_a_caret(cx: &mut TestAppContext) {
    let typing = open_folder(cx, chip_talk(PLAIN), None);
    typing.click_text(cx, 1, pos(0, 5));
    insert_component(&typing, cx, "Counter");
    let inserted = selected_text(&typing, cx).expect("the counter is selected");
    assert!(inserted.starts_with("<Counter x="), "{inserted}");
    assert!(sentence(cx, &typing).starts_with(PLAIN), "the sentence is as it was: {}", sentence(cx, &typing));
}

#[gpui_kit::test]
fn a_library_chip_is_brought_and_inserted_at_the_caret(cx: &mut TestAppContext) {
    let typing = open(cx, PLAIN);
    let folder = folder_of(&typing);
    let root = tempfile::tempdir().unwrap();
    let library = stagepack_studio::library::Library::open(root.path()).unwrap();
    cx.update(|cx| {
        typing.view.update(cx, |view, cx| {
            view.set_no_watching_for_test();
            view.set_compile_for_test(compiler::fake_compiler().0);
            view.set_library_for_test(library, cx);
        })
    });
    typing.settle(cx);
    let library = cx.read(|cx| typing.view.read(cx).library(cx)).expect("a library");
    let source = library.source("Chip").unwrap();

    typing.click_text(cx, 1, pos(0, 5));
    insert_component(&typing, cx, "Chip");
    // The fake compiler's chip takes no words: it's one marker, and the caret is after it.
    assert_eq!(sentence(cx, &typing), "# T\n\nUses <Chip />here.\n");
    assert_eq!(typing.selection(cx), caret_at(pos(0, 8)));
    typing.press(cx, "ctrl-s");
    cx.run_until_parked();
    typing.settle(cx);
    assert_eq!(std::fs::read(folder.join("components/chip.rs")).unwrap(), source);
    assert!(folder.join("build/chip.wasm").exists());
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("build/index.json")).unwrap()).unwrap();
    let entry = index["components"].as_array().unwrap().iter().find(|entry| entry["tag"] == "Chip").expect("in the index").clone();
    assert_eq!(entry["origin"]["name"], "Chip");
    assert_eq!(entry["origin"]["library"], library.id());
}
