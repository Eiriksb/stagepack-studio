//! A talk's copy of a component from your library: *Update* to the library's newer one, *Show
//! changes*, and *Add to my library*, each from the component's form, and each undone like any
//! other edit.

#[path = "support/typing.rs"]
mod typing;
#[path = "support/components.rs"]
mod components;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use typing::*;

use gpui_kit::{AppContext as _, TestAppContext};
use gpui_kit::test::TestWindowExt;
use slides_components::{BuildEntry, BuildIndex, Origin, component_tag, source_hash};
use slides_engine::{Fonts, Moment};
use stagepack_studio::added_files::{KEPT_FILE_CLASH, UPDATE_NOT_BROUGHT_BACK};
use stagepack_studio::builds::Compile;
use stagepack_studio::document::Document;
use stagepack_studio::inspector::{
    INSPECTOR_ADD_TO_LIBRARY_ID, INSPECTOR_MESSAGE_ID, INSPECTOR_SHOW_CHANGES_ID, INSPECTOR_UPDATE_ID, KEEP_LIBRARYS_ID,
    LIBRARY_CHANGES_ID, LIBRARY_QUESTION_ID, REPLACE_CHANGES_ID, REPLACE_IN_LIBRARY_ID, UPDATE_CANCEL_ID,
};
use stagepack_studio::library::{Library, LibraryFile, build_library};
use stagepack_studio::permissions::BuildPermissions;
use stagepack_studio::recovery::Recovery;
use stagepack_studio::saving::SaveTarget;
use stagepack_studio::workspace_view;

/// One slide with a Kicker on it, placed so it can be clicked.
const TALK: &str = "# One\n\n<Kicker x=\"100\" y=\"300\" w=\"600\" h=\"80\" />\n";
/// One slide with a Chip on it.
const CHIP_TALK: &str = "# One\n\n<Chip x=\"100\" y=\"300\" w=\"600\" h=\"80\" />\n";
/// The talk's own Chip, which isn't your library's.
const TALKS_CHIP: &str = "use toolkit::prelude::*;\n\n/// This talk's chip.\n#[component]\nfn Chip() -> Element {\n    text(\"chip\").size(40.0)\n}\n";
/// Another library's id.
const ANOTHER_LIBRARY: &str = "0123456789abcdef0123456789abcdef";

/// The size `source` writes its words at: what follows its first `.size(`, without a `.0`.
fn size_in(source: &str) -> String {
    let size = source.split(".size(").nth(1).and_then(|rest| rest.split(')').next()).unwrap_or_default();
    size.trim_end_matches(".0").to_string()
}

