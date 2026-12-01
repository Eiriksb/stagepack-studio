//! A background map in the editor and the show: the yes asked for before any tile is fetched,
//! remembered for a talk's folder and never kept in the talk, the editor's notes, *Insert → Map*
//! writing a background, the show that never asks, the pack used first, both windows sharing one
//! fetch, and `check` saying what isn't packed. Every server is a small HTTP/1.1 server of the
//! test's own on 127.0.0.1, every cache and data folder a scratch one: no test reaches the
//! internet, or the app's own folders.

#[path = "support/typing.rs"]
mod typing;
#[path = "support/show.rs"]
#[allow(dead_code)]
mod show;
#[path = "support/server.rs"]
mod server;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, TestAppContext, point, px};
use gpui_kit::test::TestWindowExt as _;
use server::*;
use slides_engine::{FolderFiles, Fonts, MAP_BACKGROUND_NOT_PACKED, MAP_TILES_FILE, MemoryFiles, PackedTiles, TileId};
use stagepack_studio::document::Document;
use stagepack_studio::export::{ExportInput, ExportKind, run_export};
use stagepack_studio::map_tiles::ask::{MAP_TILES_ALLOW_ID, MAP_TILES_ASK_ID, MAP_TILES_LINE_ID, MAP_TILES_NOT_NOW_ID, MAP_TILES_TITLE_ID};
use stagepack_studio::map_tiles::cache::DiskCache;
use stagepack_studio::map_tiles::permission::TilePermissions;
use stagepack_studio::map_tiles::source::{TileSource, set_tile_source_for_test};
use stagepack_studio::map_tiles::{
    MAP_TILES_FROM_INTERNET, MAP_TILES_LINE, MAP_TILES_NOT_LOADED, MAP_TILES_NOT_ONLINE, MAP_TILES_QUESTION, MAP_TILES_UNREACHABLE, TilesAnswer, use_tiles_for_test,
    wait_tiles_idle_for_test,
};
use stagepack_studio::slide_canvas::SlideCanvas;
use stagepack_studio::slide_editor::{MAP_LOAD_TILES_ID, MAP_MOVE_ID};

use show::{Rehearsal, rehearse, until_in};
use typing::*;

/// The source's version in the TileJSON the test servers give.
const VERSION: &str = "20261122_124456_pt";

/// The light background's land: what a map with a background shows where it has no tiles.
const LIGHT_LAND: [u8; 3] = [0xf6, 0xf6, 0xf4];

/// The tests share the source's test hook, the fetcher and the environment, so they go one at a
/// time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The fixture's packed tiles: of central Oslo, at zooms 12 to 14, and every ancestor.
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

