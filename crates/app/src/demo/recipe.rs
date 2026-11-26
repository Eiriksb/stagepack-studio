//! The recipe a talk's demo is made from: `demo/Containerfile`, or else `demo/Dockerfile`, and the
//! files beside it. Its hash says which recipe a packed image was made from.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use slides_engine::{DEMO_IMAGE, DEMO_MAX_BYTES, DEMO_MAX_FILES, FolderFiles, TalkFiles, open_packed};

/// The same sentences a pack refuses a `demo/` folder with.
pub const OVER_SIZE: &str = slides_engine::DEMO_OVER_SIZE;
pub const OVER_FILES: &str = slides_engine::DEMO_OVER_FILES;
pub const HOLDS_A_LINK: &str = slides_engine::DEMO_HOLDS_A_LINK;
pub const OUT_OF_DATE: &str = "The packed demo image was made from an older recipe. Prepare demo and Pack for travel again.";
pub const IMAGE_OVER_4_GB: &str = "The packed demo image is over 4 GB.";
pub const NOT_THE_RECIPES_IMAGE: &str = "The packed demo image isn't the one its recipe makes.";
pub const IMAGE_JSON_UNREADABLE: &str = "The packed demo image's image.json can't be read.";
pub const IMAGE_SIZE_DIFFERS: &str = "The packed demo image isn't the size its image.json says.";
pub const NOT_A_RECIPE_FILE: &str = "The demo folder has a folder called Containerfile or Dockerfile, which isn't a recipe.";
pub const STOPPED: &str = "It was stopped before it was done.";

/// The most files the recipe's folder can hold.
pub const MAX_FILES: usize = DEMO_MAX_FILES;
/// The most bytes the recipe's folder can hold.
pub const MAX_BYTES: u64 = DEMO_MAX_BYTES;

const IMAGE_JSON: &str = "image.json";
const IMAGE_ARCHIVE: &str = "image.tar.zst";

/// A talk's recipe: its file, its text, the images it builds from, and its hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// The `Containerfile` or `Dockerfile`.
    pub file: PathBuf,
    pub text: String,
    /// Each `FROM` line, trimmed, in order.
    pub from: Vec<String>,
    pub hash: [u8; 32],
    /// The talk's folder, which holds `demo/`.
    root: PathBuf,
}

/// A file of the recipe: its path relative to `demo/`, `/`-separated, and where it is.
struct Found {
    name: String,
    path: PathBuf,
    len: u64,
}

/// A link of any kind: a symbolic link, a junction, or on Unix a second name for a file.
fn is_link(metadata: &std::fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if metadata.is_file() && metadata.nlink() > 1 {
            return true;
        }
    }
    false
}

/// Whether `name`, relative to `demo/`, is the packed image or what says about it.
fn is_image_file(name: &str) -> bool {
    name == IMAGE_JSON || name == IMAGE_ARCHIVE
}

/// The recipe's files, sorted by path, looked at without following a link, and held to the
/// limits as they are met. Nothing is read.
fn walk(demo: &Path) -> Result<Vec<Found>, String> {
    fn go(dir: &Path, prefix: &str, found: &mut Vec<Found>, bytes: &mut u64) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("The demo folder can't be read: {e}."))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("The demo folder can't be read: {e}."))?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "The demo folder holds a file whose name isn't text.".to_string())?;
            let path = entry.path();
            let metadata = std::fs::symlink_metadata(&path).map_err(|e| format!("The demo folder can't be read: {e}."))?;
            let relative = format!("{prefix}{name}");
            let image = prefix.is_empty() && is_image_file(&name);
            if metadata.file_type().is_symlink() || (!image && is_link(&metadata)) {
                return Err(HOLDS_A_LINK.to_string());
            }
            if metadata.is_dir() {
                go(&path, &format!("{relative}/"), found, bytes)?;
            } else if metadata.is_file() {
                if image {
                    continue;
                }
                *bytes = bytes.saturating_add(metadata.len());
                if *bytes > MAX_BYTES {
                    return Err(OVER_SIZE.to_string());
                }
                found.push(Found { name: relative, path, len: metadata.len() });
                if found.len() > MAX_FILES {
                    return Err(OVER_FILES.to_string());
                }
            } else {
                return Err(HOLDS_A_LINK.to_string());
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    go(demo, "", &mut found, &mut 0)?;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

/// The `demo/` folder under `root`, if there is one, and not a link.
fn demo_folder(root: &Path) -> Result<Option<PathBuf>, String> {
    let demo = root.join("demo");
    match std::fs::symlink_metadata(&demo) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(HOLDS_A_LINK.to_string()),
        Ok(metadata) if metadata.is_dir() => Ok(Some(demo)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("The demo folder can't be read: {e}.")),
    }
}

