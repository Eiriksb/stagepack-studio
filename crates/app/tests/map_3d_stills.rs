//! The still of a tilted map: drawn in 3D by the app's drawer, its raised blocks above their flat
//! places, the attribution upright in its corner and no pixel left clear; drawn flat, and counted
//! so, where nothing can draw 3D; and never fetching a tile.
//!
//! Each test makes its own talk, and draws on the software adapter where there is one. A test that
//! needs 3D skips, saying so, where this computer has no adapter at all. They run one at a time, as
//! they share the app's one drawer, the engine's tile cache and the source's test hook.

#[path = "support/server.rs"]
mod server;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use slides_engine::{Deck, DisplayItem, FolderFiles, Fonts, MapLook, MapView, Pixmap, Projected};
use toolkit::{Color, Theme};
use slides_model::{AdapterKind, Drawer, DrawerOptions};
use stagepack_studio::export::{ExportInput, ExportKind, run_export};
use stagepack_studio::model_view;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A test running alone. The app's drawer is closed as it ends, as a program that ends while a
/// driver lets go of a device can crash in the driver.
struct Alone(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Drop for Alone {
    fn drop(&mut self) {
        let closed = model_view::close_drawer(Duration::from_secs(30));
        if !std::thread::panicking() {
            assert!(closed, "the drawer's thread never ended");
        }
    }
}

/// Waits for `drawer` to say whether it can draw.
fn ready(drawer: &Drawer) -> bool {
    let began = Instant::now();
    loop {
        if let Some(ready) = drawer.ready() {
            return ready.is_ok();
        }
        assert!(began.elapsed() < Duration::from_secs(60), "the drawer never said whether it can draw");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Has the app draw with `drawer` from now on, waiting for the one before to let go of its device.
fn use_drawer(drawer: Drawer) {
    if let Some(old) = model_view::use_drawer(drawer) {
        assert!(old.join().unwrap(), "the drawer before let go of its device");
    }
}

/// Runs alone, the app drawing on the software adapter where there is one, else on any; and
/// whether it can draw at all.
fn alone_drawing() -> (Alone, bool) {
    let alone = Alone(ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    for options in [DrawerOptions { only: Some(AdapterKind::Software), ..DrawerOptions::default() }, DrawerOptions::default()] {
        let drawer = Drawer::start_with(options);
        let can = ready(&drawer);
        use_drawer(drawer);
        if can {
            return (alone, true);
        }
    }
    (alone, false)
}

/// Runs alone with 3D drawn, or `None` after saying why `test` is skipped.
fn alone(test: &str) -> Option<Alone> {
    match alone_drawing() {
        (alone, true) => Some(alone),
        (_, false) => {
            eprintln!("{test} skipped: no graphics adapter, not even a software one, can be had here.");
            None
        }
    }
}

/// A made-up block by the harbour, 200 m high: about 110 m each way round 59.93, 10.74.
const BLOCK: &str = r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"name":"Tall Block","height":200},"geometry":{"type":"Polygon","coordinates":[[[10.739,59.9295],[10.741,59.9295],[10.741,59.9305],[10.739,59.9305],[10.739,59.9295]]]}}]}"#;

/// The block's colour.
const RED: [u8; 3] = [0xd0, 0x20, 0x20];

/// A map of the block, `attrs` added to its tag, in a box 640 by 360.
fn block_map(attrs: &str) -> String {
    format!("# Map\n\n<Map src=\"assets/block.geojson\" center=\"59.93 10.74\" zoom=\"15\" fill=\"#d02020\" height=\"height\" {attrs} x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n")
}

/// A talk folder holding the block as `assets/block.geojson`.
fn block_folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/block.geojson"), BLOCK).unwrap();
    folder
}

/// The deck of `source` in `folder`, its 3D drawn by the app's drawer if `in_3d`.
fn deck(source: &str, folder: &std::path::Path, in_3d: bool) -> Deck {
    let mut deck = Deck::open(Box::new(FolderFiles::new(folder.to_path_buf())), Fonts::bundled_only(), source.to_string());
    deck.draw_models_with(Arc::new(model_view::draw_still));
    if in_3d {
        deck.draw_scenes_with(Arc::new(model_view::draw_scene_still));
    }
    deck
}