/// Every tile the fixture has: those over its area, at every zoom.
fn fixture_tiles() -> Vec<TileId> {
    let tile = |z: u8, lon: f64, lat: f64| {
        let side = f64::from(1u32 << z);
        let lat = lat.to_radians();
        let x = ((lon + 180.0) / 360.0 * side) as u32;
        let y = ((1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * side) as u32;
        (x, y)
    };
    let mut tiles = Vec::new();
    for z in 0..=14u8 {
        let (west, north) = tile(z, 10.69, 59.945);
        let (east, south) = tile(z, 10.79, 59.915);
        for x in west..=east {
            for y in north..=south {
                let id = TileId { z, x, y };
                if fixture().covers(id) {
                    tiles.push(id);
                }
            }
        }
    }
    tiles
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

/// What each test has of its own: its turn, a scratch folder holding its data and cache
/// folders, the source's server, and the cache tiles are looked for and fetched into.
struct Around {
    _turn: MutexGuard<'static, ()>,
    scratch: tempfile::TempDir,
    server: Server,
    cache: Arc<DiskCache>,
}

/// A test's surroundings, its source answering each tile as `tile` says: by default, the
/// fixture's tile, or 404.
fn around_with(tile: impl Fn(TileId, &str) -> Option<Reply> + Send + Sync + 'static) -> Around {
    let turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let scratch = tempfile::tempdir().unwrap();
    // SAFETY: the tests here take their turn on `ONE_AT_A_TIME`.
    unsafe {
        std::env::set_var("XDG_DATA_HOME", scratch.path().join("data"));
        std::env::set_var("XDG_CACHE_HOME", scratch.path().join("cache"));
    }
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
    let cache = Arc::new(DiskCache::in_folder(scratch.path().join("cache/stagepack-studio/map-tiles"), 256 << 20));
    use_tiles_for_test(cache.clone());
    Around { _turn: turn, scratch, server, cache }
}

fn around() -> Around {
    around_with(|_, _| None)
}

impl Around {
    /// Where the windows keep the folders said yes to.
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

    /// Puts every tile of the fixture in the cache, as if fetched before.
    fn fill_cache(&self) {
        let template = format!("{}/planet/{VERSION}/{{z}}/{{x}}/{{y}}.pbf", self.server.base);
        self.cache.keep_source(&TileSource { template, version: VERSION.to_string() }).unwrap();
        for id in fixture_tiles() {
            self.cache.put(id, &fixture().tile(id).unwrap()).unwrap();
        }
    }
}

/// A map of the harbour, with `attrs`, on a slide of its own.
fn map_tag(attrs: &str) -> String {
    format!("<Map src=\"assets/places.geojson\" {attrs} center=\"59.93 10.74\" zoom=\"13\" x=\"480\" y=\"270\" w=\"960\" h=\"540\" />")
}

/// A talk whose first slide is a map with `attrs`, and whose second is plain.
fn map_talk(attrs: &str) -> String {
    format!("{}\n\n---\n\n# Two\n", map_tag(attrs))
}

const ONLINE: &str = "basemap=\"light\" online=\"true\"";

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

/// The talk `source` in a folder of its own, opened in a window that keeps its yes in the test's
/// data folder.
fn open_talk(cx: &mut TestAppContext, around: &Around, source: &str, packed: bool) -> Typing {
    let folder = tempfile::tempdir().unwrap();
    write_talk(folder.path(), source, packed);
    let typing = open_folder(cx, folder, None);
    kept_in(cx, &typing, around);
    typing
}

/// Has the window of `typing` keep its yes in the test's data folder.
fn kept_in(cx: &mut TestAppContext, typing: &Typing, around: &Around) {
    let permissions = TilePermissions::load(around.permissions());
    typing.view.update(cx, |view, cx| view.set_tile_permissions_for_test(permissions, cx));
}

/// The talk in `folder` opened again in a window of its own.
fn open_again(cx: &mut TestAppContext, around: &Around, folder: &Path) -> Typing {
    let talk = Document::open(folder, Fonts::bundled_only()).unwrap();
    let typing = open_document(cx, talk, tempfile::tempdir().unwrap(), folder.join("slides.md"), |_, _| {});
    kept_in(cx, &typing, around);
    typing
}

/// The talk `source` packed into `talk.sptx` in `dir`, opened in a window.
fn open_packed_talk(cx: &mut TestAppContext, around: &Around, dir: &Path, source: &str) -> Typing {
    let unpacked = dir.join("talk");
    std::fs::create_dir_all(&unpacked).unwrap();
    write_talk(&unpacked, source, false);
    let file = dir.join("talk.sptx");
    if !file.exists() {
        slides_engine::pack_folder(&unpacked, &file, "test").unwrap();
    }
    let talk = Document::open_packed(&file, Fonts::bundled_only()).unwrap();
    let typing = open_document(cx, talk, tempfile::tempdir().unwrap(), file, |_, _| {});
    kept_in(cx, &typing, around);
    typing
}

/// Lets real time and the test clock pass in `windows` for `millis` of real time.
fn idle(cx: &mut TestAppContext, windows: &[AnyWindowHandle], millis: u64) {
    let end = Instant::now() + Duration::from_millis(millis);
    until_in(cx, windows, 30, |_| Instant::now() > end);
}

/// Waits, letting time pass, for `done`.
fn until(cx: &mut TestAppContext, windows: &[AnyWindowHandle], what: &str, done: impl FnMut(&mut TestAppContext) -> bool) {
    assert!(until_in(cx, windows, 60, done), "waited too long for {what}");
}

/// Whether the question is showing in `window`.
fn asked(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(MAP_TILES_ASK_ID).is_some()
    })
    .unwrap()
}

/// The words of the element `id` in `window`, if it's there.
fn label_in(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<String> {
    let id = gpui_kit::SharedString::from(id.to_string());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).and_then(|found| found.label().map(str::to_string))
    })
    .unwrap()
}

/// Waits for the question in `typing`'s window, then clicks `button`.
fn answer(cx: &mut TestAppContext, typing: &Typing, button: &'static str) {
    until(cx, &[typing.handle], "the question", |cx| asked(cx, typing.handle));
    click_on(typing, cx, button);
    assert!(!asked(cx, typing.handle), "the question has gone");
}

fn answer_of(cx: &TestAppContext, typing: &Typing) -> TilesAnswer {
    typing.document(cx).read_with(cx, |document, _| document.tiles_answer())
}

