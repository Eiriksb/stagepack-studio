//! Your library of components: its folder, its id, the starter set, and what's added to it.

#[path = "support/compiler.rs"]
mod compiler;
#[path = "support/typing.rs"]
mod typing;

use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui_kit::TestAppContext;
use slides_engine::ComponentState;
use stagepack_studio::library::{
    LIBRARY_FOLDER, Library, LibraryFile, LibraryProblem, LibraryWatch, build_imported, build_library, component_comment,
};
use stagepack_studio::workspace_view::{self, WorkspaceView};

use compiler::fake_compiler;

const BADGE: &str = "use toolkit::prelude::*;\n\n/// A badge.\n#[component]\nfn Badge(children: Children) -> Element {\n    Element::from(children)\n}\n";
const OTHER_CHIP: &str = "use toolkit::prelude::*;\n\n/// Someone else's chip.\n#[component]\nfn Chip(children: Children) -> Element {\n    Element::from(children)\n}\n";

fn tags(library: &Library) -> Vec<String> {
    library.entries().into_iter().map(|entry| entry.tag).collect()
}

fn library_json(root: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(root.join("library.json")).unwrap()).unwrap()
}

#[test]
fn a_new_library_has_an_id_and_the_starter_set() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    assert_eq!(library.id().len(), 32);
    assert!(library.id().bytes().all(|byte| byte.is_ascii_hexdigit()), "{}", library.id());
    assert_eq!(library.root(), root.path());
    assert_eq!(tags(&library), ["BigNumber", "Card", "Chip", "Compare", "Kicker", "Progress", "Quote", "Steps", "Timeline"]);
    for entry in library.entries() {
        assert_eq!(entry.state, ComponentState::NeedsBuilding, "{}", entry.tag);
        assert!(!entry.imported, "{}", entry.tag);
        assert!(entry.comment.is_some(), "{}", entry.tag);
        assert!(library.build(&entry.tag).is_none());
        assert!(library.source(&entry.tag).is_some());
    }
    let json = library_json(root.path());
    assert_eq!(json["format"], 1);
    assert_eq!(json["id"], library.id());
    let mut added: Vec<String> = json["starters_added"].as_array().unwrap().iter().map(|tag| tag.as_str().unwrap().to_string()).collect();
    added.sort();
    assert_eq!(added, ["BigNumber", "Card", "Chip", "Compare", "Kicker", "Progress", "Quote", "Steps", "Timeline"]);
}

#[test]
fn the_id_stays_and_a_removed_starter_stays_removed() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let id = library.id().to_string();
    library.remove("Chip").unwrap();
    let again = Library::open(root.path()).unwrap();
    assert_eq!(again.id(), id);
    assert_eq!(tags(&again), ["BigNumber", "Card", "Compare", "Kicker", "Progress", "Quote", "Steps", "Timeline"]);
    assert!(!root.path().join("components/chip.rs").exists());
}

#[test]
fn a_starter_never_overwrites_a_file() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("components")).unwrap();
    std::fs::write(root.path().join("components/chip.rs"), BADGE).unwrap();
    let library = Library::open(root.path()).unwrap();
    assert_eq!(std::fs::read_to_string(root.path().join("components/chip.rs")).unwrap(), BADGE);
    assert_eq!(tags(&library), ["Badge", "BigNumber", "Card", "Compare", "Kicker", "Progress", "Quote", "Steps", "Timeline"]);
    assert!(library.entry("Chip").is_none());
}

/// `Chip` as the starter set had it before its example was added.
const EARLIER_CHIP: &str = include_str!("support/earlier_chip.txt");

#[test]
fn an_unedited_starter_is_brought_up_to_date() {
    for earlier in [EARLIER_CHIP.to_string(), EARLIER_CHIP.replace('\n', "\r\n")] {
        let root = tempfile::tempdir().unwrap();
        let library = Library::open(root.path()).unwrap();
        let now = library.source("Chip").unwrap();
        let chip = root.path().join("components/chip.rs");
        std::fs::write(&chip, &earlier).unwrap();
        assert_ne!(library.source("Chip").unwrap(), now);

        let again = Library::open(root.path()).unwrap();
        assert_eq!(again.source("Chip").unwrap(), now);
        assert_eq!(again.id(), library.id());
        assert!(!again.is_imported("Chip"));
    }
}

