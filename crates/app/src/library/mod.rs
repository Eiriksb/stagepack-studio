//! Your library of components: a folder in the app's data folder, laid out as a talk's
//! components are, with `library.json` beside them saying which library it is, which of its
//! components came from someone else, and which starters it was given.

pub mod comment;
pub mod diff;
pub mod import;
pub mod opener;
pub mod share;
pub mod update;
pub mod window;

use std::fmt;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use slides_components::{BuildEntry, Diagnostic, INDEX_FILE, MAX_MODULE_BYTES, Origin, component_tag, safe_stem, source_hash};
use slides_engine::{COMPONENTS_FOLDER, ComponentState, FolderFiles, MAX_SOURCE_BYTES, TalkComponents, TalkFiles, write_atomically};

pub use comment::{Example, component_comment, component_example};

use crate::builds::{BuildOutcome, Compile, build_where, read_index, write_build};
use crate::watcher::{self, TalkWatcher};

/// The library's folder within the app's data folder.
pub const LIBRARY_FOLDER: &str = "library";

/// What says which library a folder is.
const LIBRARY_FILE: &str = "library.json";
const LIBRARY_FORMAT: u32 = 1;
/// The most bytes `library.json` can have: far more than its lists of tags need.
const MAX_LIBRARY_FILE_BYTES: u64 = 1024 * 1024;

/// Every change to a `library.json` reads it, changes it and writes it back while holding
/// this, as does each `add` throughout, so no change is lost to another made at the same time,
/// and a mark is never cleared between an import's marking and the writing of its source.
static RECORD_CHANGES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn record_lock() -> std::sync::MutexGuard<'static, ()> {
    RECORD_CHANGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The components every library starts with, by tag, file name without `.rs`, and source.
const STARTERS: [(&str, &str, &str); 9] = [
    ("Kicker", "kicker", include_str!("../../../../fixtures/components/components/kicker.rs")),
    ("Chip", "chip", include_str!("../../../../fixtures/components/components/chip.rs")),
    ("Card", "card", include_str!("../../../../fixtures/components/components/card.rs")),
    ("Steps", "steps", include_str!("../../../../fixtures/components/components/steps.rs")),
    ("BigNumber", "bignumber", include_str!("../../../../fixtures/components/components/bignumber.rs")),
    ("Quote", "quote", include_str!("../../../../fixtures/components/components/quote.rs")),
    ("Timeline", "timeline", include_str!("../../../../fixtures/components/components/timeline.rs")),
    ("Compare", "compare", include_str!("../../../../fixtures/components/components/compare.rs")),
    ("Progress", "progress", include_str!("../../../../fixtures/components/components/progress.rs")),
];

/// The hash of every earlier version of a starter, by tag. A library's file that is one of these
/// hasn't been edited since it was given, so it's replaced by the starter as it is now. When a
/// starter changes, the hash of what it was is added here.
const EARLIER_STARTERS: &[(&str, &str)] = &[
    ("Kicker", "1a413dcf6ce969432cb224c44f1f56d6bae3a6de6698ad780073cae3a2eae071"),
    ("Chip", "20487379c768e516648b16c2570564cebb4cb4062d064e6903122d68a6575701"),
    ("Chip", "cd4b58573e7603e11345dff7b312507fb7bb2ffcd2d964011e2ba9fd8eb83433"),
    ("Card", "5762e84a231dbcdfe0940f12cc8718899e5c57bff165ea4a789533f443c7f4fb"),
    ("Card", "86c26a0caa440f802a5512e921668dcb44d686c0180919bbf00d7d0aab83858e"),
    ("Steps", "c8cea5f0653687c620ac93ac75645b171af47dab8c9ea27c987343533d032961"),
    ("Steps", "19f1d86ca98575b1ae197016b243042ca8e993aefd1f082f25eb9f4178225175"),
    ("BigNumber", "d1e197f16f3daabd029c2c1e36a927a48ba3804a5978a89517b726f49cb04196"),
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

/// What a talk is given of one of the library's components when it's put on a slide: its
/// source and its build, made from that source, and where they came from, for the talk's index.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryCopy {
    pub tag: String,
    /// Its source's file name without `.rs`, which the talk's copy is given too.
    pub file: String,
    pub source: Arc<[u8]>,
    pub build: Arc<[u8]>,
    pub origin: Origin,
}