/// A compiler whose module for a source draws "size N", N being the size the source writes its
/// words at, so that what's drawn tells which source it was built from.
fn sizing_compiler() -> Compile {
    Arc::new(|_: &str, source: &str| {
        let tag = component_tag(source).expect("a component");
        let schema = format!(r#"{{"name":"{tag}","props":[],"children":false}}"#);
        Ok(components::module(&schema, &[], &components::words(&format!("size {}", size_in(source)))))
    })
}

struct Setup {
    typing: Typing,
    library: Rc<Library>,
    root: tempfile::TempDir,
}

/// Writes a talk of `text` in `folder`, with `own`, each a component's file, source and build,
/// and `index` as its build index.
fn write_talk(folder: &Path, text: &str, own: &[(&str, Vec<u8>, Vec<u8>)], index: &[BuildEntry]) {
    std::fs::write(folder.join("slides.md"), text).unwrap();
    std::fs::create_dir_all(folder.join("components")).unwrap();
    std::fs::create_dir_all(folder.join("build")).unwrap();
    for (file, source, build) in own {
        std::fs::write(folder.join(format!("components/{file}.rs")), source).unwrap();
        std::fs::write(folder.join(format!("build/{file}.wasm")), build).unwrap();
    }
    let index = BuildIndex { format: 1, components: index.to_vec() };
    std::fs::write(folder.join("build/index.json"), serde_json::to_vec_pretty(&index).unwrap()).unwrap();
}

/// A window on a talk with a Kicker copied from a library, built with [`sizing_compiler`], whose
/// copy says it came from `from`, that library or another; the talk's copy changed since, if
/// `edited`; a folder, or packed if `packed`. The window has the library.
fn kicker_talk(cx: &mut TestAppContext, from: Option<&str>, edited: bool, packed: bool) -> Setup {
    kicker_talk_kept(cx, from, edited, packed, None)
}

/// [`kicker_talk`], its working copies kept in `recovery`, if given (a folder talk only).
fn kicker_talk_kept(cx: &mut TestAppContext, from: Option<&str>, edited: bool, packed: bool, recovery: Option<Recovery>) -> Setup {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    build_library(&library, &sizing_compiler());
    let copy = library.copy("Kicker").expect("built");
    let origin = Origin { library: from.unwrap_or(library.id()).to_string(), ..copy.origin.clone() };
    let entry = BuildEntry { tag: "Kicker".into(), file: "kicker".into(), source_hash: copy.origin.source_hash.clone(), origin: Some(origin) };
    let mut source = copy.source.to_vec();
    if edited {
        source.extend_from_slice(b"// edited in the talk\n");
    }
    let folder = tempfile::tempdir().unwrap();
    let typing = if packed {
        let talk = folder.path().join("talk");
        std::fs::create_dir(&talk).unwrap();
        write_talk(&talk, TALK, &[("kicker", source, copy.build.to_vec())], &[entry]);
        let file = folder.path().join("talk.sptx");
        slides_engine::pack_folder(&talk, &file, "test").unwrap();
        let opened = Document::open_packed(&file, Fonts::bundled_only()).unwrap();
        open_document(cx, opened, folder, file, |_, _| {})
    } else {
        write_talk(folder.path(), TALK, &[("kicker", source, copy.build.to_vec())], &[entry]);
        open_folder(cx, folder, recovery)
    };
    with_library(typing, library, root, cx)
}

/// Gives `typing`'s window `library`, built with [`sizing_compiler`].
fn with_library(typing: Typing, library: Library, root: tempfile::TempDir, cx: &mut TestAppContext) -> Setup {
    cx.update(|cx| {
        typing.view.update(cx, |view, cx| {
            view.set_no_watching_for_test();
            view.set_compile_for_test(sizing_compiler());
            view.set_library_for_test(library, cx);
        })
    });
    typing.settle(cx);
    let library = cx.read(|cx| typing.view.read(cx).library(cx)).expect("a library");
    Setup { typing, library, root }
}

/// Has the library's Kicker write its words at `size`, and lets the window build it.
fn library_kicker_at(setup: &Setup, size: u32, cx: &mut TestAppContext) {
    write_library_kicker(setup, size);
    library_looked_at_again(setup, cx);
}

/// Has the library's Kicker write its words at `size`, without a word to the window.
fn write_library_kicker(setup: &Setup, size: u32) {
    let file = setup.root.path().join("components/kicker.rs");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = format!(".size({}.0)", size_in(&source));
    std::fs::write(&file, source.replacen(&old, &format!(".size({size}.0)"), 1)).unwrap();
}

fn library_looked_at_again(setup: &Setup, cx: &mut TestAppContext) {
    cx.update(workspace_view::library_changed_soon);
    wait(cx, 500);
    setup.typing.settle(cx);
}

/// Selects the thing on the slide whose source starts with `start`.
fn select(typing: &Typing, cx: &mut TestAppContext, start: &str) {
    let found = thing(typing, cx, start);
    let at = middle(typing, cx, &found);
    typing.click(cx, at);
    typing.settle(cx);
    assert!(selected(typing, cx).is_some(), "{start} is selected");
}

/// What the element `id` of `typing`'s window says, if it's there.
fn said(typing: &Typing, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).map(|found| found.label().unwrap_or_default().to_string())
    })
}

