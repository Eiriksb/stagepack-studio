//! How long a frame of a map takes to draw: timing; run in release.
//! `scripts/cargo-safe.sh test --release -p stagepack-studio --features test-hooks --test map_timing`

use std::sync::Arc;
use std::time::{Duration, Instant};

use slides_engine::{Basemap, Fonts, MapLook, MapOn, MapView, MemoryFiles, Projected, Rect, Shape, StyleAttrs, draw_map, layer_styles, map_bounds, read_map_data, set_map_draw_threads};
use toolkit::Theme;

/// The most a 1080p frame of a 200,000-vertex map may take, its median of 30, drawn on
/// [`THREADS`] threads.
const MOST: Duration = Duration::from_millis(16);
/// How many threads the frame is timed on: a laptop's cores, not a workstation's.
const THREADS: usize = 4;

/// Made-up country shapes: `count` polygons of `sides` vertices each, in a grid over the world,
/// each named, with a hole in every third.
fn shapes(count: usize, sides: usize) -> String {
    let across = (count as f64).sqrt().ceil() as usize;
    let features: Vec<String> = (0..count)
        .map(|at| {
            let (col, row) = (at % across, at / across);
            let (lon, lat) = (-170.0 + 340.0 * (col as f64 + 0.5) / across as f64, -60.0 + 120.0 * (row as f64 + 0.5) / across as f64);
            let radius = 120.0 / across as f64 * 0.45;
            let ring = |r: f64, n: usize| -> String {
                let points: Vec<String> = (0..=n)
                    .map(|k| {
                        let a = std::f64::consts::TAU * (k % n) as f64 / n as f64;
                        let wobble = 1.0 + 0.15 * (a * 7.0 + at as f64).sin();
                        format!("[{:.5},{:.5}]", lon + r * wobble * a.cos(), lat + r * wobble * a.sin())
                    })
                    .collect();
                format!("[{}]", points.join(","))
            };
            let rings = if at % 3 == 0 { format!("{},{}", ring(radius, sides - 24), ring(radius * 0.3, 24)) } else { ring(radius, sides) };
            format!(r#"{{"type":"Feature","properties":{{"name":"Land {at}"}},"geometry":{{"type":"Polygon","coordinates":[{rings}]}}}}"#)
        })
        .collect();
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(","))
}

/// Made-up roads: `count` lines of `points` vertices each, across the world.
fn roads(count: usize, points: usize) -> String {
    let features: Vec<String> = (0..count)
        .map(|at| {
            let lat = -55.0 + 110.0 * at as f64 / count as f64;
            let coords: Vec<String> = (0..points)
                .map(|k| {
                    let lon = -175.0 + 350.0 * k as f64 / points as f64;
                    format!("[{lon:.5},{:.5}]", lat + 2.0 * (k as f64 * 0.05 + at as f64).sin())
                })
                .collect();
            format!(r#"{{"type":"Feature","properties":{{"name":"Road {at}"}},"geometry":{{"type":"LineString","coordinates":[{}]}}}}"#, coords.join(","))
        })
        .collect();
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(","))
}

