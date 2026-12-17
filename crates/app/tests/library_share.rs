//! Sharing components as one `.spcomponents` file: what's written, what's read back, what a
//! damaged or hostile file is refused with, and what an import adds. Every library is in a
//! scratch folder.

#[path = "support/compiler.rs"]
mod compiler;

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::Path;

use slides_components::{BuildEntry, BuildIndex, MAX_MODULE_BYTES, source_hash};
use slides_engine::{ComponentState, MAX_SOURCE_BYTES};
use stagepack_studio::library::share::{ShareError, import, read_share, write_share};
use stagepack_studio::library::{Library, LibraryFile, build_library, component_comment};
use zip::write::SimpleFileOptions;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const BADGE: &str = "use toolkit::prelude::*;\n\n/// A badge.\n#[component]\nfn Badge(children: Children) -> Element {\n    Element::from(children)\n}\n";
const OTHER_CHIP: &str = "use toolkit::prelude::*;\n\n/// Someone else's chip.\n#[component]\nfn Chip(children: Children) -> Element {\n    Element::from(children)\n}\n";

fn tags(library: &Library) -> Vec<String> {
    library.entries().into_iter().map(|entry| entry.tag).collect()
}

/// A library with the starter set, built.
fn built_library(root: &Path) -> Library {
    let library = Library::open(root).unwrap();
    build_library(&library, &compiler::fake_compiler().0);
    library
}

/// A library with nothing in it.
fn empty_library(root: &Path) -> Library {
    let library = Library::open(root).unwrap();
    for tag in tags(&library) {
        library.remove(&tag).unwrap();
    }
    assert!(library.entries().is_empty());
    library
}

#[test]
fn a_share_round_trips() {
    let root = tempfile::tempdir().unwrap();
    let library = built_library(root.path());
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("components.spcomponents");
    write_share(&library, &["Chip".to_string(), "Card".to_string()], &out, VERSION).unwrap();

    let share = read_share(&out).unwrap();
    assert_eq!(share.app_version, VERSION);
    let shared: Vec<&str> = share.components.iter().map(|shared| shared.file.tag.as_str()).collect();
    assert_eq!(shared, ["Chip", "Card"]);
    for shared in &share.components {
        let tag = shared.file.tag.as_str();
        let entry = library.entry(tag).unwrap();
        assert_eq!(shared.file.file, entry.file, "{tag}");
        assert_eq!(shared.file.source, library.source(tag).unwrap(), "{tag}");
        assert_eq!(shared.file.build, Some(library.build(tag).expect("built")), "{tag}");
        assert!(shared.comment.is_some(), "{tag}");
        assert_eq!(shared.comment, entry.comment, "{tag}");
        assert!(shared.built, "{tag}");
    }
}

#[test]
fn an_unbuilt_component_travels_as_source() {
    let root = tempfile::tempdir().unwrap();
    // Never built.
    let library = Library::open(root.path()).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("chip.spcomponents");
    write_share(&library, &["Chip".to_string()], &out, VERSION).unwrap();

    let share = read_share(&out).unwrap();
    assert_eq!(share.components.len(), 1);
    let chip = &share.components[0];
    assert_eq!(chip.file.tag, "Chip");
    assert_eq!(chip.file.source, library.source("Chip").unwrap());
    assert_eq!(chip.file.build, None);
    assert!(!chip.built);

    let other = tempfile::tempdir().unwrap();
    let theirs = empty_library(other.path());
    assert_eq!(import(&theirs, &share, &BTreeSet::new()).unwrap(), ["Chip"]);
    let entry = theirs.entry("Chip").unwrap();
    assert_eq!(entry.state, ComponentState::NeedsBuilding);
    assert!(entry.imported);
}