fn shown(typing: &Typing, cx: &mut TestAppContext, id: &'static str) -> bool {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

/// The words the first slide's `start` draws.
fn words(typing: &Typing, cx: &mut TestAppContext, start: &str) -> Vec<String> {
    let source = typing.source(cx);
    let at = source.find(start).expect("written");
    let range = at..at + source[at..].find("/>").expect("a tag") + 2;
    typing.document(cx).update(cx, |document, _| document.words_at(0, Moment::START, &range))
}

fn save(typing: &Typing, cx: &mut TestAppContext) {
    typing.press(cx, "ctrl-s");
    cx.run_until_parked();
    typing.settle(cx);
    assert!(typing.document(cx).read_with(cx, |document, _| !document.has_unsaved_changes()), "saved");
}

fn index_entry(folder: &Path, tag: &str) -> BuildEntry {
    let index: BuildIndex = serde_json::from_slice(&std::fs::read(folder.join("build/index.json")).unwrap()).unwrap();
    index.components.into_iter().find(|entry| entry.tag == tag).expect("in the index")
}

fn library_source(setup: &Setup, tag: &str) -> Vec<u8> {
    setup.library.source(tag).unwrap()
}

#[gpui_kit::test]
fn update_replaces_the_copy_and_undo_brings_it_back(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, false, false);
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    let old_source = std::fs::read(folder.join("components/kicker.rs")).unwrap();
    let old_hash = source_hash(&old_source);
    select(typing, cx, "<Kicker");
    assert_eq!(said(typing, cx, INSPECTOR_MESSAGE_ID), None, "the library has nothing newer");
    assert!(!shown(typing, cx, INSPECTOR_UPDATE_ID));
    assert!(!shown(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID), "it's the library's already");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 24"]);

    library_kicker_at(&setup, 30, cx);
    let new_source = library_source(&setup, "Kicker");
    let new_hash = source_hash(&new_source);
    assert_eq!(said(typing, cx, INSPECTOR_MESSAGE_ID).as_deref(), Some("Your library has a newer Kicker."));
    assert!(shown(typing, cx, INSPECTOR_SHOW_CHANGES_ID));

    // What would change is shown, line by line.
    click_on(typing, cx, INSPECTOR_SHOW_CHANGES_ID);
    let changes = said(typing, cx, LIBRARY_CHANGES_ID).expect("the changes are shown");
    assert!(changes.lines().any(|line| line.starts_with("- ") && line.contains(".size(24.0)")), "{changes}");
    assert!(changes.lines().any(|line| line.starts_with("+ ") && line.contains(".size(30.0)")), "{changes}");
    typing.press(cx, "escape");
    typing.settle(cx);
    assert_eq!(said(typing, cx, LIBRARY_CHANGES_ID), None);

    click_on(typing, cx, INSPECTOR_UPDATE_ID);
    assert_eq!(typing.source(cx), TALK, "the text isn't touched");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 30"]);
    assert_eq!(typing.document(cx).read_with(cx, |document, _| document.undo_label()), Some("Update Kicker"));
    assert_eq!(said(typing, cx, INSPECTOR_MESSAGE_ID), None, "it's up to date");
    assert_eq!(std::fs::read(folder.join("components/kicker.rs")).unwrap(), old_source, "nothing is written before a save");

    typing.press(cx, "ctrl-z");
    assert_eq!(typing.source(cx), TALK);
    assert_eq!(words(typing, cx, "<Kicker"), ["size 24"]);
    assert_eq!(said(typing, cx, INSPECTOR_MESSAGE_ID).as_deref(), Some("Your library has a newer Kicker."));
    typing.press(cx, "ctrl-shift-z");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 30"]);

    save(typing, cx);
    assert_eq!(std::fs::read(folder.join("components/kicker.rs")).unwrap(), new_source);
    let entry = index_entry(&folder, "Kicker");
    assert_eq!(entry.source_hash, new_hash);
    assert_eq!(entry.origin.as_ref().map(|origin| origin.source_hash.as_str()), Some(new_hash.as_str()));
    assert_eq!(entry.origin.as_ref().map(|origin| origin.library.as_str()), Some(setup.library.id()));
    assert_eq!(std::fs::read_to_string(folder.join("slides.md")).unwrap(), TALK);
    assert_eq!(words(typing, cx, "<Kicker"), ["size 30"], "what's saved is what's drawn");

    // Undone after the save, and saved again: the old copy is back on disk.
    typing.press(cx, "ctrl-z");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 24"]);
    save(typing, cx);
    assert_eq!(std::fs::read(folder.join("components/kicker.rs")).unwrap(), old_source);
    assert_eq!(index_entry(&folder, "Kicker").source_hash, old_hash);
    assert_eq!(words(typing, cx, "<Kicker"), ["size 24"]);
    typing.press(cx, "ctrl-shift-z");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 30"]);
    save(typing, cx);
    assert_eq!(std::fs::read(folder.join("components/kicker.rs")).unwrap(), new_source);
    assert_eq!(index_entry(&folder, "Kicker").source_hash, new_hash);
    assert_eq!(std::fs::read_to_string(folder.join("slides.md")).unwrap(), TALK);
    // Opened again, it draws what was saved.
    let mut reopened = Document::open(&folder, Fonts::bundled_only()).unwrap();
    let at = TALK.find("<Kicker").unwrap();
    let range = at..at + TALK[at..].find("/>").unwrap() + 2;
    assert_eq!(reopened.words_at(0, Moment::START, &range), ["size 30"]);
}

