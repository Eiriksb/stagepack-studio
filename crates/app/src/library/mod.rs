//! Your library of components: a folder in the app's data folder, laid out as a talk's
//! components are, with `library.json` beside them saying which library it is, which of its
//! components came from someone else, and which starters it was given.

pub mod comment;

use std::fmt;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use slides_components::{BuildEntry, INDEX_FILE, MAX_MODULE_BYTES, component_tag, safe_stem, source_hash};
use slides_engine::{COMPONENTS_FOLDER, ComponentState, FolderFiles, MAX_SOURCE_BYTES, TalkComponents, TalkFiles, write_atomically};

pub use comment::component_comment;

use crate::builds::{read_index, write_build};

/// What says which library a folder is.
const LIBRARY_FILE: &str = "library.json";
const LIBRARY_FORMAT: u32 = 1;
/// The most bytes `library.json` can have: far more than its lists of tags need.
const MAX_LIBRARY_FILE_BYTES: u64 = 1024 * 1024;

/// The components every library starts with, by tag, file name without `.rs`, and source.
const STARTERS: [(&str, &str, &str); 4] = [
    ("Kicker", "kicker", include_str!("../../../../fixtures/components/components/kicker.rs")),
    ("Chip", "chip", include_str!("../../../../fixtures/components/components/chip.rs")),
    ("Card", "card", include_str!("../../../../fixtures/components/components/card.rs")),
    ("Steps", "steps", include_str!("../../../../fixtures/components/components/steps.rs")),
];

/// What `library.json` holds.
#[derive(Debug, Serialize, Deserialize)]
struct LibraryRecord {
    format: u32,
    id: String,
    #[serde(default)]
    imported: Vec<String>,
    #[serde(default)]
    starters_added: Vec<String>,
}

/// Why the library can't be opened.
#[derive(Debug)]
pub enum LibraryProblem {
    /// Its `library.json` is there and can't be read, so it's left as it is.
    Unreadable(PathBuf),
    Io(io::Error),
}

impl fmt::Display for LibraryProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibraryProblem::Unreadable(path) => write!(f, "Your library can't be read: {}.", path.display()),
            LibraryProblem::Io(error) => write!(f, "Your library can't be opened: {error}."),
        }
    }
}

impl From<io::Error> for LibraryProblem {
    fn from(error: io::Error) -> LibraryProblem {
        LibraryProblem::Io(error)
    }
}

/// One component in the library. `file` is its source's file name without `.rs`.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryEntry {
    pub tag: String,
    pub file: String,
    pub comment: Option<String>,
    pub state: ComponentState,
    /// Whether it came from someone else and hasn't been built on this computer since.
    pub imported: bool,
    pub source_hash: String,
}

/// A component to add to the library: its source, and its build if it has one made from it.
#[derive(Clone, Debug)]
pub struct LibraryFile {
    pub tag: String,
    pub file: String,
    pub source: Vec<u8>,
    pub build: Option<Vec<u8>>,
}

pub struct Library {
    root: PathBuf,
    id: String,
}

