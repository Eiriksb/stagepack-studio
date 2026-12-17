//! *Components…*: your library listed, each component's file opened, someone else's built only
//! when asked, and a component removed with a talk keeping its copy. Every library is in a
//! scratch folder, and no file is ever opened for real.

#[path = "support/typing.rs"]
mod typing;
#[path = "support/components.rs"]
mod components;
#[path = "support/compiler.rs"]
mod compiler;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Bounds, Point, ScrollDelta, TestAppContext, WindowBounds, WindowOptions, point, px, size};
use slides_components::{BuildEntry, BuildIndex, Diagnostic, component_tag};
use slides_engine::Moment;
use stagepack_studio::builds::Compile;
use stagepack_studio::library::opener::Opener;
use stagepack_studio::insert_tools::INSERT_COMPONENT_ID;
use stagepack_studio::library::import::{IMPORT_ADD_ID, IMPORT_CANCEL_ID, IMPORT_DIALOG_ID, import_row_id, keep_id, replace_id};
use stagepack_studio::library::share::{ShareError, read_share, write_share};
use stagepack_studio::library::window::{
    LIBRARY_ASKED_ID, LIBRARY_EXPORT_GO_ID, LIBRARY_EXPORT_ID, LIBRARY_IMPORT_ID, LIBRARY_NO_ID, LIBRARY_PROBLEM_ID, LIBRARY_SAID_ID, LIBRARY_WINDOW_ID,
    LIBRARY_YES_ID, SHARE_FILE_NAME, build_id, open_id, problem_id, remove_id, row_id, tick_id,
};
use stagepack_studio::library::{LIBRARY_FOLDER, Library, LibraryFile, LibraryProblem, build_library};
use stagepack_studio::permissions::BuildPermissions;
use stagepack_studio::recovery::Recovery;
use stagepack_studio::ribbon::{MORE_RIGHT_ID, TAB_INSERT_ID};
use stagepack_studio::workspace_view::{FILE_MENU_ID, OpenPacked, ShowLibrary, WorkspaceView};

use typing::*;

const BADGE: &str = "use toolkit::prelude::*;\n\n/// A badge.\n#[component]\nfn Badge(children: Children) -> Element {\n    Element::from(children)\n}\n";
/// One slide with a Kicker on it.
const TALK: &str = "# One\n\n<Kicker x=\"100\" y=\"300\" w=\"600\" h=\"80\" />\n";

/// An opener that opens nothing, keeping each path it's given, and failing if `fails` is set.
fn recording_opener() -> (Opener, Arc<Mutex<Vec<PathBuf>>>, Arc<AtomicBool>) {
    let paths = Arc::new(Mutex::new(Vec::new()));
    let fails = Arc::new(AtomicBool::new(false));
    let (kept, failing) = (paths.clone(), fails.clone());
    let opener: Opener = Arc::new(move |path: &Path| {
        kept.lock().unwrap().push(path.to_path_buf());
        if failing.load(Ordering::SeqCst) { Err(std::io::Error::other("no program")) } else { Ok(()) }
    });
    (opener, paths, fails)
}

/// The size `source` writes its words at: what follows its first `.size(`, without a `.0`.
fn size_in(source: &str) -> String {
    let size = source.split(".size(").nth(1).and_then(|rest| rest.split(')').next()).unwrap_or_default();
    size.trim_end_matches(".0").to_string()
}

/// A compiler whose module for a source draws "size N", N being the size the source writes its
/// words at, counting its calls.
fn sizing_compiler() -> (Compile, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let compile: Compile = Arc::new(move |_: &str, source: &str| {
        counted.fetch_add(1, Ordering::SeqCst);
        let tag = component_tag(source).expect("a component");
        let schema = format!(r#"{{"name":"{tag}","props":[],"children":false}}"#);
        Ok(components::module(&schema, &[], &components::words(&format!("size {}", size_in(source)))))
    });
    (compile, calls)
}

/// Gives `typing`'s window `library`, built with `compile`, and `opener` for its files.
fn with_library(typing: &Typing, library: Library, compile: Compile, opener: Opener, cx: &mut TestAppContext) {
    cx.update(|cx| {
        typing.view.update(cx, |view, cx| {
            view.set_no_watching_for_test();
            view.set_compile_for_test(compile);
            view.set_opener_for_test(opener);
            view.set_library_for_test(library, cx);
        })
    });
    settle_work(typing, cx);
}

/// Lets background work end and the window draw what came of it.
fn settle_work(typing: &Typing, cx: &mut TestAppContext) {
    for _ in 0..20 {
        cx.run_until_parked();
        typing.settle(cx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn show_library(typing: &Typing, cx: &mut TestAppContext) {
    typing.with_window(cx, |window, cx| window.dispatch_action(Box::new(ShowLibrary), cx));
    typing.settle(cx);
}

fn shows(typing: &Typing, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|found| found.visible())
    })
}

fn label_of(typing: &Typing, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).and_then(|found| found.label().map(str::to_string))
    })
}