/// The still slide 0 of `deck` shows of its map.
fn still_of(deck: &mut Deck) -> Arc<Pixmap> {
    let spec = deck.specs(0).iter().find(|spec| spec.map.is_some()).expect("the map has a layer").clone();
    spec.items
        .iter()
        .find_map(|item| match item {
            DisplayItem::Picture { pixmap, .. } => Some(pixmap.clone()),
            _ => None,
        })
        .expect("the map's still")
}

/// The still of `source`'s map in `folder`, drawn in 3D where it can be.
fn still(source: &str, folder: &std::path::Path) -> Arc<Pixmap> {
    still_of(&mut deck(source, folder, true))
}

/// The pixel at `(x, y)` of `still`, as straight RGB.
fn rgb(still: &Pixmap, x: u32, y: u32) -> [u8; 3] {
    let pixel = still.pixel(x, y).unwrap().demultiply();
    [pixel.red(), pixel.green(), pixel.blue()]
}

/// Whether `pixel` is the block's red, however lit: red well above green and blue.
fn reddish(pixel: [u8; 3]) -> bool {
    let [r, g, b] = pixel.map(i32::from);
    r > 60 && r > 2 * g && r > 2 * b
}

/// `pixel`'s colour, its brightness taken away.
fn hue(pixel: [u8; 3]) -> [f32; 3] {
    let sum = pixel.iter().map(|&c| f32::from(c)).sum::<f32>().max(1.0);
    pixel.map(|c| f32::from(c) / sum)
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(&b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt()
}

/// Whether two pixels are the same, each channel within `within`.
fn near(a: [u8; 3], b: [u8; 3], within: u8) -> bool {
    a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= within)
}

/// The rows of the middle column above the block's flat place at tilt 0, which reaches about
/// 46 pixels each way from the middle.
const ABOVE: std::ops::Range<u32> = 10..130;

#[test]
fn a_tilted_maps_still_shows_its_raised_block_above_its_flat_place() {
    let Some(_alone) = alone("a_tilted_maps_still_shows_its_raised_block_above_its_flat_place") else { return };
    let folder = block_folder();
    let tilted = still(&block_map("tilt=\"45\""), folder.path());
    let flat = still(&block_map(""), folder.path());
    assert_eq!((tilted.width(), tilted.height()), (640, 360));
    assert_eq!((flat.width(), flat.height()), (640, 360));
    // Flat, the block is a pale square by the middle: above it is the ground.
    assert!(reddish(rgb(&flat, 320, 180)) || rgb(&flat, 320, 180)[0] > rgb(&flat, 320, 180)[2], "the flat block is at the middle");
    let ground = slides_engine::map_ground(&Theme::default());
    for y in ABOVE {
        assert!(near(rgb(&flat, 320, y), [ground.r, ground.g, ground.b], 2), "flat, the ground at row {y}");
    }
    // Tilted, its walls and top stand above where it lies.
    let raised = ABOVE.filter(|&y| reddish(rgb(&tilted, 320, y))).count();
    assert!(raised >= 20, "only {raised} rows above its flat place are the block's red");
}

#[test]
fn a_highlight_lights_the_block_in_the_accent() {
    let Some(_alone) = alone("a_highlight_lights_the_block_in_the_accent") else { return };
    let folder = block_folder();
    let files = FolderFiles::new(folder.path().to_path_buf());
    let theme = Theme::default();
    let on = slides_engine::MapOn {
        srcs: vec!["assets/block.geojson".to_string()],
        start: Some(MapView { lat: 59.93, lon: 10.74, zoom: 15.0, turn: 0.0, tilt: 45.0 }),
        views: Vec::new(),
        basemap: slides_engine::Basemap::None,
        online: false,
        style: slides_engine::StyleAttrs { fill: Some(Color::rgb(RED[0], RED[1], RED[2])), height: Some("height".to_string()), ..Default::default() },
        rect: slides_engine::Rect { x: 0.0, y: 0.0, w: 640.0, h: 360.0 },
        rotate: 0.0,
    };
    let data = slides_engine::read_map_data(&files, &on.srcs);
    let (styles, _) = slides_engine::layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let heights = slides_engine::feature_heights(&data, &styles);
    let mut fonts = Fonts::bundled_only();
    let drawn = |highlight: &[(usize, usize)], fonts: &mut Fonts| {
        let look = MapLook { view: on.start.unwrap(), hidden: &[], highlight, scale: 1.0, ground: None, attribution: true };
        slides_engine::draw_tilted_map(&projected, &styles, &heights, &look, (640.0, 360.0), &theme, fonts, (640, 360), model_view::draw_scene_still).unwrap()
    };
    let plain = drawn(&[], &mut fonts);
    let lit = drawn(&[(0, 0)], &mut fonts);
    let rows: Vec<u32> = ABOVE.filter(|&y| reddish(rgb(&plain, 320, y))).collect();
    assert!(rows.len() >= 20, "the block stands above its flat place");
    let accent = hue([theme.accent.r, theme.accent.g, theme.accent.b]);
    for y in rows {
        let pixel = hue(rgb(&lit, 320, y));
        assert!(apart(pixel, accent) < apart(pixel, hue(RED)), "row {y} is lit in the accent: {:?}", rgb(&lit, 320, y));
        assert!(!reddish(rgb(&lit, 320, y)));
    }
}

