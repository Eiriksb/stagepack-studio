//! *Pack for travel* takes a talk's background maps along: the tiles each map with a background
//! shows at each of its views, and their ancestors, written as `assets/basemap.pmtiles`, which the
//! show then draws from with the network gone. A pack over OpenFreeMap's rule (3,000 tiles, 50 MB),
//! a tile that fails and a Cancel each leave every file of the talk byte for byte as it was. Every
//! server is a small HTTP/1.1 server of the test's own on 127.0.0.1, every cache, data and scratch
//! folder a scratch one: no test reaches the internet, or the app's own folders.
#![cfg(unix)]

#[path = "support/engine.rs"]
mod engine_support;
#[path = "support/server.rs"]
mod server;
#[path = "support/show.rs"]
#[allow(dead_code)]
mod show;
#[path = "support/typing.rs"]
mod typing;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Action, Entity, TestAppContext};
use server::*;
use slides_engine::{Deck, FolderFiles, Fonts, MAP_TILES_FILE, MapView, MemoryFiles, PackedTiles, TalkFiles as _, TileId, tiles_seen};
use stagepack_studio::demo::ask::{DEMO_ASK_ID, DEMO_YES_ID};
use stagepack_studio::demo::engine;
use stagepack_studio::demo::jobs::{NO_RECIPE, PACKED};
use stagepack_studio::demo::recipe::{Recipe, STOPPED};
use stagepack_studio::document::Document;
use stagepack_studio::live_terminal::RunPermissions;
use stagepack_studio::map_tiles::ask::{MAP_TILES_ALLOW_ID, MAP_TILES_ASK_ID, MAP_TILES_NOT_NOW_ID};
use stagepack_studio::map_tiles::cache::DiskCache;
use stagepack_studio::map_tiles::pack::{
    PACK_SAVE_FIRST, PACK_TILE_FAILED, PACK_TOO_LARGE, PackPlace, needed, pack_tiles, pack_too_many, packed_maps, tiles_for,
};
use stagepack_studio::map_tiles::permission::TilePermissions;
use stagepack_studio::map_tiles::source::{TileSource, set_tile_source_for_test};
use stagepack_studio::map_tiles::{TilesAnswer, use_tiles_for_test};
use stagepack_studio::slide_canvas::SlideCanvas;
use stagepack_studio::workspace_view::{CANCEL_PROGRESS_ID, FILE_MENU_ID, Meter, PACK_DEMO_ITEM_ID, PREPARE_DEMO_ITEM_ID, PROGRESS_ID, PackDemo, RESET_DEMO_ITEM_ID};

use show::{rehearse, until_in};
use typing::*;

/// The source's version in the TileJSON the test servers give.
const VERSION: &str = "20261122_124456_pt";

/// The light background's land: what a map with a background shows where it has no tiles.
const LIGHT_LAND: [u8; 3] = [0xf6, 0xf6, 0xf4];

/// The tests share the source's test hook, the fetcher, the stand-in engine and the environment,
/// so they go one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The fixture's packed tiles: of a harbour, at zooms 12 to 14, and every ancestor.
fn fixture_bytes() -> &'static [u8] {
    static BYTES: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    BYTES.get_or_init(|| std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/tests/fixtures/basemap/area.pmtiles")).unwrap())
}

fn fixture() -> &'static PackedTiles {
    static PACKED: std::sync::OnceLock<PackedTiles> = std::sync::OnceLock::new();
    PACKED.get_or_init(|| {
        let files = MemoryFiles::new(vec![(MAP_TILES_FILE.to_string(), fixture_bytes().to_vec().into())]);
        PackedTiles::open(&files, MAP_TILES_FILE).unwrap()
    })
}

fn tile_of(path: &str) -> Option<TileId> {
    let rest = path.strip_prefix(&format!("/planet/{VERSION}/"))?.strip_suffix(".pbf")?;
    let mut parts = rest.split('/').map(|part| part.parse::<u32>().ok());
    let (z, x, y) = (parts.next()??, parts.next()??, parts.next()??);
    Some(TileId { z: z as u8, x, y })
}

fn tilejson(template: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "tilejson": "3.0.0", "tiles": [template], "minzoom": 0, "maxzoom": 14 })).unwrap()
}

/// What each test has of its own: its turn, a scratch folder holding its data and cache folders,
/// the source's server, and the cache tiles are looked for and fetched into.
struct Around {
    _turn: MutexGuard<'static, ()>,
    scratch: tempfile::TempDir,
    server: Server,
    cache: Arc<DiskCache>,
    /// Set to let go of answers held back.
    release: Arc<AtomicBool>,
}

impl Drop for Around {
    fn drop(&mut self) {
        self.release.store(true, Ordering::SeqCst);
    }
}