impl Recipe {
    /// The recipe of the talk whose folder is `files_root`, or `None` if it has no
    /// `demo/Containerfile` or `demo/Dockerfile`. A folder over the limits or holding a link is
    /// refused with one sentence.
    pub fn find(files_root: &Path) -> Result<Option<Recipe>, String> {
        let Some(demo) = demo_folder(files_root)? else {
            return Ok(None);
        };
        let mut file = None;
        for name in ["Containerfile", "Dockerfile"] {
            let path = demo.join(name);
            match std::fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.file_type().is_symlink() => return Err(HOLDS_A_LINK.to_string()),
                Ok(metadata) if metadata.is_file() => {
                    file = file.or(Some(path));
                }
                Ok(_) => return Err(NOT_A_RECIPE_FILE.to_string()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("The demo folder can't be read: {e}.")),
            }
        }
        let Some(file) = file else {
            return Ok(None);
        };
        let found = walk(&demo)?;
        let mut hash = Sha256::new();
        let mut text = Vec::new();
        for item in &found {
            hash.update(item.name.as_bytes());
            hash.update([0u8]);
            hash.update(item.len.to_le_bytes());
            let mut reader = std::fs::File::open(&item.path)
                .map_err(|e| format!("The demo folder can't be read: {e}."))?
                .take(item.len.saturating_add(1));
            let mut seen = 0u64;
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let n = reader.read(&mut buffer).map_err(|e| format!("The demo folder can't be read: {e}."))?;
                if n == 0 {
                    break;
                }
                seen += n as u64;
                if seen > item.len {
                    return Err("The demo folder changed while it was read.".to_string());
                }
                hash.update(&buffer[..n]);
                if item.path == file {
                    text.extend_from_slice(&buffer[..n]);
                }
            }
            if seen != item.len {
                return Err("The demo folder changed while it was read.".to_string());
            }
        }
        let text = String::from_utf8_lossy(&text).into_owned();
        let from = text
            .lines()
            .map(str::trim)
            .filter(|line| {
                line.get(..4).is_some_and(|word| word.eq_ignore_ascii_case("from")) && line[4..].starts_with(char::is_whitespace)
            })
            .map(str::to_string)
            .collect();
        Ok(Some(Recipe { file, text, from, hash: hash.finalize().into(), root: files_root.to_path_buf() }))
    }

    /// The image's tag: `stagepack-demo:` and the first 16 hex digits of the hash.
    pub fn tag(&self) -> String {
        format!("stagepack-demo:{}", &self.hex()[..16])
    }

    /// The tag of the image loaded from the packed image whose sha256 is `archive`: the built
    /// tag, `-` and the first 16 hex digits of the archive's sha256. Only a load makes it, and a
    /// load never makes the built tag, so an image built here is never taken for one brought in.
    pub fn loaded_tag(&self, archive: &str) -> String {
        format!("{}-{}", self.tag(), archive.get(..16).unwrap_or(archive))
    }

    /// The whole hash, as 64 hex digits.
    pub fn hex(&self) -> String {
        self.hash.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Copies the recipe's files, without the packed image, into `to` (made if it's missing),
    /// to be the build's context. Stopping when `stop` is set leaves what was copied so far.
    pub fn copy_context(&self, to: &Path, stop: &AtomicBool) -> Result<(), String> {
        let demo = demo_folder(&self.root)?.ok_or_else(|| "The demo folder is gone.".to_string())?;
        std::fs::create_dir_all(to).map_err(|e| format!("The demo files couldn't be copied: {e}."))?;
        for item in walk(&demo)? {
            if stop.load(Ordering::SeqCst) {
                return Err(STOPPED.to_string());
            }
            let target = to.join(&item.name);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("The demo files couldn't be copied: {e}."))?;
            }
            std::fs::copy(&item.path, &target).map_err(|e| format!("The demo files couldn't be copied: {e}."))?;
        }
        Ok(())
    }
}

/// What `demo/image.json` says of the packed image.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packed {
    /// The hash, in 64 hex digits, of the recipe the image was made from.
    pub recipe: String,
    /// The image's length in bytes, as compressed.
    pub bytes: u64,
}

impl Packed {
    /// What the packed image of the talk in `files_root` says of itself, or `None` if it has no
    /// `demo/image.json`.
    pub fn read(files_root: &Path) -> Result<Option<Packed>, String> {
        Packed::from_files(&FolderFiles::new(files_root.to_path_buf()))
    }