#[derive(Clone)]
pub struct Library {
    root: PathBuf,
    id: String,
    /// How many times the folder has been scanned, for a test to count.
    scans: Arc<std::sync::atomic::AtomicUsize>,
}

impl Library {
    /// The library in `root`, made there if it isn't yet, with each starter it was never given
    /// and doesn't have written in, and each it has in an earlier version brought up to date. A
    /// starter is never written over a file that was edited, or came from someone else.
    pub fn open(root: &Path) -> Result<Library, LibraryProblem> {
        std::fs::create_dir_all(root.join(COMPONENTS_FOLDER))?;
        let _one_at_a_time = record_lock();
        let record_path = root.join(LIBRARY_FILE);
        let (mut record, mut changed) = match std::fs::symlink_metadata(&record_path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let id = uuid::Uuid::new_v4().simple().to_string();
                (LibraryRecord { format: LIBRARY_FORMAT, id, imported: Vec::new(), starters_added: Vec::new() }, true)
            }
            _ => (read_record(&record_path).ok_or_else(|| LibraryProblem::Unreadable(record_path.clone()))?, false),
        };
        let library = Library { root: root.to_path_buf(), id: record.id.clone(), scans: Arc::default() };
        let had = library.entries();
        for (tag, file, source) in STARTERS {
            if had.iter().any(|entry| entry.tag == tag && entry.file == file && !entry.imported) && library.has_earlier_starter(tag, file) {
                write_atomically(&library.source_path(file), |out| out.write_all(source.as_bytes()))?;
                continue;
            }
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

    /// Whether the file of the starter `tag` is, word for word, an earlier version of it.
    fn has_earlier_starter(&self, tag: &str, file: &str) -> bool {
        if !std::fs::symlink_metadata(self.source_path(file)).is_ok_and(|found| found.is_file()) {
            return false;
        }
        let source = FolderFiles::new(self.root.clone()).read(&format!("{COMPONENTS_FOLDER}/{file}.rs"));
        let Some(text) = source.and_then(|bytes| String::from_utf8(bytes).ok()) else { return false };
        // Line endings aside, as a copy made on Windows can have others.
        let hash = source_hash(text.replace("\r\n", "\n").as_bytes());
        EARLIER_STARTERS.contains(&(tag, hash.as_str()))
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
        self.scans.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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

    /// The hash of the source of the component whose file is `components/<file>.rs`, read
    /// alone, with no scan of the rest: `None` for a name a component's file can't have, or a
    /// source that isn't there or is too large.
    pub fn source_hash_of(&self, file: &str) -> Option<String> {
        if !safe_stem(file) {
            return None;
        }
        let files = FolderFiles::new(self.root.clone());
        let source = files.read(&format!("{COMPONENTS_FOLDER}/{file}.rs")).filter(|bytes| bytes.len() as u64 <= MAX_SOURCE_BYTES)?;
        Some(source_hash(&source))
    }

    /// How many times the library's folder has been scanned for its components.
    #[doc(hidden)]
    pub fn scans_for_test(&self) -> usize {
        self.scans.load(std::sync::atomic::Ordering::Relaxed)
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
        self.build_of(&self.entry(tag)?)
    }

    /// A copy of `tag` for a talk, only if its build was made from its source as it is now.
    pub fn copy(&self, tag: &str) -> Option<LibraryCopy> {
        let entry = self.entry(tag)?;
        let build = self.build_of(&entry)?;
        let source = FolderFiles::new(self.root.clone()).read(&format!("{COMPONENTS_FOLDER}/{}.rs", entry.file))?;
        // Changed since it was looked at: the build isn't of this.
        if source_hash(&source) != entry.source_hash {
            return None;
        }
        Some(LibraryCopy {
            tag: entry.tag.clone(),
            file: entry.file,
            source: source.into(),
            build: build.into(),
            origin: Origin { library: self.id.clone(), name: entry.tag, source_hash: entry.source_hash },
        })
    }

    /// The build of `entry`, only if it was made from its source as it is now.
    fn build_of(&self, entry: &LibraryEntry) -> Option<Vec<u8>> {
        if entry.state != ComponentState::UpToDate {
            return None;
        }
        let tag = entry.tag.as_str();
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
        let _one_at_a_time = record_lock();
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
            let mut record = self.record()?;
            record.imported.retain(|tag| *tag != file.tag);
            write_record(&self.root.join(LIBRARY_FILE), &record)?;
        }
        Ok(true)
    }

    /// Takes `tag` out of the library, its source and its build. A starter taken out isn't
    /// given again.
    pub fn remove(&self, tag: &str) -> io::Result<()> {
        let _one_at_a_time = record_lock();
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

    /// Notes that `tag` was built on this computer from the source with the hash `built_from`,
    /// so it no longer counts as from someone else, but only if that's its source now: one
    /// written since, by an import, is left marked. Gives whether it's unmarked.
    pub fn mark_built_by_you(&self, tag: &str, built_from: &str) -> io::Result<bool> {
        let _one_at_a_time = record_lock();
        if self.entry(tag).is_none_or(|entry| entry.source_hash != built_from) {
            return Ok(!self.record()?.imported.iter().any(|imported| imported == tag));
        }
        let mut record = self.record()?;
        if record.imported.iter().any(|imported| imported == tag) {
            record.imported.retain(|imported| imported != tag);
            write_record(&self.root.join(LIBRARY_FILE), &record)?;
        }
        Ok(true)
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

/// Builds the library's components that aren't up to date, but none that came from someone
/// else: those wait to be asked for, with [`build_imported`]. If `library.json` can't be read,
/// so which came from someone else isn't known, nothing is built, and that's the problem.
pub fn build_library(library: &Library, compile: &Compile) -> BuildOutcome {
    let Ok(record) = library.record() else {
        return unreadable_record(library);
    };
    let tags: Vec<String> = library
        .entries()
        .into_iter()
        .filter(|entry| entry.state != ComponentState::UpToDate && !record.imported.contains(&entry.tag))
        .map(|entry| entry.tag)
        .collect();
    if tags.is_empty() {
        return BuildOutcome::default();
    }
    // Asked again of each as it's built, under the lock every change to the library takes:
    // one marked as someone else's since is left alone, as is one whose source is no longer
    // what was read, as it was removed and another put in its place.
    build_where(
        &library.root,
        compile,
        |info| info.state != ComponentState::UpToDate && tags.contains(&info.tag),
        |tag, file, read| {
            let _one_at_a_time = record_lock();
            library.record().is_ok_and(|record| !record.imported.iter().any(|imported| imported == tag))
                && library.source_hash_of(file).is_some_and(|hash| hash == read)
        },
    )
}

/// Builds someone else's `tag` on this computer, as asked, even if it has a build, as that build
/// may have come from someone else; and if it built, it no longer counts as someone else's,
/// unless its source was replaced while it built, as the new one wasn't what was asked about.
/// `asked_about` is the hash of the source the question was asked about: only that source is
/// built, and only while it's still someone else's. One replaced since is left as it is.
pub fn build_imported(library: &Library, compile: &Compile, tag: &str, asked_about: &str) -> BuildOutcome {
    let mut outcome = build_where(
        &library.root,
        compile,
        |info| info.tag == tag,
        |tag, file, read| {
            let _one_at_a_time = record_lock();
            read == asked_about
                && library.record().is_ok_and(|record| record.imported.iter().any(|imported| imported == tag))
                && library.source_hash_of(file).is_some_and(|hash| hash == asked_about)
        },
    );
    let built_from = outcome.built.iter().zip(&outcome.built_from).find(|(built, _)| *built == tag).map(|(_, hash)| hash.clone());
    if let Some(built_from) = built_from
        && let Err(error) = library.mark_built_by_you(tag, &built_from)
    {
        outcome.problems.push(Diagnostic::new(LIBRARY_FILE, 0, format!("It was built, but that couldn't be noted: {error}")));
    }
    outcome
}

/// What building says when `library.json` can't be read.
fn unreadable_record(library: &Library) -> BuildOutcome {
    let problem = LibraryProblem::Unreadable(library.root.join(LIBRARY_FILE));
    BuildOutcome { problems: vec![Diagnostic::new(LIBRARY_FILE, 0, problem.to_string())], ..BuildOutcome::default() }
}

/// Keeps the library's `components` folder watched until it's dropped.
pub struct LibraryWatch {
    _watcher: TalkWatcher,
}

impl LibraryWatch {
    /// Calls `on_change`, on a watcher's own thread, whenever a source in the library changes,
    /// until the returned watch is dropped. `None` if the library's folder can't be watched.
    pub fn start(library: Rc<Library>, on_change: impl Fn() + Send + 'static) -> Option<LibraryWatch> {
        let watcher = watcher::watch(&library.root, move |_| on_change()).ok()?;
        Some(LibraryWatch { _watcher: watcher })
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