/// A test's surroundings, its source answering each tile as `tile` says: by default, the
/// fixture's tile, or no content, a tile with nothing in it.
fn around_with(tile: impl Fn(TileId, &Arc<AtomicBool>) -> Option<Reply> + Send + Sync + 'static) -> Around {
    let turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let scratch = tempfile::tempdir().unwrap();
    // SAFETY: the tests here take their turn on `ONE_AT_A_TIME`.
    unsafe {
        std::env::set_var("XDG_DATA_HOME", scratch.path().join("data"));
        std::env::set_var("XDG_CACHE_HOME", scratch.path().join("cache"));
    }
    std::fs::create_dir_all(scratch.path().join("demo-scratch")).unwrap();
    stagepack_studio::demo::recipe::use_scratch_for_tests(Some(scratch.path().join("demo-scratch")));
    let release = Arc::new(AtomicBool::new(false));
    let base: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
    let server = Server::start({
        let (base, release) = (base.clone(), release.clone());
        move |path| {
            if path == "/planet" {
                return ok(tilejson(&format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", base.get().unwrap())));
            }
            let Some(id) = tile_of(path) else { return Reply::Fixed(404, Vec::new(), b"not here".to_vec()) };
            tile(id, &release).unwrap_or_else(|| match fixture().tile(id) {
                Some(bytes) => ok(bytes),
                None => Reply::Fixed(204, Vec::new(), Vec::new()),
            })
        }
    });
    base.set(server.base.clone()).unwrap();
    set_tile_source_for_test(&server.url("/planet"));
    let cache = Arc::new(DiskCache::in_folder(scratch.path().join("cache/stagepack-studio/map-tiles"), 512 << 20));
    use_tiles_for_test(cache.clone());
    Around { _turn: turn, scratch, server, cache, release }
}

fn around() -> Around {
    around_with(|_, _| None)
}

impl Around {
    fn permissions(&self) -> PathBuf {
        self.scratch.path().join("data/stagepack-studio/map-permissions.json")
    }

    /// Every tile the server was asked for, in order.
    fn tiles_asked(&self) -> Vec<TileId> {
        self.server.heads.lock().unwrap().iter().filter_map(|head| head.first().and_then(|line| line.split(' ').nth(1)).and_then(tile_of)).collect()
    }

    fn hits(&self) -> usize {
        self.server.hits.load(Ordering::SeqCst)
    }
}

/// The map of the harbour: a light background, not loaded online, so that only a pack fetches.
const BACKGROUND: &str = "basemap=\"light\"";
const W: f64 = 960.0;
const H: f64 = 540.0;

fn map_tag(attrs: &str) -> String {
    format!("<Map src=\"assets/places.geojson\" {attrs} center=\"59.93 10.74\" zoom=\"13\" x=\"480\" y=\"270\" w=\"960\" h=\"540\" />")
}

/// A talk whose first slide is a map with `attrs`, and whose second is plain.
fn map_talk(attrs: &str) -> String {
    format!("{}\n\n---\n\n# Two\n", map_tag(attrs))
}

/// The map's views: its start, and those `views` gives.
const VIEWS: &str = "views=\"59.92 10.73 12; 59.94 10.75 14\"";

fn views() -> Vec<MapView> {
    let view = |lat: f64, lon: f64, zoom: f64| MapView { lat, lon, zoom, turn: 0.0, tilt: 0.0 };
    vec![view(59.93, 10.74, 13.0), view(59.92, 10.73, 12.0), view(59.94, 10.75, 14.0)]
}

/// The map's data: one small made-up square by the harbour.
fn places() -> String {
    let (lon, lat, half) = (10.735, 59.925, 0.001);
    let ring = [(lon - half, lat - half), (lon + half, lat - half), (lon + half, lat + half), (lon - half, lat + half), (lon - half, lat - half)];
    let ring: Vec<String> = ring.iter().map(|(x, y)| format!("[{x},{y}]")).collect();
    format!(r#"{{"type":"FeatureCollection","features":[{{"type":"Feature","properties":{{"name":"Pier Shed"}},"geometry":{{"type":"Polygon","coordinates":[[{}]]}}}}]}}"#, ring.join(","))
}

/// Writes the talk `source` into `folder`, with its data, and the fixture as its packed tiles if
/// `packed`.
fn write_talk(folder: &Path, source: &str, packed: bool) {
    std::fs::write(folder.join("slides.md"), source).unwrap();
    std::fs::create_dir_all(folder.join("assets")).unwrap();
    std::fs::write(folder.join("assets/places.geojson"), places()).unwrap();
    if packed {
        std::fs::write(folder.join(MAP_TILES_FILE), fixture_bytes()).unwrap();
    }
}

/// Has the window of `typing` keep its yes in the test's data folder.
fn kept_in(cx: &mut TestAppContext, typing: &Typing, around: &Around) {
    let permissions = TilePermissions::load(around.permissions());
    typing.view.update(cx, |view, cx| view.set_tile_permissions_for_test(permissions, cx));
    let runs = RunPermissions::load(around.scratch.path().join("terminal-permissions.json"));
    typing.view.update(cx, |view, _| view.set_run_permissions_for_test(runs));
}

/// The talk `source` in a folder of its own, opened in a window.
fn open_talk(cx: &mut TestAppContext, around: &Around, source: &str, packed: bool) -> Typing {
    let folder = tempfile::tempdir().unwrap();
    write_talk(folder.path(), source, packed);
    let typing = open_folder(cx, folder, None);
    kept_in(cx, &typing, around);
    typing
}

/// The talk `source` packed into `talk.sptx`, opened in a window: its folder holds the file.
fn open_packed_talk(cx: &mut TestAppContext, around: &Around, source: &str, packed: bool) -> Typing {
    let dir = tempfile::tempdir().unwrap();
    let unpacked = dir.path().join("talk");
    std::fs::create_dir_all(&unpacked).unwrap();
    write_talk(&unpacked, source, packed);
    let file = dir.path().join("talk.sptx");
    slides_engine::pack_folder(&unpacked, &file, "test").unwrap();
    let talk = Document::open_packed(&file, Fonts::bundled_only()).unwrap();
    let typing = open_document(cx, talk, dir, file, |_, _| {});
    kept_in(cx, &typing, around);
    typing
}

/// Every file under `folder`, and its bytes.
fn every_file(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(at: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
            } else {
                found.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(folder, &mut found);
    found
}

fn says_yes(cx: &mut TestAppContext, typing: &Typing) {
    typing.document(cx).update(cx, |document, _| document.set_tiles_answer(TilesAnswer::Allowed));
}

fn dispatch(typing: &Typing, cx: &mut TestAppContext, action: impl Action) {
    typing.with_window(cx, |window, cx| window.dispatch_action(action.boxed_clone(), cx));
    typing.settle(cx);
}

fn showing(typing: &Typing, cx: &mut TestAppContext, id: &'static str) -> bool {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|found| found.visible())
    })
}

/// Lets real time and the test clock pass, drawing, until `done` or `seconds` run out.
fn until(typing: &Typing, cx: &mut TestAppContext, seconds: u64, mut done: impl FnMut(&Typing, &mut TestAppContext) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        typing.settle(cx);
        if done(typing, cx) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
    }
}

/// Waits for the work to end, and says what the status line says then.
fn done(typing: &Typing, cx: &mut TestAppContext) -> String {
    assert!(until(typing, cx, 60, |t, cx| !showing(t, cx, PROGRESS_ID) && t.status(cx).is_some()), "the work ends");
    typing.status(cx).unwrap_or_default()
}

/// *Pack for travel*, with the yes already had, to its end: what it said.
fn pack(typing: &Typing, cx: &mut TestAppContext) -> String {
    dispatch(typing, cx, PackDemo);
    done(typing, cx)
}

fn item_label(typing: &Typing, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click(FILE_MENU_ID, cx);
        window.render_frame(cx);
        let found = window.try_find(id).and_then(|item| item.label().map(str::to_string));
        window.click(FILE_MENU_ID, cx);
        found
    })
}

