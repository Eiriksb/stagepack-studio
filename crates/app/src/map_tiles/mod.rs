//! A background map's tiles, got online: where they come from ([`source`]), where they're kept
//! ([`cache`]), and who fetches them ([`fetcher`]). The engine never fetches a tile: it looks in
//! the talk's pack, its memory and the app's [`cache::DiskCache`], and the [`fetcher::Fetcher`]
//! puts what it fetches there and says so.
//!
//! Nothing is fetched without the yes ([`ask`]), which the app keeps, never the talk: for a talk in
//! a folder it's remembered ([`permission`]), and otherwise it lasts for the talk in its window.

pub mod ask;
pub mod cache;
pub mod fetcher;
pub mod pack;
pub mod permission;
pub mod source;

use slides_engine::TileId;

/// The question asked before any tile is fetched.
pub const MAP_TILES_QUESTION: &str = "Load background maps from OpenFreeMap?";
/// The line under it.
pub const MAP_TILES_LINE: &str = "While this talk's maps are on screen, the app fetches map tiles from tiles.openfreemap.org. Nothing of the talk is sent.";
/// The editor's note on a map whose background may be fetched, when the talk hasn't the yes.
pub const MAP_TILES_NOT_LOADED: &str = "Background maps aren't loaded for this talk, so this map is blank where its background isn't packed.";
/// The editor's note on a map with a background that doesn't load it online.
pub const MAP_TILES_NOT_ONLINE: &str = "This map doesn't load its background online, so it's blank where it isn't packed. Set online to true to load it.";
/// The editor's note on a map whose background is fetched, while the source can't be reached.
pub const MAP_TILES_UNREACHABLE: &str = "Background maps can't be reached right now, so parts of this map are blank.";
/// The editor's note on a map whose background is fetched.
pub const MAP_TILES_FROM_INTERNET: &str = "This map's background comes from the internet. Pack for travel to take it along.";
/// The button beside [`MAP_TILES_NOT_LOADED`], which asks again.
pub const MAP_LOAD_TILES: &str = "Load background maps";

/// What a talk, in its window, has been told about fetching tiles. Never kept in the talk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TilesAnswer {
    #[default]
    Unasked,
    Allowed,
    NotNow,
}

/// Makes the app's disk cache the one every talk's tiles are looked for in, once: a show or an
/// editor without the yes still draws what's there. Making it reads the cache's folder only, and
/// sends nothing; no fetcher is started. A test's build never uses the app's own cache: it
/// uses its own, with [`use_tiles_for_test`].
pub fn install_cache() {
    #[cfg(not(feature = "test-hooks"))]
    if let Some(cache) = cache::DiskCache::app() {
        install(cache);
    }
}

/// Makes `cache`, the app's one, the tiles' cache, the first time only.
fn install(cache: std::sync::Arc<cache::DiskCache>) {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| slides_engine::set_tile_cache(cache));
}

/// Asks for `tiles`, the first the most wanted, as [`fetcher::Fetcher::want`] does. Only for
/// a map that loads its background online, on screen, in a talk with the yes. Never waits.
pub fn want(tiles: &[TileId]) {
    if tiles.is_empty() {
        return;
    }
    with_fetcher(|fetcher| fetcher.want(tiles));
}

/// Whether the source of tiles can't be reached now: never, while nothing has been fetched.
/// Asking never starts the fetcher.
pub fn unreachable() -> bool {
    #[cfg(feature = "test-hooks")]
    {
        with_fetcher(|fetcher| fetcher.unreachable()).unwrap_or(false)
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        fetcher::Fetcher::global_if_started().is_some_and(fetcher::Fetcher::unreachable)
    }
}

/// What `work` gives of the app's fetcher, if there is one: none in a test's build, unless the
/// test has given one.
fn with_fetcher<T>(work: impl FnOnce(&fetcher::Fetcher) -> T) -> Option<T> {
    #[cfg(feature = "test-hooks")]
    {
        let fetcher = TEST_FETCHER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()?;
        Some(work(&fetcher))
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        fetcher::Fetcher::global().map(work)
    }
}

/// What fetches a tile for *Pack for travel*: the fetcher's [`fetcher::Fetcher::fetch_now`],
/// sharing its four requests.
pub(crate) type PackFetch = std::sync::Arc<dyn Fn(TileId, &std::sync::atomic::AtomicBool) -> Result<Vec<u8>, crate::net::NetFailure> + Send + Sync>;

/// The app's fetcher, for a pack, which the person asked for: started if it isn't. None in a
/// test's build unless the test has given one, or if the system has no cache folder.
pub(crate) fn pack_fetch() -> Option<PackFetch> {
    #[cfg(feature = "test-hooks")]
    {
        let fetcher = TEST_FETCHER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()?;
        Some(std::sync::Arc::new(move |id, stop: &std::sync::atomic::AtomicBool| fetcher.fetch_now(id, stop)))
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        let fetcher = fetcher::Fetcher::global()?;
        Some(std::sync::Arc::new(move |id, stop: &std::sync::atomic::AtomicBool| fetcher.fetch_now(id, stop)))
    }
}

#[cfg(feature = "test-hooks")]
static TEST_FETCHER: std::sync::Mutex<Option<std::sync::Arc<fetcher::Fetcher>>> = std::sync::Mutex::new(None);

/// Has every talk's tiles looked for in `cache`, and fetched into it by a fetcher of its own,
/// in place of any a test gave before.
#[cfg(feature = "test-hooks")]
pub fn use_tiles_for_test(cache: std::sync::Arc<cache::DiskCache>) {
    slides_engine::set_tile_cache(cache.clone());
    let fetcher = std::sync::Arc::new(fetcher::Fetcher::in_cache(cache));
    *TEST_FETCHER.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(fetcher);
}

/// Waits until the test's fetcher has nothing queued or being fetched.
#[cfg(feature = "test-hooks")]
pub fn wait_tiles_idle_for_test() {
    with_fetcher(fetcher::Fetcher::wait_idle_for_tests);
}
