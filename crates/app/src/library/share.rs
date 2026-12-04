//! Components shared as one file: a zip, `<name>.spcomponents`, holding each component's source,
//! its build if it has one made from that source, the build index, and a manifest saying which
//! version of the app wrote it. A share file is someone else's, so it's read as a packed talk
//! is: every name and size is checked before anything in it is read, and only what's named in
//! the manifest is taken.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write as _};
use std::path::Path;

use serde::{Deserialize, Serialize};
use slides_components::{BuildEntry, BuildIndex, INDEX_FILE, MAX_MODULE_BYTES, component_tag, safe_stem, shortened, source_hash};
use slides_engine::{COMPONENTS_FOLDER, MAX_INDEX_BYTES, MAX_SOURCE_BYTES, normalise, write_atomically};
use zip::ZipArchive;
use zip::write::SimpleFileOptions;

use super::{Library, LibraryFile, component_comment};

/// The extension of a share file.
pub const SHARE_EXTENSION: &str = "spcomponents";
/// The format of share file this version of the app writes and reads.
const SHARE_FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
/// The most bytes a share file can have.
pub const MAX_SHARE_BYTES: u64 = 64 * 1024 * 1024;
/// The most components a share file can hold.
pub const MAX_SHARED: usize = 64;
/// The most bytes everything in a share file can unpack to.
const MAX_UNPACKED_BYTES: u64 = 128 * 1024 * 1024;
/// The most bytes its manifest can have: far more than 64 components' names need.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const BUILD_FOLDER: &str = "build";
/// The most characters of the version of the app that wrote a share file that are kept.
const MAX_VERSION_CHARS: usize = 32;

/// Whether `path` names a share file, by its extension.
pub fn is_share_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(SHARE_EXTENSION))
}

/// What a share file holds.
#[derive(Clone, Debug)]
pub struct Share {
    /// The version of the app that wrote it, as it says, held to 32 characters.
    pub app_version: String,
    pub components: Vec<SharedComponent>,
}

/// One component in a share file: its source, and its build only if it was made from that
/// source. `built` says whether it has one.
#[derive(Clone, Debug)]
pub struct SharedComponent {
    pub file: LibraryFile,
    pub comment: Option<String>,
    pub built: bool,
}

/// Why a share file is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareError {
    NotAShare,
    Damaged,
    TooLarge,
    TooNew,
}

impl fmt::Display for ShareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ShareError::NotAShare => "This file isn't a file of components.",
            ShareError::Damaged => "This file of components is damaged.",
            ShareError::TooLarge => "This file of components is too large.",
            ShareError::TooNew => "This file of components was made by a newer version of the app.",
        })
    }
}

impl std::error::Error for ShareError {}

/// What `manifest.json` holds.
#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format: u32,
    app_version: String,
    components: Vec<ManifestEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ManifestEntry {
    tag: String,
    file: String,
    source_hash: String,
    comment: Option<String>,
    built: bool,
}

/// Writes the library's components `tags` into one share file at `out`, each with its build if
/// it has one made from its source as it is, saying they were written by `app_version`. A tag
/// asked for twice is written once. Nothing is written if one of them isn't in the library, or
/// they'd make a file too large to be read back.
pub fn write_share(library: &Library, tags: &[String], out: &Path, app_version: &str) -> io::Result<()> {
    let mut seen = BTreeSet::new();
    let tags: Vec<&String> = tags.iter().filter(|tag| seen.insert(tag.as_str())).collect();
    if tags.len() > MAX_SHARED {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("a file can hold at most {MAX_SHARED} components")));
    }
    let mut manifest = Manifest { format: SHARE_FORMAT, app_version: app_version.to_string(), components: Vec::new() };
    let mut index = BuildIndex { format: 1, components: Vec::new() };
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for tag in tags {
        let not_there = || io::Error::new(io::ErrorKind::NotFound, format!("your library has no {tag}"));
        let entry = library.entry(tag).ok_or_else(not_there)?;
        let source = library.source(tag).ok_or_else(not_there)?;
        let hash = source_hash(&source);
        // Its build only if it was made from this source, read now.
        let build = library.build(tag).filter(|_| hash == entry.source_hash);
        if let Some(build) = &build {
            index.components.push(BuildEntry { tag: entry.tag.clone(), file: entry.file.clone(), source_hash: hash.clone(), origin: None });
            files.push((format!("{BUILD_FOLDER}/{}.wasm", entry.file), build.clone()));
        }
        manifest.components.push(ManifestEntry { tag: entry.tag.clone(), file: entry.file.clone(), source_hash: hash, comment: entry.comment.clone(), built: build.is_some() });
        files.push((format!("{COMPONENTS_FOLDER}/{}.rs", entry.file), source));
    }
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(io::Error::other)?;
    let index = serde_json::to_vec_pretty(&index).map_err(io::Error::other)?;
    let unpacked: u64 = files.iter().map(|(_, bytes)| bytes.len() as u64).sum::<u64>() + manifest.len() as u64 + index.len() as u64;
    if unpacked > MAX_UNPACKED_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "they're too large for one file"));
    }
    write_atomically(out, |file| {
        let mut zip = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        zip.start_file(MANIFEST, options).map_err(io::Error::other)?;
        zip.write_all(&manifest)?;
        for (name, bytes) in &files {
            zip.start_file(name.as_str(), options).map_err(io::Error::other)?;
            zip.write_all(bytes)?;
        }
        zip.start_file(INDEX_FILE, options).map_err(io::Error::other)?;
        zip.write_all(&index)?;
        let file = zip.finish().map_err(io::Error::other)?;
        // Left unwritten, rather than written and then refused when it's opened.
        if file.metadata()?.len() > MAX_SHARE_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "they're too large for one file"));
        }
        Ok(())
    })
}