#[gpui_kit::test]
fn the_same_in_a_packed_talk(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, false, true);
    let typing = &setup.typing;
    library_kicker_at(&setup, 30, cx);
    select(typing, cx, "<Kicker");
    click_on(typing, cx, INSPECTOR_UPDATE_ID);
    assert_eq!(words(typing, cx, "<Kicker"), ["size 30"]);
    typing.press(cx, "ctrl-z");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 24"]);
    typing.press(cx, "ctrl-shift-z");
    save(typing, cx);
    assert_eq!(words(typing, cx, "<Kicker"), ["size 30"]);

    // Opened again with no library at all, it draws the copy saved.
    let mut reopened = Document::open_packed(&typing.file, Fonts::bundled_only()).unwrap();
    assert_eq!(reopened.source(), TALK);
    let at = TALK.find("<Kicker").unwrap();
    let range = at..at + TALK[at..].find("/>").unwrap() + 2;
    assert_eq!(reopened.words_at(0, Moment::START, &range), ["size 30"]);
    assert_eq!(reopened.notices(), Vec::<String>::new());

    // Undone and saved again, the pack holds the old copy.
    typing.press(cx, "ctrl-z");
    save(typing, cx);
    let mut reopened = Document::open_packed(&typing.file, Fonts::bundled_only()).unwrap();
    assert_eq!(reopened.words_at(0, Moment::START, &range), ["size 24"]);
}

#[gpui_kit::test]
fn a_changed_copy_asks_first(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, true, false);
    let typing = &setup.typing;
    library_kicker_at(&setup, 30, cx);
    select(typing, cx, "<Kicker");
    let message = said(typing, cx, INSPECTOR_MESSAGE_ID).expect("a message");
    assert!(message.contains("Your library has a newer Kicker."), "{message}");
    assert!(message.contains("This talk's copy was changed since it was copied."), "{message}");

    click_on(typing, cx, INSPECTOR_UPDATE_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID).as_deref(), Some("Replace this talk's changes to Kicker with your library's?"));
    click_on(typing, cx, UPDATE_CANCEL_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID), None);
    assert!(!typing.document(cx).read_with(cx, |document, _| document.can_undo()), "nothing changed");
    assert!(said(typing, cx, INSPECTOR_MESSAGE_ID).is_some_and(|message| message.contains("newer Kicker")));

    click_on(typing, cx, INSPECTOR_UPDATE_ID);
    click_on(typing, cx, REPLACE_CHANGES_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID), None);
    assert_eq!(words(typing, cx, "<Kicker"), ["size 30"]);
    assert_eq!(typing.source(cx), TALK);
    typing.press(cx, "ctrl-z");
    assert!(said(typing, cx, INSPECTOR_MESSAGE_ID).is_some_and(|message| message.contains("changed since it was copied")));
}

#[gpui_kit::test]
fn an_update_waits_for_the_library_to_build(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, false, false);
    let typing = &setup.typing;
    // The library is opened again by a window that can't build it.
    write_library_kicker(&setup, 30);
    let library = Library::clone(&setup.library);
    cx.update(|cx| {
        typing.view.update(cx, |view, cx| {
            view.set_no_compiler_for_test();
            view.set_library_for_test(library, cx);
        })
    });
    wait(cx, 500);
    typing.settle(cx);
    select(typing, cx, "<Kicker");
    let message = said(typing, cx, INSPECTOR_MESSAGE_ID).expect("a message");
    assert_eq!(message, "Your library has a newer Kicker. Build it in Components… first.");
    click_on(typing, cx, INSPECTOR_UPDATE_ID);
    assert!(!typing.document(cx).read_with(cx, |document, _| document.can_undo()), "Update is off");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 24"]);
}

#[gpui_kit::test]
fn a_talk_from_another_library_is_offered_nothing(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, Some(ANOTHER_LIBRARY), false, false);
    let typing = &setup.typing;
    library_kicker_at(&setup, 30, cx);
    select(typing, cx, "<Kicker");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 24"], "it draws as it did");
    assert_eq!(said(typing, cx, INSPECTOR_MESSAGE_ID), None);
    assert!(!shown(typing, cx, INSPECTOR_UPDATE_ID));
    assert!(!shown(typing, cx, INSPECTOR_SHOW_CHANGES_ID));
    assert!(shown(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID));
}

