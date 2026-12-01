//! Where fetched tiles are kept: `<folder>/<version>/<z>/<x>/<y>.mvt`, as they came, the source
//! they came from in `<folder>/source.json`. It holds at most its limit: past it, other versions
//! go first, then the tiles used longest ago. Only the source's current version is looked in.
//!
//! A frame asks for every tile it lacks, every frame, so a tile found nowhere is remembered as
//! missing, in memory, until it's put here: a frame of missing tiles looks at no file.

use std::collections::HashSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use slides_engine::{MAP_MOST_TILE_ZOOM, TileCache, TileId, write_atomically};

use super::source::{TileSource, version_is_plain};

/// The most the app's cache holds.
pub const MAP_CACHE_LIMIT: u64 = 512 << 20;
/// The most a tile may be, as stored.
pub const MAP_MOST_TILE_BYTES: u64 = 2 << 20;
/// The file the source is kept in.
const SOURCE_FILE: &str = "source.json";
/// The most missing tiles remembered; past it, they're forgotten and looked for again.
const MOST_MISSES: usize = 65_536;

/// A folder of tiles, held within a limit.
pub struct DiskCache {
    folder: PathBuf,
    limit: u64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The version looked in and put under: the kept source's.
    version: Option<String>,
    /// The tiles of `version` known not to be here.
    misses: HashSet<TileId>,
    /// The bytes of tiles here, of every version, once they've been counted.
    held: Option<u64>,
    /// How many tiles have been put: a miss found while one was put isn't remembered, since the
    /// tile may have landed after it was looked for.
    puts: u64,
}

impl DiskCache {
    /// The app's own, in the system's cache folder, shared by everything that uses it, if the
    /// system has such a folder.
    pub fn app() -> Option<Arc<DiskCache>> {
        static APP: OnceLock<Option<Arc<DiskCache>>> = OnceLock::new();
        APP.get_or_init(|| Some(Arc::new(DiskCache::in_folder(dirs::cache_dir()?.join("stagepack-studio").join("map-tiles"), MAP_CACHE_LIMIT))))
            .clone()
    }

    /// A cache in `folder`, holding `limit` bytes of tiles at most, under the version of the
    /// source kept there, if there is one. Nothing is made until a tile or a source is put.
    pub fn in_folder(folder: PathBuf, limit: u64) -> DiskCache {
        let cache = DiskCache { folder, limit, state: Mutex::new(State::default()) };
        let version = cache.kept_source().map(|source| source.version);
        cache.state().version = version;
        cache
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The version looked in, if a source is kept.
    pub fn version(&self) -> Option<String> {
        self.state().version.clone()
    }

    /// The source kept here last, if any can be read.
    pub fn kept_source(&self) -> Option<TileSource> {
        let bytes = read_capped(&self.folder.join(SOURCE_FILE), 64 * 1024)?;
        let source: TileSource = serde_json::from_slice(&bytes).ok()?;
        version_is_plain(&source.version).then_some(source)
    }

    /// Keeps `source` as the one in use, and its version as the one looked in.
    pub fn keep_source(&self, source: &TileSource) -> std::io::Result<()> {
        if !version_is_plain(&source.version) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a plain version"));
        }
        {
            let mut state = self.state();
            if state.version.as_deref() != Some(source.version.as_str()) {
                state.version = Some(source.version.clone());
                state.misses.clear();
            }
        }
        if self.kept_source().as_ref() == Some(source) {
            return Ok(());
        }
        make_private_folder(&self.folder)?;
        let json = serde_json::to_vec(source).map_err(std::io::Error::other)?;
        write_atomically(&self.folder.join(SOURCE_FILE), |file| std::io::Write::write_all(file, &json))
    }