fn labels_within(typing: &Typing, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> Vec<String> {
    let id = id.into();
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.within(id).elements().iter().filter_map(|element| element.label().map(str::to_string)).collect()
    })
}

fn click(typing: &Typing, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) {
    click_on(typing, cx, id);
    settle_work(typing, cx);
}

/// The words the first slide's `start` draws.
fn words(typing: &Typing, cx: &mut TestAppContext, start: &str) -> Vec<String> {
    let source = typing.source(cx);
    let at = source.find(start).expect("written");
    let range = at..at + source[at..].find("/>").expect("a tag") + 2;
    typing.document(cx).update(cx, |document, _| document.words_at(0, Moment::START, &range))
}

/// A library at `root` with four of the starter set, whose rows all fit in the window.
fn four_starters(root: &Path) -> Library {
    let library = Library::open(root).unwrap();
    for tag in ["BigNumber", "Compare", "Progress", "Quote", "Timeline"] {
        library.remove(tag).unwrap();
    }
    library
}

#[gpui_kit::test]
fn the_window_lists_the_library(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let typing = open(cx, "# One\n");
    let (compile, calls) = sizing_compiler();
    let (opener, opened, _) = recording_opener();
    with_library(&typing, library.clone(), compile, opener, cx);
    assert_eq!(calls.load(Ordering::SeqCst), 9);

    show_library(&typing, cx);
    assert!(shows(&typing, cx, LIBRARY_WINDOW_ID));
    for tag in ["BigNumber", "Card", "Chip", "Compare", "Kicker", "Progress", "Quote", "Steps", "Timeline"] {
        // Scrolled along until its row is in view.
        for _ in 0..20 {
            if shows(&typing, cx, open_id(tag)) {
                break;
            }
            typing.with_window(cx, |window, cx| {
                window.render_frame(cx);
                window.scroll(LIBRARY_WINDOW_ID, ScrollDelta::Pixels(point(px(0.), px(-60.))), cx);
            });
            typing.settle(cx);
        }
        assert!(shows(&typing, cx, row_id(tag)), "{tag}");
        let row = labels_within(&typing, cx, row_id(tag));
        let comment = library.entry(tag).unwrap().comment.expect("a starter says what it is");
        assert!(row.iter().any(|label| label == tag), "{tag}: {row:?}");
        assert!(row.contains(&comment), "{tag}: {row:?}");
        assert!(row.iter().any(|label| label == "Built"), "{tag}: {row:?}");
        assert!(shows(&typing, cx, open_id(tag)) && shows(&typing, cx, remove_id(tag)), "{tag}");
        assert!(!shows(&typing, cx, build_id(tag)), "{tag} is up to date");
    }
    assert!(opened.lock().unwrap().is_empty(), "nothing is opened unasked");
}

#[gpui_kit::test]
fn open_file_opens_the_libraries_own_file(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());
    let typing = open(cx, "# One\n");
    let (compile, _) = sizing_compiler();
    let (opener, opened, fails) = recording_opener();
    with_library(&typing, library, compile, opener, cx);
    show_library(&typing, cx);

    click(&typing, cx, open_id("Chip"));
    let chip = root.path().join("components/chip.rs");
    assert_eq!(*opened.lock().unwrap(), std::slice::from_ref(&chip));
    assert_eq!(label_of(&typing, cx, LIBRARY_SAID_ID), None);

    fails.store(true, Ordering::SeqCst);
    click(&typing, cx, open_id("Chip"));
    assert_eq!(opened.lock().unwrap().len(), 2);
    assert_eq!(label_of(&typing, cx, LIBRARY_SAID_ID), Some(format!("No program opened chip.rs. It's at {}.", chip.display())));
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