#[gpui_kit::test]
fn add_to_my_library_asks_when_the_name_is_taken(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    build_library(&library, &sizing_compiler());
    let starter = library.source("Chip").unwrap();
    let build = (sizing_compiler())("components/chip.rs", TALKS_CHIP).unwrap();
    let entry = BuildEntry { tag: "Chip".into(), file: "chip".into(), source_hash: source_hash(TALKS_CHIP.as_bytes()), origin: None };
    let folder = tempfile::tempdir().unwrap();
    write_talk(folder.path(), CHIP_TALK, &[("chip", TALKS_CHIP.as_bytes().to_vec(), build)], &[entry]);
    let talk_folder = folder.path().to_path_buf();
    let typing = open_folder(cx, folder, None);
    let setup = with_library(typing, library, root, cx);
    let typing = &setup.typing;
    select(typing, cx, "<Chip");
    assert!(!shown(typing, cx, INSPECTOR_UPDATE_ID));

    click_on(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID).as_deref(), Some("Your library already has a Chip."));
    click_on(typing, cx, KEEP_LIBRARYS_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID), None);
    assert_eq!(library_source(&setup, "Chip"), starter, "the library's is kept");

    // Replaced from a talk whose folder isn't always built, it's someone else's.
    click_on(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID);
    click_on(typing, cx, REPLACE_IN_LIBRARY_ID);
    assert_eq!(typing.status(cx).as_deref(), Some("Added Chip to your library."));
    assert_eq!(library_source(&setup, "Chip"), TALKS_CHIP.as_bytes());
    assert!(setup.library.is_imported("Chip"));
    assert_eq!(typing.source(cx), CHIP_TALK, "the talk isn't touched");
    assert!(!typing.document(cx).read_with(cx, |document, _| document.can_undo()));

    // Once added, there's nothing to add; so the library's is put back to try again.
    library_looked_at_again(&setup, cx);
    assert!(!shown(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID), "the library has the talk's Chip");
    let starter_file = LibraryFile { tag: "Chip".into(), file: "chip".into(), source: starter.clone(), build: None };
    assert!(setup.library.add(starter_file, true, false).unwrap());

    // From one that is, it's yours.
    let permissions = tempfile::tempdir().unwrap();
    let mut always = BuildPermissions::load(permissions.path().join("permissions.json"));
    always.set_always(&talk_folder).unwrap();
    cx.update(|cx| typing.view.update(cx, |view, _| view.set_permissions_for_test(always)));
    library_looked_at_again(&setup, cx);
    click_on(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID).as_deref(), Some("Your library already has a Chip."));
    click_on(typing, cx, REPLACE_IN_LIBRARY_ID);
    assert!(!setup.library.is_imported("Chip"));
    assert_eq!(library_source(&setup, "Chip"), TALKS_CHIP.as_bytes());
}

#[gpui_kit::test]
fn nothing_is_offered_in_the_show(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, false, false);
    let typing = &setup.typing;
    library_kicker_at(&setup, 30, cx);
    select(typing, cx, "<Kicker");
    assert!(shown(typing, cx, INSPECTOR_UPDATE_ID), "offered in the editor");
    cx.update(|cx| typing.view.update(cx, |view, cx| view.rehearse_for_test(cx)));
    cx.run_until_parked();
    let show = typing.view.read_with(cx, |view, _| view.current_show()).expect("a show");
    let windows = cx.read(|cx| [show.read(cx).presenter().unwrap().0, show.read(cx).audience().unwrap().0]);
    for window in windows {
        let offered = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                [INSPECTOR_UPDATE_ID, INSPECTOR_SHOW_CHANGES_ID, INSPECTOR_ADD_TO_LIBRARY_ID, INSPECTOR_MESSAGE_ID]
                    .into_iter()
                    .filter(|id| window.try_find(*id).is_some())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert!(offered.is_empty(), "{offered:?}");
    }
}

/// Sets `typing`'s talk folder to be always built, as *Always build* would.
fn always_build(setup: &Setup, cx: &mut TestAppContext) -> tempfile::TempDir {
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    let permissions = tempfile::tempdir().unwrap();
    let mut always = BuildPermissions::load(permissions.path().join("permissions.json"));
    always.set_always(&folder).unwrap();
    cx.update(|cx| typing.view.update(cx, |view, _| view.set_permissions_for_test(always)));
    library_looked_at_again(setup, cx);
    permissions
}

#[gpui_kit::test]
fn a_rebuilt_copy_keeps_where_it_came_from(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, true, false);
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    library_kicker_at(&setup, 30, cx);
    // The talk's edited copy is built, as Build components does.
    assert!(shown(typing, cx, workspace_view::BUILD_ONCE_ID), "the edited copy needs building");
    click_on(typing, cx, workspace_view::BUILD_ONCE_ID);
    wait(cx, 500);
    typing.settle(cx);
    let entry = index_entry(&folder, "Kicker");
    let talks = std::fs::read(folder.join("components/kicker.rs")).unwrap();
    assert_eq!(entry.source_hash, source_hash(&talks), "built from the edited copy");
    let origin = entry.origin.expect("it still says where it came from");
    assert_eq!(origin.library, setup.library.id());
    assert_eq!(origin.name, "Kicker");
    assert_ne!(origin.source_hash, entry.source_hash);

    select(typing, cx, "<Kicker");
    let message = said(typing, cx, INSPECTOR_MESSAGE_ID).expect("a message");
    assert!(message.contains("Your library has a newer Kicker."), "{message}");
    assert!(message.contains("This talk's copy was changed since it was copied."), "{message}");
    assert!(shown(typing, cx, INSPECTOR_UPDATE_ID));
}