/// What an entry of a share file is, by its name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Manifest,
    Index,
    Source,
    Build,
    Folder,
}

/// What the entry `name` is, if it's one a share file can hold.
fn kind_of(name: &str) -> Option<Kind> {
    let stem_in = |folder: &str, extension: &str| {
        name.strip_prefix(folder).and_then(|rest| rest.strip_prefix('/')).and_then(|rest| rest.strip_suffix(extension)).is_some_and(safe_stem)
    };
    match name {
        MANIFEST => Some(Kind::Manifest),
        INDEX_FILE => Some(Kind::Index),
        "components/" | "build/" => Some(Kind::Folder),
        _ if stem_in(COMPONENTS_FOLDER, ".rs") => Some(Kind::Source),
        _ if stem_in(BUILD_FOLDER, ".wasm") => Some(Kind::Build),
        _ => None,
    }
}

/// The most bytes an entry of `kind` can have.
fn limit_of(kind: Kind) -> u64 {
    match kind {
        Kind::Manifest => MAX_MANIFEST_BYTES,
        Kind::Index => MAX_INDEX_BYTES,
        Kind::Source => MAX_SOURCE_BYTES,
        Kind::Build => MAX_MODULE_BYTES as u64,
        Kind::Folder => 0,
    }
}

/// Reads the share file at `path`. It's refused, in one of four sentences, if it isn't a zip
/// with a manifest, if it was written in a later format, if it or anything in it is over its
/// limit, or if it holds anything but what its manifest names, a name that isn't plain, or a
/// source that isn't the component it's named as. A build that wasn't made from its source is
/// left out, and that component needs building.
pub fn read_share(path: &Path) -> Result<Share, ShareError> {
    let found = std::fs::symlink_metadata(path).map_err(|_| ShareError::NotAShare)?;
    if !found.is_file() {
        return Err(ShareError::NotAShare);
    }
    if found.len() > MAX_SHARE_BYTES {
        return Err(ShareError::TooLarge);
    }
    let file = File::open(path).map_err(|_| ShareError::NotAShare)?;
    if file.metadata().map_err(|_| ShareError::NotAShare)?.len() > MAX_SHARE_BYTES {
        return Err(ShareError::TooLarge);
    }
    let mut zip = ZipArchive::new(file).map_err(|_| ShareError::NotAShare)?;
    // First, so that a zip of another kind, such as a packed talk, is said to be one.
    let Some(manifest_at) = zip.index_for_name(MANIFEST) else {
        return Err(ShareError::NotAShare);
    };
    if zip.has_duplicate_names() {
        return Err(ShareError::Damaged);
    }
    let manifest = read_entry(&mut zip, manifest_at, MAX_MANIFEST_BYTES)?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).map_err(|_| ShareError::Damaged)?;
    let format = manifest.get("format").and_then(serde_json::Value::as_u64).filter(|format| *format >= 1).ok_or(ShareError::Damaged)?;
    // Before what's in it is looked at: a later format may hold what this one doesn't name.
    if format > u64::from(SHARE_FORMAT) {
        return Err(ShareError::TooNew);
    }
    let manifest: Manifest = serde_json::from_value(manifest).map_err(|_| ShareError::Damaged)?;
    if manifest.components.len() > MAX_SHARED {
        return Err(ShareError::TooLarge);
    }
    // A manifest, an index, folders, and a source and a build for each component.
    if zip.len() > 2 * MAX_SHARED + 4 {
        return Err(ShareError::TooLarge);
    }

    // Every name and size is checked before anything else is read.
    let mut entries: HashMap<String, (Kind, usize)> = HashMap::new();
    let mut unpacked = 0u64;
    for at in 0..zip.len() {
        let entry = zip.by_index_data(at).map_err(|_| ShareError::Damaged)?;
        let name = entry.name().map_err(|_| ShareError::Damaged)?.to_string();
        let plain = normalise(&name).is_some_and(|normal| normal == name.trim_end_matches('/'));
        let kind = kind_of(&name).filter(|_| plain).ok_or(ShareError::Damaged)?;
        if entry.is_symlink() || entry.encrypted() || (kind == Kind::Folder) != entry.is_dir() {
            return Err(ShareError::Damaged);
        }
        if entry.size() > limit_of(kind) {
            return Err(ShareError::TooLarge);
        }
        unpacked = unpacked.saturating_add(entry.size());
        if unpacked > MAX_UNPACKED_BYTES {
            return Err(ShareError::TooLarge);
        }
        entries.insert(name, (kind, at));
    }
    // What each entry says it holds is held to the file's own length.
    if zip.has_overlapping_entries().map_err(|_| ShareError::Damaged)? {
        return Err(ShareError::Damaged);
    }

    // Only what the manifest names, each once.
    let mut tags = BTreeSet::new();
    let mut stems = BTreeSet::new();
    // Two files whose names differ only in case would be one file on Windows.
    let mut folded = BTreeSet::new();
    for component in &manifest.components {
        let once = tags.insert(component.tag.as_str()) && stems.insert(component.file.as_str()) && folded.insert(component.file.to_ascii_lowercase());
        if !safe_stem(&component.file) || !once {
            return Err(ShareError::Damaged);
        }
    }
    for (name, (kind, _)) in &entries {
        let stem = match kind {
            Kind::Source => name.strip_prefix("components/").and_then(|rest| rest.strip_suffix(".rs")),
            Kind::Build => name.strip_prefix("build/").and_then(|rest| rest.strip_suffix(".wasm")),
            Kind::Manifest | Kind::Index | Kind::Folder => continue,
        };
        // A source or a build of no component the manifest names.
        if !stem.is_some_and(|stem| stems.contains(stem)) {
            return Err(ShareError::Damaged);
        }
    }
    let index: Option<BuildIndex> = match entries.get(INDEX_FILE) {
        Some(&(_, at)) => Some(serde_json::from_slice(&read_entry(&mut zip, at, MAX_INDEX_BYTES)?).map_err(|_| ShareError::Damaged)?),
        None => None,
    };

    let mut components = Vec::new();
    for component in manifest.components {
        let at = |name: &str| entries.get(name).map(|&(_, at)| at);
        let source_at = at(&format!("components/{}.rs", component.file)).ok_or(ShareError::Damaged)?;
        let source = read_entry(&mut zip, source_at, MAX_SOURCE_BYTES)?;
        let text = std::str::from_utf8(&source).map_err(|_| ShareError::Damaged)?;
        let hash = source_hash(&source);
        if component_tag(text).as_deref() != Some(component.tag.as_str()) || hash != component.source_hash {
            return Err(ShareError::Damaged);
        }
        let build_at = at(&format!("build/{}.wasm", component.file));
        // One said to be built and without its build doesn't hold what it says.
        if component.built && build_at.is_none() {
            return Err(ShareError::Damaged);
        }
        let made_from_this = index.as_ref().is_some_and(|index| {
            index.components.iter().any(|built| built.tag == component.tag && built.file == component.file && built.source_hash == hash)
        });
        let build = match build_at.filter(|_| component.built && made_from_this) {
            Some(at) => Some(read_entry(&mut zip, at, MAX_MODULE_BYTES as u64)?),
            None => None,
        };
        components.push(SharedComponent {
            comment: component_comment(text),
            built: build.is_some(),
            file: LibraryFile { tag: component.tag, file: component.file, source, build },
        });
    }
    // Someone else's words, shown in every row: held to a version's length.
    Ok(Share { app_version: shortened(&manifest.app_version, MAX_VERSION_CHARS), components })
}