    /// The same, from any talk's files, a packed talk's among them.
    pub fn from_files(files: &dyn TalkFiles) -> Result<Option<Packed>, String> {
        // An image.json without its archive says of an image that isn't there.
        let (Some(len), Some(json)) = (files.len(DEMO_IMAGE), files.read("demo/image.json")) else {
            return Ok(None);
        };
        let packed: Packed = serde_json::from_slice(&json).map_err(|_| IMAGE_JSON_UNREADABLE.to_string())?;
        let hex = packed.recipe.len() == 64 && packed.recipe.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !hex {
            return Err(IMAGE_JSON_UNREADABLE.to_string());
        }
        if len > slides_engine::MAX_LARGE_FILE {
            return Err(IMAGE_OVER_4_GB.to_string());
        }
        if len != packed.bytes {
            return Err(IMAGE_SIZE_DIFFERS.to_string());
        }
        Ok(Some(packed))
    }
}

/// The sha256 of the talk's packed image, `demo/image.tar.zst`, as 64 hex digits, streamed in
/// pieces (it may be 4 GB, so callers run this in the background before asking). The yes to load
/// an image is for exactly these bytes. Setting `stop` ends it early with an error.
pub fn archive_digest(files: &dyn TalkFiles, stop: &AtomicBool) -> Result<String, String> {
    const UNREADABLE: &str = "The packed demo image can't be read.";
    let mut archive = files.open(DEMO_IMAGE).ok_or_else(|| UNREADABLE.to_string())?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err(STOPPED.to_string());
        }
        let n = archive.read(&mut buffer).map_err(|_| UNREADABLE.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether a talk carries a packed image, and whether it is for this recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFile {
    None,
    Current,
    OutOfDate,
}

pub fn image_state(recipe: &Recipe, packed: Option<&Packed>) -> ImageFile {
    match packed {
        None => ImageFile::None,
        Some(packed) if packed.recipe == recipe.hex() => ImageFile::Current,
        Some(_) => ImageFile::OutOfDate,
    }
}

/// Unpacks only the `demo/` folder of the packed talk at `sptx` into `to`, without the packed
/// image and its `image.json`, so that `Recipe::find(to)` gives the hash the talk's folder would.
/// `to` must be missing or empty. A failure or a stop leaves `to` as it was.
pub fn unpack_demo(sptx: &Path, to: &Path, stop: &AtomicBool) -> Result<(), String> {
    unpack_some(sptx, to, stop, |name| name.strip_prefix("demo/").is_some_and(|inside| !is_image_file(inside)), Some(MAX_BYTES))
}

/// Unpacks every file of the packed talk at `sptx` into `to`, but its packed demo image and that
/// image's `image.json`: the copy a container of the talk sees as `/talk`. `to` must be missing or
/// empty. A failure or a stop leaves `to` as it was.
pub fn unpack_talk(sptx: &Path, to: &Path, stop: &AtomicBool) -> Result<(), String> {
    unpack_some(sptx, to, stop, |name| !name.strip_prefix("demo/").is_some_and(is_image_file), None)
}

/// Unpacks the files of `sptx` that are `wanted` into `to`, no more than `most` bytes of them if
/// that's given, and no more than [`MAX_FILES`] of them then too.
fn unpack_some(sptx: &Path, to: &Path, stop: &AtomicBool, wanted: impl Fn(&str) -> bool, most: Option<u64>) -> Result<(), String> {
    let files = open_packed(sptx).map_err(|e| e.to_string())?;
    let existed = match std::fs::read_dir(to) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err("The folder for the demo files isn't empty.".to_string());
            }
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(format!("The demo files couldn't be unpacked: {e}.")),
    };
    // Held to the limits from what the pack says, before anything is written.
    let wanted: Vec<String> = files.names().into_iter().filter(|name| wanted(name)).collect();
    if most.is_some() && wanted.len() > MAX_FILES {
        return Err(OVER_FILES.to_string());
    }
    let mut stated = most.unwrap_or(u64::MAX);
    for name in &wanted {
        stated = stated.checked_sub(files.len(name).unwrap_or(0)).ok_or_else(|| OVER_SIZE.to_string())?;
    }
    // What may still be written, in all: the whole limit less what has been.
    let mut budget = most.unwrap_or(u64::MAX);
    let result = (|| -> Result<(), String> {
        let io = |e: std::io::Error| format!("The demo files couldn't be unpacked: {e}.");
        std::fs::create_dir_all(to).map_err(io)?;
        for name in &wanted {
            // Names in a pack are checked when it opens: never absolute, never climbing out.
            let target = to.join(name);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            let out = std::fs::File::create(&target).map_err(io)?;
            // A stated size can lie: no more is written than what is left of the budget.
            let mut out = Capped { out, left: budget, over: false };
            let copied = files.copy_entry(name, &mut out, &|_, _| {}, stop);
            if out.over {
                return Err(OVER_SIZE.to_string());
            }
            copied.map_err(|e| e.to_string())?;
            budget = out.left;
        }
        Ok(())
    })();
    if result.is_err() {
        if existed {
            if let Ok(entries) = std::fs::read_dir(to) {
                for entry in entries.flatten() {
                    let _ = std::fs::remove_dir_all(entry.path()).or_else(|_| std::fs::remove_file(entry.path()));
                }
            }
        } else {
            let _ = std::fs::remove_dir_all(to);
        }
    }
    result
}

