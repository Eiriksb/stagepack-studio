//! How long a frame of a map over a background takes to draw: timing; run in release.
//! `scripts/cargo-safe.sh test --release -p stagepack-studio --features test-hooks --test basemap_timing`

use std::sync::Arc;
use std::time::{Duration, Instant};

use slides_engine::{Basemap, Fonts, Ground, MAP_TILES_FILE, MapLook, MapOn, MapView, MemoryFiles, Projected, Rect, StyleAttrs, TileSet, draw_map, from_world, layer_styles, read_map_data, set_map_draw_threads};
use toolkit::Theme;

/// The most a 1080p frame of a `streets` background at zoom 14 may take, its median of 30, drawn
/// on [`THREADS`] threads.
const MOST: Duration = Duration::from_millis(16);
/// How many threads the frame is timed on: a laptop's cores, not a workstation's.
const THREADS: usize = 4;

fn read(path: &str) -> Arc<[u8]> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Arc::from(std::fs::read(root.join(path)).unwrap_or_else(|why| panic!("{path}: {why}")))
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timed in a release build")]
fn a_streets_frame_at_1080p_draws_within_16_ms_at_4_threads() {
    // The example's data, over the engine's fixture tiles of its area.
    let files = MemoryFiles::new(vec![
        ("assets/fields.geojson".to_string(), read("fixtures/map/assets/fields.geojson")),
        ("assets/walk.gpx".to_string(), read("fixtures/map/assets/walk.gpx")),
        ("assets/stops.csv".to_string(), read("fixtures/map/assets/stops.csv")),
        ("assets/stops.style.json".to_string(), read("fixtures/map/assets/stops.style.json")),
        (MAP_TILES_FILE.to_string(), read("crates/engine/tests/fixtures/basemap/area.pmtiles")),
    ]);
    let on = MapOn {
        srcs: vec!["assets/fields.geojson".into(), "assets/walk.gpx".into(), "assets/stops.csv".into()],
        start: None,
        views: Vec::new(),
        basemap: Basemap::Streets,
        online: false,
        style: StyleAttrs::default(),
        rect: Rect { x: 0.0, y: 0.0, w: 960.0, h: 540.0 },
        rotate: 0.0,
    };
    let data = read_map_data(&files, &on.srcs);
    assert!(data.notices.is_empty(), "{:?}", data.notices);
    let theme = Theme::default();
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let (tiles, notices) = TileSet::for_talk(&files);
    assert!(notices.is_empty(), "{notices:?}");
    let mut fonts = Fonts::bundled_only();
    // The middle of the fixture's tiles of zoom 14, seen at zoom 13 drawn at 2 pixels a unit:
    // tiles of zoom 14.
    let side = 512.0 / 16384.0;
    let middle = from_world((8681.0 * side, 4764.0 * side));
    let view = MapView { lat: middle.lat, lon: middle.lon, zoom: 13.0, turn: 0.0, tilt: 0.0 };
    let look = MapLook { view, hidden: &[], highlight: &[], scale: 2.0, ground: Some(Ground { basemap: Basemap::Streets, tiles: &tiles }), attribution: true };
    // Once to decode its tiles and shape its labels, as the first frame of a map does.
    draw_map(&projected, &styles, &look, &theme, &mut fonts, 1920, 1080);
    let mut median = |threads: usize| {
        set_map_draw_threads(threads);
        let mut times: Vec<Duration> = (0..30)
            .map(|frame| {
                // Panning a little each frame, as a drag does, within the fixture's tiles.
                let view = MapView { lon: view.lon + (frame % 10) as f64 * 0.0004, ..view };
                let look = MapLook { view, ..look };
                let began = Instant::now();
                let pixmap = draw_map(&projected, &styles, &look, &theme, &mut fonts, 1920, 1080);
                let took = began.elapsed();
                assert_eq!((pixmap.width(), pixmap.height()), (1920, 1080));
                took
            })
            .collect();
        times.sort();
        eprintln!("a 1080p streets frame on {threads} threads: median {:?}, least {:?}, most {:?}", times[15], times[0], times[29]);
        times[15]
    };
    // For the record: how it goes with fewer threads and more.
    for threads in [1, 2, 8] {
        median(threads);
    }
    let timed = median(THREADS);
    set_map_draw_threads(0);
    assert!(timed <= MOST, "{timed:?} on {THREADS} threads");
}