#[test]
fn an_edited_or_imported_or_removed_starter_is_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let chip = root.path().join("components/chip.rs");
    let edited = format!("{EARLIER_CHIP}// mine\n");
    std::fs::write(&chip, &edited).unwrap();
    Library::open(root.path()).unwrap();
    assert_eq!(std::fs::read_to_string(&chip).unwrap(), edited);

    // One from someone else stays as it came, and isn't taken for one of yours.
    let theirs = LibraryFile { tag: "Chip".into(), file: "chip".into(), source: EARLIER_CHIP.as_bytes().to_vec(), build: None };
    assert!(library.add(theirs, true, true).unwrap());
    Library::open(root.path()).unwrap();
    assert_eq!(std::fs::read_to_string(&chip).unwrap(), EARLIER_CHIP);
    assert!(library.is_imported("Chip"));

    library.remove("Chip").unwrap();
    Library::open(root.path()).unwrap();
    assert!(!chip.exists());
}

/// Each starter as it is now. When one changes and this fails, add its hash from here to
/// `EARLIER_STARTERS` in `library/mod.rs`, so that libraries that have it are given the new
/// one, and then put the new hash here.
#[test]
fn a_changed_starter_is_known_by_what_it_was() {
    let now = [
        ("Kicker", "e1afa6b3d7c4dcf8c2f07babdd0a70a16dd8f3bcffa4750ffeb1cea17add4c92"),
        ("Chip", "80f48caeba34479f61970cd5f3a07288eba001d2d78d44ab2b862aa678f4ec08"),
        ("Card", "a9db96ecb700deac907c7c6046b833c9e217af3a993a04aeffc4febdab22c63b"),
        ("Steps", "8335bd65ba81fa90d0df84a45fbcb0761fc6f769c91d34227bfc0159f2a1df48"),
        ("BigNumber", "3b754f5a8a153a0601972d47358aaff786b256de352583b58dd08a8ccca413d9"),
        ("Quote", "a654a7643f797ce78d063d7ba1dba5d9e9e6b6d7a73ce91d0f89616bb7924842"),
        ("Timeline", "fb0d04a2060dce7e2a19ff557fef3398eca24c1bf552dab2399c367ad679797c"),
        ("Compare", "b7f83eb85ee6a2ed4266ee27869bd5d86abea3b3c5e541571233f4eaac481844"),
        ("Progress", "aa3970f56da3ac2fd2ca7dc3faa484a1681a6219d3e2d3a1d9021a109b87d59d"),
    ];
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    for (tag, hash) in now {
        let source = String::from_utf8(library.source(tag).unwrap()).unwrap().replace("\r\n", "\n");
        assert_eq!(slides_components::source_hash(source.as_bytes()), hash, "{tag} changed: see above this test");
    }
}

#[test]
fn an_unreadable_library_json_is_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("library.json");
    std::fs::write(&path, "{").unwrap();
    match Library::open(root.path()) {
        Err(LibraryProblem::Unreadable(at)) => assert_eq!(at, path),
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("it opened"),
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
    assert_eq!(LibraryProblem::Unreadable(path.clone()).to_string(), format!("Your library can't be read: {}.", path.display()));
}

#[test]
fn adding_respects_names_and_marks_imports() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let starter = library.source("Chip").unwrap();
    let file = || LibraryFile { tag: "Chip".into(), file: "chip".into(), source: OTHER_CHIP.as_bytes().to_vec(), build: None };

    assert!(!library.add(file(), false, true).unwrap());
    assert_eq!(library.source("Chip").unwrap(), starter);
    assert!(!library.is_imported("Chip"));

    assert!(library.add(file(), true, true).unwrap());
    assert_eq!(library.source("Chip").unwrap(), OTHER_CHIP.as_bytes());
    assert!(library.is_imported("Chip"));
    assert!(library.entry("Chip").unwrap().imported);
    assert_eq!(library.entry("Chip").unwrap().comment.as_deref(), Some("Someone else's chip."));

    // Built from another source than it has, it stays marked.
    assert!(!library.mark_built_by_you("Chip", &"0".repeat(64)).unwrap());
    assert!(library.is_imported("Chip"));
    let hash = library.entry("Chip").unwrap().source_hash;
    assert!(library.mark_built_by_you("Chip", &hash).unwrap());
    assert!(!library.is_imported("Chip"));
    // What's marked is kept in library.json.
    assert!(!Library::open(root.path()).unwrap().is_imported("Chip"));
}

#[test]
fn an_added_build_is_given_only_while_it_is_up_to_date() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: Some(b"\0asm-ish".to_vec()) };
    assert!(library.add(badge, false, false).unwrap());
    let entry = library.entry("Badge").unwrap();
    assert_eq!(entry.state, ComponentState::UpToDate);
    assert_eq!(entry.source_hash, slides_components::source_hash(BADGE.as_bytes()));
    assert_eq!(library.build("Badge").unwrap(), b"\0asm-ish");
    std::fs::write(root.path().join("components/badge.rs"), BADGE.replace("A badge.", "A changed badge.")).unwrap();
    assert_eq!(library.entry("Badge").unwrap().state, ComponentState::OutOfDate);
    assert!(library.build("Badge").is_none());
}

