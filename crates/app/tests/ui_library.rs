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
use gpui_kit::{App, AppContext as _, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, px, size};
use slides_components::{BuildEntry, BuildIndex, component_tag};
use slides_engine::Moment;
use stagepack_studio::builds::Compile;
use stagepack_studio::library::opener::Opener;
use stagepack_studio::library::window::{
    LIBRARY_ASKED_ID, LIBRARY_NO_ID, LIBRARY_PROBLEM_ID, LIBRARY_SAID_ID, LIBRARY_WINDOW_ID, LIBRARY_YES_ID, build_id, open_id, remove_id, row_id,
};
use stagepack_studio::library::{LIBRARY_FOLDER, Library, LibraryFile, LibraryProblem, build_library};
use stagepack_studio::permissions::BuildPermissions;
use stagepack_studio::recovery::Recovery;
use stagepack_studio::workspace_view::{FILE_MENU_ID, ShowLibrary, WorkspaceView};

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

#[gpui_kit::test]
fn the_window_lists_the_library(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let typing = open(cx, "# One\n");
    let (compile, calls) = sizing_compiler();
    let (opener, opened, _) = recording_opener();
    with_library(&typing, library.clone(), compile, opener, cx);
    assert_eq!(calls.load(Ordering::SeqCst), 4);

    show_library(&typing, cx);
    assert!(shows(&typing, cx, LIBRARY_WINDOW_ID));
    for tag in ["Card", "Chip", "Kicker", "Steps"] {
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
    let library = Library::open(root.path()).unwrap();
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
    let library = Library::open(root.path()).unwrap();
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
    let library = Library::open(root.path()).unwrap();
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
    let library = Library::open(root.path()).unwrap();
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
    with_library(&typing, Library::open(root.path()).unwrap(), compile, opener, cx);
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
