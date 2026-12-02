//! Fetching a background map's tiles: the source's TileJSON, the tiles themselves, at most four
//! requests at once, the newest first, and the disk cache they're kept in. Every server here is a
//! small HTTP/1.1 server of the test's own on 127.0.0.1; no test reaches the internet, and every
//! cache is in a scratch folder.

#[path = "support/server.rs"]
mod server;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use server::*;
use slides_engine::{MAP_TILES_FILE, MemoryFiles, PackedTiles, TileCache as _, TileId, tiles_changed};
use stagepack_studio::map_tiles::cache::DiskCache;
use stagepack_studio::map_tiles::fetcher::{Fetcher, advance_clock_for_test};
use stagepack_studio::map_tiles::source::{TEMPLATE_PREFIX, TILEJSON_URL, TileSource, set_tile_source_for_test};
use stagepack_studio::net::{self, NetFailure};

/// The source's version in the TileJSON the test servers give.
const VERSION: &str = "20261122_124456_pt";

/// The tests share the source's test hook and the test clock, so they go one at a time.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn no_stop() -> AtomicBool {
    AtomicBool::new(false)
}

/// The fixture's packed tiles: of central Oslo, at zooms 12 to 14, and every ancestor.
fn fixture() -> &'static PackedTiles {
    static PACKED: std::sync::OnceLock<PackedTiles> = std::sync::OnceLock::new();
    PACKED.get_or_init(|| {
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/tests/fixtures/basemap/area.pmtiles")).unwrap();
        let files = MemoryFiles::new(vec![(MAP_TILES_FILE.to_string(), bytes.into())]);
        PackedTiles::open(&files, MAP_TILES_FILE).unwrap()
    })
}

/// The tile of zoom `z` that holds 10.74 E, 59.93 N, in the fixture's area.
fn in_oslo(z: u8) -> TileId {
    let (lon, lat) = (10.74f64, 59.93f64.to_radians());
    let side = f64::from(1u32 << z);
    let x = ((lon + 180.0) / 360.0 * side) as u32;
    let y = ((1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * side) as u32;
    TileId { z, x, y }
}

/// The fixture's tiles, from zoom 0 to 14, along the line through Oslo, and the 4 children of
/// each of zooms 12 and 13: 23 tiles, all of them in the fixture.
fn fixture_tiles() -> Vec<TileId> {
    let mut tiles: Vec<TileId> = (0..=14).map(in_oslo).collect();
    tiles.extend(in_oslo(12).children());
    tiles.extend(in_oslo(13).children());
    tiles.sort();
    tiles.dedup();
    tiles.retain(|&id| fixture().covers(id));
    tiles
}

/// The path a tile is served at, as the TileJSON's template gives it.
fn tile_path(id: TileId) -> String {
    format!("/planet/{VERSION}/{}/{}/{}.pbf", id.z, id.x, id.y)
}

fn tile_of(path: &str) -> Option<TileId> {
    let rest = path.strip_prefix(&format!("/planet/{VERSION}/"))?.strip_suffix(".pbf")?;
    let mut parts = rest.split('/').map(|part| part.parse::<u32>().ok());
    let (z, x, y) = (parts.next()??, parts.next()??, parts.next()??);
    Some(TileId { z: z as u8, x, y })
}

/// The TileJSON a source at `base` gives, with `template`.
fn tilejson(template: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "tilejson": "3.0.0",
        "tiles": [template],
        "minzoom": 0,
        "maxzoom": 14,
        "attribution": "OpenFreeMap © OpenMapTiles Data from OpenStreetMap",
    }))
    .unwrap()
}