#[test]
fn the_example_is_the_tag_after_its_line() {
    let source = |docs: &str| format!("{docs}#[component]\nfn Label() -> Element {{ todo!() }}\n");
    let example = |docs: &str| stagepack_studio::library::component_example(&source(docs), "Label");
    let whole = "/// A label\n/// in two lines. And more.\n///\n/// For example:\n/// <Label words=\"one two\" size=\"3\">\n///\n/// - one\n///   - two\n///\n/// </Label>\n";
    let found = example(whole).unwrap();
    assert_eq!(found.attrs, [("words".to_string(), "one two".to_string()), ("size".to_string(), "3".to_string())]);
    assert_eq!(found.body.as_deref(), Some("- one\n  - two"));
    assert_eq!(component_comment(&source(whole)).as_deref(), Some("A label in two lines."));
    assert_eq!(found.size(), None);
    let size = |attrs: &str| example(&format!("/// For example:\n/// <Label {attrs} />\n")).unwrap().size();
    assert_eq!(size("w=\"160\" h=\"40\""), Some((160.0, 40.0)));
    for none in ["w=\"160\"", "w=\"0\" h=\"40\"", "w=\"160\" h=\"1081\"", "w=\"NaN\" h=\"40\""] {
        assert_eq!(size(none), None, "{none}");
    }
    assert_eq!(example("/// For example:\n/// <Label />\n").unwrap().body, None);
    for none in ["", "/// A label.\n", "/// For example:\n", "/// For example:\n/// <Other />\n", "/// For example:\n/// just words\n"] {
        assert_eq!(example(none), None, "{none}");
    }
}

#[test]
fn the_comment_is_the_first_doc_line_above_the_component() {
    assert_eq!(
        component_comment("use toolkit::prelude::*;\n\n/// A small label.\n/// More.\n#[component]\nfn Label() -> Element { todo!() }\n").as_deref(),
        Some("A small label.")
    );
    assert_eq!(
        component_comment("/// A small label.\n/// More.\n#[allow(dead_code)]\n#[component]\nfn Label() -> Element { todo!() }\n").as_deref(),
        Some("A small label.")
    );
    assert_eq!(component_comment("/// Something else.\nenum Kind { A }\n\n#[component]\nfn Label() -> Element { todo!() }\n"), None);
    let long = format!("/// {}\n#[component]\nfn Label() -> Element {{ todo!() }}\n", "x".repeat(200));
    let comment = component_comment(&long).unwrap();
    assert_eq!(comment.chars().count(), 120);
    assert!(comment.ends_with('…'), "{comment}");
    for starter in ["kicker", "chip", "card", "steps", "bignumber", "quote", "timeline", "compare", "progress"] {
        let path = format!("{}/../../fixtures/components/components/{starter}.rs", env!("CARGO_MANIFEST_DIR"));
        let source = std::fs::read_to_string(path).unwrap();
        let comment = component_comment(&source).unwrap();
        assert!(comment.ends_with('.'), "{starter} says what it is in one short sentence: {comment}");
        let tag = slides_components::component_tag(&source).unwrap();
        let example = stagepack_studio::library::component_example(&source, &tag).unwrap_or_else(|| panic!("{starter} has an example"));
        assert!(example.size().is_some(), "{starter}");
        assert!(!example.attrs.is_empty() || example.body.is_some_and(|body| !body.is_empty()), "{starter}");
    }
}

#[test]
fn adding_refuses_a_bad_name_a_mismatched_tag_and_another_components_file() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let before = library.entries();

    let bad_stem = LibraryFile { tag: "Badge".into(), file: "../badge".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert_eq!(library.add(bad_stem, true, true).unwrap_err().kind(), std::io::ErrorKind::InvalidData);

    let mismatched = LibraryFile { tag: "Label".into(), file: "label".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert_eq!(library.add(mismatched, true, true).unwrap_err().kind(), std::io::ErrorKind::InvalidData);

    // `chip.rs` is Chip's: a Badge can't be written over it, even when replacing.
    let over_chip = LibraryFile { tag: "Badge".into(), file: "chip".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert_eq!(library.add(over_chip, true, true).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);

    assert_eq!(library.entries(), before);
    assert!(!library.is_imported("Badge") && !library.is_imported("Label"));
    assert!(!root.path().join("components/label.rs").exists());
}

#[cfg(unix)]
#[test]
fn someone_elses_component_stays_marked_when_its_build_cant_be_written() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let build = root.path().join("build");
    std::fs::create_dir(&build).unwrap();
    std::fs::set_permissions(&build, std::fs::Permissions::from_mode(0o500)).unwrap();
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: Some(b"\0asm".to_vec()) };
    let added = library.add(badge, false, true);
    std::fs::set_permissions(&build, std::fs::Permissions::from_mode(0o700)).unwrap();
    // Root can write anywhere, so there the build is written and nothing failed.
    if added.is_ok() {
        return;
    }
    assert!(library.entry("Badge").is_some(), "its source was written before the build failed");
    assert!(library.is_imported("Badge"));
    assert!(library.entry("Badge").unwrap().imported);
}