#[gpui_kit::test]
fn remove_asks_and_a_talk_keeps_its_copy(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());
    let (compile, _) = sizing_compiler();
    build_library(&library, &compile);
    let copy = library.copy("Kicker").expect("built");
    let entry = BuildEntry { tag: "Kicker".into(), file: "kicker".into(), source_hash: copy.origin.source_hash.clone(), origin: Some(copy.origin.clone()) };
    let folder = tempfile::tempdir().unwrap();
    write_talk(folder.path(), TALK, &[("kicker", copy.source.to_vec(), copy.build.to_vec())], &[entry]);
    let talk = folder.path().to_path_buf();
    let typing = open_folder(cx, folder, None);
    let (opener, _, _) = recording_opener();
    with_library(&typing, library, compile, opener, cx);
    assert_eq!(words(&typing, cx, "<Kicker"), ["size 24"]);
    show_library(&typing, cx);

    // Asked, and Cancel keeps it.
    click(&typing, cx, remove_id("Kicker"));
    let asked = "Remove Kicker from your library? Talks that use it keep their own copy.";
    assert_eq!(label_of(&typing, cx, LIBRARY_ASKED_ID).as_deref(), Some(asked));
    click(&typing, cx, LIBRARY_NO_ID);
    assert!(!shows(&typing, cx, LIBRARY_ASKED_ID));
    assert!(root.path().join("components/kicker.rs").is_file());
    assert!(root.path().join("build/kicker.wasm").is_file());
    assert!(shows(&typing, cx, row_id("Kicker")));

    // Remove takes out its source and its build, and its row.
    click(&typing, cx, remove_id("Kicker"));
    assert_eq!(label_of(&typing, cx, LIBRARY_ASKED_ID).as_deref(), Some(asked));
    click(&typing, cx, LIBRARY_YES_ID);
    assert!(!shows(&typing, cx, LIBRARY_ASKED_ID));
    assert!(!root.path().join("components/kicker.rs").exists());
    assert!(!root.path().join("build/kicker.wasm").exists());
    assert!(!shows(&typing, cx, row_id("Kicker")));
    assert!(shows(&typing, cx, row_id("Chip")));
    let left = cx.read(|cx| typing.view.read(cx).library_entries(cx).iter().map(|entry| entry.tag.clone()).collect::<Vec<_>>());
    assert_eq!(left, ["Card", "Chip", "Steps"]);

    // The talk still has its own copy, and draws it.
    assert!(talk.join("components/kicker.rs").is_file());
    assert!(talk.join("build/kicker.wasm").is_file());
    assert_eq!(words(&typing, cx, "<Kicker"), ["size 24"]);
}

#[gpui_kit::test]
fn an_imported_component_is_built_only_when_asked(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert!(library.add(badge, false, true).unwrap());
    let typing = open(cx, "# One\n");
    let (compile, calls) = compiler::fake_compiler();
    let (opener, _, _) = recording_opener();
    with_library(&typing, library.clone(), compile, opener, cx);
    assert_eq!(calls.load(Ordering::SeqCst), 4, "the starters, not Badge");
    show_library(&typing, cx);
    assert!(labels_within(&typing, cx, row_id("Badge")).iter().any(|label| label == "From someone else, not built"));

    // Build asks; Cancel builds nothing.
    click(&typing, cx, build_id("Badge"));
    let asked = "Badge came from someone else. Build its code on this computer?";
    assert_eq!(label_of(&typing, cx, LIBRARY_ASKED_ID).as_deref(), Some(asked));
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    click(&typing, cx, LIBRARY_NO_ID);
    assert!(!shows(&typing, cx, LIBRARY_ASKED_ID));
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert!(library.is_imported("Badge"));
    assert!(labels_within(&typing, cx, row_id("Badge")).iter().any(|label| label == "From someone else, not built"));

    // Build builds it, and it's yours from then on.
    click(&typing, cx, build_id("Badge"));
    click(&typing, cx, LIBRARY_YES_ID);
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert!(!library.is_imported("Badge"));
    let row = labels_within(&typing, cx, row_id("Badge"));
    assert!(row.iter().any(|label| label == "Built"), "{row:?}");
    assert!(!shows(&typing, cx, build_id("Badge")));
}

const THEIR_KICKER: &str = "use toolkit::prelude::*;\n\n/// Someone else's kicker.\n#[component]\nfn Kicker(children: Children) -> Element {\n    Element::from(children)\n}\n";