/// A source serving its TileJSON at `/planet`, and each tile `tile` answers for: by default,
/// the fixture's tile, or 404.
fn source_server(tile: impl Fn(TileId, &str) -> Option<Reply> + Send + Sync + 'static) -> Server {
    let base: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
    let server = Server::start({
        let base = base.clone();
        move |path| {
            if path == "/planet" {
                return ok(tilejson(&format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", base.get().unwrap())));
            }
            let Some(id) = tile_of(path) else { return Reply::Fixed(404, Vec::new(), b"not here".to_vec()) };
            tile(id, path).unwrap_or_else(|| match fixture().tile(id) {
                Some(bytes) => ok(bytes),
                None => Reply::Fixed(404, Vec::new(), b"not here".to_vec()),
            })
        }
    });
    base.set(server.base.clone()).unwrap();
    set_tile_source_for_test(&server.url("/planet"));
    server
}

fn fixture_server() -> Server {
    source_server(|_, _| None)
}

/// A cache in a scratch folder, with room to spare.
fn scratch_cache() -> (tempfile::TempDir, Arc<DiskCache>) {
    let folder = tempfile::tempdir().unwrap();
    let cache = Arc::new(DiskCache::in_folder(folder.path().join("map-tiles"), 64 << 20));
    (folder, cache)
}

/// How many requests `server` was sent for tiles, and for which.
fn tiles_asked(server: &Server) -> Vec<TileId> {
    server.heads.lock().unwrap().iter().filter_map(|head| head.first().and_then(|line| line.split(' ').nth(1)).and_then(tile_of)).collect()
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_tilejson_gives_the_template_and_version() {
    let _one = one_at_a_time();
    assert_eq!(TILEJSON_URL, "https://tiles.openfreemap.org/planet");
    assert_eq!(TEMPLATE_PREFIX, "https://tiles.openfreemap.org/");

    let server = fixture_server();
    let (_folder, cache) = scratch_cache();
    let source = TileSource::get_in(&cache, &no_stop()).unwrap();
    assert_eq!(source.template, format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", server.base));
    assert_eq!(source.version, VERSION);
    assert_eq!(source.url(TileId { z: 14, x: 8681, y: 4763 }), server.url(&format!("/planet/{VERSION}/14/8681/4763.pbf")));
    // It's kept in the cache's folder, for when the TileJSON can't be had, and keys the cache.
    assert_eq!(cache.kept_source(), Some(source.clone()));
    assert_eq!(cache.version().as_deref(), Some(VERSION));
    let again = DiskCache::in_folder(cache.folder().to_path_buf(), 64 << 20);
    assert_eq!(again.kept_source(), Some(source));
    assert_eq!(again.version().as_deref(), Some(VERSION));

    // OpenFreeMap's own, read as the app reads it.
    let official = TileSource::read(
        &tilejson("https://tiles.openfreemap.org/planet/20261122_124456_pt/{z}/{x}/{y}.pbf"),
        TEMPLATE_PREFIX,
    )
    .unwrap();
    assert_eq!(official.version, "20261122_124456_pt");
    assert_eq!(official.url(TileId { z: 3, x: 4, y: 2 }), "https://tiles.openfreemap.org/planet/20261122_124456_pt/3/4/2.pbf");

    // A TileJSON over 64 KB isn't read.
    let large = Server::start(|_| ok(vec![b' '; 64 * 1024 + 1]));
    set_tile_source_for_test(&large.url("/planet"));
    let (_folder, empty) = scratch_cache();
    assert_eq!(TileSource::get_in(&empty, &no_stop()), Err(NetFailure::TooLarge));
}

#[test]
fn a_template_on_another_host_is_refused_and_the_kept_one_used() {
    let _one = one_at_a_time();
    for template in [
        "https://tiles.openfreemap.org.example/planet/v1/{z}/{x}/{y}.pbf",
        "https://tiles.openfreemap.org@example.invalid/planet/v1/{z}/{x}/{y}.pbf",
        "http://tiles.openfreemap.org/planet/v1/{z}/{x}/{y}.pbf",
        "https://example.invalid/planet/v1/{z}/{x}/{y}.pbf",
        "https://tiles.openfreemap.org/planet/v1/{z}/{x}.pbf",
        "https://tiles.openfreemap.org/planet/v1/{z}/{y}/{y}.pbf",
        "https://tiles.openfreemap.org/{z}/{x}/{y}.pbf",
        "https://tiles.openfreemap.org/planet/../{z}/{x}/{y}.pbf",
        "https://tiles.openfreemap.org/planet/v1/{z}/{x}/{y}.pbf?key=1",
        "https://tiles.openfreemap.org/planet/v1/{z}/{x}/{y}.pbf#a",
        "https://tiles.openfreemap.org/planet/v 1/{z}/{x}/{y}.pbf",
        "https://tiles.openfreemap.org/planet\\v1/{z}/{x}/{y}.pbf",
    ] {
        assert_eq!(TileSource::read(&tilejson(template), TEMPLATE_PREFIX), None, "{template}");
    }
    assert_eq!(TileSource::read(b"<html>sign in</html>", TEMPLATE_PREFIX), None);
    assert_eq!(TileSource::read(br#"{"tiles": []}"#, TEMPLATE_PREFIX), None);

    // A good source, kept.
    let good = fixture_server();
    let (_folder, cache) = scratch_cache();
    let kept = TileSource::get_in(&cache, &no_stop()).unwrap();
    assert!(kept.template.starts_with(&good.base));

    // Then one whose template is on another host: the kept one is used, and nothing is asked of
    // the other host.
    let elsewhere = Server::start(|_| ok(b"tile".to_vec()));
    let other = Server::start({
        let template = format!("{}/planet/v2/{{z}}/{{x}}/{{y}}.pbf", elsewhere.base);
        move |_| ok(tilejson(&template))
    });
    set_tile_source_for_test(&other.url("/planet"));
    assert_eq!(TileSource::get_in(&cache, &no_stop()), Ok(kept.clone()));
    assert_eq!(cache.kept_source(), Some(kept));
    assert_eq!(elsewhere.hits.load(Ordering::SeqCst), 0);

    // With none kept, it's refused.
    let (_folder, empty) = scratch_cache();
    assert_eq!(TileSource::get_in(&empty, &no_stop()), Err(NetFailure::Refused));
    assert_eq!(empty.kept_source(), None);
}

#[test]
fn wanted_tiles_arrive_in_the_cache_and_bump_the_generation() {
    let _one = one_at_a_time();
    let server = fixture_server();
    let (_folder, cache) = scratch_cache();
    let tiles = fixture_tiles();
    assert!(tiles.len() >= 15, "{tiles:?}");
    // One is in the cache already: it's never fetched.
    let (held, wanted) = tiles.split_first().unwrap();
    cache.keep_source(&TileSource::read(&tilejson(&format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", server.base)), &format!("{}/", server.base)).unwrap()).unwrap();
    cache.put(*held, b"held already").unwrap();

    let fetcher = Fetcher::in_cache(cache.clone());
    let before = tiles_changed();
    fetcher.want(&tiles);
    fetcher.wait_idle_for_tests();
    assert!(tiles_changed() > before);
    for &id in wanted {
        assert_eq!(cache.cached(id), fixture().tile(id), "{id:?}");
    }
    assert_eq!(cache.cached(*held).as_deref(), Some(&b"held already"[..]));
    let mut asked = tiles_asked(&server);
    asked.sort();
    assert_eq!(asked, wanted.to_vec(), "each wanted tile once, and the held one never");
    // On disk, where the cache keeps them.
    let id = wanted[0];
    let file = cache.folder().join(VERSION).join(id.z.to_string()).join(id.x.to_string()).join(format!("{}.mvt", id.y));
    assert_eq!(std::fs::read(file).ok(), fixture().tile(id));

    // Wanted again, nothing more is asked.
    let hits = server.hits.load(Ordering::SeqCst);
    fetcher.want(&tiles);
    fetcher.wait_idle_for_tests();
    assert_eq!(server.hits.load(Ordering::SeqCst), hits);
    assert!(!fetcher.unreachable());
}

#[test]
fn at_most_4_requests_are_open_at_once() {
    let _one = one_at_a_time();
    let server = source_server(|id, _| Some(Reply::Late(Duration::from_millis(100), Box::new(ok(format!("{id:?}").into_bytes())))));
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    let wanted: Vec<TileId> = (0..24).map(|x| TileId { z: 10, x, y: 7 }).collect();
    fetcher.want(&wanted);
    // And packing, at the same time, through the same four.
    std::thread::scope(|scope| {
        for x in 0..4 {
            let fetcher = &fetcher;
            scope.spawn(move || fetcher.fetch_now(TileId { z: 11, x, y: 9 }, &no_stop()).unwrap());
        }
    });
    fetcher.wait_idle_for_tests();
    assert_eq!(tiles_asked(&server).len(), 28);
    assert_eq!(server.most_open.load(Ordering::SeqCst), 4);
}

#[test]
fn fetch_now_looks_in_the_cache_first_and_shares_the_4() {
    let _one = one_at_a_time();
    let gate = Arc::new(AtomicBool::new(false));
    let server = source_server({
        let gate = gate.clone();
        move |id, _| Some(Reply::Held(gate.clone(), Box::new(ok(format!("{id:?}").into_bytes()))))
    });
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());

    // A tile in the cache sends nothing, not even for the TileJSON.
    let held = TileId { z: 5, x: 1, y: 1 };
    cache.keep_source(&TileSource { template: format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", server.base), version: VERSION.into() }).unwrap();
    cache.put(held, b"held").unwrap();
    assert_eq!(fetcher.fetch_now(held, &no_stop()).unwrap(), b"held");
    assert_eq!(server.hits.load(Ordering::SeqCst), 0);

    // Four held requests take the four.
    fetcher.want(&(0..4).map(|x| TileId { z: 6, x, y: 1 }).collect::<Vec<_>>());
    until("the four held requests", || tiles_asked(&server).len() == 4);
    let asked = server.hits.load(Ordering::SeqCst);
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let now = scope.spawn(|| fetcher.fetch_now(TileId { z: 7, x: 3, y: 3 }, &no_stop()));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(server.hits.load(Ordering::SeqCst), asked, "it waits for one of the four");
        // A stop set while another waits is seen within a tick.
        let stopped = scope.spawn(|| {
            let result = fetcher.fetch_now(TileId { z: 7, x: 4, y: 3 }, &stop);
            (result, Instant::now())
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(!stopped.is_finished(), "it waits for one of the four");
        let stopped_at = Instant::now();
        stop.store(true, Ordering::SeqCst);
        let (result, ended) = stopped.join().unwrap();
        assert_eq!(result, Err(NetFailure::Cancelled));
        assert!(ended.saturating_duration_since(stopped_at) < Duration::from_millis(500), "{:?}", ended - stopped_at);
        assert_eq!(server.hits.load(Ordering::SeqCst), asked, "the stopped one asked nothing");
        gate.store(true, Ordering::SeqCst);
        assert_eq!(now.join().unwrap().unwrap(), format!("{:?}", TileId { z: 7, x: 3, y: 3 }).into_bytes());
    });
    fetcher.wait_idle_for_tests();
    assert_eq!(server.most_open.load(Ordering::SeqCst), 4);
    assert_eq!(tiles_asked(&server).len(), 5);
    // What it fetched is in the cache.
    assert!(cache.cached(TileId { z: 7, x: 3, y: 3 }).is_some());
}

#[test]
fn the_newest_requests_go_first_and_the_queue_keeps_256() {
    let _one = one_at_a_time();
    let gate = Arc::new(AtomicBool::new(false));
    let server = source_server({
        let gate = gate.clone();
        move |id, _| Some(Reply::Held(gate.clone(), Box::new(ok(format!("{id:?}").into_bytes()))))
    });
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    let blockers: Vec<TileId> = (0..4).map(|x| TileId { z: 8, x, y: 0 }).collect();
    fetcher.want(&blockers);
    until("the four held requests", || tiles_asked(&server).len() == 4);

    // 300 wanted at once: the first are the most wanted, and the 256 first are kept.
    let older: Vec<TileId> = (0..300).map(|x| TileId { z: 12, x, y: 5 }).collect();
    fetcher.want(&older);
    assert_eq!(fetcher.queued_for_test(), older[..256].to_vec());
    // Then one more, newer: it goes first, and the oldest of the rest goes.
    let newest = TileId { z: 13, x: 1, y: 1 };
    fetcher.want(&[newest]);
    let mut expected = vec![newest];
    expected.extend_from_slice(&older[..255]);
    assert_eq!(fetcher.queued_for_test(), expected);
    // One wanted again goes first again, and isn't there twice.
    fetcher.want(&[older[100]]);
    assert_eq!(fetcher.queued_for_test()[0], older[100]);
    assert_eq!(fetcher.queued_for_test().len(), 256);
    // One being fetched isn't queued again.
    fetcher.want(&blockers[..1]);
    assert!(!fetcher.queued_for_test().contains(&blockers[0]));

    gate.store(true, Ordering::SeqCst);
    fetcher.wait_idle_for_tests();
    let asked = tiles_asked(&server);
    assert_eq!(asked.len(), 4 + 256);
    assert_eq!(&asked[..4].iter().copied().collect::<std::collections::BTreeSet<_>>(), &blockers.iter().copied().collect());
    // The next are the newest, in whatever order the four threads came to them.
    let next: std::collections::BTreeSet<TileId> = asked[4..10].iter().copied().collect();
    assert!(next.contains(&older[100]) && next.contains(&newest), "{next:?}");
    for dropped in &older[255..] {
        assert!(!asked.contains(dropped), "{dropped:?} was dropped from the queue");
    }
}

#[test]
fn a_failed_tile_is_not_asked_again_within_60_s() {
    let _one = one_at_a_time();
    let failing = TileId { z: 9, x: 2, y: 2 };
    let server = source_server(move |id, _| (id == failing).then(|| Reply::Fixed(503, Vec::new(), b"busy".to_vec())));
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    let asked = || tiles_asked(&server).iter().filter(|&&id| id == failing).count();

    fetcher.want(&[failing]);
    fetcher.wait_idle_for_tests();
    assert_eq!(asked(), 1);
    assert_eq!(cache.cached(failing), None);

    fetcher.want(&[failing]);
    fetcher.wait_idle_for_tests();
    advance_clock_for_test(Duration::from_secs(59));
    fetcher.want(&[failing]);
    fetcher.wait_idle_for_tests();
    assert_eq!(asked(), 1, "not again within 60 s");
    assert!(fetcher.queued_for_test().is_empty());

    advance_clock_for_test(Duration::from_secs(2));
    fetcher.want(&[failing]);
    fetcher.wait_idle_for_tests();
    assert_eq!(asked(), 2, "again after 60 s");
}

#[test]
fn a_redirect_to_another_host_and_a_private_address_are_refused() {
    let _one = one_at_a_time();
    let elsewhere = Server::start(|_| ok(b"tile".to_vec()));
    // The other host is one a test allowed for plain http, so only the redirect rule refuses it.
    net::allow_loopback_for_test(&elsewhere.base);
    let to_elsewhere = TileId { z: 10, x: 1, y: 1 };
    let to_private = TileId { z: 10, x: 2, y: 1 };
    let to_loopback = TileId { z: 10, x: 3, y: 1 };
    let to_here = TileId { z: 10, x: 4, y: 1 };
    let moved = TileId { z: 10, x: 5, y: 1 };
    let base: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
    let server = source_server({
        let (elsewhere, base) = (elsewhere.base.clone(), base.clone());
        move |id, path| {
            if id == to_elsewhere {
                Some(redirect(&format!("{elsewhere}{path}")))
            } else if id == to_private {
                Some(redirect("https://192.168.1.1/tile.pbf"))
            } else if id == to_loopback {
                Some(redirect("https://[::1]/tile.pbf"))
            } else if id == to_here {
                Some(redirect(&format!("{}{}", base.get().unwrap(), tile_path(moved))))
            } else if id == moved {
                Some(ok(b"moved here".to_vec()))
            } else {
                None
            }
        }
    });
    base.set(server.base.clone()).unwrap();
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    for id in [to_elsewhere, to_private, to_loopback] {
        assert_eq!(fetcher.fetch_now(id, &no_stop()), Err(NetFailure::Refused), "{id:?}");
        assert_eq!(cache.cached(id), None);
    }
    assert_eq!(elsewhere.hits.load(Ordering::SeqCst), 0);
    // A redirect on the same host is followed.
    assert_eq!(fetcher.fetch_now(to_here, &no_stop()).unwrap(), b"moved here");

    // And asked directly, an address on this computer or a private network, or plain http a
    // test didn't allow, is refused before anything is sent.
    let unallowed = Server::start(|_| ok(b"tile".to_vec()));
    let requests = net::requests_for_test();
    for url in ["https://10.0.0.1/tile.pbf", "https://localhost/tile.pbf", "https://127.1/tile.pbf", &unallowed.url("/tile.pbf")] {
        assert_eq!(net::get_capped(url, 1024, Duration::from_secs(5), "*/*", &no_stop()), Err(NetFailure::Refused), "{url}");
    }
    assert_eq!(net::requests_for_test(), requests);
    assert_eq!(unallowed.hits.load(Ordering::SeqCst), 0);
}

#[test]
fn a_tile_over_2_mb_is_refused() {
    let _one = one_at_a_time();
    let large = TileId { z: 11, x: 1, y: 1 };
    let endless = TileId { z: 11, x: 2, y: 1 };
    let largest = TileId { z: 11, x: 3, y: 1 };
    let server = source_server(move |id, _| {
        if id == large {
            Some(ok(vec![7u8; (2 << 20) + 1]))
        } else if id == endless {
            Some(Reply::Endless)
        } else if id == largest {
            Some(ok(vec![7u8; 2 << 20]))
        } else {
            None
        }
    });
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    for id in [large, endless] {
        assert_eq!(fetcher.fetch_now(id, &no_stop()), Err(NetFailure::TooLarge), "{id:?}");
        assert_eq!(cache.cached(id), None);
    }
    assert_eq!(fetcher.fetch_now(largest, &no_stop()).map(|bytes| bytes.len()), Ok(2 << 20));
    drop(server);
}

#[test]
fn the_disk_cache_drops_other_versions_then_the_oldest_past_its_limit() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("map-tiles");
    // An older version's tile, left from before.
    let old = root.join("20250101_000000_pt").join("14").join("1");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("1.mvt"), vec![1u8; 400]).unwrap();

    let cache = DiskCache::in_folder(root.clone(), 1000);
    let source = TileSource { template: "https://tiles.openfreemap.org/planet/v2/{z}/{x}/{y}.pbf".into(), version: "v2".into() };
    cache.keep_source(&source).unwrap();
    let tile = |x: u32| TileId { z: 14, x, y: 3 };
    let file = |x: u32| root.join("v2").join("14").join(x.to_string()).join("3.mvt");
    let aged = |x: u32, seconds_ago: u64| {
        let file = std::fs::OpenOptions::new().write(true).open(file(x)).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(seconds_ago)).unwrap();
    };

    // A miss, then the tile put: it's found.
    assert_eq!(cache.cached(tile(1)), None);
    cache.put(tile(1), &[1u8; 300]).unwrap();
    assert_eq!(cache.cached(tile(1)), Some(vec![1u8; 300]));
    aged(1, 300);
    cache.put(tile(2), &[2u8; 300]).unwrap();
    aged(2, 200);
    // 1,000 bytes: within the limit, so nothing goes.
    assert!(old.join("1.mvt").exists());

    // Past it: the other version goes first.
    cache.put(tile(3), &[3u8; 300]).unwrap();
    aged(3, 100);
    assert!(!root.join("20250101_000000_pt").exists());
    assert!(file(1).exists() && file(2).exists() && file(3).exists());

    // Then the least recently used: 1 was just used, so 2 goes.
    assert!(cache.cached(tile(1)).is_some());
    cache.put(tile(4), &[4u8; 300]).unwrap();
    assert!(!file(2).exists());
    assert!(file(1).exists() && file(3).exists() && file(4).exists());
    assert_eq!(cache.cached(tile(2)), None);
    assert!(root.join("source.json").exists(), "the kept source is never dropped");

    // Written atomically: nothing half-written is left beside them.
    for entry in walk(&root) {
        let name = entry.file_name().unwrap().to_string_lossy().into_owned();
        assert!(!name.starts_with('.') && (name.ends_with(".mvt") || name == "source.json"), "{entry:?}");
    }

    // Opened again, it counts what's there, and keeps within its limit.
    let again = DiskCache::in_folder(root.clone(), 700);
    again.put(tile(5), &[5u8; 100]).unwrap();
    let total: u64 = walk(&root).iter().filter(|path| path.extension().is_some_and(|ext| ext == "mvt")).map(|path| std::fs::metadata(path).unwrap().len()).sum();
    assert!(total <= 700, "{total}");
    assert!(file(5).exists());
}

fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        if entry.file_type().unwrap().is_dir() {
            found.extend(walk(&entry.path()));
        } else {
            found.push(entry.path());
        }
    }
    found
}

#[test]
fn requests_carry_only_user_agent_and_accept() {
    let _one = one_at_a_time();
    let server = fixture_server();
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    fetcher.want(&fixture_tiles()[..3]);
    fetcher.wait_idle_for_tests();
    let heads = server.heads.lock().unwrap().clone();
    assert_eq!(heads.len(), 4, "the TileJSON and three tiles: {heads:?}");
    for head in heads {
        let (request, fields) = head.split_first().unwrap();
        assert!(request.starts_with("GET /planet") && request.ends_with(" HTTP/1.1") && !request.contains('?'), "{request}");
        let mut names = Vec::new();
        for field in fields {
            let (name, value) = field.split_once(':').unwrap();
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            match name.as_str() {
                "user-agent" => assert_eq!(value, concat!("stagepack-studio/", env!("CARGO_PKG_VERSION"))),
                "accept" => assert!(!value.is_empty()),
                // The framing HTTP itself needs.
                "host" => assert_eq!(value, server.base.trim_start_matches("http://")),
                "connection" => {}
                _ => panic!("a field the request needn't carry: {field}"),
            }
            names.push(name);
        }
        assert!(names.contains(&"user-agent".to_string()) && names.contains(&"accept".to_string()), "{head:?}");
    }
}

#[test]
fn three_failures_in_a_row_say_unreachable_until_one_works() {
    let _one = one_at_a_time();
    let failing: Vec<TileId> = (0..3).map(|x| TileId { z: 9, x, y: 4 }).collect();
    let server = source_server({
        let failing = failing.clone();
        move |id, _| failing.contains(&id).then_some(Reply::Close)
    });
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    for (n, id) in failing.iter().enumerate() {
        assert!(!fetcher.unreachable(), "after {n}");
        fetcher.want(&[*id]);
        fetcher.wait_idle_for_tests();
    }
    assert!(fetcher.unreachable());
    // A good one says it's back.
    fetcher.want(&[in_oslo(0)]);
    fetcher.wait_idle_for_tests();
    assert!(!fetcher.unreachable());
    assert!(cache.cached(in_oslo(0)).is_some());

    // A source that's gone: refused connections count as well.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    set_tile_source_for_test(&format!("http://127.0.0.1:{port}/planet"));
    let (_folder, cache) = scratch_cache();
    let gone = Fetcher::in_cache(cache);
    for x in 0..3 {
        gone.want(&[TileId { z: 4, x, y: 4 }]);
        gone.wait_idle_for_tests();
    }
    assert!(gone.unreachable());
    drop(server);
}

#[test]
fn answers_that_are_not_tiles_do_not_say_unreachable() {
    let _one = one_at_a_time();
    let closing: Vec<TileId> = (0..3).map(|x| TileId { z: 9, x, y: 6 }).collect();
    let missing: Vec<TileId> = (0..3).map(|x| TileId { z: 9, x, y: 5 }).collect();
    let server = source_server({
        let (closing, missing) = (closing.clone(), missing.clone());
        move |id, _| {
            if closing.contains(&id) {
                Some(Reply::Close)
            } else if missing.contains(&id) {
                Some(Reply::Fixed(404, Vec::new(), b"Not Found".to_vec()))
            } else {
                None
            }
        }
    });
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    // Three 404s in a row: the source answered each time.
    for id in &missing {
        fetcher.want(&[*id]);
        fetcher.wait_idle_for_tests();
    }
    assert!(!fetcher.unreachable());
    assert_eq!(tiles_asked(&server).len(), 3);
    // Two with no answer, then a 404: the answer ends the run.
    for id in &closing[..2] {
        fetcher.want(&[*id]);
        fetcher.wait_idle_for_tests();
    }
    assert!(!fetcher.unreachable());
    assert_eq!(fetcher.fetch_now(TileId { z: 9, x: 7, y: 5 }, &no_stop()), Err(NetFailure::Status(404)));
    fetcher.want(&closing[2..]);
    fetcher.wait_idle_for_tests();
    assert_eq!(tiles_asked(&server).len(), 3 + 3 + 1);
    assert!(!fetcher.unreachable(), "only one without an answer since the last answer");
}

#[test]
fn a_failing_tilejson_is_asked_once_a_minute_and_the_kept_source_used_meanwhile() {
    let _one = one_at_a_time();
    let busy = Arc::new(AtomicBool::new(true));
    let base: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
    let server = Server::start({
        let (base, busy) = (base.clone(), busy.clone());
        move |path| {
            if path == "/planet" {
                if busy.load(Ordering::SeqCst) {
                    return Reply::Fixed(503, Vec::new(), b"busy".to_vec());
                }
                return ok(tilejson(&format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", base.get().unwrap())));
            }
            let Some(id) = tile_of(path) else { return Reply::Fixed(404, Vec::new(), b"not here".to_vec()) };
            match fixture().tile(id) {
                Some(bytes) => ok(bytes),
                None => Reply::Fixed(404, Vec::new(), b"not here".to_vec()),
            }
        }
    });
    base.set(server.base.clone()).unwrap();
    set_tile_source_for_test(&server.url("/planet"));
    let tilejson_asked = || server.heads.lock().unwrap().iter().filter(|head| head.first().is_some_and(|line| line.starts_with("GET /planet "))).count();
    let tiles = fixture_tiles();

    // With no source kept, every tile fails, but the TileJSON is asked for once.
    let (_folder, cache) = scratch_cache();
    let fetcher = Fetcher::in_cache(cache.clone());
    for &id in &tiles[..8] {
        fetcher.want(&[id]);
        fetcher.wait_idle_for_tests();
    }
    assert_eq!(tilejson_asked(), 1, "asked once for eight tiles");
    assert!(tiles_asked(&server).is_empty());

    // With a source kept, it's used meanwhile.
    let (_kept_folder, kept) = scratch_cache();
    kept.keep_source(&TileSource { template: format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", server.base), version: VERSION.into() }).unwrap();
    let with_kept = Fetcher::in_cache(kept.clone());
    with_kept.want(&tiles[..8]);
    with_kept.wait_idle_for_tests();
    assert_eq!(tilejson_asked(), 2, "its own first ask");
    assert!(tiles[..8].iter().all(|&id| kept.cached(id).is_some()), "the kept source's tiles arrive");
    with_kept.want(&tiles[8..14]);
    with_kept.wait_idle_for_tests();
    assert_eq!(tilejson_asked(), 2, "not again within 60 s");

    // A minute on, it's asked for again, and once it answers, it's used.
    advance_clock_for_test(Duration::from_secs(61));
    busy.store(false, Ordering::SeqCst);
    fetcher.want(&tiles[14..17]);
    fetcher.wait_idle_for_tests();
    assert_eq!(tilejson_asked(), 3);
    assert!(tiles[14..17].iter().all(|&id| cache.cached(id).is_some()));
    fetcher.want(&tiles[17..]);
    fetcher.wait_idle_for_tests();
    assert_eq!(tilejson_asked(), 3, "kept once had");
}