/// What is wrong with the demo of the talk in the folder `folder`, as `check` says it: the
/// recipe's refusals, and that its packed image is out of date. Nothing for a talk without one.
pub fn folder_problems(folder: &Path) -> Vec<String> {
    problems_with(Recipe::find(folder), Packed::read(folder))
}

/// The same for the packed talk at `sptx`.
pub fn packed_problems(sptx: &Path) -> Vec<String> {
    let Ok(files) = open_packed(sptx) else {
        return Vec::new();
    };
    let Some(scratch) = Scratch::make() else {
        return Vec::new();
    };
    let found = match unpack_demo(sptx, &scratch.0.join("talk"), &AtomicBool::new(false)) {
        Ok(()) => Recipe::find(&scratch.0.join("talk")),
        Err(e) => Err(e),
    };
    problems_with(found, Packed::from_files(&files))
}

fn problems_with(found: Result<Option<Recipe>, String>, packed: Result<Option<Packed>, String>) -> Vec<String> {
    let mut problems = Vec::new();
    let recipe = match found {
        Ok(recipe) => recipe,
        Err(sentence) => {
            problems.push(sentence);
            None
        }
    };
    match (&recipe, packed) {
        (Some(recipe), Ok(packed)) if image_state(recipe, packed.as_ref()) == ImageFile::OutOfDate => problems.push(OUT_OF_DATE.to_string()),
        (_, Err(sentence)) => problems.push(sentence),
        _ => {}
    }
    problems
}

/// A folder made to unpack into, removed when this goes.
pub struct Scratch(PathBuf);

#[cfg(feature = "test-hooks")]
static SCRATCH_HOOK: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Makes the demo's scratch folders in `folder` (or the system's temp folder, for `None`) in a
/// build with `test-hooks`, which never uses the app's cache folder.
#[cfg(feature = "test-hooks")]
pub fn use_scratch_for_tests(folder: Option<PathBuf>) {
    *SCRATCH_HOOK.lock().unwrap_or_else(|e| e.into_inner()) = folder;
}

/// Where the demo's scratch folders go: `demo-scratch/` in the app's cache folder, as its large
/// files' unpacked videos do, and not the temp folder, which is often in memory and can't hold a
/// 4 GB image. The system's temp folder only if there is no cache folder.
fn scratch_root() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    {
        let chosen = SCRATCH_HOOK.lock().unwrap_or_else(|e| e.into_inner()).clone();
        chosen.unwrap_or_else(std::env::temp_dir)
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        dirs::cache_dir().map(|cache| cache.join("stagepack-studio").join("demo-scratch")).unwrap_or_else(std::env::temp_dir)
    }
}

/// Makes `folder`, readable by its owner only, and fails if it is there already.
fn make_private(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(folder)
}

impl Scratch {
    /// A new, empty folder of the owner's only, in the demo's scratch place.
    pub fn make() -> Option<Scratch> {
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = MADE.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
        let root = scratch_root();
        if std::fs::symlink_metadata(&root).is_err() {
            if let Some(parent) = root.parent() {
                std::fs::create_dir_all(parent).ok()?;
            }
            // Another thread may make it at the same moment.
            let _ = make_private(&root);
        }
        let folder = root.join(format!("stagepack-demo-{}-{nanos}-{count}", std::process::id()));
        make_private(&folder).ok()?;
        Some(Scratch(folder))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A file written to, up to a number of bytes; more is an error.
struct Capped<W = std::fs::File> {
    out: W,
    left: u64,
    /// Set when a write was refused for going over.
    over: bool,
}

impl<W: std::io::Write> std::io::Write for Capped<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() as u64 > self.left {
            self.over = true;
            return Err(std::io::Error::other(OVER_SIZE));
        }
        // Only what was written is counted: a short write leaves the rest to be written again.
        let written = self.out.write(bytes)?;
        self.left -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::Capped;
    use std::io::Write as _;

    /// Takes at most one byte at a time, as a short write does.
    struct Short(Vec<u8>);

    impl std::io::Write for Short {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.extend(bytes.iter().take(1));
            Ok(bytes.len().min(1))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_short_write_counts_only_what_was_written() {
        let mut capped = Capped { out: Short(Vec::new()), left: 4, over: false };
        capped.write_all(b"abcd").unwrap();
        assert_eq!(capped.out.0, b"abcd");
        assert_eq!(capped.left, 0);
        assert!(!capped.over);
        assert!(capped.write_all(b"e").is_err());
        assert!(capped.over);
    }
}