#[gpui_kit::test]
fn a_copy_from_another_library_is_added_as_someone_elses_even_when_always_built(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, Some(ANOTHER_LIBRARY), false, false);
    let typing = &setup.typing;
    let _permissions = always_build(&setup, cx);
    library_kicker_at(&setup, 30, cx);
    select(typing, cx, "<Kicker");
    click_on(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID).as_deref(), Some("Your library already has a Kicker."));
    click_on(typing, cx, REPLACE_IN_LIBRARY_ID);
    assert_eq!(size_in(&String::from_utf8(library_source(&setup, "Kicker")).unwrap()), "24", "the talk's is added");
    assert!(setup.library.is_imported("Kicker"), "another library's is someone else's");
}

#[gpui_kit::test]
fn an_edited_copy_is_given_back_to_your_library(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, true, false);
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    let _permissions = always_build(&setup, cx);
    select(typing, cx, "<Kicker");
    assert_eq!(said(typing, cx, INSPECTOR_MESSAGE_ID), None, "the library has nothing newer");
    assert!(shown(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID), "the copy was changed, so it can be given back");

    click_on(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID).as_deref(), Some("Your library already has a Kicker."));
    click_on(typing, cx, REPLACE_IN_LIBRARY_ID);
    assert_eq!(typing.status(cx).as_deref(), Some("Added Kicker to your library."));
    let talks = std::fs::read(folder.join("components/kicker.rs")).unwrap();
    assert_eq!(library_source(&setup, "Kicker"), talks, "the library has the talk's copy");
    assert!(!setup.library.is_imported("Kicker"), "it was yours, from a folder always built");
    library_looked_at_again(&setup, cx);
    select(typing, cx, "<Kicker");
    assert!(!shown(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID), "there's nothing left to add");
    assert!(!shown(typing, cx, INSPECTOR_UPDATE_ID), "the library's is the talk's");
    assert_eq!(said(typing, cx, INSPECTOR_MESSAGE_ID), None);
}

#[gpui_kit::test]
fn a_copy_restores_what_your_library_removed(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, false, false);
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    select(typing, cx, "<Kicker");
    assert!(!shown(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID), "it's the library's already");

    setup.library.remove("Kicker").unwrap();
    library_looked_at_again(&setup, cx);
    select(typing, cx, "<Kicker");
    assert!(shown(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID), "the library no longer has it");
    click_on(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID);
    assert_eq!(said(typing, cx, LIBRARY_QUESTION_ID), None, "nothing to ask: the name is free");
    assert_eq!(typing.status(cx).as_deref(), Some("Added Kicker to your library."));
    assert_eq!(library_source(&setup, "Kicker"), std::fs::read(folder.join("components/kicker.rs")).unwrap());
    library_looked_at_again(&setup, cx);
    select(typing, cx, "<Kicker");
    assert!(!shown(typing, cx, INSPECTOR_ADD_TO_LIBRARY_ID), "there's nothing left to add");
}

/// The words `document` draws for the talk's Kicker.
fn kicker_words(document: &mut Document) -> Vec<String> {
    let at = TALK.find("<Kicker").unwrap();
    let range = at..at + TALK[at..].find("/>").unwrap() + 2;
    document.words_at(0, Moment::START, &range)
}

/// Updates the talk's Kicker to the library's, now at size 30, and gives the library's source.
fn update_kicker(setup: &Setup, cx: &mut TestAppContext) -> Vec<u8> {
    library_kicker_at(setup, 30, cx);
    select(&setup.typing, cx, "<Kicker");
    click_on(&setup.typing, cx, INSPECTOR_UPDATE_ID);
    assert_eq!(words(&setup.typing, cx, "<Kicker"), ["size 30"]);
    library_source(setup, "Kicker")
}

