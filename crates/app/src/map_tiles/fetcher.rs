//! Who fetches tiles: four threads, started on first use, taking the newest wanted tile first.
//! Each looks in the cache, then fetches, then puts what came there, then says tiles arrived. A
//! tile in the cache is never fetched; one that failed isn't asked for again for 60 s; the queue
//! keeps the 256 newest. Fetching for a pack goes through the same four requests at once.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use slides_engine::{MAP_MOST_TILE_ZOOM, TileCache as _, TileId, note_tiles_arrived};

use super::cache::{DiskCache, MAP_MOST_TILE_BYTES};
use super::source::TileSource;
use crate::net::{self, NetFailure};

/// The most requests open at once, for every purpose.
pub const MAP_MOST_REQUESTS: usize = 4;
/// The most tiles waiting to be fetched: the newest are kept.
pub const MAP_MOST_QUEUED: usize = 256;
/// How long a tile that failed isn't asked for again.
pub const MAP_FAILED_WAIT: Duration = Duration::from_secs(60);
/// How many failures in a row say the source can't be reached.
const FAILURES_UNREACHABLE: usize = 3;
/// How long a tile may take.
const TILE_TIME: Duration = Duration::from_secs(20);
/// How often a stop is looked for while waiting for a request of the four.
const STOP_TICK: Duration = Duration::from_millis(20);

/// The app's own fetcher, once started.
static GLOBAL: OnceLock<Option<Fetcher>> = OnceLock::new();

/// Fetches tiles into a [`DiskCache`].
pub struct Fetcher {
    shared: Arc<Shared>,
}

struct Shared {
    cache: Arc<DiskCache>,
    queue: Mutex<Queue>,
    /// Told when a tile is queued, or the fetcher is let go.
    wanted: Condvar,
    /// Told when a tile is done.
    done: Condvar,
    /// How many of the four requests are open.
    open: Mutex<usize>,
    freed: Condvar,
    /// The source, once had, and when asking for its TileJSON last failed, and how.
    source: Mutex<SourceHad>,
    failures_in_row: AtomicUsize,
    /// How many of the four threads have started.
    workers: Mutex<usize>,
    closed: AtomicBool,
}

/// The source, once had, and when asking for its TileJSON last failed, and how.
type SourceHad = (Option<TileSource>, Option<(Instant, NetFailure)>);

#[derive(Default)]
struct Queue {
    /// The newest first.
    waiting: VecDeque<TileId>,
    being_fetched: HashSet<TileId>,
    /// When each tile that failed failed.
    failed: HashMap<TileId, Instant>,
}