/// How much of `pixels`, BGRA or RGBA as `bgra` says, `w` wide, within `area` (x, y, w, h in
/// pixels), isn't the light background's land: a background drawn from tiles has water, roads and
/// buildings; one with none is all land but the data.
fn not_land(pixels: &[u8], w: usize, bgra: bool, area: (usize, usize, usize, usize)) -> f32 {
    let (x0, y0, aw, ah) = area;
    let (mut other, mut all) = (0, 0);
    for y in (y0..y0 + ah).step_by(4) {
        for x in (x0..x0 + aw).step_by(4) {
            let at = (y * w + x) * 4;
            let Some(pixel) = pixels.get(at..at + 4) else { continue };
            let rgb = if bgra { [pixel[2], pixel[1], pixel[0]] } else { [pixel[0], pixel[1], pixel[2]] };
            all += 1;
            if rgb.iter().zip(LIGHT_LAND).any(|(a, b)| a.abs_diff(b) > 3) {
                other += 1;
            }
        }
    }
    other as f32 / all.max(1) as f32
}

/// How much of the map's still in the editor, on the slide shown, isn't the background's land.
fn still_not_land(cx: &mut TestAppContext, typing: &Typing) -> f32 {
    let layers = typing.document(cx).update(cx, |document, _| document.editor_layers(0.5));
    // The map's box at half a pixel a unit, a little in from its edges and above its attribution.
    let (left, top, right, bottom) = (250, 145, 710, 380);
    // The topmost layer over all of it that's opaque in its middle: the map's, under the slide's
    // empty text regions.
    let opaque_middle = |layer: &&Arc<slides_engine::Layer>| {
        let (x, y) = (((left + right) / 2 - layer.x) as usize, ((top + bottom) / 2 - layer.y) as usize);
        layer.pixmap.data().get((y * layer.pixmap.width() as usize + x) * 4 + 3) == Some(&255)
    };
    layers
        .iter()
        .rev()
        .filter(|layer| layer.x <= left && layer.y <= top && layer.x + layer.pixmap.width() as i32 >= right && layer.y + layer.pixmap.height() as i32 >= bottom)
        .find(opaque_middle)
        .map(|layer| {
            let area = ((left - layer.x) as usize, (top - layer.y) as usize, (right - left) as usize, (bottom - top) as usize);
            not_land(layer.pixmap.data(), layer.pixmap.width() as usize, false, area)
        })
        .unwrap_or(0.0)
}

/// How much of the live frame of the first map `canvas` draws isn't the background's land.
fn frame_not_land(cx: &TestAppContext, canvas: &Entity<SlideCanvas>) -> f32 {
    let Some((Some(frame), _)) = cx.read(|cx| canvas.read(cx).map_pictures()).into_iter().next() else { return 0.0 };
    let size = frame.size(0);
    let (w, h) = (size.width.0 as usize, size.height.0 as usize);
    let bytes = frame.as_bytes(0).expect("one frame");
    // Above its attribution.
    not_land(bytes, w, true, (w / 20, h / 20, w * 18 / 20, h * 15 / 20))
}

fn presenter_canvas(show: &Rehearsal, cx: &TestAppContext) -> Entity<SlideCanvas> {
    let view = cx.read(|cx| show.show.read(cx).presenter()).expect("the presenter's window").1;
    cx.read(|cx| view.read(cx).current().clone())
}

/// Selects the map, by a click a little way in from its corner.
fn select_map(typing: &Typing, cx: &mut TestAppContext) {
    let map = thing(typing, cx, "<Map");
    let at = typing.at(cx, map.rect.x + map.rect.w / 5., map.rect.y + map.rect.h / 5.);
    typing.click(cx, at);
    assert!(selected(typing, cx).is_some(), "the map is selected");
}

fn map_said(note: &str) -> String {
    format!("Map selected. {note}")
}

// Nothing without the yes.