fn sorted(mut tags: Vec<String>) -> Vec<String> {
    tags.sort();
    tags
}

#[test]
fn the_library_builds_its_own_and_not_imports() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert!(library.add(badge, false, true).unwrap());
    let (compile, calls) = fake_compiler();

    let outcome = build_library(&library, &compile);
    assert!(outcome.problems.is_empty(), "{:?}", outcome.problems);
    assert_eq!(sorted(outcome.built), ["BigNumber", "Card", "Chip", "Compare", "Kicker", "Progress", "Quote", "Steps", "Timeline"]);
    assert_eq!(calls.load(Ordering::SeqCst), 9);
    assert_eq!(library.entry("Badge").unwrap().state, ComponentState::NeedsBuilding);
    assert!(library.entry("Badge").unwrap().imported);
    // Built, they aren't built again, and Badge still waits to be asked.
    assert!(build_library(&library, &compile).built.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 9);

    let outcome = build_imported(&library, &compile, "Badge", &slides_components::source_hash(BADGE.as_bytes()));
    assert!(outcome.problems.is_empty(), "{:?}", outcome.problems);
    assert_eq!(outcome.built, ["Badge"]);
    let entry = library.entry("Badge").unwrap();
    assert_eq!(entry.state, ComponentState::UpToDate);
    assert!(!entry.imported);
    assert!(!library.is_imported("Badge"));
}

#[test]
fn someone_elses_build_is_made_again_on_this_computer_when_asked() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let theirs = b"\0asm from someone else".to_vec();
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: Some(theirs.clone()) };
    assert!(library.add(badge, false, true).unwrap());
    assert_eq!(library.entry("Badge").unwrap().state, ComponentState::UpToDate);
    let (compile, calls) = fake_compiler();
    assert_eq!(build_imported(&library, &compile, "Badge", &slides_components::source_hash(BADGE.as_bytes())).built, ["Badge"]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_ne!(library.build("Badge").unwrap(), theirs);
    assert!(!library.is_imported("Badge"));
}

const OTHER_BADGE: &str = "use toolkit::prelude::*;\n\n/// Another badge.\n#[component]\nfn Badge(children: Children) -> Element {\n    Element::from(children)\n}\n";

#[test]
fn a_source_imported_while_its_last_was_built_stays_someone_elses() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let badge = |source: &str| LibraryFile { tag: "Badge".into(), file: "badge".into(), source: source.as_bytes().to_vec(), build: None };
    assert!(library.add(badge(BADGE), false, true).unwrap());
    // While the first Badge compiles, another replaces it, from someone else again.
    let (fake, _) = fake_compiler();
    let during = library.clone();
    let compiled = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = compiled.clone();
    let compile: stagepack_studio::builds::Compile = std::sync::Arc::new(move |file: &str, source: &str| {
        seen.lock().unwrap().push(source.to_string());
        if source == BADGE {
            assert!(during.add(badge(OTHER_BADGE), true, true).unwrap());
        }
        fake(file, source)
    });
    let outcome = build_imported(&library, &compile, "Badge", &slides_components::source_hash(BADGE.as_bytes()));
    assert_eq!(outcome.built, ["Badge"]);
    assert_eq!(outcome.built_from, [slides_components::source_hash(BADGE.as_bytes())]);
    assert_eq!(library.source("Badge").unwrap(), OTHER_BADGE.as_bytes());
    assert!(library.is_imported("Badge"), "the new source wasn't what was asked about");
    assert!(library.entry("Badge").unwrap().imported);
    // So building the library leaves it alone.
    let outcome = build_library(&library, &compile);
    assert!(!outcome.built.contains(&"Badge".to_string()), "{:?}", outcome.built);
    assert!(!compiled.lock().unwrap().iter().any(|source| source == OTHER_BADGE));
}