impl Fetcher {
    /// The app's own, fetching into [`DiskCache::app`], which it makes the cache every talk's
    /// tiles are looked for in. `None` if the system has no cache folder.
    pub fn global() -> Option<&'static Fetcher> {
        GLOBAL
            .get_or_init(|| {
                // The one cache, made the tiles' cache once whoever comes first.
                let cache = DiskCache::app()?;
                super::install(cache.clone());
                Some(Fetcher::new(cache))
            })
            .as_ref()
    }

    /// The app's own, if it has been started: never starts it.
    pub fn global_if_started() -> Option<&'static Fetcher> {
        GLOBAL.get()?.as_ref()
    }

    /// A fetcher of a test's own, into `cache`, with four requests of its own.
    #[cfg(feature = "test-hooks")]
    pub fn in_cache(cache: Arc<DiskCache>) -> Fetcher {
        Fetcher::new(cache)
    }

    fn new(cache: Arc<DiskCache>) -> Fetcher {
        Fetcher {
            shared: Arc::new(Shared {
                cache,
                queue: Mutex::new(Queue::default()),
                wanted: Condvar::new(),
                done: Condvar::new(),
                open: Mutex::new(0),
                freed: Condvar::new(),
                source: Mutex::new((None, None)),
                failures_in_row: AtomicUsize::new(0),
                workers: Mutex::new(0),
                closed: AtomicBool::new(false),
            }),
        }
    }

    /// Asks for `tiles`, the first the most wanted, ahead of any asked for before. A tile being
    /// fetched, or that failed less than 60 s ago, isn't asked for again. Never waits on the
    /// network.
    pub fn want(&self, tiles: &[TileId]) {
        self.start();
        let now = now();
        let mut queue = self.shared.queue();
        queue.failed.retain(|_, at| now.saturating_duration_since(*at) < MAP_FAILED_WAIT);
        let mut added = false;
        for &id in tiles.iter().take(MAP_MOST_QUEUED).rev() {
            let id = id.wrapped();
            if id.z > MAP_MOST_TILE_ZOOM || queue.being_fetched.contains(&id) || queue.failed.contains_key(&id) {
                continue;
            }
            if let Some(at) = queue.waiting.iter().position(|&queued| queued == id) {
                queue.waiting.remove(at);
            }
            queue.waiting.push_front(id);
            added = true;
        }
        queue.waiting.truncate(MAP_MOST_QUEUED);
        drop(queue);
        if added {
            self.shared.wanted.notify_all();
        }
    }

    /// The tile `id`, from the cache, or else fetched now, as one of the four requests at once,
    /// and put in the cache. `stop` is looked at while it waits and while it reads.
    pub fn fetch_now(&self, id: TileId, stop: &AtomicBool) -> Result<Vec<u8>, NetFailure> {
        let id = id.wrapped();
        if id.z > MAP_MOST_TILE_ZOOM {
            return Err(NetFailure::Refused);
        }
        if let Some(bytes) = self.shared.cache.cached(id) {
            return Ok(bytes);
        }
        let fetched = self.shared.fetch(id, stop);
        self.shared.counted(&fetched);
        if fetched.is_ok() {
            note_tiles_arrived();
        }
        fetched
    }

    /// Whether the source couldn't be reached 3 times in a row (no answer, or too slow), and has
    /// answered since.
    pub fn unreachable(&self) -> bool {
        self.shared.failures_in_row.load(Ordering::SeqCst) >= FAILURES_UNREACHABLE
    }

    /// Waits until nothing is queued or being fetched.
    pub fn wait_idle_for_tests(&self) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut queue = self.shared.queue();
        while !queue.waiting.is_empty() || !queue.being_fetched.is_empty() {
            assert!(Instant::now() < deadline, "the fetcher stayed busy for a minute");
            queue = self.shared.done.wait_timeout(queue, Duration::from_millis(50)).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// The tiles waiting, the next first.
    #[cfg(feature = "test-hooks")]
    pub fn queued_for_test(&self) -> Vec<TileId> {
        self.shared.queue().waiting.iter().copied().collect()
    }

    /// Starts the four threads, or those of them that couldn't be started before: a thread the
    /// system wouldn't start is said, and tried again at the next [`Self::want`].
    fn start(&self) {
        let mut workers = self.shared.workers.lock().unwrap_or_else(PoisonError::into_inner);
        while *workers < MAP_MOST_REQUESTS {
            let shared = self.shared.clone();
            match std::thread::Builder::new().name(format!("map-tiles-{}", *workers)).spawn(move || shared.work()) {
                Ok(_) => *workers += 1,
                Err(error) => {
                    eprintln!("background map tiles: a fetching thread couldn't be started ({error}); {} of {MAP_MOST_REQUESTS} running", *workers);
                    break;
                }
            }
        }
    }
}

impl Drop for Fetcher {
    fn drop(&mut self) {
        // Under the queue's lock, so that no thread is between looking and waiting.
        let _queue = self.shared.queue();
        self.shared.closed.store(true, Ordering::SeqCst);
        self.shared.wanted.notify_all();
    }
}

impl Shared {
    /// A thread's work: the newest tile wanted, until the fetcher is let go.
    fn work(&self) {
        loop {
            let id = {
                let mut queue = self.queue();
                loop {
                    if self.closed.load(Ordering::SeqCst) {
                        return;
                    }
                    if let Some(id) = queue.waiting.pop_front() {
                        queue.being_fetched.insert(id);
                        break id;
                    }
                    queue = self.wanted.wait(queue).unwrap_or_else(PoisonError::into_inner);
                }
            };
            if self.cache.cached(id).is_none() {
                let fetched = self.fetch(id, &self.closed);
                self.counted(&fetched);
                match fetched {
                    Ok(_) => note_tiles_arrived(),
                    Err(NetFailure::Cancelled) => {}
                    Err(_) => {
                        self.queue().failed.insert(id, now());
                    }
                }
            }
            self.queue().being_fetched.remove(&id);
            self.done.notify_all();
        }
    }