/// Made-up towns: `count` points.
fn towns(count: usize) -> String {
    let mut csv = String::from("name,lat,lon\n");
    for at in 0..count {
        let lon = -175.0 + 350.0 * ((at * 7919) % count) as f64 / count as f64;
        let lat = -60.0 + 120.0 * ((at * 104_729) % count) as f64 / count as f64;
        csv.push_str(&format!("Town {at},{lat:.5},{lon:.5}\n"));
    }
    csv
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timed in a release build")]
fn a_200000_vertex_map_draws_a_1080p_frame_within_16_ms() {
    // 100,000 vertices of shapes, 90,000 of roads and 10,000 towns, labelled.
    let files = MemoryFiles::new(vec![
        ("assets/land.geojson".to_string(), Arc::from(shapes(500, 200).into_bytes())),
        ("assets/roads.geojson".to_string(), Arc::from(roads(300, 300).into_bytes())),
        ("assets/towns.csv".to_string(), Arc::from(towns(10_000).into_bytes())),
    ]);
    let on = MapOn {
        srcs: vec!["assets/land.geojson".into(), "assets/roads.geojson".into(), "assets/towns.csv".into()],
        start: None,
        views: Vec::new(),
        basemap: Basemap::None,
        online: false,
        style: StyleAttrs { label: Some("name".into()), ..StyleAttrs::default() },
        rect: Rect { x: 0.0, y: 0.0, w: 960.0, h: 540.0 },
        rotate: 0.0,
    };
    let data = read_map_data(&files, &on.srcs);
    let vertices: usize = data
        .layers
        .iter()
        .flat_map(|layer| &layer.features)
        .map(|feature| match &feature.shape {
            Shape::Points(points) => points.len(),
            Shape::Lines(lines) => lines.iter().map(Vec::len).sum(),
            Shape::Polygons(polygons) => polygons.iter().flatten().map(Vec::len).sum(),
        })
        .sum();
    assert!(vertices >= 200_000, "{vertices} vertices, {:?}", data.notices);
    let theme = Theme::default();
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let mut fonts = Fonts::bundled_only();
    let view = MapView::fitting(map_bounds(&data).unwrap(), 960.0, 540.0);
    let look = MapLook { view, hidden: &[], highlight: &[], scale: 2.0, ground: None, attribution: true };
    // Once to shape its labels, as the first frame of a map does.
    draw_map(&projected, &styles, &look, &theme, &mut fonts, 1920, 1080);
    let mut median = |threads: usize| {
        set_map_draw_threads(threads);
        let mut times: Vec<Duration> = (0..30)
            .map(|frame| {
                // Panning a little each frame, as a drag does.
                let view = MapView { lon: view.lon + frame as f64 * 0.2, ..view };
                let look = MapLook { view, ..look };
                let began = Instant::now();
                let pixmap = draw_map(&projected, &styles, &look, &theme, &mut fonts, 1920, 1080);
                let took = began.elapsed();
                assert_eq!((pixmap.width(), pixmap.height()), (1920, 1080));
                took
            })
            .collect();
        times.sort();
        eprintln!("a 1080p frame of a {vertices}-vertex map on {threads} threads: median {:?}, least {:?}, most {:?}", times[15], times[0], times[29]);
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

/// Made-up blocks: `count` boxes, each 4 corners and a top, 10 to 49 m high, in a grid of 400 a
/// row round 59.91, 10.75.
fn blocks(count: usize) -> String {
    let features: Vec<String> = (0..count)
        .map(|at| {
            let (x, y) = ((at % 400) as f64, (at / 400) as f64);
            let (lon, lat) = (10.75 - 0.2 + x * 0.001, 59.91 - 0.12 + y * 0.001);
            let half = 0.0003;
            let ring = format!("[[{w:.5},{s:.5}],[{e:.5},{s:.5}],[{e:.5},{n:.5}],[{w:.5},{n:.5}],[{w:.5},{s:.5}]]", w = lon - half, e = lon + half, s = lat - half, n = lat + half);
            format!(r#"{{"type":"Feature","properties":{{"height":{}}},"geometry":{{"type":"Polygon","coordinates":[{ring}]}}}}"#, 10 + at % 40)
        })
        .collect();
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(","))
}

#[test]
#[ignore = "a timing run on a hardware adapter: scripts/cargo-safe.sh test --release -p stagepack-studio --features test-hooks --test map_timing -- --ignored --nocapture"]
fn a_tilted_frame_of_100000_blocks() {
    use slides_model::{AdapterKind, Drawer};
    let drawer = Drawer::start();
    let began = Instant::now();
    let kind = loop {
        if let Some(ready) = drawer.ready() {
            break ready;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "the drawer never said whether it can draw");
        std::thread::sleep(Duration::from_millis(5));
    };
    match kind {
        Ok(AdapterKind::Discrete | AdapterKind::Integrated) => {}
        other => {
            eprintln!("a_tilted_frame_of_100000_blocks skipped: no hardware adapter here ({other:?}).");
            assert!(drawer.close(Duration::from_secs(30)));
            return;
        }
    }
    let files = MemoryFiles::new(vec![("assets/blocks.geojson".to_string(), Arc::from(blocks(100_000).into_bytes()))]);
    let on = MapOn {
        srcs: vec!["assets/blocks.geojson".into()],
        start: None,
        views: Vec::new(),
        basemap: Basemap::None,
        online: false,
        style: StyleAttrs { height: Some("height".into()), ..StyleAttrs::default() },
        rect: Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 },
        rotate: 0.0,
    };
    let data = read_map_data(&files, &on.srcs);
    let theme = Theme::default();
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let heights = slides_engine::feature_heights(&data, &styles);
    let mut fonts = Fonts::bundled_only();
    let view = MapView { lat: 59.91, lon: 10.75, zoom: 16.0, turn: 0.0, tilt: 45.0 };
    let look = MapLook { view, hidden: &[], highlight: &[], scale: 1.0, ground: None, attribution: true };
    let room = (1920.0, 1080.0);
    let (ground, scene) = slides_engine::tilted_scene(&projected, &styles, &heights, &look, room, &theme, &mut fonts);
    assert_eq!(scene.raised.len(), 100_000);
    let uploaded = drawer.upload(slides_engine::scene_for_card(scene.model));
    // Once, so that the ground is on the card before the frames are timed.
    drawer.draw(&uploaded, slides_engine::scene_view(view, room, &ground), 1920, 1080).recv().expect("a first frame");
    let mut times: Vec<Duration> = (0..60)
        .map(|frame| {
            // Turning a little each frame, as a drag does.
            let view = MapView { turn: frame as f64 * 0.5, ..view };
            let look = MapLook { view, ..look };
            let began = Instant::now();
            let picture = drawer.draw(&uploaded, slides_engine::scene_view(view, room, &ground), 1920, 1080).recv().expect("a frame");
            let drawn = began.elapsed();
            let pixmap = slides_engine::finish_tilted_frame(&picture, &look, &theme, &mut fonts);
            let took = began.elapsed();
            if frame % 20 == 0 {
                eprintln!("frame {frame}: drawn on the card {:?}, read back {:?}, all {drawn:?} till it came, finished {:?}", picture.drawing, picture.reading_back, took - drawn);
            }
            assert_eq!((pixmap.width(), pixmap.height()), (1920, 1080));
            took
        })
        .collect();
    times.sort();
    eprintln!("a 1080p tilted frame of 100,000 blocks on a {kind:?} adapter: median {:?}, least {:?}, most {:?}", times[30], times[0], times[59]);
    drop(uploaded);
    assert!(drawer.close(Duration::from_secs(30)), "the drawer let go of its device");
    assert!(times[30] <= MOST, "{:?}", times[30]);
}
