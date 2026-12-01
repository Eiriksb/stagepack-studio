//! Where a background map's tiles come from: OpenFreeMap, whose TileJSON gives the address of
//! its tiles. Its template must be on OpenFreeMap's own host; the path segment before `/{z}` is
//! its version, which keys the disk cache. A TileJSON that can't be had or isn't taken leaves
//! the last template kept in the cache's folder in use.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use slides_engine::TileId;

use super::cache::DiskCache;
use crate::net::{self, NetFailure};

/// OpenFreeMap's TileJSON.
pub const TILEJSON_URL: &str = "https://tiles.openfreemap.org/planet";
/// What the tiles' template must start with.
pub const TEMPLATE_PREFIX: &str = "https://tiles.openfreemap.org/";
/// The most a TileJSON may be.
pub const MAX_TILEJSON_BYTES: u64 = 64 * 1024;
/// How long the TileJSON may take.
const TILEJSON_TIME: Duration = Duration::from_secs(20);
/// The longest version taken.
const MOST_VERSION: usize = 64;

/// The tiles' address, `{z}`, `{x}` and `{y}` in it, and the version it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileSource {
    pub template: String,
    pub version: String,
}

impl TileSource {
    /// The source as OpenFreeMap gives it now, kept in the app's cache; or the one kept there
    /// last, if its TileJSON is refused. Never asked for by a test, which has its own cache.
    pub fn get(stop: &AtomicBool) -> Result<TileSource, NetFailure> {
        let cache = DiskCache::app().ok_or(NetFailure::Refused)?;
        TileSource::get_in(&cache, stop)
    }

    /// The source as its TileJSON gives it now, kept in `cache`'s folder and keying it; or, if
    /// the TileJSON is refused, the one kept there last. Network failures are said as they are.
    pub fn get_in(cache: &DiskCache, stop: &AtomicBool) -> Result<TileSource, NetFailure> {
        let (url, prefix) = tilejson();
        let bytes = net::get_capped(&url, MAX_TILEJSON_BYTES, TILEJSON_TIME, "application/json", stop)?;
        match TileSource::read(&bytes, &prefix) {
            Some(source) => {
                // Kept if it can be; used either way.
                let _ = cache.keep_source(&source);
                Ok(source)
            }
            None => cache.kept_source().ok_or(NetFailure::Refused),
        }
    }

    /// The source a TileJSON's `bytes` give, if its first template starts with `prefix`, holds
    /// `{z}`, `{x}` and `{y}` once each, after a version, and nothing that isn't a plain path.
    pub fn read(bytes: &[u8], prefix: &str) -> Option<TileSource> {
        #[derive(Deserialize)]
        struct TileJson {
            tiles: Vec<String>,
        }
        let json: TileJson = serde_json::from_slice(bytes).ok()?;
        TileSource::from_template(json.tiles.first()?, prefix)
    }

    /// The source `template` gives, as [`Self::read`] takes it.
    pub fn from_template(template: &str, prefix: &str) -> Option<TileSource> {
        let path = template.strip_prefix(prefix)?;
        let plain = path.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-' | b'{' | b'}'));
        if !plain || ["{z}", "{x}", "{y}"].iter().any(|field| path.matches(field).count() != 1) {
            return None;
        }
        // Only the three fields are in braces.
        if path.matches('{').count() != 3 || path.matches('}').count() != 3 {
            return None;
        }
        let (before, after) = path.split_once("/{z}")?;
        if !after.starts_with("/{x}/{y}") {
            return None;
        }
        let segments: Vec<&str> = before.split('/').collect();
        if segments.iter().chain(after.split('/').skip(1).collect::<Vec<_>>().iter()).any(|part| part.is_empty() || *part == "." || *part == "..") {
            return None;
        }
        // The version, and at least one segment before it.
        let version = *segments.last()?;
        if segments.len() < 2 || !version_is_plain(version) {
            return None;
        }
        Some(TileSource { template: template.to_string(), version: version.to_string() })
    }

    /// The address of the tile `id`, its column taken round the world.
    pub fn url(&self, id: TileId) -> String {
        let id = id.wrapped();
        self.template.replace("{z}", &id.z.to_string()).replace("{x}", &id.x.to_string()).replace("{y}", &id.y.to_string())
    }
}

/// Whether `version` is one the cache can be kept under: a plain name of letters, digits and
/// `_`, `-` and `.`, not `.` or `..`.
pub(crate) fn version_is_plain(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= MOST_VERSION
        && version != "."
        && version != ".."
        && version.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

/// The TileJSON's address, and what its template must start with: OpenFreeMap's, unless a test
/// put another in its place.
fn tilejson() -> (String, String) {
    #[cfg(feature = "test-hooks")]
    if let Some(url) = TEST_TILEJSON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
        let rest = url.strip_prefix("http://").unwrap_or(&url);
        let origin_len = url.len() - rest.len() + rest.find('/').unwrap_or(rest.len());
        return (url.clone(), format!("{}/", &url[..origin_len]));
    }
    (TILEJSON_URL.to_string(), TEMPLATE_PREFIX.to_string())
}

#[cfg(feature = "test-hooks")]
static TEST_TILEJSON: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Puts `tilejson_url` in place of OpenFreeMap's TileJSON for the whole process, its templates
/// then taken on its own origin, and lets plain http go there if it is on
/// `http://127.0.0.1:<port>/`, and to no other.
#[cfg(feature = "test-hooks")]
pub fn set_tile_source_for_test(tilejson_url: &str) {
    net::allow_loopback_for_test(tilejson_url);
    *TEST_TILEJSON.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tilejson_url.to_string());
}