/// The tiles the rule says `views` of a box `W` by `H` need, worked out view by view, each zoom
/// listed whole: each view at a pixel a unit, its box grown by half on each side, at its tile
/// zoom and one either side; and every ancestor. For views at whole zooms.
fn by_the_rule(views: &[MapView]) -> BTreeSet<TileId> {
    let mut tiles = BTreeSet::new();
    for view in views {
        for step in [-1.0f64, 0.0, 1.0] {
            let zoom = view.zoom + step;
            if !(0.0..=14.0).contains(&zoom) {
                continue;
            }
            let grow = step.exp2();
            let at = MapView { zoom, ..*view };
            tiles.extend(tiles_seen(at, (2.0 * W * grow) as u32, (2.0 * H * grow) as u32, 1.0));
        }
    }
    for tile in tiles.clone() {
        let mut at = tile.parent();
        while let Some(parent) = at {
            tiles.insert(parent);
            at = parent.parent();
        }
    }
    tiles
}

/// The tiles the talk `source` in `folder` needs, as [`tiles_for`] finds them.
fn tiles_of_talk(folder: &Path, source: &str) -> Vec<TileId> {
    let mut deck = Deck::open(Box::new(FolderFiles::new(folder.to_path_buf())), Fonts::bundled_only(), source.to_string());
    tiles_for(&mut deck)
}

/// How much of `pixels`, BGRA, `w` wide, within `area`, isn't the light background's land.
fn not_land(pixels: &[u8], w: usize, area: (usize, usize, usize, usize)) -> f32 {
    let (x0, y0, aw, ah) = area;
    let (mut other, mut all) = (0, 0);
    for y in (y0..y0 + ah).step_by(4) {
        for x in (x0..x0 + aw).step_by(4) {
            let at = (y * w + x) * 4;
            let Some(pixel) = pixels.get(at..at + 4) else { continue };
            all += 1;
            if [pixel[2], pixel[1], pixel[0]].iter().zip(LIGHT_LAND).any(|(a, b)| a.abs_diff(b) > 3) {
                other += 1;
            }
        }
    }
    other as f32 / all.max(1) as f32
}

/// How much of the live frame of the first map `canvas` draws isn't the background's land.
fn frame_not_land(cx: &TestAppContext, canvas: &Entity<SlideCanvas>) -> f32 {
    let Some((Some(frame), _)) = cx.read(|cx| canvas.read(cx).map_pictures()).into_iter().next() else { return 0.0 };
    let size = frame.size(0);
    let (w, h) = (size.width.0 as usize, size.height.0 as usize);
    let bytes = frame.as_bytes(0).expect("one frame");
    not_land(bytes, w, (w / 20, h / 20, w * 18 / 20, h * 15 / 20))
}

/// The packed file of the talk whose files are `files`, opened.
fn packed_in(files: &dyn slides_engine::TalkFiles) -> PackedTiles {
    PackedTiles::open(files, MAP_TILES_FILE).expect("the talk has packed background maps")
}

// What's packed.