#[test]
fn someone_elses_component_is_built_only_from_the_source_asked_about() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let badge = |source: &str| LibraryFile { tag: "Badge".into(), file: "badge".into(), source: source.as_bytes().to_vec(), build: None };
    assert!(library.add(badge(BADGE), false, true).unwrap());
    let asked_about = slides_components::source_hash(BADGE.as_bytes());
    let (fake, _) = fake_compiler();
    let compiled = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = compiled.clone();
    let compile: stagepack_studio::builds::Compile = std::sync::Arc::new(move |file: &str, source: &str| {
        seen.lock().unwrap().push(source.to_string());
        fake(file, source)
    });

    // Replaced after the question and before the build: the new one isn't built.
    assert!(library.add(badge(OTHER_BADGE), true, true).unwrap());
    let outcome = build_imported(&library, &compile, "Badge", &asked_about);
    assert!(outcome.built.is_empty(), "{:?}", outcome.built);
    assert!(compiled.lock().unwrap().is_empty(), "{:?}", compiled.lock().unwrap());
    assert!(library.is_imported("Badge"));
    assert_eq!(library.entry("Badge").unwrap().state, ComponentState::NeedsBuilding);

    // Asked about the source there now, but replaced again once it was read: what was read
    // isn't Badge's source any more, so it isn't compiled either.
    let asked_about = slides_components::source_hash(OTHER_BADGE.as_bytes());
    let during = library.clone();
    let replaced = std::cell::Cell::new(false);
    stagepack_studio::builds::after_reading_for_test(Some(Box::new(move |file: &str| {
        if file == "components/badge.rs" && !replaced.replace(true) {
            assert!(during.add(badge(BADGE), true, true).unwrap());
        }
    })));
    let outcome = build_imported(&library, &compile, "Badge", &asked_about);
    stagepack_studio::builds::after_reading_for_test(None);
    assert!(outcome.built.is_empty(), "{:?}", outcome.built);
    assert!(compiled.lock().unwrap().is_empty(), "{:?}", compiled.lock().unwrap());
    assert!(library.is_imported("Badge"));

    // Once yours, it isn't built as someone else's.
    let source = library.source("Badge").unwrap();
    let hash = slides_components::source_hash(&source);
    assert!(library.add(badge(std::str::from_utf8(&source).unwrap()), true, false).unwrap());
    assert!(build_imported(&library, &compile, "Badge", &hash).built.is_empty());
    assert!(compiled.lock().unwrap().is_empty());
}