    /// Keeps `bytes` as the tile `id` of the current version, written atomically, then takes
    /// away what's past the limit.
    pub fn put(&self, id: TileId, bytes: &[u8]) -> std::io::Result<()> {
        let id = id.wrapped();
        let version = self.version().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no source kept"))?;
        let at = self.file_of(&version, id).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no such tile"))?;
        if bytes.len() as u64 > MAP_MOST_TILE_BYTES {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "larger than a tile may be"));
        }
        let was = std::fs::symlink_metadata(&at).ok().filter(std::fs::Metadata::is_file).map_or(0, |there| there.len());
        make_private_folder(at.parent().unwrap_or(&self.folder))?;
        write_atomically(&at, |file| std::io::Write::write_all(file, bytes))?;
        let over = {
            let mut state = self.state();
            if state.version.as_deref() == Some(version.as_str()) {
                state.misses.remove(&id);
            }
            state.puts += 1;
            match &mut state.held {
                Some(held) => {
                    *held = (*held + bytes.len() as u64).saturating_sub(was);
                    *held > self.limit
                }
                None => true,
            }
        };
        if over {
            self.trim(&version, &at);
        }
        Ok(())
    }

    /// The file the tile `id` of `version` is kept in, if it's a tile one can be kept for.
    fn file_of(&self, version: &str, id: TileId) -> Option<PathBuf> {
        if id.z > MAP_MOST_TILE_ZOOM || !version_is_plain(version) {
            return None;
        }
        Some(self.folder.join(version).join(id.z.to_string()).join(id.x.to_string()).join(format!("{}.mvt", id.y)))
    }

    /// Counts what's here, then, if it's past the limit, takes away the other versions, then
    /// the tiles of `version` used longest ago but `keep`, until it's within 15/16 of the limit,
    /// so that the next few tiles don't each count it all again.
    fn trim(&self, version: &str, keep: &Path) {
        let mut tiles = Vec::new();
        let mut others = Vec::new();
        let mut total = 0u64;
        if let Ok(entries) = std::fs::read_dir(&self.folder) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(metadata) = std::fs::symlink_metadata(&path) else { continue };
                if !metadata.is_dir() {
                    continue;
                }
                let mut found = Vec::new();
                files_in(&path, 3, &mut found);
                let bytes: u64 = found.iter().map(|(_, _, len)| len).sum();
                total += bytes;
                if entry.file_name().to_str() == Some(version) {
                    tiles = found;
                } else {
                    others.push((path, bytes));
                }
            }
        }
        if total > self.limit {
            let target = self.limit - self.limit / 16;
            for (path, bytes) in others {
                if total <= target {
                    break;
                }
                if std::fs::remove_dir_all(&path).is_ok() {
                    total -= bytes;
                }
            }
            tiles.sort();
            for (_, path, len) in tiles {
                if total <= target {
                    break;
                }
                // One being read can't be taken away on some systems: it stays, and goes later.
                if path != keep && std::fs::remove_file(&path).is_ok() {
                    total -= len;
                }
            }
        }
        self.state().held = Some(total);
    }

    /// Remembers the tile `id` of `version` as missing, found so when [`State::puts`] was
    /// `puts`: unless a tile has been put since, or the version has changed.
    fn missed(&self, id: TileId, version: &str, puts: u64) {
        let mut state = self.state();
        if state.version.as_deref() != Some(version) || state.puts != puts {
            return;
        }
        if state.misses.len() >= MOST_MISSES {
            state.misses.clear();
        }
        state.misses.insert(id);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TileCache for DiskCache {
    /// The tile `id` of the current version, as it came, if it's here. A tile found missing is
    /// remembered so until it's put, so it isn't looked for on disk again; one found is marked
    /// as used now.
    fn cached(&self, id: TileId) -> Option<Vec<u8>> {
        let id = id.wrapped();
        let (version, puts) = {
            let state = self.state();
            let version = state.version.clone()?;
            if state.misses.contains(&id) {
                return None;
            }
            (version, state.puts)
        };
        let at = self.file_of(&version, id)?;
        let Some(bytes) = read_capped(&at, MAP_MOST_TILE_BYTES) else {
            self.missed(id, &version, puts);
            return None;
        };
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&at) {
            file.set_modified(SystemTime::now()).ok();
        }
        Some(bytes)
    }
}

/// The bytes of the plain file at `path`, if it is one of at most `most` bytes.
fn read_capped(path: &Path, most: u64) -> Option<Vec<u8>> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > most {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(most + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= most).then_some(bytes)
}

/// The plain files under `folder`, `depth` folders down, with when each was last changed and
/// how long it is. Files whose names start with a dot, being written, aren't counted.
fn files_in(folder: &Path, depth: usize, found: &mut Vec<(SystemTime, PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = std::fs::symlink_metadata(&path) else { continue };
        if metadata.is_dir() && depth > 0 {
            files_in(&path, depth - 1, found);
        } else if metadata.is_file() && entry.file_name().to_str().is_some_and(|name| !name.starts_with('.')) {
            found.push((metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH), path, metadata.len()));
        }
    }
}

/// Makes `folder`, and the folders it's in, readable by the user alone where it's made.
fn make_private_folder(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache_in(folder: &Path) -> DiskCache {
        let cache = DiskCache::in_folder(folder.join("map-tiles"), 1 << 20);
        cache.keep_source(&TileSource { template: "https://tiles.openfreemap.org/planet/v1/{z}/{x}/{y}.pbf".into(), version: "v1".into() }).unwrap();
        cache
    }

    #[test]
    fn a_miss_found_while_the_tile_was_put_is_not_remembered() {
        let folder = tempfile::tempdir().unwrap();
        let cache = cache_in(folder.path());
        let id = TileId { z: 3, x: 1, y: 2 };
        // A frame looks, finds no file, and before it remembers the miss, the tile is put.
        let looked_at = cache.state().puts;
        cache.put(id, b"tile").unwrap();
        cache.missed(id, "v1", looked_at);
        assert_eq!(cache.cached(id).as_deref(), Some(&b"tile"[..]));

        // A miss with no put between is remembered: the file is no longer looked at.
        let other = TileId { z: 3, x: 2, y: 2 };
        assert_eq!(cache.cached(other), None);
        assert!(cache.state().misses.contains(&other));
        let file = folder.path().join("map-tiles/v1/3/2/2.mvt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"written by another").unwrap();
        assert_eq!(cache.cached(other), None);
        // Until it's put.
        cache.put(other, b"put").unwrap();
        assert_eq!(cache.cached(other).as_deref(), Some(&b"put"[..]));
    }
}