#[test]
fn a_tilted_still_keeps_the_attribution_upright_in_its_corner() {
    let Some(_alone) = alone("a_tilted_still_keeps_the_attribution_upright_in_its_corner") else { return };
    let folder = block_folder();
    // A light background with no tiles anywhere: its land, and its attribution bottom-right.
    let tilted = still(&block_map("basemap=\"light\" tilt=\"45\" turn=\"-35\""), folder.path());
    let flat = still(&block_map("basemap=\"light\""), folder.path());
    let (w, h) = (tilted.width(), tilted.height());
    let strip = (w - 300, h - 24, 294, 18);
    let first = rgb(&flat, strip.0, strip.1);
    let mut varies = false;
    for y in strip.1..strip.1 + strip.3 {
        for x in strip.0..strip.0 + strip.2 {
            assert!(near(rgb(&tilted, x, y), rgb(&flat, x, y), 2), "({x}, {y}) is {:?} tilted and {:?} flat", rgb(&tilted, x, y), rgb(&flat, x, y));
            varies |= rgb(&flat, x, y) != first;
        }
    }
    assert!(varies, "the attribution's text is there");
}

#[test]
fn a_tall_box_at_tilt_60_has_no_clear_pixels() {
    let Some(_alone) = alone("a_tall_box_at_tilt_60_has_no_clear_pixels") else { return };
    let folder = block_folder();
    let source = "# Map\n\n<Map src=\"assets/block.geojson\" center=\"59.93 10.74\" zoom=\"15\" fill=\"#d02020\" height=\"height\" tilt=\"60\" x=\"100\" y=\"100\" w=\"200\" h=\"600\" />\n";
    let mut deck = deck(source, folder.path(), true);
    let tall = still_of(&mut deck);
    assert_eq!((tall.width(), tall.height()), (200, 600));
    assert_eq!(deck.maps_drawn_flat(&[0]), 0, "drawn in 3D");
    assert!(tall.pixels().iter().all(|pixel| pixel.alpha() == 255), "no pixel is clear");
    // Past the horizon, at the top, is the map's ground colour.
    let ground = slides_engine::map_ground(&Theme::default());
    assert!(near(rgb(&tall, 100, 0), [ground.r, ground.g, ground.b], 2), "{:?}", rgb(&tall, 100, 0));
}