#[gpui_kit::test]
fn pack_writes_basemap_pmtiles_covering_each_view_and_its_ancestors(cx: &mut TestAppContext) {
    let around = around();
    let source = map_talk(&format!("{BACKGROUND} {VIEWS}"));
    let typing = open_talk(cx, &around, &source, false);
    let folder = typing._folder.path().to_path_buf();
    // The rule, worked out here view by view, is what's found to pack.
    let expected = by_the_rule(&views());
    let found = tiles_of_talk(&folder, &source);
    assert_eq!(found.iter().copied().collect::<BTreeSet<_>>(), expected);
    assert!(found.windows(2).all(|pair| pair[0] < pair[1]), "sorted, each once");
    let files = FolderFiles::new(folder.clone());
    let maps = {
        let mut deck = Deck::open(Box::new(FolderFiles::new(folder.clone())), Fonts::bundled_only(), source.clone());
        stagepack_studio::map_tiles::pack::background_maps(&mut deck)
    };
    assert_eq!(needed(&maps, &files).count, expected.len() as u64, "counted, not listed, the same");
    // Two tiles are in the cache already: they're used, never fetched.
    let cached: Vec<TileId> = expected.iter().copied().filter(|&id| fixture().tile(id).is_some()).take(2).collect();
    assert_eq!(cached.len(), 2);
    let template = format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", around.server.base);
    around.cache.keep_source(&TileSource { template, version: VERSION.to_string() }).unwrap();
    for &id in &cached {
        around.cache.put(id, &fixture().tile(id).unwrap()).unwrap();
    }

    says_yes(cx, &typing);
    let said = pack(&typing, cx);
    let written = std::fs::read(folder.join(MAP_TILES_FILE)).expect("assets/basemap.pmtiles is written");
    assert_eq!(said, packed_maps(written.len() as u64));
    assert!(said.starts_with("Packed ") && said.ends_with(" of background maps."), "{said}");
    let packed = packed_in(&files);
    for &id in &expected {
        assert!(packed.covers(id), "{id:?} is packed");
        let stored = packed.tile(id).unwrap();
        assert_eq!(&stored[..2], &[0x1f, 0x8b], "every tile is stored gzipped");
    }
    // A fixture tile reads back as it came.
    let one = cached[0];
    assert_eq!(slides_engine::read_tile(&packed.tile(one).unwrap(), one).unwrap(), slides_engine::read_tile(&fixture().tile(one).unwrap(), one).unwrap());
    // Nothing beyond the rule: every tile written was asked for or cached.
    let asked: Vec<TileId> = around.tiles_asked();
    let asked_set: BTreeSet<TileId> = asked.iter().copied().collect();
    assert_eq!(asked.len(), asked_set.len(), "each tile asked for once");
    assert!(cached.iter().all(|id| !asked_set.contains(id)), "cached tiles aren't fetched");
    assert_eq!(asked_set.len() + cached.len(), expected.len());
    assert!(asked_set.iter().all(|id| expected.contains(id)));
    assert!(around.server.most_open.load(Ordering::SeqCst) <= 4, "at most four at once");
}