#[gpui_kit::test]
fn build_on_one_of_yours_builds_the_library_with_its_checks(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());
    // Chip and Kicker don't build, so they need building.
    let chip = root.path().join("components/chip.rs");
    let kicker = root.path().join("components/kicker.rs");
    let chip_source = std::fs::read_to_string(&chip).unwrap();
    for file in [&chip, &kicker] {
        let source = std::fs::read_to_string(file).unwrap();
        std::fs::write(file, format!("{source}// broken\n")).unwrap();
    }
    let typing = open(cx, "# One\n");
    let (fake, _) = compiler::fake_compiler();
    let compiled = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = compiled.clone();
    let compile: Compile = Arc::new(move |file: &str, source: &str| {
        seen.lock().unwrap().push(source.to_string());
        fake(file, source)
    });
    let (opener, _, _) = recording_opener();
    with_library(&typing, library.clone(), compile, opener, cx);
    show_library(&typing, cx);
    for tag in ["Chip", "Kicker"] {
        assert!(labels_within(&typing, cx, row_id(tag)).iter().any(|label| label == "Needs building"), "{tag}");
        assert!(shows(&typing, cx, build_id(tag)), "{tag}");
    }

    // Chip is mended; and, unknown to the window, someone else's Kicker takes the place of yours.
    std::fs::write(&chip, &chip_source).unwrap();
    let theirs = LibraryFile { tag: "Kicker".into(), file: "kicker".into(), source: THEIR_KICKER.as_bytes().to_vec(), build: None };
    assert!(library.add(theirs, true, true).unwrap());
    compiled.lock().unwrap().clear();

    // Build on the row that still shows your Kicker builds what's yours, and not theirs.
    click(&typing, cx, build_id("Kicker"));
    assert!(!shows(&typing, cx, LIBRARY_ASKED_ID), "yours isn't asked about");
    assert!(!compiled.lock().unwrap().iter().any(|source| source == THEIR_KICKER), "someone else's was built unasked");
    assert!(library.is_imported("Kicker"));
    assert!(labels_within(&typing, cx, row_id("Kicker")).iter().any(|label| label == "From someone else, not built"));
    assert_eq!(*compiled.lock().unwrap(), [chip_source]);
    assert!(labels_within(&typing, cx, row_id("Chip")).iter().any(|label| label == "Built"));
    assert!(!shows(&typing, cx, build_id("Chip")));
}

#[gpui_kit::test]
fn an_unreadable_library_says_so(cx: &mut TestAppContext) {
    let app = tempfile::tempdir().unwrap();
    let path = app.path().join(LIBRARY_FOLDER).join("library.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{").unwrap();
    let typing = open(cx, "# One\n");
    let (compile, calls) = compiler::fake_compiler();
    let app_folder = app.path().to_path_buf();
    cx.update(|cx| {
        typing.view.update(cx, |view, cx| {
            view.set_no_watching_for_test();
            view.set_compile_for_test(compile);
            view.set_app_folder_for_test(app_folder, cx);
            view.open_library(cx);
        })
    });
    settle_work(&typing, cx);
    show_library(&typing, cx);
    assert!(shows(&typing, cx, LIBRARY_WINDOW_ID));
    assert_eq!(label_of(&typing, cx, LIBRARY_PROBLEM_ID), Some(format!("Your library can't be read: {}.", path.display())));
    assert_eq!(label_of(&typing, cx, LIBRARY_PROBLEM_ID), Some(LibraryProblem::Unreadable(path.clone()).to_string()));
    for tag in ["Card", "Chip", "Kicker", "Steps"] {
        assert!(!shows(&typing, cx, row_id(tag)), "{tag}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
}

/// Opens the File menu, and clicks *Components…* in it.
fn pick_components(typing: &Typing, cx: &mut TestAppContext) {
    let at = typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click(FILE_MENU_ID, cx);
        window.render_frame(cx);
        window.within("popup-menu").find_by_label("Components…").bounds().center()
    });
    typing.click(cx, at);
    settle_work(typing, cx);
}

fn file_menu_has(typing: &Typing, cx: &mut TestAppContext, item: &str) -> bool {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click(FILE_MENU_ID, cx);
        let found = window.within("popup-menu").try_find_by_label(item).is_some();
        window.click(FILE_MENU_ID, cx);
        found
    })
}

/// A start window whose working copies, Documents folder, build permissions and app folder are
/// all under `root`.
fn open_start(cx: &mut TestAppContext, root: &Path) -> Typing {
    let places = UntitledPlaces::under(root);
    let app = root.join("app");
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("no file yet");
    let (handle, view) = cx.update(|cx: &mut App| {
        gpui_kit::init(cx);
        stagepack_studio::workspace_view::init(cx);
        let bounds = Bounds { origin: Point::default(), size: size(px(1280.), px(800.)) };
        gpui_kit::open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, cx, |window, cx| {
            cx.new(|cx| {
                let mut view = WorkspaceView::for_start(Some(Recovery::new(places.recovery)), window, cx);
                view.set_permissions_for_test(BuildPermissions::load(places.permissions));
                view.set_documents_folder_for_test(places.documents);
                view.set_no_watching_for_test();
                view.set_stagepack_for_test(None);
                view.set_app_folder_for_test(app, cx);
                view
            })
        })
        .expect("open test window")
    });
    let typing = Typing { _folder: scratch, file, handle, view };
    typing.settle(cx);
    typing
}