/// The bytes of entry `at`, which says it holds at most `limit`; one that holds more or less
/// than it says is damaged.
fn read_entry(zip: &mut ZipArchive<File>, at: usize, limit: u64) -> Result<Vec<u8>, ShareError> {
    let entry = zip.by_index(at).map_err(|_| ShareError::Damaged)?;
    let size = entry.size();
    if size > limit {
        return Err(ShareError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    entry.take(size + 1).read_to_end(&mut bytes).map_err(|_| ShareError::Damaged)?;
    if bytes.len() as u64 != size {
        return Err(ShareError::Damaged);
    }
    Ok(bytes)
}

/// Adds the components of `share` to `library`, each marked as someone else's, so none is built
/// without asking. One whose tag the library has is added in place of the library's only if
/// its tag is in `replace`. Gives the tags added. Each is tried; if one couldn't be added, the
/// rest still are, and the first that couldn't is the error.
pub fn import(library: &Library, share: &Share, replace: &BTreeSet<String>) -> io::Result<Vec<String>> {
    let mut added = Vec::new();
    let mut failed = None;
    for shared in &share.components {
        let tag = &shared.file.tag;
        match library.add(shared.file.clone(), replace.contains(tag), true) {
            Ok(true) => added.push(tag.clone()),
            Ok(false) => {}
            Err(error) => {
                failed.get_or_insert_with(|| io::Error::new(error.kind(), format!("{tag} couldn't be added to your library: {error}")));
            }
        }
    }
    match failed {
        Some(error) => Err(error),
        None => Ok(added),
    }
}