#[gpui_kit::test]
fn the_show_then_draws_from_the_pack_with_the_network_gone(cx: &mut TestAppContext) {
    let around = around();
    let source = map_talk(BACKGROUND);
    let typing = open_talk(cx, &around, &source, false);
    says_yes(cx, &typing);
    let said = pack(&typing, cx);
    assert!(said.starts_with("Packed "), "{said}");
    // The network gone, and nothing in the cache: only the pack is left.
    set_tile_source_for_test("http://127.0.0.1:9/planet");
    let empty = tempfile::tempdir().unwrap();
    use_tiles_for_test(Arc::new(DiskCache::in_folder(empty.path().join("map-tiles"), 64 << 20)));
    let hits = around.hits();
    let show = rehearse(&typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    assert!(until_in(cx, &windows, 60, |cx| frame_not_land(cx, &show.canvas(cx)) > 0.2), "the show draws the background from the pack");
    assert_eq!(around.hits(), hits, "nothing went online");
    let files = FolderFiles::new(typing._folder.path().to_path_buf());
    let packed = packed_in(&files);
    assert!(tiles_of_talk(typing._folder.path(), &source).iter().all(|&id| packed.covers(id)));
}

// What changes nothing.

#[gpui_kit::test]
fn a_pack_needing_3001_tiles_sends_no_request_and_changes_nothing(cx: &mut TestAppContext) {
    let around = around();
    // Views at zoom 14 all over the world: far more than 3,000 tiles.
    let far: Vec<String> = (0..150).map(|n| format!("{} {} 14", -60 + (n * 2) % 120, -170 + (n * 37) % 340)).collect();
    let source = map_talk(&format!("{BACKGROUND} views=\"{}\"", far.join("; ")));
    let mut all_views = vec![MapView { lat: 59.93, lon: 10.74, zoom: 13.0, turn: 0.0, tilt: 0.0 }];
    for n in 0..150 {
        all_views.push(MapView { lat: f64::from(-60 + (n * 2) % 120), lon: f64::from(-170 + (n * 37) % 340), zoom: 14.0, turn: 0.0, tilt: 0.0 });
    }
    let expected = by_the_rule(&all_views);
    assert!(expected.len() > 3_000, "{}", expected.len());
    for packed_talk in [false, true] {
        let typing = if packed_talk { open_packed_talk(cx, &around, &source, true) } else { open_talk(cx, &around, &source, true) };
        let folder = typing._folder.path().to_path_buf();
        let before = every_file(&folder);
        says_yes(cx, &typing);
        let said = pack(&typing, cx);
        assert_eq!(said, pack_too_many(expected.len() as u64), "the count is exact");
        assert!(said.starts_with("These maps need ") && said.contains(" background tiles, more than the 3,000 OpenFreeMap allows in one download, so nothing was packed. Give them fewer views, or views less far in, then Pack for travel again."));
        assert_eq!(around.hits(), 0, "no request at all");
        assert_eq!(every_file(&folder), before, "every file as it was");
    }
    // Counting stops one past the limit: the list is never longer.
    let talk = tempfile::tempdir().unwrap();
    write_talk(talk.path(), &source, false);
    assert_eq!(tiles_of_talk(talk.path(), &source).len(), 3_001);
    // 3,001 tiles given are refused before any request; 3,001 is said with its comma.
    let three_thousand_and_one: Vec<TileId> = (0..3_001).map(|n| TileId { z: 12, x: n, y: 7 }).collect();
    let into = tempfile::tempdir().unwrap();
    let refused = pack_tiles(&three_thousand_and_one, PackPlace::Folder(into.path().to_path_buf()), &Meter::default());
    assert_eq!(refused, Err(pack_too_many(3_001)));
    assert!(pack_too_many(3_001).starts_with("These maps need 3,001 background tiles"));
    assert_eq!(around.hits(), 0);
    assert!(every_file(into.path()).is_empty());
}

/// The tiles the rule says a tilted `view` of a box `W` by `H` needs: the ground square, three
/// times the longer side across, north-up, at its tile zoom and one either side; and every
/// ancestor. For views at whole zooms.
fn by_the_ground_rule(views: &[MapView]) -> BTreeSet<TileId> {
    let side = 3.0 * W.max(H);
    let mut tiles = BTreeSet::new();
    for view in views {
        for step in [-1.0f64, 0.0, 1.0] {
            let zoom = view.zoom + step;
            if !(0.0..=14.0).contains(&zoom) {
                continue;
            }
            let at = MapView { zoom, turn: 0.0, tilt: 0.0, ..*view };
            let across = (side * step.exp2()) as u32;
            tiles.extend(tiles_seen(at, across, across, 1.0));
        }
    }
    for tile in tiles.clone() {
        let mut at = tile.parent();
        while let Some(parent) = at {
            tiles.insert(parent);
            at = parent.parent();
        }
    }
    tiles
}

#[gpui_kit::test]
fn packing_a_tilted_view_covers_its_ground_square(_cx: &mut TestAppContext) {
    // A turned and tilted start, and a tilted view to fly to, beside a flat one.
    let source = map_talk(&format!("{BACKGROUND} turn=\"-35\" tilt=\"45\" views=\"59.92 10.73 12 20 30; 59.94 10.75 14\""));
    let talk = tempfile::tempdir().unwrap();
    write_talk(talk.path(), &source, false);
    let tilted = |lat: f64, lon: f64, zoom: f64, turn: f64, tilt: f64| MapView { lat, lon, zoom, turn, tilt };
    let ground = by_the_ground_rule(&[tilted(59.93, 10.74, 13.0, -35.0, 45.0), tilted(59.92, 10.73, 12.0, 20.0, 30.0)]);
    let flat = by_the_rule(&[tilted(59.94, 10.75, 14.0, 0.0, 0.0)]);
    let expected: BTreeSet<TileId> = ground.union(&flat).copied().collect();
    let found = tiles_of_talk(talk.path(), &source);
    assert!(found.iter().copied().collect::<BTreeSet<_>>() == expected, "found {} tiles, the rule says {}", found.len(), expected.len());
    assert!(found.windows(2).all(|pair| pair[0] < pair[1]), "sorted, each once");
    // The ground square is larger than the box grown by half.
    let grown = by_the_rule(&[tilted(59.93, 10.74, 13.0, 0.0, 0.0)]);
    assert!(ground.len() > grown.len());
    let files = FolderFiles::new(talk.path().to_path_buf());
    let maps = {
        let mut deck = Deck::open(Box::new(FolderFiles::new(talk.path().to_path_buf())), Fonts::bundled_only(), source.clone());
        stagepack_studio::map_tiles::pack::background_maps(&mut deck)
    };
    assert_eq!(needed(&maps, &files).count, expected.len() as u64, "counted, not listed, the same");
}

#[gpui_kit::test]
fn a_tilted_view_past_3000_tiles_sends_nothing(cx: &mut TestAppContext) {
    let around = around();
    // A flat view needs a few hundred tiles here; tilted views at zoom 14, far apart, need more
    // than 3,000 for their ground squares.
    let far: Vec<String> = (0..40).map(|n| format!("{} {} 14 0 45", -60 + (n * 3) % 120, -170 + (n * 37) % 340)).collect();
    let source = map_talk(&format!("{BACKGROUND} views=\"{}\"", far.join("; ")));
    let mut all_views = vec![MapView { lat: 59.93, lon: 10.74, zoom: 13.0, turn: 0.0, tilt: 0.0 }];
    for n in 0..40 {
        all_views.push(MapView { lat: f64::from(-60 + (n * 3) % 120), lon: f64::from(-170 + (n * 37) % 340), zoom: 14.0, turn: 0.0, tilt: 45.0 });
    }
    let expected = by_the_ground_rule(&all_views[1..]).union(&by_the_rule(&all_views[..1])).copied().collect::<BTreeSet<_>>();
    assert!(expected.len() > 3_000, "{}", expected.len());
    // The same views flat come to fewer than 3,000: it's the ground squares that are too many.
    let flat_views: Vec<MapView> = all_views.iter().map(|view| MapView { tilt: 0.0, ..*view }).collect();
    assert!(by_the_rule(&flat_views).len() <= 3_000, "{}", by_the_rule(&flat_views).len());
    let typing = open_talk(cx, &around, &source, true);
    let folder = typing._folder.path().to_path_buf();
    let before = every_file(&folder);
    says_yes(cx, &typing);
    let said = pack(&typing, cx);
    assert_eq!(said, pack_too_many(expected.len() as u64), "the count is exact");
    assert_eq!(around.hits(), 0, "no request at all");
    assert_eq!(every_file(&folder), before, "every file as it was");
}

#[gpui_kit::test]
fn crossing_50_mb_stops_and_changes_nothing(cx: &mut TestAppContext) {
    // Every tile a megabyte.
    let around = around_with(|_, _| Some(ok(vec![7u8; 1_000_000])));
    assert_eq!(PACK_TOO_LARGE, "The background maps came to more than 50 MB, the most OpenFreeMap allows in one download, so nothing was packed. Give the maps fewer views, or views less far in, then Pack for travel again.");
    let source = map_talk(BACKGROUND);
    for packed_talk in [false, true] {
        let typing = if packed_talk { open_packed_talk(cx, &around, &source, true) } else { open_talk(cx, &around, &source, true) };
        let folder = typing._folder.path().to_path_buf();
        let before = every_file(&folder);
        let hits = around.hits();
        let wanted = tiles_of_talk(&folder, &source).len();
        says_yes(cx, &typing);
        assert_eq!(pack(&typing, cx), PACK_TOO_LARGE);
        // The second time, the tiles fetched the first time come from the cache.
        let asked = around.hits() - hits;
        assert!(asked < wanted, "stopped before every tile: {asked} asked of {wanted}");
        assert_eq!(every_file(&folder), before, "every file as it was");
    }
}

#[gpui_kit::test]
fn a_failing_tile_stops_and_changes_nothing(cx: &mut TestAppContext) {
    let around = around_with(|id, _| (id.z == 3).then(|| Reply::Fixed(500, Vec::new(), b"broken".to_vec())));
    assert_eq!(PACK_TILE_FAILED, "Some background tiles couldn't be loaded, so nothing was packed. Check the internet connection, then Pack for travel again.");
    let source = map_talk(BACKGROUND);
    for packed_talk in [false, true] {
        // Each has packed maps already, which stay as they were.
        let typing = if packed_talk { open_packed_talk(cx, &around, &source, true) } else { open_talk(cx, &around, &source, true) };
        let folder = typing._folder.path().to_path_buf();
        let before = every_file(&folder);
        says_yes(cx, &typing);
        assert_eq!(pack(&typing, cx), PACK_TILE_FAILED);
        assert_eq!(every_file(&folder), before, "every file as it was");
    }
}

#[gpui_kit::test]
fn cancel_mid_fetch_changes_nothing(cx: &mut TestAppContext) {
    // One tile never comes until the test is over. How many times it's been asked for is counted.
    let held = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = held.clone();
    let around = around_with(move |id, release| {
        (id.z == 2).then(|| {
            counted.fetch_add(1, Ordering::SeqCst);
            Reply::Held(release.clone(), Box::new(ok(Vec::new())))
        })
    });
    let source = map_talk(BACKGROUND);
    for packed_talk in [false, true] {
        let typing = if packed_talk { open_packed_talk(cx, &around, &source, true) } else { open_talk(cx, &around, &source, true) };
        let folder = typing._folder.path().to_path_buf();
        let before = every_file(&folder);
        says_yes(cx, &typing);
        let held_before = held.load(Ordering::SeqCst);
        dispatch(&typing, cx, PackDemo);
        // Until this pack's own request for the tile held back is being waited for: the second
        // time, every other tile comes from the cache, and the first pack's request is still held.
        let fetching = |_: &Typing, _: &mut TestAppContext| held.load(Ordering::SeqCst) > held_before;
        assert!(until(&typing, cx, 10, fetching), "status {:?}", typing.status(cx));
        // A moment for the others to come in.
        idle(cx, &typing, 200);
        assert!(showing(&typing, cx, PROGRESS_ID));
        let started = Instant::now();
        click_on(&typing, cx, CANCEL_PROGRESS_ID);
        assert!(until(&typing, cx, 5, |t, cx| !showing(t, cx, PROGRESS_ID)));
        let took = started.elapsed();
        assert!(took < Duration::from_secs(1), "stopped in {took:?}");
        assert_eq!(typing.status(cx).as_deref(), Some(STOPPED));
        assert_eq!(every_file(&folder), before, "every file as it was");
        // Nor afterwards, once the request held back ends on its own.
        idle(cx, &typing, 300);
        assert_eq!(every_file(&folder), before, "every file as it was still");
    }
}

/// Lets real time and the test clock pass for `millis`.
fn idle(cx: &mut TestAppContext, typing: &Typing, millis: u64) {
    let end = Instant::now() + Duration::from_millis(millis);
    until(typing, cx, 10, |_, _| Instant::now() > end);
}

#[gpui_kit::test]
fn packing_a_packed_talk_rewrites_it_and_reads_it_back(cx: &mut TestAppContext) {
    let around = around();
    let source = map_talk(&format!("{BACKGROUND} {VIEWS}"));
    let typing = open_packed_talk(cx, &around, &source, false);
    let expected = by_the_rule(&views());
    says_yes(cx, &typing);
    // Twice: the second time, the maps packed the first time are replaced.
    for _ in 0..2 {
        let said = pack(&typing, cx);
        let files = slides_engine::open_packed(&typing.file).expect("the talk still opens");
        assert_eq!(files.slides().unwrap(), source);
        assert_eq!(said, packed_maps(files.len(MAP_TILES_FILE).unwrap()));
        assert_eq!(files.names().iter().filter(|name| *name == MAP_TILES_FILE).count(), 1, "{:?}", files.names());
        let packed = packed_in(&files);
        assert!(expected.iter().all(|&id| packed.covers(id)));
        Document::open_packed(&typing.file, Fonts::bundled_only()).expect("and as a talk");
        assert_eq!(typing.source(cx), source);
    }
}

// The menu, the question, and the demo.

/// The stand-in engine, a copy of it of this test's own as `docker`, with its log and its state
/// in a scratch folder, for as long as this is held.
struct Stand {
    dir: tempfile::TempDir,
}

impl Stand {
    fn new() -> Stand {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let engine = bin.join("docker");
        std::fs::copy(engine_support::fake_engine(), &engine).unwrap();
        for _ in 0..200 {
            if std::process::Command::new(&engine).output().is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: the tests here take their turn on `ONE_AT_A_TIME`.
        unsafe {
            std::env::set_var("FAKE_ENGINE_LOG", dir.path().join("log"));
            std::env::set_var("FAKE_ENGINE_STATE", dir.path().join("state"));
        }
        engine::use_for_tests(Some(engine));
        Stand { dir }
    }

    /// The engine has `tag`, as if it had been built.
    fn add_image(&self, tag: &str) {
        std::fs::create_dir_all(self.dir.path().join("state")).unwrap();
        std::fs::write(self.dir.path().join("state/images"), format!("{tag} sha256:built-{tag}\n")).unwrap();
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        engine::use_for_tests(None);
    }
}

#[gpui_kit::test]
fn a_talk_with_maps_and_a_recipe_packs_both_and_says_both(cx: &mut TestAppContext) {
    let around = around();
    let stand = Stand::new();
    let talk = tempfile::tempdir().unwrap();
    write_talk(talk.path(), &map_talk(BACKGROUND), false);
    std::fs::create_dir_all(talk.path().join("demo")).unwrap();
    std::fs::write(talk.path().join("demo/Containerfile"), "FROM alpine:3.20\nRUN echo one\n").unwrap();
    let recipe = Recipe::find(talk.path()).unwrap().unwrap();
    let typing = open_folder(cx, talk, None);
    kept_in(cx, &typing, &around);
    let folder = typing._folder.path().to_path_buf();
    stand.add_image(&recipe.tag());
    says_yes(cx, &typing);
    dispatch(&typing, cx, PackDemo);
    // The maps first: they're packed by the time the demo's question is asked.
    assert!(until(&typing, cx, 60, |t, cx| showing(t, cx, DEMO_ASK_ID)), "the demo's question; status {:?}", typing.status(cx));
    let maps = std::fs::read(folder.join(MAP_TILES_FILE)).expect("the maps are packed first");
    assert!(!folder.join("demo/image.tar.zst").exists());
    click_on(&typing, cx, DEMO_YES_ID);
    assert_eq!(done(&typing, cx), format!("{} {PACKED}", packed_maps(maps.len() as u64)));
    assert!(folder.join("demo/image.tar.zst").exists() && folder.join("demo/image.json").exists());
    assert_eq!(std::fs::read(folder.join(MAP_TILES_FILE)).unwrap(), maps);
}

#[gpui_kit::test]
fn a_talk_with_maps_and_no_recipe_has_pack_for_travel_on(cx: &mut TestAppContext) {
    let around = around();
    // A map with no background leaves it off.
    let plain = open_talk(cx, &around, &map_talk("basemap=\"none\""), false);
    assert_eq!(item_label(&plain, cx, PACK_DEMO_ITEM_ID), Some(format!("Pack for travel ({NO_RECIPE})")));
    dispatch(&plain, cx, PackDemo);
    assert_eq!(plain.status(cx).as_deref(), Some(NO_RECIPE));

    let typing = open_talk(cx, &around, &map_talk(BACKGROUND), false);
    assert_eq!(item_label(&typing, cx, PACK_DEMO_ITEM_ID).as_deref(), Some("Pack for travel"));
    assert_eq!(item_label(&typing, cx, PREPARE_DEMO_ITEM_ID), Some(format!("Prepare demo ({NO_RECIPE})")));
    assert_eq!(item_label(&typing, cx, RESET_DEMO_ITEM_ID), Some(format!("Reset demo ({NO_RECIPE})")));
    says_yes(cx, &typing);
    let said = pack(&typing, cx);
    let written = std::fs::metadata(typing._folder.path().join(MAP_TILES_FILE)).unwrap().len();
    assert_eq!(said, packed_maps(written), "the maps alone are said");
    // A map given a background by an edit turns it on.
    let edited = open_talk(cx, &around, &map_talk("basemap=\"none\""), false);
    edited.document(cx).update(cx, |document, _| document.take_theirs(map_talk(BACKGROUND)).unwrap());
    edited.settle(cx);
    assert_eq!(item_label(&edited, cx, PACK_DEMO_ITEM_ID).as_deref(), Some("Pack for travel"));
}

#[gpui_kit::test]
fn an_untitled_talk_is_asked_to_be_saved_first(cx: &mut TestAppContext) {
    let around = around();
    assert_eq!(PACK_SAVE_FIRST, "Save this talk first, then Pack for travel.");
    let (typing, _places) = open_untitled(cx, "light");
    typing.document(cx).update(cx, |document, _| document.take_theirs(map_talk(BACKGROUND)).unwrap());
    typing.settle(cx);
    assert_eq!(item_label(&typing, cx, PACK_DEMO_ITEM_ID).as_deref(), Some("Pack for travel"));
    dispatch(&typing, cx, PackDemo);
    assert_eq!(typing.status(cx).as_deref(), Some(PACK_SAVE_FIRST));
    assert!(!showing(&typing, cx, MAP_TILES_ASK_ID), "nothing is asked");
    assert!(!showing(&typing, cx, PROGRESS_ID));
    assert_eq!(around.hits(), 0);
}

#[gpui_kit::test]
fn pack_without_the_yes_asks_first_and_not_now_packs_nothing(cx: &mut TestAppContext) {
    let around = around();
    let source = map_talk(BACKGROUND);
    let typing = open_talk(cx, &around, &source, false);
    let folder = typing._folder.path().to_path_buf();
    let before = every_file(&folder);
    dispatch(&typing, cx, PackDemo);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, MAP_TILES_ASK_ID)), "the question is asked");
    assert_eq!(around.hits(), 0, "nothing before the answer");
    click_on(&typing, cx, MAP_TILES_NOT_NOW_ID);
    assert!(!showing(&typing, cx, MAP_TILES_ASK_ID));
    idle(cx, &typing, 300);
    assert!(!showing(&typing, cx, PROGRESS_ID));
    assert_eq!(around.hits(), 0, "Not now packs nothing");
    assert_eq!(every_file(&folder), before);
    assert_eq!(typing.document(cx).read_with(cx, |document, _| document.tiles_answer()), TilesAnswer::NotNow);
    // Asked again on the next pack; Allow packs, and is remembered for the folder.
    dispatch(&typing, cx, PackDemo);
    assert!(until(&typing, cx, 10, |t, cx| showing(t, cx, MAP_TILES_ASK_ID)), "asked again");
    click_on(&typing, cx, MAP_TILES_ALLOW_ID);
    let said = done(&typing, cx);
    assert!(said.starts_with("Packed "), "{said}");
    assert!(folder.join(MAP_TILES_FILE).exists());
    assert!(TilePermissions::load(around.permissions()).allowed(&folder));
    // The folder opened again packs without asking.
    let talk = Document::open(&folder, Fonts::bundled_only()).unwrap();
    let again = open_document(cx, talk, tempfile::tempdir().unwrap(), folder.join("slides.md"), |_, _| {});
    kept_in(cx, &again, &around);
    dispatch(&again, cx, PackDemo);
    assert!(!showing(&again, cx, MAP_TILES_ASK_ID), "not asked");
    let said = done(&again, cx);
    assert!(said.starts_with("Packed "), "{said}");
}