#[gpui_kit::test]
fn the_file_menu_opens_it(cx: &mut TestAppContext) {
    // From a talk.
    let root = tempfile::tempdir().unwrap();
    let typing = open(cx, "# One\n");
    let (compile, _) = sizing_compiler();
    let (opener, _, _) = recording_opener();
    with_library(&typing, four_starters(root.path()), compile, opener, cx);
    assert!(file_menu_has(&typing, cx, "Components…"));
    assert!(!shows(&typing, cx, LIBRARY_WINDOW_ID));
    pick_components(&typing, cx);
    assert!(shows(&typing, cx, LIBRARY_WINDOW_ID));
    assert!(shows(&typing, cx, row_id("Chip")));

    // From the start screen.
    let places = tempfile::tempdir().unwrap();
    let start = open_start(cx, places.path());
    let (opener, _, _) = recording_opener();
    cx.update(|cx| start.view.update(cx, |view, _| view.set_opener_for_test(opener)));
    assert!(file_menu_has(&start, cx, "Components…"));
    assert!(!shows(&start, cx, LIBRARY_WINDOW_ID));
    pick_components(&start, cx);
    assert!(shows(&start, cx, LIBRARY_WINDOW_ID));
    assert!(shows(&start, cx, row_id("Chip")), "the app's one library, in every window");
}

/// Opens the Insert tab's list of components, scrolling the tab along until its tool is in view.
fn open_insert_list(typing: &Typing, cx: &mut TestAppContext) {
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
}

/// Answers the Open dialog showing with `chosen`, a file.
fn answer_open(typing: &Typing, cx: &mut TestAppContext, chosen: PathBuf) {
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths(), "an Open dialog is showing");
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![chosen])
    });
    settle_work(typing, cx);
}

fn close_dialogs(typing: &Typing, cx: &mut TestAppContext) {
    for _ in 0..3 {
        typing.with_window(cx, gpui_kit::component::WindowExt::close_dialog);
        typing.settle(cx);
    }
}