/// Writes a zip of `entries`, by name and bytes, to `path`.
fn write_zip(path: &Path, entries: &[(String, Vec<u8>)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in entries {
        zip.start_file(name.as_str(), SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

/// One component of a hand-made share file: its tag, file name, source, and build if any.
struct Part {
    tag: String,
    file: String,
    source: Vec<u8>,
    build: Option<Vec<u8>>,
}

fn part(tag: &str, file: &str, source: &str, build: Option<Vec<u8>>) -> Part {
    Part { tag: tag.to_string(), file: file.to_string(), source: source.as_bytes().to_vec(), build }
}

/// The manifest of a share file of `parts`, at `format`.
fn manifest(format: u32, parts: &[Part]) -> Vec<u8> {
    let components: Vec<serde_json::Value> = parts
        .iter()
        .map(|part| {
            serde_json::json!({
                "tag": part.tag,
                "file": part.file,
                "source_hash": source_hash(&part.source),
                "comment": component_comment(&String::from_utf8_lossy(&part.source)),
                "built": part.build.is_some(),
            })
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({ "format": format, "app_version": VERSION, "components": components })).unwrap()
}

/// The entries of a share file of `parts` as the app writes one, at `format`.
fn share_entries(format: u32, parts: &[Part]) -> Vec<(String, Vec<u8>)> {
    let mut entries = vec![("manifest.json".to_string(), manifest(format, parts))];
    let mut index = BuildIndex { format: 1, components: Vec::new() };
    for part in parts {
        entries.push((format!("components/{}.rs", part.file), part.source.clone()));
        if let Some(build) = &part.build {
            entries.push((format!("build/{}.wasm", part.file), build.clone()));
            index.components.push(BuildEntry { tag: part.tag.clone(), file: part.file.clone(), source_hash: source_hash(&part.source), origin: None });
        }
    }
    entries.push(("build/index.json".to_string(), serde_json::to_vec(&index).unwrap()));
    entries
}

fn chip_source() -> String {
    include_str!("../../../fixtures/components/components/chip.rs").to_string()
}

#[test]
fn a_hostile_share_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let before = library.entries();
    let scratch = tempfile::tempdir().unwrap();
    let chip = || part("Chip", "chip", &chip_source(), Some(compiler::module("Chip")));
    // Each file is read, and what it holds would be imported only if it's read.
    let refused = |name: &str, entries: Vec<(String, Vec<u8>)>| -> ShareError {
        let path = scratch.path().join(format!("{name}.spcomponents"));
        write_zip(&path, &entries);
        let read = read_share(&path).map(|share| import(&library, &share, &BTreeSet::from(["Chip".to_string()])).unwrap());
        assert_eq!(library.entries(), before, "{name}");
        read.expect_err(name)
    };

    // As written, it's a share file: the cases below each change one thing.
    let path = scratch.path().join("sound.spcomponents");
    write_zip(&path, &share_entries(1, &[chip()]));
    assert_eq!(read_share(&path).unwrap().components.len(), 1);

    let mut climbs = share_entries(1, &[chip()]);
    climbs.push(("../x.rs".to_string(), chip_source().into_bytes()));
    assert_eq!(refused("climbs", climbs), ShareError::Damaged);

    let mut absolute = share_entries(1, &[chip()]);
    absolute.push(("/abs.rs".to_string(), chip_source().into_bytes()));
    assert_eq!(refused("absolute", absolute), ShareError::Damaged);

    let mut long = chip_source();
    long.push_str("// ");
    long.push_str(&"x".repeat(MAX_SOURCE_BYTES as usize + 1 - long.len() - 1));
    long.push('\n');
    assert_eq!(long.len() as u64, MAX_SOURCE_BYTES + 1);
    assert_eq!(refused("long source", share_entries(1, &[part("Chip", "chip", &long, None)])), ShareError::TooLarge);

    let large_build = vec![0u8; MAX_MODULE_BYTES + 1];
    assert_eq!(refused("large build", share_entries(1, &[part("Chip", "chip", &chip_source(), Some(large_build))])), ShareError::TooLarge);

    let many: Vec<Part> = (0..65)
        .map(|n| {
            let tag = format!("Piece{n}");
            let source = format!("use toolkit::prelude::*;\n\n#[component]\nfn {tag}() -> Element {{\n    text(\"{n}\")\n}}\n");
            part(&tag, &format!("piece{n}"), &source, None)
        })
        .collect();
    assert_eq!(refused("65 components", share_entries(1, &many)), ShareError::TooLarge);

    let no_source: Vec<(String, Vec<u8>)> = share_entries(1, &[chip()]).into_iter().filter(|(name, _)| name != "components/chip.rs").collect();
    assert_eq!(refused("a build with no source", no_source), ShareError::Damaged);

    let mut stray_build = share_entries(1, &[part("Chip", "chip", &chip_source(), None)]);
    stray_build.push(("build/badge.wasm".to_string(), compiler::module("Badge")));
    assert_eq!(refused("a build of no component", stray_build), ShareError::Damaged);

    assert_eq!(refused("not its tag", share_entries(1, &[part("Chip", "chip", BADGE, None)])), ShareError::Damaged);

    let text = scratch.path().join("text.spcomponents");
    std::fs::write(&text, "Just some words, not a zip.\n").unwrap();
    assert_eq!(read_share(&text).unwrap_err(), ShareError::NotAShare);

    let talk: Vec<(String, Vec<u8>)> = vec![("slides.md".to_string(), b"# One\n".to_vec()), ("talk.json".to_string(), br#"{"format":1,"entry":"slides.md"}"#.to_vec())];
    assert_eq!(refused("a packed talk", talk), ShareError::NotAShare);

    assert_eq!(refused("format 2", share_entries(2, &[chip()])), ShareError::TooNew);

    let mut notes = share_entries(1, &[chip()]);
    notes.push(("notes.txt".to_string(), b"made-up notes\n".to_vec()));
    assert_eq!(refused("notes.txt", notes), ShareError::Damaged);

    let unsafe_name = share_entries(1, &[part("Chip", "../chip", &chip_source(), None)]);
    assert_eq!(refused("an unsafe file name", unsafe_name), ShareError::Damaged);

    let same_file = share_entries(1, &[part("Chip", "chip", &chip_source(), None), part("Badge", "Chip", BADGE, None)]);
    assert_eq!(refused("names that differ only in case", same_file), ShareError::Damaged);

    let huge = scratch.path().join("huge.spcomponents");
    std::fs::File::create(&huge).unwrap().set_len(64 * 1024 * 1024 + 1).unwrap();
    assert_eq!(read_share(&huge).unwrap_err(), ShareError::TooLarge);

    assert_eq!(library.entries(), before);
}

#[test]
fn the_refusals_say_so_in_one_sentence() {
    assert_eq!(ShareError::NotAShare.to_string(), "This file isn't a file of components.");
    assert_eq!(ShareError::Damaged.to_string(), "This file of components is damaged.");
    assert_eq!(ShareError::TooLarge.to_string(), "This file of components is too large.");
    assert_eq!(ShareError::TooNew.to_string(), "This file of components was made by a newer version of the app.");
}

#[test]
fn a_build_that_doesnt_match_its_source_is_left_out() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("badge.spcomponents");
    let mut entries = share_entries(1, &[part("Badge", "badge", BADGE, Some(compiler::module("Badge")))]);
    // The index says the build was made from another source.
    let index = BuildIndex { format: 1, components: vec![BuildEntry { tag: "Badge".into(), file: "badge".into(), source_hash: source_hash(b"another source"), origin: None }] };
    entries.retain(|(name, _)| name != "build/index.json");
    entries.push(("build/index.json".to_string(), serde_json::to_vec(&index).unwrap()));
    write_zip(&path, &entries);

    let share = read_share(&path).unwrap();
    assert_eq!(share.components.len(), 1);
    assert_eq!(share.components[0].file.build, None);
    assert!(!share.components[0].built);

    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    assert_eq!(import(&library, &share, &BTreeSet::new()).unwrap(), ["Badge"]);
    let badge = library.entry("Badge").unwrap();
    assert_eq!(badge.state, ComponentState::NeedsBuilding);
    assert!(badge.imported);
    assert!(library.build("Badge").is_none());
}

#[test]
fn importing_keeps_yours_unless_you_say_replace() {
    let theirs_root = tempfile::tempdir().unwrap();
    let theirs = Library::open(theirs_root.path()).unwrap();
    let chip = LibraryFile { tag: "Chip".into(), file: "chip".into(), source: OTHER_CHIP.as_bytes().to_vec(), build: None };
    assert!(theirs.add(chip, true, false).unwrap());
    let badge = LibraryFile { tag: "Badge".into(), file: "badge".into(), source: BADGE.as_bytes().to_vec(), build: None };
    assert!(theirs.add(badge, false, false).unwrap());
    build_library(&theirs, &compiler::fake_compiler().0);
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("theirs.spcomponents");
    write_share(&theirs, &["Chip".to_string(), "Badge".to_string()], &out, VERSION).unwrap();
    let share = read_share(&out).unwrap();

    let root = tempfile::tempdir().unwrap();
    let library = Library::open(root.path()).unwrap();
    let mine = library.source("Chip").unwrap();
    assert_ne!(mine, OTHER_CHIP.as_bytes());

    // Kept: only Badge is added, and it's someone else's.
    assert_eq!(import(&library, &share, &BTreeSet::new()).unwrap(), ["Badge"]);
    assert_eq!(library.source("Chip").unwrap(), mine);
    assert!(!library.is_imported("Chip"));
    assert_eq!(library.source("Badge").unwrap(), BADGE.as_bytes());
    assert!(library.is_imported("Badge"));
    assert_eq!(library.build("Badge"), Some(compiler::module("Badge")), "its build came with it");

    // Replaced: Chip is theirs now, and someone else's.
    assert_eq!(import(&library, &share, &BTreeSet::from(["Chip".to_string()])).unwrap(), ["Chip"]);
    assert_eq!(library.source("Chip").unwrap(), OTHER_CHIP.as_bytes());
    assert!(library.is_imported("Chip"));
    assert_eq!(tags(&library), ["Badge", "BigNumber", "Card", "Chip", "Compare", "Kicker", "Progress", "Quote", "Steps", "Timeline"]);
}

#[test]
fn a_long_app_version_is_cut_short() {
    let root = tempfile::tempdir().unwrap();
    let library = built_library(root.path());
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("long.spcomponents");
    write_share(&library, &["Chip".to_string()], &out, &"9".repeat(1 << 19)).unwrap();
    let share = read_share(&out).unwrap();
    assert_eq!(share.app_version, format!("{}…", "9".repeat(31)));
    // A version of ordinary length is kept as it is.
    write_share(&library, &["Chip".to_string()], &out, VERSION).unwrap();
    assert_eq!(read_share(&out).unwrap().app_version, VERSION);
}