/// Selects the map, by a click on it.
fn select_map(typing: &Typing, cx: &mut TestAppContext) {
    let map = thing(typing, cx, "<Map");
    let at = typing.at(cx, map.rect.x + map.rect.w / 5., map.rect.y + map.rect.h / 5.);
    typing.click(cx, at);
    assert!(selected(typing, cx).is_some(), "the map is selected");
}

#[gpui_kit::test]
fn the_selected_maps_note_goes_once_its_background_is_packed(cx: &mut TestAppContext) {
    let around = around();
    let typing = open_talk(cx, &around, &map_talk(&format!("{BACKGROUND} online=\"true\"")), false);
    says_yes(cx, &typing);
    select_map(&typing, cx);
    let from_internet = format!("Map selected. {}", stagepack_studio::map_tiles::MAP_TILES_FROM_INTERNET);
    assert!(until(&typing, cx, 30, |t, cx| t.status(cx).as_deref() == Some(from_internet.as_str())), "the note before; status {:?}", typing.status(cx));
    assert!(pack(&typing, cx).starts_with("Packed "));
    // Selected again, it says nothing of packing: its background is all packed now.
    let mut seen = Vec::new();
    let quiet = until(&typing, cx, 30, |t, cx| {
        select_map(t, cx);
        t.settle(cx);
        let now = t.status(cx);
        seen.push(now.clone());
        now.as_deref() == Some("Map selected")
    });
    assert!(quiet, "no note once packed; said {:?}", seen.last());
    assert!(seen.iter().flatten().all(|said| !said.contains("Pack for travel")), "{seen:?}");
}