impl Library {
    /// The library in `root`, made there if it isn't yet, with each starter it was never given
    /// and doesn't have written in. A starter is never written over a file.
    pub fn open(root: &Path) -> Result<Library, LibraryProblem> {
        std::fs::create_dir_all(root.join(COMPONENTS_FOLDER))?;
        let record_path = root.join(LIBRARY_FILE);
        let (mut record, mut changed) = match std::fs::symlink_metadata(&record_path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let id = uuid::Uuid::new_v4().simple().to_string();
                (LibraryRecord { format: LIBRARY_FORMAT, id, imported: Vec::new(), starters_added: Vec::new() }, true)
            }
            _ => (read_record(&record_path).ok_or_else(|| LibraryProblem::Unreadable(record_path.clone()))?, false),
        };
        let library = Library { root: root.to_path_buf(), id: record.id.clone() };
        let had = library.entries();
        for (tag, file, source) in STARTERS {
            if record.starters_added.iter().any(|added| added == tag) || had.iter().any(|entry| entry.tag == tag) {
                continue;
            }
            let path = library.source_path(file);
            if std::fs::symlink_metadata(&path).is_ok() {
                continue;
            }
            write_atomically(&path, |out| out.write_all(source.as_bytes()))?;
            record.starters_added.push(tag.to_string());
            changed = true;
        }
        if changed {
            write_record(&record_path, &record)?;
        }
        Ok(library)
    }

    /// The library's id, which a talk's copy of one of its components records.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The library's components, by tag, as a talk's would be found in the same folder.
    pub fn entries(&self) -> Vec<LibraryEntry> {
        let files: Rc<dyn TalkFiles> = Rc::new(FolderFiles::new(self.root.clone()));
        let imported = self.record().map(|record| record.imported).unwrap_or_default();
        let prefix = format!("{COMPONENTS_FOLDER}/");
        let mut entries: Vec<LibraryEntry> = TalkComponents::scan(files.clone())
            .infos()
            .iter()
            .filter_map(|info| {
                // Only components with a source: a build alone isn't one to copy.
                let stem = info.file.strip_prefix(&prefix)?.strip_suffix(".rs")?;
                let source = files.read(&info.file).filter(|bytes| bytes.len() as u64 <= MAX_SOURCE_BYTES)?;
                let text = std::str::from_utf8(&source).ok()?;
                Some(LibraryEntry {
                    tag: info.tag.clone(),
                    file: stem.to_string(),
                    comment: component_comment(text),
                    state: info.state,
                    imported: imported.contains(&info.tag),
                    source_hash: source_hash(&source),
                })
            })
            .collect();
        entries.sort_by(|a, b| a.tag.cmp(&b.tag));
        entries
    }

    pub fn entry(&self, tag: &str) -> Option<LibraryEntry> {
        self.entries().into_iter().find(|entry| entry.tag == tag)
    }

    /// The source of `tag`, if the library has it.
    pub fn source(&self, tag: &str) -> Option<Vec<u8>> {
        let entry = self.entry(tag)?;
        FolderFiles::new(self.root.clone()).read(&format!("{COMPONENTS_FOLDER}/{}.rs", entry.file))
    }

    /// The build of `tag`, only if it was made from its source as it is now.
    pub fn build(&self, tag: &str) -> Option<Vec<u8>> {
        let entry = self.entry(tag).filter(|entry| entry.state == ComponentState::UpToDate)?;
        let index = read_index(&self.root.join(INDEX_FILE))?;
        let built = index.components.iter().find(|built| built.tag == tag && built.source_hash == entry.source_hash)?;
        let files = FolderFiles::new(self.root.clone());
        let path = format!("build/{}.wasm", built.file);
        if files.len(&path)? > MAX_MODULE_BYTES as u64 {
            return None;
        }
        files.read(&path).filter(|bytes| bytes.len() <= MAX_MODULE_BYTES)
    }

    /// Adds `file` to the library, with its build if it has one, marked as from someone else if
    /// `imported`. Gives false, changing nothing, if the library has its tag and `replace` is
    /// false. Its source must be the component it's named as, in a file of a name a component
    /// can have, and never written over another component's file.
    pub fn add(&self, file: LibraryFile, replace: bool, imported: bool) -> io::Result<bool> {
        if !safe_stem(&file.file) {
            return Err(invalid(format!("{:?} isn't a name a component's file can have", file.file)));
        }
        let text = std::str::from_utf8(&file.source).map_err(|_| invalid("its source isn't UTF-8 text".into()))?;
        if component_tag(text).as_deref() != Some(file.tag.as_str()) {
            return Err(invalid(format!("its source isn't the component {}", file.tag)));
        }
        let entries = self.entries();
        let had = entries.iter().find(|entry| entry.tag == file.tag);
        if had.is_some() && !replace {
            return Ok(false);
        }
        let path = self.source_path(&file.file);
        let ours = had.is_some_and(|entry| entry.file == file.file);
        if !ours && std::fs::symlink_metadata(&path).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("components/{}.rs is another component's file", file.file)));
        }
        let mut record = self.record()?;
        let marked = record.imported.contains(&file.tag);
        // Someone else's code is marked before any of it is written, so that however far the
        // writing gets, it's never built without asking. What you made is unmarked only after.
        if imported && !marked {
            record.imported.push(file.tag.clone());
            write_record(&self.root.join(LIBRARY_FILE), &record)?;
        }
        if let Some(old) = had.filter(|_| !ours) {
            self.remove_files(&old.file)?;
        }
        write_atomically(&path, |out| out.write_all(&file.source))?;
        if let Some(build) = &file.build {
            let entry = BuildEntry { tag: file.tag.clone(), file: file.file.clone(), source_hash: source_hash(&file.source), origin: None };
            write_build(&self.root, &entry, build)?;
        }
        if !imported && marked {
            record.imported.retain(|tag| *tag != file.tag);
            write_record(&self.root.join(LIBRARY_FILE), &record)?;
        }
        Ok(true)
    }

    /// Takes `tag` out of the library, its source and its build. A starter taken out isn't
    /// given again.
    pub fn remove(&self, tag: &str) -> io::Result<()> {
        if let Some(entry) = self.entry(tag) {
            self.remove_files(&entry.file)?;
        }
        let mut record = self.record()?;
        if record.imported.iter().any(|imported| imported == tag) {
            record.imported.retain(|imported| imported != tag);
            write_record(&self.root.join(LIBRARY_FILE), &record)?;
        }
        Ok(())
    }

    /// Whether `tag` came from someone else and hasn't been built on this computer since.
    pub fn is_imported(&self, tag: &str) -> bool {
        self.record().is_ok_and(|record| record.imported.iter().any(|imported| imported == tag))
    }

    /// Notes that `tag` was built on this computer, so it no longer counts as from someone else.
    pub fn mark_built_by_you(&self, tag: &str) -> io::Result<()> {
        let mut record = self.record()?;
        if record.imported.iter().any(|imported| imported == tag) {
            record.imported.retain(|imported| imported != tag);
            write_record(&self.root.join(LIBRARY_FILE), &record)?;
        }
        Ok(())
    }

    fn source_path(&self, file: &str) -> PathBuf {
        self.root.join(COMPONENTS_FOLDER).join(format!("{file}.rs"))
    }

    /// Removes the source and build of the component in `components/<file>.rs`. Its entry in the
    /// index is left, naming a build that's no longer there, which counts as none.
    fn remove_files(&self, file: &str) -> io::Result<()> {
        for path in [self.source_path(file), self.root.join("build").join(format!("{file}.wasm"))] {
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    fn record(&self) -> io::Result<LibraryRecord> {
        let path = self.root.join(LIBRARY_FILE);
        read_record(&path).ok_or_else(|| invalid(format!("{} can't be read", path.display())))
    }
}

fn invalid(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// `library.json` as it is, or `None` if it isn't a file, is too large, or isn't one this
/// version of the app can read.
fn read_record(path: &Path) -> Option<LibraryRecord> {
    let found = std::fs::symlink_metadata(path).ok()?;
    if !found.is_file() || found.len() > MAX_LIBRARY_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok().filter(|bytes| bytes.len() as u64 <= MAX_LIBRARY_FILE_BYTES)?;
    serde_json::from_slice::<LibraryRecord>(&bytes).ok().filter(|record| record.format == LIBRARY_FORMAT && !record.id.is_empty())
}

fn write_record(path: &Path, record: &LibraryRecord) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
    write_atomically(path, |out| out.write_all(&json))
}