    /// The tile `id` fetched, as one of the four requests, and put in the cache.
    fn fetch(&self, id: TileId, stop: &AtomicBool) -> Result<Vec<u8>, NetFailure> {
        let source = self.source(stop)?;
        let fetched = {
            let _request = self.request(stop)?;
            net::get_capped(&source.url(id), MAP_MOST_TILE_BYTES, TILE_TIME, "application/vnd.mapbox-vector-tile", stop)
        };
        let bytes = match fetched {
            Ok(bytes) => bytes,
            // No content: a tile with nothing in it.
            Err(NetFailure::Status(204)) => Vec::new(),
            Err(failure) => return Err(failure),
        };
        // Kept if it can be; used either way.
        let _ = self.cache.put(id, &bytes);
        Ok(bytes)
    }

    /// The source, got the first time it's needed, as one of the four requests. Once asking for
    /// it fails, it isn't asked for again for 60 s: the one kept in the cache's folder is used
    /// meanwhile, if there is one, and otherwise the tile fails as the TileJSON did.
    fn source(&self, stop: &AtomicBool) -> Result<TileSource, NetFailure> {
        let mut had = self.source.lock().unwrap_or_else(PoisonError::into_inner);
        let (source, failed) = &mut *had;
        if let Some(source) = source.as_ref() {
            return Ok(source.clone());
        }
        if let Some((at, failure)) = *failed
            && now().saturating_duration_since(at) < MAP_FAILED_WAIT
        {
            return self.cache.kept_source().ok_or(failure);
        }
        let got = {
            let _request = self.request(stop)?;
            TileSource::get_in(&self.cache, stop)
        };
        match got {
            Ok(got) => {
                *source = Some(got.clone());
                *failed = None;
                Ok(got)
            }
            Err(NetFailure::Cancelled) => Err(NetFailure::Cancelled),
            Err(failure) => {
                *failed = Some((now(), failure));
                self.cache.kept_source().ok_or(failure)
            }
        }
    }

    /// One of the four requests, once one is free, or `Cancelled` if `stop` is set first.
    fn request(&self, stop: &AtomicBool) -> Result<Request<'_>, NetFailure> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if stop.load(Ordering::SeqCst) {
                return Err(NetFailure::Cancelled);
            }
            if *open < MAP_MOST_REQUESTS {
                *open += 1;
                return Ok(Request { shared: self });
            }
            open = self.freed.wait_timeout(open, STOP_TICK).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Counts `fetched` towards the failures in a row to reach the source, or ends them. Only no
    /// answer, or one too slow, says the source can't be reached. Any answer says it can, whatever
    /// it was: a status that isn't 200, a tile too large, or a refusal, which follows an answer
    /// sending the app on to another host (an address refused before asking is never the
    /// source's, whose template was checked).
    fn counted(&self, fetched: &Result<Vec<u8>, NetFailure>) {
        match fetched {
            Err(NetFailure::Unreachable | NetFailure::TooSlow) => {
                self.failures_in_row.fetch_add(1, Ordering::SeqCst);
            }
            Err(NetFailure::Cancelled) => {}
            Ok(_) | Err(NetFailure::Status(_) | NetFailure::TooLarge | NetFailure::Refused) => self.failures_in_row.store(0, Ordering::SeqCst),
        }
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One of the four requests, given back when dropped.
struct Request<'a> {
    shared: &'a Shared,
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        *self.shared.open.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        self.shared.freed.notify_one();
    }
}

/// The time now, as the fetcher counts it: moved on by the tests' clock.
fn now() -> Instant {
    #[cfg(feature = "test-hooks")]
    {
        Instant::now() + *CLOCK_AHEAD.lock().unwrap_or_else(PoisonError::into_inner)
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        Instant::now()
    }
}

#[cfg(feature = "test-hooks")]
static CLOCK_AHEAD: Mutex<Duration> = Mutex::new(Duration::ZERO);

/// Moves the fetcher's clock on by `by`, for the whole process.
#[cfg(feature = "test-hooks")]
pub fn advance_clock_for_test(by: Duration) {
    *CLOCK_AHEAD.lock().unwrap_or_else(PoisonError::into_inner) += by;
}