#[gpui_kit::test]
fn export_then_open_in_another_library(cx: &mut TestAppContext) {
    // Library 1: the starter set, Kicker not building.
    let first = tempfile::tempdir().unwrap();
    let library = four_starters(first.path());
    let kicker = first.path().join("components/kicker.rs");
    let source = std::fs::read_to_string(&kicker).unwrap();
    std::fs::write(&kicker, format!("{source}// broken\n")).unwrap();
    let typing = open(cx, "# One\n");
    let (compile, calls) = compiler::fake_compiler();
    let (opener, _, _) = recording_opener();
    with_library(&typing, library.clone(), compile.clone(), opener.clone(), cx);
    show_library(&typing, cx);

    // Export… ticks every row; Steps is unticked, and the rest written where the Save dialog says.
    for tag in ["Card", "Chip", "Kicker", "Steps"] {
        assert!(!shows(&typing, cx, tick_id(tag)), "{tag}");
    }
    click(&typing, cx, LIBRARY_EXPORT_ID);
    for tag in ["Card", "Chip", "Kicker", "Steps"] {
        assert!(shows(&typing, cx, tick_id(tag)), "{tag}");
    }
    // Kicker's row says why it didn't build, so Steps, the last, is scrolled to first.
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.scroll(row_id("Card"), ScrollDelta::Pixels(point(px(0.), px(-400.))), cx);
    });
    typing.settle(cx);
    click(&typing, cx, tick_id("Steps"));
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("shared.spcomponents");
    assert_eq!(SHARE_FILE_NAME, "components.spcomponents");
    click(&typing, cx, LIBRARY_EXPORT_GO_ID);
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "a Save dialog is showing");
    let chosen = out.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    settle_work(&typing, cx);
    let share = read_share(&out).expect("written");
    assert_eq!(share.app_version, env!("CARGO_PKG_VERSION"));
    let written: Vec<(&str, bool)> = share.components.iter().map(|shared| (shared.file.tag.as_str(), shared.built)).collect();
    assert_eq!(written, [("Card", true), ("Chip", true), ("Kicker", false)]);
    assert_eq!(label_of(&typing, cx, LIBRARY_SAID_ID).as_deref(), Some("Exported shared.spcomponents."));
    assert!(!shows(&typing, cx, tick_id("Card")), "the ticks go once it's written");
    close_dialogs(&typing, cx);

    // Library 2 has none of them.
    let second = tempfile::tempdir().unwrap();
    let theirs = four_starters(second.path());
    for tag in ["Card", "Chip", "Kicker", "Steps"] {
        theirs.remove(tag).unwrap();
    }
    with_library(&typing, theirs.clone(), compile, opener, cx);
    let built_before = calls.load(Ordering::SeqCst);
    show_library(&typing, cx);
    click(&typing, cx, LIBRARY_IMPORT_ID);
    answer_open(&typing, cx, out.clone());
    assert!(shows(&typing, cx, IMPORT_DIALOG_ID));
    for (tag, built) in [("Card", "Built by version 0.1.0"), ("Chip", "Built by version 0.1.0"), ("Kicker", "Not built")] {
        let row = labels_within(&typing, cx, import_row_id(tag));
        let comment = library.entry(tag).unwrap().comment.unwrap();
        assert!(row.iter().any(|label| label == tag), "{tag}: {row:?}");
        assert!(row.contains(&comment), "{tag}: {row:?}");
        assert!(row.iter().any(|label| label == built), "{tag}: {row:?}");
        assert!(!shows(&typing, cx, replace_id(tag)) && !shows(&typing, cx, keep_id(tag)), "{tag} isn't in the library");
    }
    assert!(!shows(&typing, cx, import_row_id("Steps")));

    // Cancel adds nothing.
    click(&typing, cx, IMPORT_CANCEL_ID);
    assert!(!shows(&typing, cx, IMPORT_DIALOG_ID));
    assert!(shows(&typing, cx, LIBRARY_WINDOW_ID), "back in Components…");
    assert!(theirs.entries().is_empty());

    // Add to my library adds them, as someone else's, and builds nothing.
    click(&typing, cx, LIBRARY_IMPORT_ID);
    answer_open(&typing, cx, out);
    click(&typing, cx, IMPORT_ADD_ID);
    assert!(!shows(&typing, cx, IMPORT_DIALOG_ID));
    let added: Vec<(String, bool)> = theirs.entries().into_iter().map(|entry| (entry.tag, entry.imported)).collect();
    assert_eq!(added, [("Card".to_string(), true), ("Chip".to_string(), true), ("Kicker".to_string(), true)]);
    assert_eq!(calls.load(Ordering::SeqCst), built_before, "nothing is built");
    // Those that came built say so; the one that didn't says it isn't. Each offers Build.
    for (tag, state) in [("Card", "From someone else, built elsewhere"), ("Chip", "From someone else, built elsewhere"), ("Kicker", "From someone else, not built")] {
        assert!(shows(&typing, cx, row_id(tag)), "{tag}");
        let row = labels_within(&typing, cx, row_id(tag));
        assert!(row.iter().any(|label| label == state), "{tag}: {row:?}");
        assert!(shows(&typing, cx, build_id(tag)), "{tag}");
    }
    close_dialogs(&typing, cx);

    // The talk's Insert tab lists them: those that came built can go on a slide.
    open_insert_list(&typing, cx);
    settle_work(&typing, cx);
    let palette = typing.document(cx).update(cx, |document, _| document.palette());
    let listed: Vec<(&str, bool)> = palette.iter().filter(|entry| entry.library).map(|entry| (entry.tag.as_str(), entry.can_insert())).collect();
    assert_eq!(listed, [("Card", true), ("Chip", true), ("Kicker", false)]);
}