#[gpui_kit::test]
fn a_strangers_talk_with_online_maps_sends_nothing_on_opening_showing_or_exporting(cx: &mut TestAppContext) {
    let around = around();
    let source = map_talk(ONLINE);
    let typing = open_talk(cx, &around, &source, false);
    // Shown before the editor has asked anything: the show never asks.
    let show = rehearse(&typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    let canvas = show.canvas(cx);
    until(cx, &windows, "the map drawn live", |cx| cx.read(|cx| canvas.read(cx).map_pictures()).first().is_some_and(|(frame, _)| frame.is_some()));
    idle(cx, &windows, 1500);
    assert!(!asked(cx, show.audience) && !asked(cx, show.presenter), "the show never asks");
    assert!(!asked(cx, typing.handle), "nor does the editor while a show is on");
    let out = tempfile::tempdir().unwrap();
    let files = Arc::new(FolderFiles::new(typing._folder.path().to_path_buf()));
    for (kind, name) in [(ExportKind::Pdf, "talk.pdf"), (ExportKind::PowerPoint, "talk.pptx")] {
        let input = ExportInput { source: source.clone(), files: files.clone(), talk_fonts: Vec::new() };
        run_export(input, kind, &out.path().join(name)).unwrap();
    }
    wait_tiles_idle_for_test();
    assert_eq!(around.hits(), 0, "nothing went online");
    assert!(!around.permissions().exists(), "nothing was remembered");
}

#[gpui_kit::test]
fn the_question_comes_when_an_online_map_is_first_on_screen_in_the_editor(cx: &mut TestAppContext) {
    let around = around();
    let typing = open_talk(cx, &around, &format!("# One\n\n---\n\n{}\n", map_tag(ONLINE)), false);
    idle(cx, &[typing.handle], 600);
    assert!(!asked(cx, typing.handle), "not while the map isn't on screen");
    assert_eq!(answer_of(cx, &typing), TilesAnswer::Unasked);
    go_to(&typing, cx, 1);
    until(cx, &[typing.handle], "the question", |cx| asked(cx, typing.handle));
    assert_eq!(label_in(cx, typing.handle, MAP_TILES_TITLE_ID).as_deref(), Some(MAP_TILES_QUESTION));
    assert_eq!(label_in(cx, typing.handle, MAP_TILES_LINE_ID).as_deref(), Some(MAP_TILES_LINE));
    assert_eq!(MAP_TILES_QUESTION, "Load background maps from OpenFreeMap?");
    assert_eq!(MAP_TILES_LINE, "While this talk's maps are on screen, the app fetches map tiles from tiles.openfreemap.org. Nothing of the talk is sent.");
    assert!(label_in(cx, typing.handle, MAP_TILES_ALLOW_ID).is_some() && label_in(cx, typing.handle, MAP_TILES_NOT_NOW_ID).is_some());
    // Escape is Not now.
    typing.press(cx, "escape");
    assert!(!asked(cx, typing.handle));
    assert_eq!(answer_of(cx, &typing), TilesAnswer::NotNow);
    // It isn't asked again in this window.
    typing.press(cx, "pageup");
    typing.press(cx, "pagedown");
    assert_eq!(typing.current(cx), 1);
    idle(cx, &[typing.handle], 600);
    assert!(!asked(cx, typing.handle));
    // Enter is Not now too.
    let again = open_talk(cx, &around, &map_talk(ONLINE), false);
    until(cx, &[again.handle], "the question", |cx| asked(cx, again.handle));
    again.press(cx, "enter");
    assert!(!asked(cx, again.handle));
    assert_eq!(answer_of(cx, &again), TilesAnswer::NotNow);
    idle(cx, &[typing.handle, again.handle], 500);
    assert_eq!(around.hits(), 0);
}

#[gpui_kit::test]
fn allow_fetches_and_the_background_appears_in_the_still_and_the_show(cx: &mut TestAppContext) {
    let around = around();
    let typing = open_talk(cx, &around, &map_talk(ONLINE), false);
    until(cx, &[typing.handle], "the still", |cx| typing.document(cx).read_with(cx, |document, _| !document.stills_coming()));
    assert!(still_not_land(cx, &typing) < 0.1, "no background before the yes: {}", still_not_land(cx, &typing));
    answer(cx, &typing, MAP_TILES_ALLOW_ID);
    assert_eq!(answer_of(cx, &typing), TilesAnswer::Allowed);
    until(cx, &[typing.handle], "the background in the still", |cx| still_not_land(cx, &typing) > 0.2);
    assert!(!around.tiles_asked().is_empty());
    let show = rehearse(&typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    until(cx, &windows, "the background in the show", |cx| frame_not_land(cx, &show.canvas(cx)) > 0.2);
}

#[gpui_kit::test]
fn allow_is_remembered_for_a_folder_and_not_for_a_packed_talk(cx: &mut TestAppContext) {
    let around = around();
    let typing = open_talk(cx, &around, &map_talk(ONLINE), false);
    answer(cx, &typing, MAP_TILES_ALLOW_ID);
    let folder = typing._folder.path().canonicalize().unwrap();
    assert!(TilePermissions::load(around.permissions()).allowed(&folder));
    let written = std::fs::read_to_string(around.permissions()).unwrap();
    assert!(written.contains(&*folder.to_string_lossy()), "{written}");
    // Nothing of it in the talk.
    assert_eq!(typing.source(cx), map_talk(ONLINE));
    assert_eq!(std::fs::read_to_string(typing._folder.path().join("slides.md")).unwrap(), map_talk(ONLINE));
    // The folder opened again isn't asked about.
    let again = open_again(cx, &around, typing._folder.path());
    until(cx, &[again.handle], "the yes remembered", |cx| answer_of(cx, &again) == TilesAnswer::Allowed);
    assert!(!asked(cx, again.handle));

    // A packed talk's yes lasts for it in its window, and isn't written down.
    let dir = tempfile::tempdir().unwrap();
    let packed = open_packed_talk(cx, &around, dir.path(), &map_talk(ONLINE));
    answer(cx, &packed, MAP_TILES_ALLOW_ID);
    assert_eq!(answer_of(cx, &packed), TilesAnswer::Allowed);
    let written_after = std::fs::read_to_string(around.permissions()).unwrap();
    assert_eq!(written_after, written, "nothing more was written down");
    let packed_again = open_packed_talk(cx, &around, dir.path(), &map_talk(ONLINE));
    until(cx, &[packed_again.handle], "the question again", |cx| asked(cx, packed_again.handle));
    assert_eq!(answer_of(cx, &packed_again), TilesAnswer::Unasked);
}

#[gpui_kit::test]
fn not_now_sends_nothing_and_the_note_offers_load_background_maps(cx: &mut TestAppContext) {
    let around = around();
    let typing = open_talk(cx, &around, &map_talk(ONLINE), false);
    answer(cx, &typing, MAP_TILES_NOT_NOW_ID);
    idle(cx, &[typing.handle], 800);
    assert_eq!(around.hits(), 0, "Not now sends nothing");
    assert!(!around.permissions().exists());
    select_map(&typing, cx);
    let said = map_said(MAP_TILES_NOT_LOADED);
    until(cx, &[typing.handle], "the note", |cx| typing.status(cx).as_deref() == Some(said.as_str()));
    assert_eq!(MAP_TILES_NOT_LOADED, "Background maps aren't loaded for this talk, so this map is blank where its background isn't packed.");
    assert_eq!(label_in(cx, typing.handle, MAP_LOAD_TILES_ID).as_deref(), Some("Load background maps"));
    // It asks again; Allow then fetches.
    click_on(&typing, cx, MAP_LOAD_TILES_ID);
    assert!(asked(cx, typing.handle), "Load background maps asks again");
    click_on(&typing, cx, MAP_TILES_ALLOW_ID);
    until(cx, &[typing.handle], "tiles fetched", |_| !around.tiles_asked().is_empty());
    let said = map_said(MAP_TILES_FROM_INTERNET);
    until(cx, &[typing.handle], "the note once allowed", |cx| typing.status(cx).as_deref() == Some(said.as_str()));
    assert!(label_in(cx, typing.handle, MAP_LOAD_TILES_ID).is_none());
}

#[gpui_kit::test]
fn the_show_never_asks_and_without_the_yes_uses_the_pack_and_the_cache_only(cx: &mut TestAppContext) {
    let around = around();
    around.fill_cache();
    let typing = open_talk(cx, &around, &map_talk(ONLINE), false);
    let show = rehearse(&typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    // The cache's tiles are drawn.
    until(cx, &windows, "the cached background in the show", |cx| frame_not_land(cx, &show.canvas(cx)) > 0.2);
    // Panned off the cached tiles, it still asks nothing and fetches nothing.
    let canvas = show.canvas(cx);
    let slide = cx.read(|cx| canvas.read(cx).slide_bounds()).unwrap();
    let unit = f32::from(slide.size.width) / 1920.;
    let from = slide.origin + point(px(960. * unit), px(540. * unit));
    cx.update_window(show.audience, |_, window, cx| {
        window.render_frame(cx);
        let modifiers = Default::default();
        window.dispatch_event(MouseMoveEvent { position: from, pressed_button: None, modifiers }.to_platform_input(), cx);
        window.dispatch_event(MouseDownEvent { button: MouseButton::Left, position: from, modifiers, click_count: 1, first_mouse: false }.to_platform_input(), cx);
        for step in 1..=10 {
            let to = from + point(px(step as f32 * 40.), px(0.));
            window.dispatch_event(MouseMoveEvent { position: to, pressed_button: Some(MouseButton::Left), modifiers }.to_platform_input(), cx);
        }
        let to = from + point(px(400.), px(0.));
        window.dispatch_event(MouseUpEvent { button: MouseButton::Left, position: to, modifiers, click_count: 1 }.to_platform_input(), cx);
    })
    .unwrap();
    idle(cx, &windows, 1500);
    for window in windows {
        assert!(!asked(cx, window), "nothing is asked");
    }
    wait_tiles_idle_for_test();
    assert_eq!(around.hits(), 0, "nothing went online");
    assert_eq!(answer_of(cx, &typing), TilesAnswer::Unasked);

    // A packed talk's show draws its pack, and fetches nothing either.
    let packed = open_talk(cx, &around, &map_talk(ONLINE), true);
    std::fs::remove_dir_all(around.cache.folder()).unwrap();
    let show = rehearse(&packed, cx);
    let windows = [packed.handle, show.audience, show.presenter];
    until(cx, &windows, "the packed background in the show", |cx| frame_not_land(cx, &show.canvas(cx)) > 0.2);
    idle(cx, &windows, 500);
    assert_eq!(around.hits(), 0);
}

#[gpui_kit::test]
fn online_false_never_fetches_and_says_so_in_the_editor(cx: &mut TestAppContext) {
    let around = around();
    let folder = tempfile::tempdir().unwrap();
    write_talk(folder.path(), &map_talk("basemap=\"light\" online=\"false\""), false);
    // Even with the folder said yes to.
    TilePermissions::load(around.permissions()).allow(folder.path()).unwrap();
    let typing = open_folder(cx, folder, None);
    kept_in(cx, &typing, &around);
    idle(cx, &[typing.handle], 800);
    assert!(!asked(cx, typing.handle), "a map that doesn't go online asks nothing");
    select_map(&typing, cx);
    let said = map_said(MAP_TILES_NOT_ONLINE);
    until(cx, &[typing.handle], "the note", |cx| typing.status(cx).as_deref() == Some(said.as_str()));
    assert_eq!(MAP_TILES_NOT_ONLINE, "This map doesn't load its background online, so it's blank where it isn't packed. Set online to true to load it.");
    // Moved by hand, it fetches nothing either.
    click_on(&typing, cx, MAP_MOVE_ID);
    idle(cx, &[typing.handle], 800);
    wait_tiles_idle_for_test();
    assert_eq!(around.hits(), 0);
    // Online left out is false.
    let quiet = open_talk(cx, &around, &map_talk("basemap=\"light\""), false);
    idle(cx, &[quiet.handle], 500);
    assert!(!asked(cx, quiet.handle));
    assert_eq!(around.hits(), 0);
}

#[gpui_kit::test]
fn insert_map_writes_light_and_online_and_asks(cx: &mut TestAppContext) {
    let around = around();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), "# One\n\nSome words\n").unwrap();
    let typing = open_folder(cx, folder, None);
    kept_in(cx, &typing, &around);
    let work = tempfile::tempdir().unwrap();
    let file = work.path().join("pier.geojson");
    std::fs::write(&file, places()).unwrap();
    let view = typing.view.clone();
    cx.update(|cx| view.update(cx, |view, cx| view.chosen_maps(vec![file], cx)));
    until(cx, &[typing.handle], "the map put on", |cx| typing.source(cx).contains("<Map"));
    let source = typing.source(cx);
    assert!(source.contains("<Map src=\"assets/pier.geojson\" basemap=\"light\" online=\"true\" "), "{source}");
    until(cx, &[typing.handle], "the question", |cx| asked(cx, typing.handle));
    click_on(&typing, cx, MAP_TILES_NOT_NOW_ID);
    // Asked once: a second map isn't asked about again in this window.
    let file = work.path().join("shed.geojson");
    std::fs::write(&file, places().replace("Pier Shed", "Boat Shed")).unwrap();
    cx.update(|cx| view.update(cx, |view, cx| view.chosen_maps(vec![file], cx)));
    until(cx, &[typing.handle], "the second map put on", |cx| typing.source(cx).matches("<Map").count() == 2);
    idle(cx, &[typing.handle], 500);
    assert!(!asked(cx, typing.handle));
    assert_eq!(around.hits(), 0);
}

#[gpui_kit::test]
fn with_the_source_unreachable_panning_stays_responsive_and_the_note_says_so(cx: &mut TestAppContext) {
    let around = around();
    // Every request is closed with no answer.
    let closing = Server::start(|_| Reply::Close);
    set_tile_source_for_test(&closing.url("/planet"));
    let typing = open_talk(cx, &around, &map_talk(ONLINE), false);
    answer(cx, &typing, MAP_TILES_ALLOW_ID);
    until(cx, &[typing.handle], "the source found unreachable", |_| stagepack_studio::map_tiles::unreachable());
    select_map(&typing, cx);
    let said = map_said(MAP_TILES_UNREACHABLE);
    until(cx, &[typing.handle], "the note", |cx| typing.status(cx).as_deref() == Some(said.as_str()));
    assert_eq!(MAP_TILES_UNREACHABLE, "Background maps can't be reached right now, so parts of this map are blank.");
    // Moved by hand, every step of a drag is handled at once: no frame is waited for.
    click_on(&typing, cx, MAP_MOVE_ID);
    let canvas = cx.read(|cx| typing.view.read(cx).slide_canvas().clone());
    until(cx, &[typing.handle], "the first live frame", |cx| cx.read(|cx| canvas.read(cx).map_pictures()).first().is_some_and(|(frame, _)| frame.is_some()));
    let map = thing(&typing, cx, "<Map");
    let from = middle(&typing, cx, &map) + point(px(-60.), px(60.));
    let mut slowest = Duration::ZERO;
    cx.update_window(typing.handle, |_, window, cx| {
        let modifiers = Default::default();
        window.render_frame(cx);
        window.dispatch_event(MouseMoveEvent { position: from, pressed_button: None, modifiers }.to_platform_input(), cx);
        window.dispatch_event(MouseDownEvent { button: MouseButton::Left, position: from, modifiers, click_count: 1, first_mouse: false }.to_platform_input(), cx);
        for step in 1..=30 {
            let began = Instant::now();
            let to = from + point(px(step as f32 * 6.), px(0.));
            window.dispatch_event(MouseMoveEvent { position: to, pressed_button: Some(MouseButton::Left), modifiers }.to_platform_input(), cx);
            window.render_frame(cx);
            slowest = slowest.max(began.elapsed());
        }
        window.dispatch_event(MouseUpEvent { button: MouseButton::Left, position: from + point(px(180.), px(0.)), modifiers, click_count: 1 }.to_platform_input(), cx);
    })
    .unwrap();
    // Generous for a loaded machine, and far under the 20 s a tile may take: no step waited on
    // the network, or on a frame.
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
    idle(cx, &[typing.handle], 300);
    assert!(stagepack_studio::map_tiles::unreachable());
    assert!(around.tiles_asked().is_empty(), "the test's own source was never asked");
}

#[gpui_kit::test]
fn a_packed_tile_is_used_and_not_fetched(cx: &mut TestAppContext) {
    let around = around();
    let typing = open_talk(cx, &around, &map_talk(ONLINE), true);
    // Before any yes, the still draws the pack.
    until(cx, &[typing.handle], "the packed background in the still", |cx| still_not_land(cx, &typing) > 0.2);
    answer(cx, &typing, MAP_TILES_ALLOW_ID);
    idle(cx, &[typing.handle], 800);
    let show = rehearse(&typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    until(cx, &windows, "the packed background in the show", |cx| frame_not_land(cx, &show.canvas(cx)) > 0.2);
    idle(cx, &windows, 800);
    wait_tiles_idle_for_test();
    let asked = around.tiles_asked();
    assert!(asked.iter().all(|&id| !fixture().covers(id)), "a packed tile was fetched: {asked:?}");
}

#[gpui_kit::test]
fn both_windows_show_the_background_and_fetch_once(cx: &mut TestAppContext) {
    let around = around();
    let typing = open_talk(cx, &around, &map_talk(ONLINE), false);
    answer(cx, &typing, MAP_TILES_ALLOW_ID);
    let show = rehearse(&typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    let presenter = presenter_canvas(&show, cx);
    until(cx, &windows, "the background in both windows", |cx| frame_not_land(cx, &show.canvas(cx)) > 0.2 && frame_not_land(cx, &presenter) > 0.2);
    idle(cx, &windows, 800);
    wait_tiles_idle_for_test();
    let asked = around.tiles_asked();
    assert!(!asked.is_empty());
    let mut once = asked.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), asked.len(), "a tile was fetched twice: {asked:?}");
    let tilejsons = around.server.heads.lock().unwrap().iter().filter(|head| head.first().is_some_and(|line| line.contains(" /planet "))).count();
    assert_eq!(tilejsons, 1, "the source is asked for once");
}

#[gpui_kit::test]
fn a_remembered_folder_is_used_by_the_show_wherever_the_editor_is(cx: &mut TestAppContext) {
    let around = around();
    let folder = tempfile::tempdir().unwrap();
    write_talk(folder.path(), &format!("# Title\n\n---\n\n{}\n", map_tag(ONLINE)), false);
    TilePermissions::load(around.permissions()).allow(folder.path()).unwrap();
    // Opened afresh, the editor on the title slide, with no map on screen.
    let typing = open_folder(cx, folder, None);
    assert_eq!(typing.current(cx), 0);
    assert_eq!(answer_of(cx, &typing), TilesAnswer::Allowed, "the folder's yes is taken in as the talk is opened");
    let show = rehearse(&typing, cx);
    show.press(cx, "right");
    let windows = [typing.handle, show.audience, show.presenter];
    until(cx, &windows, "the show's map fetched and drawn", |cx| !around.tiles_asked().is_empty() && frame_not_land(cx, &show.canvas(cx)) > 0.2);
    assert!(!asked(cx, typing.handle));
}

#[gpui_kit::test]
fn a_burst_of_tiles_redraws_a_live_map_once_a_look_at_most(cx: &mut TestAppContext) {
    // The source has no tile at all, so the show's frames always lack theirs.
    let around = around_with(|_, _| Some(Reply::Fixed(404, Vec::new(), b"not here".to_vec())));
    let typing = open_talk(cx, &around, &map_talk(ONLINE), false);
    answer(cx, &typing, MAP_TILES_ALLOW_ID);
    let show = rehearse(&typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    let (audience, presenter) = (show.canvas(cx), presenter_canvas(&show, cx));
    let live = |cx: &mut TestAppContext, canvas: &Entity<SlideCanvas>| cx.read(|cx| canvas.read(cx).map_pictures()).first().is_some_and(|(frame, _)| frame.is_some());
    until(cx, &windows, "the show's live maps, and the tiles asked for", |cx| live(cx, &audience) && live(cx, &presenter) && !around.tiles_asked().is_empty());
    idle(cx, &windows, 800);
    wait_tiles_idle_for_test();
    // Anything a look found already is drawn first.
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        for window in windows {
            show::render(cx, window);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let before = stagepack_studio::map_view::frames_drawn();
    // A burst of arrivals, the windows drawn all the while, with no look between.
    for _ in 0..20 {
        slides_engine::note_tiles_arrived();
        for window in windows {
            show::render(cx, window);
        }
        std::thread::sleep(Duration::from_millis(5));
        for window in windows {
            show::render(cx, window);
        }
    }
    assert_eq!(stagepack_studio::map_view::frames_drawn(), before, "nothing is drawn again between looks");
    // One look: each window's map drawn again once.
    cx.executor().advance_clock(stagepack_studio::slide_canvas::MAP_TILES_LOOK);
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        for window in windows {
            show::render(cx, window);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let drawn = stagepack_studio::map_view::frames_drawn() - before;
    assert!((1..=2).contains(&drawn), "{drawn} frames for one look in two windows");
}

// Check.

#[test]
fn check_says_a_map_whose_background_isnt_packed() {
    let around = around();
    assert_eq!(MAP_BACKGROUND_NOT_PACKED, "This map's background isn't packed, so the show needs the internet for it. Pack for travel to take it along.");
    let says = |source: &str, packed: bool| {
        let dir = tempfile::tempdir().unwrap();
        write_talk(dir.path(), source, packed);
        let mut talk = stagepack_studio::ai_tool::open_talk(dir.path()).unwrap();
        stagepack_studio::ai_tool::slide_problems(&mut talk, 0)
    };
    let not_packed = MAP_BACKGROUND_NOT_PACKED.to_string();
    assert!(says(&map_talk(ONLINE), false).contains(&not_packed));
    assert!(says(&map_talk("basemap=\"streets\""), false).contains(&not_packed), "online or not");
    // The fixture holds every tile of a view inside its area.
    let inside = "<Map src=\"assets/places.geojson\" basemap=\"light\" online=\"true\" center=\"59.93 10.74\" zoom=\"13\" x=\"480\" y=\"270\" w=\"200\" h=\"120\" />\n";
    assert!(!says(inside, true).contains(&not_packed), "{:?}", says(inside, true));
    assert!(says(inside, false).contains(&not_packed));
    // No background, nothing to pack.
    assert!(!says(&map_talk(""), false).contains(&not_packed));
    assert_eq!(around.hits(), 0, "check sends nothing");
}
