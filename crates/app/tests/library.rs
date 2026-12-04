//! Your library of components: its folder, its id, the starter set, and what's added to it.

use std::path::Path;

use slides_engine::ComponentState;
use stagepack_studio::library::{component_comment, Library, LibraryFile, LibraryProblem};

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
    assert_eq!(tags(&library), ["Card", "Chip", "Kicker", "Steps"]);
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
    assert_eq!(added, ["Card", "Chip", "Kicker", "Steps"]);
}

#[test]
fn the_id_stays_and_a_removed_starter_stays_removed() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let id = library.id().to_string();
    library.remove("Chip").unwrap();
    let again = Library::open(root.path()).unwrap();
    assert_eq!(again.id(), id);
    assert_eq!(tags(&again), ["Card", "Kicker", "Steps"]);
    assert!(!root.path().join("components/chip.rs").exists());
}

#[test]
fn a_starter_never_overwrites_a_file() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("components")).unwrap();
    std::fs::write(root.path().join("components/chip.rs"), BADGE).unwrap();
    let library = Library::open(root.path()).unwrap();
    assert_eq!(std::fs::read_to_string(root.path().join("components/chip.rs")).unwrap(), BADGE);
    assert_eq!(tags(&library), ["Badge", "Card", "Kicker", "Steps"]);
    assert!(library.entry("Chip").is_none());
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

    library.mark_built_by_you("Chip").unwrap();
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
    for starter in ["kicker", "chip", "card", "steps"] {
        let path = format!("{}/../../fixtures/components/components/{starter}.rs", env!("CARGO_MANIFEST_DIR"));
        assert!(component_comment(&std::fs::read_to_string(path).unwrap()).is_some(), "{starter}");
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