#[test]
fn marks_made_at_once_are_all_kept() {
    // Without one lock over every change to library.json, a mark written between another
    // change's read and write is lost, and that component then built unasked. The lock makes
    // that interleaving impossible, so this runs many at once and counts what's kept.
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let mine = library.entry("Chip").unwrap().source_hash;
    let threads: Vec<_> = (0..16)
        .map(|at| {
            let library = library.clone();
            let mine = mine.clone();
            std::thread::spawn(move || {
                if at % 2 == 0 {
                    let tag = format!("Other{at}");
                    let source = BADGE.replace("Badge", &tag);
                    let file = LibraryFile { tag: tag.clone(), file: format!("other{at}"), source: source.into_bytes(), build: None };
                    assert!(library.add(file, false, true).unwrap());
                } else {
                    for _ in 0..8 {
                        library.mark_built_by_you("Chip", &mine).unwrap();
                        library.remove("Nothing").unwrap();
                    }
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    for at in (0..16).step_by(2) {
        assert!(library.is_imported(&format!("Other{at}")), "Other{at}");
    }
}

#[test]
fn a_failed_build_is_a_problem_and_the_rest_build() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let kicker = root.path().join("components/kicker.rs");
    let mut source = std::fs::read_to_string(&kicker).unwrap();
    source.push_str("// broken\n");
    std::fs::write(&kicker, source).unwrap();
    let (compile, _) = fake_compiler();
    let outcome = build_library(&library, &compile);
    assert_eq!(sorted(outcome.built), ["BigNumber", "Card", "Chip", "Compare", "Progress", "Quote", "Steps", "Timeline"]);
    assert_eq!(outcome.problems.len(), 1, "{:?}", outcome.problems);
    assert_eq!(outcome.problems[0].file, "components/kicker.rs");
    assert_eq!(library.entry("Kicker").unwrap().state, ComponentState::NeedsBuilding);
}

#[test]
fn a_component_replaced_after_it_was_read_is_not_built_from_what_was_read() {
    // Chip is read to be built; before it's compiled, it's removed and another Chip of yours
    // added in its place. What was read is no longer Chip's source, so it isn't compiled, and
    // no build is entered for it.
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let old_chip = library.source("Chip").unwrap();
    let during = library.clone();
    let replaced = std::cell::Cell::new(false);
    stagepack_studio::builds::after_reading_for_test(Some(Box::new(move |file: &str| {
        if file == "components/chip.rs" && !replaced.replace(true) {
            during.remove("Chip").unwrap();
            let chip = LibraryFile { tag: "Chip".into(), file: "chip".into(), source: OTHER_CHIP.as_bytes().to_vec(), build: None };
            assert!(during.add(chip, false, false).unwrap());
        }
    })));
    let (fake, _) = fake_compiler();
    let compiled = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = compiled.clone();
    let compile: stagepack_studio::builds::Compile = std::sync::Arc::new(move |file: &str, source: &str| {
        seen.lock().unwrap().push(source.to_string());
        fake(file, source)
    });
    let outcome = build_library(&library, &compile);
    stagepack_studio::builds::after_reading_for_test(None);
    assert!(!outcome.built.contains(&"Chip".to_string()), "{:?}", outcome.built);
    assert!(!compiled.lock().unwrap().iter().any(|source| source.as_bytes() == old_chip), "the old Chip was compiled");
    let entry = library.entry("Chip").unwrap();
    assert_eq!(entry.source_hash, slides_components::source_hash(OTHER_CHIP.as_bytes()));
    assert_ne!(entry.state, ComponentState::UpToDate);
    // The next build builds the new one.
    let outcome = build_library(&library, &compile);
    assert_eq!(outcome.built, ["Chip"]);
    assert_eq!(library.entry("Chip").unwrap().state, ComponentState::UpToDate);
}

#[test]
fn a_library_json_unreadable_after_opening_builds_nothing() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert!(library.add(badge, false, true).unwrap());
    let path = root.path().join("library.json");
    std::fs::write(&path, "{").unwrap();
    let (compile, calls) = fake_compiler();
    let outcome = build_library(&library, &compile);
    assert!(outcome.built.is_empty(), "{:?}", outcome.built);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(outcome.problems.len(), 1, "{:?}", outcome.problems);
    assert_eq!(outcome.problems[0].message, LibraryProblem::Unreadable(path.clone()).to_string());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
}

#[test]
#[ignore = "needs the compiler bundle"]
fn a_change_in_the_library_builds_it_again() {
    let root = tempfile::tempdir().unwrap();
    let library = Rc::new(Library::open(root.path()).unwrap());
    let compile = stagepack_studio::builds::bundled_compiler().expect("STUDIO_BUNDLE names a bundle");
    let outcome = build_library(&library, &compile);
    assert!(outcome.problems.is_empty(), "{:?}", outcome.problems);
    assert!(library.entries().iter().all(|entry| entry.state == ComponentState::UpToDate));

    let (changed, changes) = std::sync::mpsc::channel();
    let _watch = LibraryWatch::start(library.clone(), move || {
        changed.send(()).ok();
    })
    .expect("the library is watched");
    let kicker = root.path().join("components/kicker.rs");
    let source = std::fs::read_to_string(&kicker).unwrap().replacen("///", "/// A new first line.\n///", 1);
    std::fs::write(&kicker, &source).unwrap();
    let hash = slides_components::source_hash(source.as_bytes());

    let deadline = Instant::now() + Duration::from_secs(10);
    changes.recv_timeout(Duration::from_secs(10)).expect("the change is seen");
    loop {
        std::thread::sleep(workspace_view::RELOAD_DELAY);
        while changes.try_recv().is_ok() {}
        build_library(&library, &compile);
        let entry = library.entry("Kicker").unwrap();
        if entry.state == ComponentState::UpToDate && entry.source_hash == hash {
            assert_eq!(entry.comment.as_deref(), Some("A new first line."));
            break;
        }
        assert!(Instant::now() < deadline, "{entry:?}");
    }
}

/// A window on a talk, made for a test: not watching anything, and with the app folder `app`.
fn window(cx: &mut TestAppContext, app: &Path) -> typing::Typing {
    let typing = typing::open(cx, "# One\n");
    let app = app.to_path_buf();
    cx.update(|cx| {
        typing.view.update(cx, |view, cx| {
            view.set_no_watching_for_test();
            view.set_app_folder_for_test(app, cx);
        })
    });
    typing
}

fn entries_shown(typing: &typing::Typing, cx: &TestAppContext) -> Vec<(String, ComponentState)> {
    cx.read(|cx| typing.view.read(cx).library_entries(cx).iter().map(|entry| (entry.tag.clone(), entry.state)).collect())
}

#[gpui_kit::test]
fn with_no_compiler_the_starters_wait(cx: &mut TestAppContext) {
    let app = tempfile::tempdir().unwrap();
    let typing = window(cx, app.path());
    cx.update(|cx| {
        typing.view.update(cx, |view, cx| {
            view.set_no_compiler_for_test();
            view.open_library(cx);
        })
    });
    typing.settle(cx);
    let root = cx.read(|cx| typing.view.read(cx).library(cx).expect("a library").root().to_path_buf());
    assert_eq!(root, app.path().join(LIBRARY_FOLDER));
    let shown = entries_shown(&typing, cx);
    assert_eq!(shown.len(), 9, "{shown:?}");
    assert!(shown.iter().all(|(_, state)| *state == ComponentState::NeedsBuilding), "{shown:?}");
    cx.read(|cx| {
        let view = typing.view.read(cx);
        assert!(view.library_build_problems(cx).is_empty());
        assert_eq!(view.library_problem(cx), None);
    });
}

#[gpui_kit::test]
fn every_window_shares_the_library_and_sees_it_built(cx: &mut TestAppContext) {
    let app = tempfile::tempdir().unwrap();
    let first = window(cx, app.path());
    let (compile, calls) = fake_compiler();
    cx.update(|cx| {
        first.view.update(cx, |view, cx| {
            view.set_compile_for_test(compile.clone());
            view.open_library(cx);
        })
    });
    first.settle(cx);
    assert_eq!(calls.load(Ordering::SeqCst), 9);
    assert!(entries_shown(&first, cx).iter().all(|(_, state)| *state == ComponentState::UpToDate));

    // A second window opens none of its own.
    let second = window(cx, &app.path().join("elsewhere"));
    cx.update(|cx| second.view.update(cx, |view, cx| view.open_library(cx)));
    second.settle(cx);
    cx.read(|cx| {
        let one = first.view.read(cx).library(cx).unwrap();
        let other = second.view.read(cx).library(cx).unwrap();
        assert!(Rc::ptr_eq(&one, &other));
    });
    assert!(!app.path().join("elsewhere").exists());

    // A change in it, once quiet, is built, and both windows see it.
    let kicker = app.path().join(LIBRARY_FOLDER).join("components/kicker.rs");
    let source = std::fs::read_to_string(&kicker).unwrap().replacen("///", "/// Changed.\n///", 1);
    std::fs::write(&kicker, &source).unwrap();
    cx.update(workspace_view::library_changed_soon);
    cx.executor().advance_clock(workspace_view::RELOAD_DELAY);
    first.settle(cx);
    assert_eq!(calls.load(Ordering::SeqCst), 10);
    for typing in [&first, &second] {
        let entry = cx.read(|cx| typing.view.read(cx).library_entries(cx).iter().find(|entry| entry.tag == "Kicker").cloned().unwrap());
        assert_eq!(entry.state, ComponentState::UpToDate);
        assert_eq!(entry.source_hash, slides_components::source_hash(source.as_bytes()));
        assert_eq!(entry.comment.as_deref(), Some("Changed."));
    }
}

#[gpui_kit::test]
fn a_library_that_cant_be_read_is_not_opened_and_says_why(cx: &mut TestAppContext) {
    let app = tempfile::tempdir().unwrap();
    let path = app.path().join(LIBRARY_FOLDER).join("library.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{").unwrap();
    let typing = window(cx, app.path());
    let (compile, calls) = fake_compiler();
    cx.update(|cx| {
        typing.view.update(cx, |view, cx| {
            view.set_compile_for_test(compile);
            view.open_library(cx);
        })
    });
    typing.settle(cx);
    cx.read(|cx| {
        let view = typing.view.read(cx);
        assert!(view.library(cx).is_none());
        assert!(view.library_entries(cx).is_empty());
        assert_eq!(view.library_problem(cx), Some(LibraryProblem::Unreadable(path.clone()).to_string()));
    });
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
}

#[gpui_kit::test]
fn a_library_given_for_a_test_is_built_with_the_windows_compiler(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let typing = typing::open(cx, "# One\n");
    let (compile, calls) = fake_compiler();
    cx.update(|cx| {
        typing.view.update(cx, |view: &mut WorkspaceView, cx| {
            view.set_no_watching_for_test();
            view.set_compile_for_test(compile);
            view.set_library_for_test(Library::open(root.path()).unwrap(), cx);
        })
    });
    typing.settle(cx);
    assert_eq!(calls.load(Ordering::SeqCst), 9);
    assert!(entries_shown(&typing, cx).iter().all(|(_, state)| *state == ComponentState::UpToDate));
}

// A talk's copy, and an update to it

#[test]
fn the_update_offer_follows_the_rule() {
    use slides_components::{BuildEntry, Origin, source_hash};
    use stagepack_studio::library::update::{UpdateOffer, offer};
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let (compile, _) = fake_compiler();
    build_library(&library, &compile);
    let copied = library.source("Kicker").unwrap();
    let copied_hash = source_hash(&copied);
    let entry = |library_id: Option<&str>| BuildEntry {
        tag: "Kicker".into(),
        file: "kicker".into(),
        source_hash: copied_hash.clone(),
        origin: library_id.map(|id| Origin { library: id.into(), name: "Kicker".into(), source_hash: copied_hash.clone() }),
    };
    // Copied from nowhere, or from another library, or as the library has it now: nothing.
    assert_eq!(offer(&library, &entry(None), &copied), None);
    assert_eq!(offer(&library, &entry(Some("0123456789abcdef0123456789abcdef")), &copied), None);
    assert_eq!(offer(&library, &entry(Some(library.id())), &copied), None);

    // The library's changes, and is built again.
    let newer = String::from_utf8(copied.clone()).unwrap().replace(".size(24.0)", ".size(30.0)");
    std::fs::write(root.path().join("components/kicker.rs"), &newer).unwrap();
    build_library(&library, &compile);
    let ours = entry(Some(library.id()));
    assert_eq!(offer(&library, &ours, &copied), Some(UpdateOffer { tag: "Kicker".into(), changed: false, ready: true }));
    // The talk's copy was changed too.
    let edited = [&copied[..], b"// edited\n"].concat();
    assert_eq!(offer(&library, &ours, &edited), Some(UpdateOffer { tag: "Kicker".into(), changed: true, ready: true }));
    // The library's isn't built from its source as it is.
    std::fs::write(root.path().join("components/kicker.rs"), newer.replace(".size(30.0)", ".size(32.0)")).unwrap();
    assert_eq!(offer(&library, &ours, &copied), Some(UpdateOffer { tag: "Kicker".into(), changed: false, ready: false }));
    // Nor is anything offered for one the library no longer has.
    library.remove("Kicker").unwrap();
    assert_eq!(offer(&library, &ours, &copied), None);
}

#[test]
fn line_changes_marks_what_went_and_came() {
    use stagepack_studio::library::diff::{LineChange, line_changes};
    let same = |line: &str| LineChange::Same(line.into());
    assert_eq!(
        line_changes("a\nb\nc", "a\nx\nc"),
        Some(vec![same("a"), LineChange::Gone("b".into()), LineChange::Added("x".into()), same("c")])
    );
    assert_eq!(line_changes("a\nb", "a\nb"), Some(vec![same("a"), same("b")]));
    assert_eq!(line_changes("", "a"), Some(vec![LineChange::Added("a".into())]));
    assert_eq!(
        line_changes("a\nb\nc\nd", "b\nd\ne"),
        Some(vec![LineChange::Gone("a".into()), same("b"), LineChange::Gone("c".into()), same("d"), LineChange::Added("e".into())])
    );
    let long: String = (0..4001).map(|at| format!("line {at}\n")).collect();
    let most: String = (0..4000).map(|at| format!("line {at}\n")).collect();
    assert_eq!(line_changes(&long, "a"), None);
    assert_eq!(line_changes("a", &long), None);
    assert!(line_changes(&most, &most.replace("line 2000\n", "changed\n")).is_some());
}

#[test]
fn building_the_library_scans_it_once_or_twice() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert!(library.add(badge, false, false).unwrap());
    let (compile, calls) = fake_compiler();
    let before = library.scans_for_test();
    let outcome = build_library(&library, &compile);
    assert_eq!(outcome.built.len(), 10, "{:?}", outcome.problems);
    assert_eq!(calls.load(Ordering::SeqCst), 10);
    assert!(library.scans_for_test() - before <= 2, "{} scans to build 10", library.scans_for_test() - before);
}

#[cfg(unix)]
#[test]
fn opening_a_file_does_not_wait_for_its_program() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kicker.rs");
    std::fs::write(&file, "x").unwrap();
    let open = stagepack_studio::library::opener::opener_from(|_| {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "sleep 30"]);
        command
    });
    let started = Instant::now();
    assert!(open(&file).is_ok());
    assert!(started.elapsed() < Duration::from_secs(5), "waited {:?}", started.elapsed());
}

#[cfg(unix)]
#[test]
fn a_program_that_fails_at_once_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kicker.rs");
    std::fs::write(&file, "x").unwrap();
    let open = stagepack_studio::library::opener::opener_from(|_| {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "exit 3"]);
        command
    });
    assert!(open(&file).is_err());
}