#[gpui_kit::test]
fn an_unsaved_update_is_kept_for_recovery(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().unwrap();
    let setup = kicker_talk_kept(cx, None, false, false, Some(Recovery::new(kept.path().to_path_buf())));
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    let old_source = std::fs::read(folder.join("components/kicker.rs")).unwrap();
    let new_source = update_kicker(&setup, cx);
    assert_eq!(typing.source(cx), TALK, "the text isn't touched");
    wait(cx, 1_500);
    typing.settle(cx);

    let place = typing.document(cx).read_with(cx, |document, _| document.place().clone());
    let found = Recovery::new(kept.path().to_path_buf()).find(&place).expect("the update is kept");
    let source = found.files.iter().find(|(path, _)| path == "components/kicker.rs").map(|(_, bytes)| bytes.to_vec());
    assert_eq!(source, Some(new_source.clone()), "the library's source is kept");
    assert_eq!(found.replaced, ["build/kicker.wasm", "components/kicker.rs"]);
    assert_eq!(std::fs::read(folder.join("components/kicker.rs")).unwrap(), old_source, "nothing is written before a save");

    // Brought back into the talk as it is on disk, it replaces the talk's copy in place.
    let mut back = Document::open(&folder, Fonts::bundled_only()).unwrap();
    assert_eq!(kicker_words(&mut back), ["size 24"]);
    back.recover_kept(&found).unwrap();
    assert_eq!(back.take_message(), None, "everything came back");
    assert_eq!(kicker_words(&mut back), ["size 30"]);
    assert_eq!(back.source(), TALK);
    let paths: Vec<String> = back.added_files().into_iter().map(|(path, _)| path).collect();
    assert!(!paths.iter().any(|path| path.starts_with("components/kicker-")), "not added under a new name: {paths:?}");
    back.save_job().run().unwrap();
    assert_eq!(std::fs::read(folder.join("components/kicker.rs")).unwrap(), new_source);
    assert_eq!(index_entry(&folder, "Kicker").source_hash, source_hash(&new_source));
}

#[gpui_kit::test]
fn a_second_update_before_a_save_is_kept_again(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().unwrap();
    let setup = kicker_talk_kept(cx, None, false, false, Some(Recovery::new(kept.path().to_path_buf())));
    let typing = &setup.typing;
    update_kicker(&setup, cx);
    wait(cx, 1_500);
    typing.settle(cx);
    // Updated again, in place, before any save.
    library_kicker_at(&setup, 36, cx);
    select(typing, cx, "<Kicker");
    click_on(typing, cx, INSPECTOR_UPDATE_ID);
    assert_eq!(words(typing, cx, "<Kicker"), ["size 36"]);
    wait(cx, 1_500);
    typing.settle(cx);

    let place = typing.document(cx).read_with(cx, |document, _| document.place().clone());
    let found = Recovery::new(kept.path().to_path_buf()).find(&place).expect("the update is kept");
    let source = found.files.iter().find(|(path, _)| path == "components/kicker.rs").map(|(_, bytes)| bytes.to_vec());
    assert_eq!(source, Some(library_source(&setup, "Kicker")), "the second update's source is kept");
    assert_eq!(found.replaced, ["build/kicker.wasm", "components/kicker.rs"]);
}

#[gpui_kit::test]
fn an_update_that_cant_come_back_says_so(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().unwrap();
    let setup = kicker_talk_kept(cx, None, false, false, Some(Recovery::new(kept.path().to_path_buf())));
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    update_kicker(&setup, cx);
    wait(cx, 1_500);
    typing.settle(cx);
    let place = typing.document(cx).read_with(cx, |document, _| document.place().clone());
    let found = Recovery::new(kept.path().to_path_buf()).find(&place).expect("the update is kept");

    // Between the sessions, the talk's Kicker stops being the library's.
    kicker_not_from_the_library(&folder);

    let mut back = Document::open(&folder, Fonts::bundled_only()).unwrap();
    back.recover_kept(&found).unwrap();
    assert_eq!(kicker_words(&mut back), ["size 24"], "the talk's copy stays");
    assert_eq!(back.take_message(), Some(UPDATE_NOT_BROUGHT_BACK.to_string()));
}

/// The talk in `folder` with its Kicker no longer from the library, as if changed on disk
/// between the sessions.
fn kicker_not_from_the_library(folder: &Path) {
    let index_file = folder.join("build/index.json");
    let mut index: serde_json::Value = serde_json::from_slice(&std::fs::read(&index_file).unwrap()).unwrap();
    for entry in index["components"].as_array_mut().unwrap() {
        if entry["tag"] == "Kicker" {
            entry["origin"] = serde_json::Value::Null;
        }
    }
    std::fs::write(&index_file, serde_json::to_vec(&index).unwrap()).unwrap();
}

#[gpui_kit::test]
fn a_dropped_update_and_a_large_file_clash_are_both_said(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().unwrap();
    let setup = kicker_talk_kept(cx, None, false, false, Some(Recovery::new(kept.path().to_path_buf())));
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    update_kicker(&setup, cx);
    wait(cx, 1_500);
    typing.settle(cx);
    let place = typing.document(cx).read_with(cx, |document, _| document.place().clone());
    let found = Recovery::new(kept.path().to_path_buf()).find(&place).expect("the update is kept");
    kicker_not_from_the_library(&folder);
    // The talk now has a video of that name, and last time's is another.
    std::fs::create_dir_all(folder.join("assets")).unwrap();
    std::fs::write(folder.join("assets/clip.mp4"), b"the talk's own").unwrap();
    std::fs::write(kept.path().join("clip.mp4"), b"last time's").unwrap();

    let mut back = Document::open(&folder, Fonts::bundled_only()).unwrap();
    back.recover_kept(&found).unwrap();
    back.bring_back_large(vec![("assets/clip.mp4".to_string(), kept.path().join("clip.mp4"))]);
    assert_eq!(back.take_message(), Some(format!("{UPDATE_NOT_BROUGHT_BACK} {KEPT_FILE_CLASH}")));
    assert_eq!(back.take_message(), None);
}