#[test]
fn with_no_adapter_the_still_is_flat_and_counted() {
    let _alone = Alone(ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    let no_adapter = Drawer::start_with(DrawerOptions { no_adapter: true, ..DrawerOptions::default() });
    assert!(!ready(&no_adapter));
    use_drawer(no_adapter);
    let folder = block_folder();
    let source = block_map("tilt=\"45\"");
    let mut tilted = deck(&source, folder.path(), true);
    let drawn = still_of(&mut tilted);
    // Drawn flat: the map at tilt 0, as it was before 3D.
    let flat = still_of(&mut deck(&block_map(""), folder.path(), true));
    assert_eq!(drawn.data(), flat.data(), "the flat still");
    assert_eq!(tilted.maps_drawn_flat(&[0]), 1);
    // A deck given nothing to draw 3D with draws it flat too, and a flat map isn't counted.
    let mut nothing = deck(&source, folder.path(), false);
    assert_eq!(still_of(&mut nothing).data(), flat.data());
    assert_eq!(nothing.maps_drawn_flat(&[0]), 1);
    assert_eq!(deck(&block_map(""), folder.path(), true).maps_drawn_flat(&[0]), 0);
    assert_eq!(nothing.maps_drawn_flat(&[]), 0, "only the slides asked about");
}

/// A loopback source that counts what it's asked, its tile template pointing back at itself, and
/// a scratch cache, the app's fetcher told to use both, as in a window whose talk said yes.
fn loopback_source() -> (server::Server, tempfile::TempDir) {
    let base: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
    let server = server::Server::start({
        let base = base.clone();
        move |path| {
            if path == "/planet" {
                let template = format!("{}/planet/v1/{{z}}/{{x}}/{{y}}.pbf", base.get().unwrap());
                return server::ok(serde_json::to_vec(&serde_json::json!({ "tilejson": "3.0.0", "tiles": [template], "minzoom": 0, "maxzoom": 14 })).unwrap());
            }
            server::Reply::Fixed(404, Vec::new(), b"not here".to_vec())
        }
    });
    base.set(server.base.clone()).unwrap();
    stagepack_studio::map_tiles::source::set_tile_source_for_test(&server.url("/planet"));
    let scratch = tempfile::tempdir().unwrap();
    let cache = Arc::new(stagepack_studio::map_tiles::cache::DiskCache::in_folder(scratch.path().join("map-tiles"), 64 << 20));
    stagepack_studio::map_tiles::use_tiles_for_test(cache);
    (server, scratch)
}

#[test]
fn a_tilted_still_fetches_nothing() {
    // Drawn in 3D where it can be, else flat: neither fetches.
    let (_alone, _) = alone_drawing();
    let (server, _scratch) = loopback_source();
    let folder = block_folder();
    let source = block_map("basemap=\"streets\" online=\"true\" tilt=\"60\" turn=\"-35\"");
    still(&source, folder.path());
    for kind in [ExportKind::Pdf, ExportKind::PowerPoint] {
        let input = ExportInput { source: source.clone(), files: Arc::new(FolderFiles::new(folder.path().to_path_buf())), talk_fonts: Vec::new() };
        let out = tempfile::tempdir().unwrap();
        run_export(input, kind, &out.path().join(format!("talk.{}", kind.extension()))).unwrap();
    }
    stagepack_studio::map_tiles::wait_tiles_idle_for_test();
    assert_eq!(server.hits.load(std::sync::atomic::Ordering::SeqCst), 0, "a still and an export never ask the source for anything");
}

// The owner's look check.

/// Twelve made-up farm buildings between the example's fields, each 4 to 30 m high: a farmhouse,
/// barns, silos, sheds and a tower, as (name, height in metres, west, south, east, north).
const FARM_BUILDINGS: [(&str, f64, f64, f64, f64, f64); 12] = [
    ("Farmhouse", 9.0, 10.7420, 59.9280, 10.7440, 59.9288),
    ("Big barn", 14.0, 10.7450, 59.9282, 10.7490, 59.9294),
    ("Small barn", 8.0, 10.7500, 59.9270, 10.7520, 59.9280),
    ("North silo", 26.0, 10.7462, 59.9298, 10.7468, 59.9301),
    ("South silo", 22.0, 10.7472, 59.9298, 10.7478, 59.9301),
    ("Water tower", 30.0, 10.7395, 59.9262, 10.7400, 59.9265),
    ("Tool shed", 4.0, 10.7410, 59.9268, 10.7418, 59.9272),
    ("Stable", 7.0, 10.7360, 59.9285, 10.7390, 59.9292),
    ("Grain store", 12.0, 10.7530, 59.9284, 10.7555, 59.9292),
    ("Workshop", 6.0, 10.7505, 59.9250, 10.7525, 59.9258),
    ("Hay loft", 11.0, 10.7340, 59.9262, 10.7360, 59.9272),
    ("Cottage", 5.0, 10.7435, 59.9245, 10.7448, 59.9251),
];

/// The farm's buildings as GeoJSON, each a rectangle.
fn farm_buildings() -> String {
    let features: Vec<String> = FARM_BUILDINGS
        .iter()
        .map(|(name, height, w, s, e, n)| {
            format!(r#"{{"type":"Feature","properties":{{"name":"{name}","height":{height}}},"geometry":{{"type":"Polygon","coordinates":[[[{w},{s}],[{e},{s}],[{e},{n}],[{w},{n}],[{w},{s}]]]}}}}"#)
        })
        .collect();
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(","))
}

/// A talk folder holding the example's farm, its packed background, and the buildings.
fn farm_folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let assets = folder.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/map/assets");
    for name in ["basemap.pmtiles", "fields.geojson", "stops.csv", "stops.style.json", "walk.gpx"] {
        std::fs::copy(example.join(name), assets.join(name)).unwrap();
    }
    std::fs::write(assets.join("buildings.geojson"), farm_buildings()).unwrap();
    std::fs::write(assets.join("buildings.style.json"), r##"{"fill": "#b5651d", "height": "height", "label": "name"}"##).unwrap();
    folder
}

const FARM_SRCS: &str = "assets/fields.geojson;assets/walk.gpx;assets/stops.csv;assets/buildings.geojson";
/// Where the farm is seen from: by the farmhouse, close in.
const FARM_VIEW: (f64, f64, f64) = (59.9278, 10.7445, 15.2);

/// Writes stills of the farm, tilted, to the folder `LOOK_CHECK_DIR` names, for the owner to look
/// at: tilt 30, 45 and 60 at turn 0 and −35 over each background, one flat for each, and one with
/// the farmhouse highlighted. Run by hand:
/// `LOOK_CHECK_DIR=… scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test map_3d_stills -- --ignored look_check_3d_stills`.
#[test]
#[ignore = "writes PNGs for the owner's look check"]
fn look_check_3d_stills() {
    let Some(out) = std::env::var_os("LOOK_CHECK_DIR") else {
        eprintln!("look_check_3d_stills skipped: LOOK_CHECK_DIR isn't set.");
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let Some(_alone) = alone("look_check_3d_stills") else { return };
    let folder = farm_folder();
    let (lat, lon, zoom) = FARM_VIEW;
    let tag = |basemap: &str, turn: f64, tilt: f64| {
        format!("# Farm\n\n<Map src=\"{FARM_SRCS}\" basemap=\"{basemap}\" center=\"{lat} {lon}\" zoom=\"{zoom}\" turn=\"{turn}\" tilt=\"{tilt}\" x=\"0\" y=\"0\" w=\"1600\" h=\"900\" />\n")
    };
    for basemap in ["light", "streets", "dark"] {
        for turn in [0.0, -35.0] {
            for tilt in [0.0, 30.0, 45.0, 60.0] {
                if tilt == 0.0 && turn != 0.0 {
                    continue;
                }
                let mut deck = deck(&tag(basemap, turn, tilt), folder.path(), true);
                let still = still_of(&mut deck);
                assert_eq!(deck.maps_drawn_flat(&[0]), 0, "drawn in 3D");
                let name = format!("farm-{basemap}-turn{}-tilt{}.png", turn as i32, tilt as i32);
                std::fs::write(out.join(&name), still.encode_png().unwrap()).unwrap();
            }
        }
    }
    // The farmhouse highlighted, lit in the accent.
    let files = FolderFiles::new(folder.path().to_path_buf());
    let theme = Theme::default();
    let view = MapView { lat, lon, zoom, turn: -35.0, tilt: 45.0 };
    let on = slides_engine::MapOn {
        srcs: FARM_SRCS.split(';').map(str::to_string).collect(),
        start: Some(view),
        views: Vec::new(),
        basemap: slides_engine::Basemap::Light,
        online: false,
        style: slides_engine::StyleAttrs::default(),
        rect: slides_engine::Rect { x: 0.0, y: 0.0, w: 1600.0, h: 900.0 },
        rotate: 0.0,
    };
    let data = slides_engine::read_map_data(&files, &on.srcs);
    let (styles, _) = slides_engine::layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let heights = slides_engine::feature_heights(&data, &styles);
    let farmhouse = (3, 0);
    assert_eq!(heights.of(farmhouse), Some(9.0), "the farmhouse is raised");
    let tiles = slides_engine::TileSet::for_talk(&files).0;
    let ground = Some(slides_engine::Ground { basemap: slides_engine::Basemap::Light, tiles: &tiles });
    let look = MapLook { view, hidden: &[], highlight: &[farmhouse], scale: 1.0, ground, attribution: true };
    let mut fonts = Fonts::bundled_only();
    let lit = slides_engine::draw_tilted_map(&projected, &styles, &heights, &look, (1600.0, 900.0), &theme, &mut fonts, (1600, 900), model_view::draw_scene_still).unwrap();
    std::fs::write(out.join("farm-light-turn-35-tilt45-highlight.png"), lit.encode_png().unwrap()).unwrap();
}