#[gpui_kit::test]
fn a_name_the_library_has_is_kept_unless_replaced(cx: &mut TestAppContext) {
    let first = tempfile::tempdir().unwrap();
    let mine = four_starters(first.path());
    let other = tempfile::tempdir().unwrap();
    let theirs = four_starters(other.path());
    let kicker = LibraryFile { tag: "Kicker".into(), file: "kicker".into(), source: THEIR_KICKER.as_bytes().to_vec(), build: None };
    assert!(theirs.add(kicker, true, false).unwrap());
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert!(theirs.add(badge, false, false).unwrap());
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("theirs.spcomponents");
    write_share(&theirs, &["Badge".to_string(), "Kicker".to_string()], &out, "0.0.9").unwrap();

    let typing = open(cx, "# One\n");
    let (compile, _) = compiler::fake_compiler();
    let (opener, _, _) = recording_opener();
    with_library(&typing, mine.clone(), compile, opener, cx);
    let yours = mine.source("Kicker").unwrap();
    show_library(&typing, cx);
    click(&typing, cx, LIBRARY_IMPORT_ID);
    answer_open(&typing, cx, out.clone());
    assert!(labels_within(&typing, cx, import_row_id("Badge")).iter().any(|label| label == "Not built"));
    assert!(!shows(&typing, cx, replace_id("Badge")));
    assert!(shows(&typing, cx, replace_id("Kicker")) && shows(&typing, cx, keep_id("Kicker")));

    // Keep mine, as it starts.
    click(&typing, cx, IMPORT_ADD_ID);
    assert_eq!(mine.source("Kicker").unwrap(), yours);
    assert!(!mine.is_imported("Kicker"));
    assert!(mine.is_imported("Badge"));

    // Replace.
    click(&typing, cx, LIBRARY_IMPORT_ID);
    answer_open(&typing, cx, out);
    click(&typing, cx, replace_id("Kicker"));
    click(&typing, cx, IMPORT_ADD_ID);
    assert_eq!(mine.source("Kicker").unwrap(), THEIR_KICKER.as_bytes());
    assert!(mine.is_imported("Kicker"));
}

#[gpui_kit::test]
fn a_damaged_share_file_is_refused_in_one_sentence(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());
    let typing = open(cx, "# One\n");
    let (compile, _) = compiler::fake_compiler();
    let (opener, _, _) = recording_opener();
    with_library(&typing, library.clone(), compile, opener, cx);
    let before = library.entries();
    let scratch = tempfile::tempdir().unwrap();
    let text = scratch.path().join("words.spcomponents");
    std::fs::write(&text, "Just some words.\n").unwrap();
    show_library(&typing, cx);
    click(&typing, cx, LIBRARY_IMPORT_ID);
    answer_open(&typing, cx, text);
    assert!(!shows(&typing, cx, IMPORT_DIALOG_ID));
    assert_eq!(label_of(&typing, cx, LIBRARY_SAID_ID), Some(ShareError::NotAShare.to_string()));
    assert_eq!(library.entries(), before);
}

/// A share file of someone else's Badge, in `folder`.
fn badge_share(folder: &Path) -> PathBuf {
    let other = tempfile::tempdir().unwrap();
    let theirs = four_starters(other.path());
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert!(theirs.add(badge, false, false).unwrap());
    let out = folder.join("badge.spcomponents");
    write_share(&theirs, &["Badge".to_string()], &out, "0.1.0").unwrap();
    out
}

fn ask_to_open(typing: &Typing, cx: &mut TestAppContext) {
    typing.with_window(cx, |window, cx| window.dispatch_action(Box::new(OpenPacked), cx));
    typing.settle(cx);
}

#[gpui_kit::test]
fn opening_a_share_file_from_the_open_dialog_imports(cx: &mut TestAppContext) {
    let scratch = tempfile::tempdir().unwrap();
    let share = badge_share(scratch.path());
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());

    // From the start screen: the import dialog, over the start screen, and no talk.
    let places = tempfile::tempdir().unwrap();
    let start = open_start(cx, places.path());
    let (compile, calls) = compiler::fake_compiler();
    let (opener, _, _) = recording_opener();
    with_library(&start, library.clone(), compile.clone(), opener.clone(), cx);
    let windows = cx.update(|cx| cx.windows().len());
    let built = calls.load(Ordering::SeqCst);
    ask_to_open(&start, cx);
    answer_open(&start, cx, share.clone());
    assert!(shows(&start, cx, IMPORT_DIALOG_ID));
    assert!(cx.read(|cx| start.view.read(cx).document().is_none()), "no talk is opened");
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);
    click(&start, cx, IMPORT_ADD_ID);
    assert!(library.is_imported("Badge"));
    assert_eq!(calls.load(Ordering::SeqCst), built, "nothing is built");
    library.remove("Badge").unwrap();

    // From a talk's window: in that window, which keeps its talk.
    let typing = open(cx, "# One\n");
    with_library(&typing, library.clone(), compile, opener, cx);
    let windows = cx.update(|cx| cx.windows().len());
    ask_to_open(&typing, cx);
    answer_open(&typing, cx, share);
    assert!(shows(&typing, cx, IMPORT_DIALOG_ID));
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);
    assert_eq!(typing.source(cx), "# One\n");
    click(&typing, cx, IMPORT_ADD_ID);
    assert!(library.is_imported("Badge"));

    // One that isn't a share file says so.
    let text = scratch.path().join("words.spcomponents");
    std::fs::write(&text, "Just some words.\n").unwrap();
    ask_to_open(&typing, cx);
    answer_open(&typing, cx, text);
    assert!(!shows(&typing, cx, IMPORT_DIALOG_ID));
    assert_eq!(typing.status(cx), Some(ShareError::NotAShare.to_string()));
    assert_eq!(typing.source(cx), "# One\n");
}