#[gpui_kit::test]
fn bring_back_shows_that_an_update_couldnt_come(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().unwrap();
    let setup = kicker_talk_kept(cx, None, false, false, Some(Recovery::new(kept.path().to_path_buf())));
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    update_kicker(&setup, cx);
    wait(cx, 1_500);
    typing.settle(cx);
    // The app stops without saving, and the talk changes on disk before it starts again.
    let Setup { typing, .. } = setup;
    let Typing { _folder: _talk, handle, view, .. } = typing;
    drop(view);
    cx.update_window(handle, |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
    kicker_not_from_the_library(&folder);

    let recovery = Recovery::new(kept.path().to_path_buf());
    let document = Document::open(&folder, Fonts::bundled_only()).unwrap();
    let reopened = open_document(cx, document, tempfile::tempdir().unwrap(), folder.join("slides.md"), move |view, cx| {
        view.set_recovery_for_test(recovery, cx);
    });
    wait(cx, 500);
    assert!(shown(&reopened, cx, workspace_view::RECOVERY_ID), "the kept copy is offered");
    click_on(&reopened, cx, workspace_view::RECOVER_ID);
    assert_eq!(said(&reopened, cx, workspace_view::STATUS_ID).as_deref(), Some(UPDATE_NOT_BROUGHT_BACK));
}

#[gpui_kit::test]
fn an_update_undone_before_a_stop_comes_back_as_nothing(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().unwrap();
    let setup = kicker_talk_kept(cx, None, false, false, Some(Recovery::new(kept.path().to_path_buf())));
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    update_kicker(&setup, cx);
    wait(cx, 1_500);
    typing.settle(cx);
    typing.press(cx, "ctrl-z");
    assert_eq!(words(typing, cx, "<Kicker"), ["size 24"]);
    wait(cx, 1_500);
    typing.settle(cx);

    let place = typing.document(cx).read_with(cx, |document, _| document.place().clone());
    // Nothing kept is fine; a copy kept must bring back nothing new.
    if let Some(found) = Recovery::new(kept.path().to_path_buf()).find(&place) {
        let mut back = Document::open(&folder, Fonts::bundled_only()).unwrap();
        back.recover_kept(&found).unwrap();
        assert_eq!(kicker_words(&mut back), ["size 24"]);
        let paths: Vec<String> = back.added_files().into_iter().map(|(path, _)| path).collect();
        assert!(!paths.iter().any(|path| path.starts_with("components/kicker-")), "not added under a new name: {paths:?}");
    }
}

#[gpui_kit::test]
fn save_as_after_an_update_writes_the_librarys_files(cx: &mut TestAppContext) {
    let setup = kicker_talk(cx, None, false, false);
    let typing = &setup.typing;
    let folder = typing.file.parent().unwrap().to_path_buf();
    let old_source = std::fs::read(folder.join("components/kicker.rs")).unwrap();
    let new_source = update_kicker(&setup, cx);
    let new_build = setup.library.copy("Kicker").expect("built").build.to_vec();
    let elsewhere = tempfile::tempdir().unwrap();

    // As a folder.
    let copy = elsewhere.path().join("copy");
    typing.document(cx).read_with(cx, |document, _| document.save_as_job(SaveTarget::Folder(copy.clone()))).run().unwrap();
    assert_eq!(std::fs::read(copy.join("components/kicker.rs")).unwrap(), new_source);
    assert_eq!(std::fs::read(copy.join("build/kicker.wasm")).unwrap(), new_build);
    assert_eq!(index_entry(&copy, "Kicker").source_hash, source_hash(&new_source));
    assert_eq!(std::fs::read_to_string(copy.join("slides.md")).unwrap(), TALK);

    // And packed.
    let packed = elsewhere.path().join("copy.sptx");
    typing.document(cx).read_with(cx, |document, _| document.save_as_job(SaveTarget::Packed(packed.clone()))).run().unwrap();
    let mut opened = Document::open_packed(&packed, Fonts::bundled_only()).unwrap();
    assert_eq!(kicker_words(&mut opened), ["size 30"]);

    // The talk it came from is as it was.
    assert_eq!(std::fs::read(folder.join("components/kicker.rs")).unwrap(), old_source);
}