/// How many of this process's open files are `path`.
fn handles_to(path: &Path) -> usize {
    let Ok(path) = path.canonicalize() else { return 0 };
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
        .filter(|target| *target == path)
        .count()
}

#[gpui_kit::test]
fn nothing_of_the_window_holds_the_file_as_it_is_replaced(cx: &mut TestAppContext) {
    let around = around();
    let seen: Arc<Mutex<Vec<(PathBuf, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    stagepack_studio::demo::jobs::before_replacing_for_test(Some(Box::new(move |target: &Path| {
        record.lock().unwrap().push((target.to_path_buf(), handles_to(target)));
    })));
    let source = map_talk(BACKGROUND);
    // A folder talk whose packed maps its still is drawn from: its tiles hold the file open.
    let typing = open_talk(cx, &around, &source, true);
    let pmtiles = typing._folder.path().join(MAP_TILES_FILE);
    assert!(until(&typing, cx, 30, |_, _| handles_to(&pmtiles) > 0), "the window reads the packed maps");
    says_yes(cx, &typing);
    assert!(pack(&typing, cx).starts_with("Packed "));
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0], (pmtiles.clone(), 0), "nothing holds assets/basemap.pmtiles as it's replaced");
    }
    // Read again afterwards, from the new file.
    assert!(until(&typing, cx, 30, |_, _| handles_to(&pmtiles) > 0), "the window reads the new packed maps");

    // A packed talk: only the talk's own pack, which every reader of it shares, is open as it's
    // written again, as when it's saved in place.
    seen.lock().unwrap().clear();
    let packed = open_packed_talk(cx, &around, &source, true);
    says_yes(cx, &packed);
    assert!(pack(&packed, cx).starts_with("Packed "));
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0, packed.file);
        assert!(seen[0].1 <= 1, "{} handles to the talk's file as it's written again", seen[0].1);
    }
    // Its files can be opened again.
    assert!(!packed.document(cx).read_with(cx, |document, _| document.saving_the_pack()));
    stagepack_studio::demo::jobs::before_replacing_for_test(None);
}