#[gpui_kit::test]
fn a_build_that_failed_says_why_under_its_row(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());
    let chip = root.path().join("components/chip.rs");
    let source = std::fs::read_to_string(&chip).unwrap();
    std::fs::write(&chip, format!("{source}// broken\n")).unwrap();
    let typing = open(cx, "# One\n");
    let (fake, _) = compiler::fake_compiler();
    // A broken source is refused twice over, the first time in two lines.
    let compile: Compile = Arc::new(move |file: &str, source: &str| {
        fake(file, source).map_err(|_| {
            vec![
                Diagnostic { file: file.to_string(), line: 12, message: "expected `;`\nhelp: add `;` here".to_string() },
                Diagnostic { file: file.to_string(), line: 14, message: "cannot find value `x`".to_string() },
            ]
        })
    });
    let (opener, _, _) = recording_opener();
    with_library(&typing, library, compile, opener, cx);
    show_library(&typing, cx);
    assert!(labels_within(&typing, cx, row_id("Chip")).iter().any(|label| label == "Needs building"));
    assert_eq!(label_of(&typing, cx, problem_id("Chip")).as_deref(), Some("components/chip.rs:12: expected `;`"));
    for tag in ["Card", "Kicker", "Steps"] {
        assert!(!shows(&typing, cx, problem_id(tag)), "{tag} built");
    }

    // Mended and built again, it has nothing left to say.
    std::fs::write(&chip, &source).unwrap();
    click(&typing, cx, build_id("Chip"));
    assert!(labels_within(&typing, cx, row_id("Chip")).iter().any(|label| label == "Built"));
    assert!(!shows(&typing, cx, problem_id("Chip")));
}

#[gpui_kit::test]
fn export_names_the_file_as_a_share_file(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());
    let typing = open(cx, "# One\n");
    let (compile, _) = compiler::fake_compiler();
    let (opener, _, _) = recording_opener();
    with_library(&typing, library, compile, opener, cx);
    let scratch = tempfile::tempdir().unwrap();
    for (chosen, written) in [("shared", "shared.spcomponents"), ("kept.zip", "kept.zip.spcomponents"), ("Loud.SPCOMPONENTS", "Loud.SPCOMPONENTS")] {
        show_library(&typing, cx);
        click(&typing, cx, LIBRARY_EXPORT_ID);
        click(&typing, cx, LIBRARY_EXPORT_GO_ID);
        cx.run_until_parked();
        assert!(cx.did_prompt_for_new_path(), "a Save dialog is showing");
        let out = scratch.path().join(chosen);
        cx.simulate_new_path_selection(move |_| Some(out));
        settle_work(&typing, cx);
        assert!(!scratch.path().join(chosen).exists() || chosen == written, "{chosen}");
        let share = read_share(&scratch.path().join(written)).expect(written);
        assert_eq!(share.components.len(), 4, "{written}");
        assert_eq!(label_of(&typing, cx, LIBRARY_SAID_ID), Some(format!("Exported {written}.")));
        close_dialogs(&typing, cx);
    }
}

#[gpui_kit::test]
fn a_long_version_is_cut_short_in_the_dialog(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = four_starters(root.path());
    build_library(&library, &compiler::fake_compiler().0);
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("long.spcomponents");
    write_share(&library, &["Chip".to_string()], &out, &"9".repeat(1 << 19)).unwrap();
    let typing = open(cx, "# One\n");
    let (compile, _) = compiler::fake_compiler();
    let (opener, _, _) = recording_opener();
    with_library(&typing, library, compile, opener, cx);
    show_library(&typing, cx);
    click(&typing, cx, LIBRARY_IMPORT_ID);
    answer_open(&typing, cx, out);
    let row = labels_within(&typing, cx, import_row_id("Chip"));
    let built = row.iter().find(|label| label.starts_with("Built by version ")).expect("says how it came");
    let version = built.strip_prefix("Built by version ").unwrap();
    assert!(version.chars().count() <= 32, "{} characters", version.chars().count());
    assert!(version.ends_with('…'), "{version}");
}
