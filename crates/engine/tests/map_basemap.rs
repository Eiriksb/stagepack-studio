//! Drawing a map's background: the tiles' shapes under the data, their labels, the attribution,
//! and the still on the slide. The fixture's tiles are of the area of `fixtures/map`, 59.915 to
//! 59.945 N and 10.69 to 10.79 E, at zooms 12 to 14 and every ancestor.

mod common;

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use slides_engine::*;
use toolkit::{Color, Theme};

/// Where the fixture's packed tiles are.
const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/basemap/area.pmtiles");

/// Writes the fixture once, from the raw tiles in the folder `STUDIO_RAW_TILES` names, as
/// `scripts/fetch-basemap-fixture.sh` left them: `<z>/<x>/<y>.mvt`. Each is stored gzipped.
#[test]
#[ignore = "writes the fixture from raw tiles fetched by hand"]
fn write_basemap_fixture() {
    let folder = std::path::PathBuf::from(std::env::var("STUDIO_RAW_TILES").expect("STUDIO_RAW_TILES names the raw tiles' folder"));
    let mut tiles = Vec::new();
    for z in std::fs::read_dir(&folder).unwrap() {
        let z = z.unwrap();
        let Ok(zoom) = z.file_name().to_string_lossy().parse::<u8>() else { continue };
        for x in std::fs::read_dir(z.path()).unwrap() {
            let x = x.unwrap();
            let column: u32 = x.file_name().to_string_lossy().parse().unwrap();
            for y in std::fs::read_dir(x.path()).unwrap() {
                let y = y.unwrap();
                let name = y.file_name().to_string_lossy().into_owned();
                let row: u32 = name.strip_suffix(".mvt").unwrap().parse().unwrap();
                let raw = std::fs::read(y.path()).unwrap();
                assert!(!raw.is_empty(), "{zoom}/{column}/{row} is empty");
                let id = TileId { z: zoom, x: column, y: row };
                read_tile(&raw, id).unwrap_or_else(|why| panic!("{zoom}/{column}/{row}: {why:?}"));
                tiles.push((id, gzip(&raw)));
            }
        }
    }
    let count = tiles.len();
    let mut out = Vec::new();
    write_pmtiles(&mut tiles.into_iter(), MAP_ATTRIBUTION, &mut out).unwrap();
    std::fs::write(FIXTURE, &out).unwrap();
    eprintln!("{count} tiles, {} bytes", out.len());
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut zipped = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    zipped.write_all(bytes).unwrap();
    zipped.finish().unwrap()
}

fn fixture_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| std::fs::read(FIXTURE).expect("the fixture's tiles"))
}

/// The talk's files: the fixture's tiles as its packed background maps, and `more`.
fn files_with(pmtiles: Option<Vec<u8>>, more: &[(&str, &[u8])]) -> MemoryFiles {
    let mut files: Vec<(String, Arc<[u8]>)> = more.iter().map(|(path, bytes)| (path.to_string(), Arc::from(*bytes))).collect();
    if let Some(bytes) = pmtiles {
        files.push((MAP_TILES_FILE.to_string(), Arc::from(bytes)));
    }
    MemoryFiles::new(files)
}

fn fixture_tiles() -> Arc<TileSet> {
    let (tiles, notices) = TileSet::for_talk(&files_with(Some(fixture_bytes().to_vec()), &[]));
    assert!(notices.is_empty(), "{notices:?}");
    tiles
}

/// The fixture's tiles, but for those `drop` says, packed again.
fn fixture_without(drop: impl Fn(TileId) -> bool) -> Arc<TileSet> {
    let full = files_with(Some(fixture_bytes().to_vec()), &[]);
    let packed = PackedTiles::open(&full, MAP_TILES_FILE).unwrap();
    let mut kept = Vec::new();
    for z in 0..=14u8 {
        let side = 1u32 << z;
        let (x0, x1, y0, y1) = (8678 >> (14 - z), 8683 >> (14 - z), 4762 >> (14 - z), 4765 >> (14 - z));
        for x in x0..=x1.min(side - 1) {
            for y in y0..=y1.min(side - 1) {
                let id = TileId { z, x, y };
                if let Some(bytes) = packed.tile(id).filter(|_| !drop(id)) {
                    kept.push((id, bytes));
                }
            }
        }
    }
    let mut out = Vec::new();
    write_pmtiles(&mut kept.into_iter(), MAP_ATTRIBUTION, &mut out).unwrap();
    TileSet::for_talk(&files_with(Some(out), &[])).0
}

/// The middle of the fixture's tiles of zoom 14: 6 across, from 8678, and 4 down, from 4762.
fn area_middle() -> LonLat {
    let side = MAP_WORLD / 16384.0;
    from_world((8681.0 * side, 4764.0 * side))
}

/// A view of the fixture's area from its middle at `zoom`.
fn area_view(zoom: f64) -> MapView {
    let middle = area_middle();
    MapView { lat: middle.lat, lon: middle.lon, zoom, turn: 0.0, tilt: 0.0 }
}

const PLACES: &[u8] = include_bytes!("fixtures/map-look/places.csv");
const FIELDS: &[u8] = include_bytes!("fixtures/map-look/fields.geojson");
const ROUTE: &[u8] = include_bytes!("fixtures/map-look/route.gpx");
const LOOK_SRCS: [&str; 3] = ["assets/fields.geojson", "assets/route.gpx", "assets/places.csv"];

/// The look data of `tests/fixtures/map-look`, as `fixtures/map` has it: three fields, a route and
/// five places, labelled by name; or nothing, when `with_data` is false.
fn look_data(theme: &Theme, with_data: bool) -> (Projected, Vec<MapStyle>) {
    let files = files_with(None, &[("assets/fields.geojson", FIELDS), ("assets/route.gpx", ROUTE), ("assets/places.csv", PLACES)]);
    let srcs: Vec<String> = if with_data { LOOK_SRCS.iter().map(|src| src.to_string()).collect() } else { Vec::new() };
    let on = MapOn {
        srcs,
        start: None,
        views: Vec::new(),
        basemap: Basemap::Streets,
        online: false,
        style: StyleAttrs { label: Some("name".to_string()), ..StyleAttrs::default() },
        rect: Rect { x: 0.0, y: 0.0, w: 960.0, h: 540.0 },
        rotate: 0.0,
    };
    let data = read_map_data(&files, &on.srcs);
    let (styles, notices) = layer_styles(&on, &data, &files, theme);
    assert!(notices.is_empty(), "{notices:?}");
    (Projected::new(&data, &styles), styles)
}

fn dark_theme() -> Theme {
    Theme { background: Color::rgb(0x0f, 0x17, 0x2a), text: Color::rgb(0xe2, 0xe8, 0xf0), accent: Color::rgb(0x38, 0xbd, 0xf8), ..Theme::default() }
}

/// A frame of a map box 960 by 540 units drawn at `scale`, seen from `view`.
struct Scene {
    view: MapView,
    scale: f64,
}

impl Scene {
    fn size(&self) -> (u32, u32) {
        ((960.0 * self.scale) as u32, (540.0 * self.scale) as u32)
    }

    /// Where the world place `at` is in the frame, in pixels.
    fn pixel(&self, at: (f64, f64)) -> (f64, f64) {
        let (x, y) = self.view.to_box(at, 960.0, 540.0);
        (x * self.scale, y * self.scale)
    }

    fn world(&self, (x, y): (f64, f64)) -> (f64, f64) {
        self.view.from_box((x / self.scale, y / self.scale), 960.0, 540.0)
    }

    fn look<'a>(&self, ground: Option<Ground<'a>>) -> MapLook<'a> {
        MapLook { view: self.view, hidden: &[], highlight: &[], scale: self.scale as f32, ground, attribution: true }
    }
}

fn draw(scene: &Scene, data: &(Projected, Vec<MapStyle>), ground: Option<Ground>, theme: &Theme) -> Pixmap {
    let (w, h) = scene.size();
    draw_map(&data.0, &data.1, &scene.look(ground), theme, &mut Fonts::bundled_only(), w, h)
}

/// The colour at `(x, y)`, its alpha taken out.
fn pixel(pixmap: &Pixmap, (x, y): (f64, f64)) -> Color {
    let c = pixmap.pixel(x.round() as u32, y.round() as u32).expect("inside the pixmap").demultiply();
    Color { r: c.red(), g: c.green(), b: c.blue(), a: c.alpha() }
}

fn close(a: Color, b: Color, within: i32) -> bool {
    let apart = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
    apart(a.r, b.r) <= within && apart(a.g, b.g) <= within && apart(a.b, b.b) <= within
}

/// Whether `at` is inside `rings`, even-odd.
fn contains(rings: &[Vec<(f64, f64)>], at: (f64, f64)) -> bool {
    let mut inside = false;
    for ring in rings {
        let Some(&last) = ring.last() else { continue };
        let mut before = last;
        for &now in ring {
            if (now.1 > at.1) != (before.1 > at.1) && at.0 < (before.0 - now.0) * (at.1 - now.1) / (before.1 - now.1) + now.0 {
                inside = !inside;
            }
            before = now;
        }
    }
    inside
}

/// How far the pixel `at` is from the nearest edge of `rings`, in pixels.
fn edge_distance(scene: &Scene, rings: &[Vec<(f64, f64)>], at: (f64, f64)) -> f64 {
    rings.iter().flat_map(|ring| ring.iter().zip(ring.iter().cycle().skip(1))).map(|(&a, &b)| segment_distance(at, scene.pixel(a), scene.pixel(b))).fold(f64::INFINITY, f64::min)
}

fn segment_distance(at: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let along = dx * dx + dy * dy;
    let t = if along > 0.0 { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / along).clamp(0.0, 1.0) } else { 0.0 };
    ((a.0 + dx * t - at.0).powi(2) + (a.1 + dy * t - at.1).powi(2)).sqrt()
}

fn text_field<'f>(feature: &'f TileFeature, name: &str) -> Option<&'f str> {
    feature.fields.iter().find(|(field, _)| field == name).and_then(|(_, value)| match value {
        TileValue::Text(text) => Some(text.as_str()),
        _ => None,
    })
}

/// The zoom-14 tile the world place `at` is in, and how far, in pixels of `scene`, it is from the
/// tile's nearest edge.
fn tile_at(scene: &Scene, at: (f64, f64)) -> (TileId, f64) {
    let side = MAP_WORLD / 16384.0;
    let id = TileId { z: 14, x: (at.0 / side).floor() as u32, y: (at.1 / side).floor() as u32 };
    let (west, north) = (f64::from(id.x) * side, f64::from(id.y) * side);
    let from_edge = (at.0 - west).min(west + side - at.0).min(at.1 - north).min(north + side - at.1);
    let per_world = scene.view.zoom.exp2() * scene.scale;
    (id, from_edge * per_world)
}

/// The layers of the tile scheme the background draws lines of.
const LINE_LAYERS: [&str; 3] = ["waterway", "transportation", "boundary"];

/// Everything a pixel near the world place `at` may show of `tile`, at most `reach` pixels from
/// it: the layers whose polygons hold it, and the layers and classes of the lines drawn that pass
/// within `reach`.
fn shown_near(scene: &Scene, tile: &VectorTile, at: (f64, f64), reach: f64) -> (Vec<String>, Vec<(String, String)>) {
    let (mut within, mut near) = (Vec::new(), Vec::new());
    let here = scene.pixel(at);
    for layer in &tile.layers {
        if !drawn_layer(&layer.name) {
            continue;
        }
        for feature in &layer.features {
            match &feature.shape {
                TileShape::Polygons(polygons) => {
                    if polygons.iter().any(|rings| contains(rings, at)) {
                        within.push(layer.name.clone());
                    }
                }
                TileShape::Lines(lines) if LINE_LAYERS.contains(&layer.name.as_str()) => {
                    let passes = lines.iter().any(|line| line.windows(2).any(|pair| segment_distance(here, scene.pixel(pair[0]), scene.pixel(pair[1])) <= reach));
                    if passes {
                        near.push((layer.name.clone(), text_field(feature, "class").unwrap_or_default().to_string()));
                    }
                }
                TileShape::Lines(_) | TileShape::Points(_) => {}
            }
        }
    }
    (within, near)
}

/// Whether the background draws anything of the layer `name`.
fn drawn_layer(name: &str) -> bool {
    ["water", "landuse", "landcover", "park", "waterway", "building", "transportation", "boundary"].contains(&name)
}

/// Whether the pixel `at` is clear, by `margin`, of every label placed and the attribution.
fn clear_of_labels(placed: &LabelsPlaced, at: (f64, f64), margin: f32) -> bool {
    let (x, y) = (at.0 as f32, at.1 as f32);
    let outside = |r: [f32; 4]| x < r[0] - margin || x > r[2] + margin || y < r[1] - margin || y > r[3] + margin;
    placed.0.iter().all(|&(bx, by, bw, bh)| outside([bx, by, bx + bw, by + bh])) && placed.1.iter().all(|label| outside(label.reach)) && placed.2.is_none_or(outside)
}

/// A pixel of `scene` that shows only water: 3 pixels or more inside a water polygon of the
/// fixture, in no building or area of a road, more than 8 pixels from any line but a
/// waterway's, and clear of every label.
fn water_pixel(scene: &Scene, tiles: &TileSet, labels: &LabelsPlaced) -> Option<(f64, f64)> {
    let (w, h) = scene.size();
    for id in tiles_seen(scene.view, w, h, scene.scale as f32) {
        let Got::Here(tile) = tiles.get(id) else { continue };
        for layer in tile.layers.iter().filter(|layer| layer.name == "water") {
            for feature in &layer.features {
                let TileShape::Polygons(polygons) = &feature.shape else { continue };
                for rings in polygons {
                    let pixels: Vec<(f64, f64)> = rings[0].iter().map(|&at| scene.pixel(at)).collect();
                    let (left, top) = pixels.iter().fold((f64::MAX, f64::MAX), |(l, t), p| (l.min(p.0), t.min(p.1)));
                    let (right, bottom) = pixels.iter().fold((f64::MIN, f64::MIN), |(r, b), p| (r.max(p.0), b.max(p.1)));
                    let mut y = top.max(20.0);
                    while y < bottom.min(f64::from(h) - 20.0) {
                        let mut x = left.max(20.0);
                        while x < right.min(f64::from(w) - 20.0) {
                            let at = scene.world((x, y));
                            let (in_tile, from_edge) = tile_at(scene, at);
                            let deep = contains(rings, at) && edge_distance(scene, rings, (x, y)) >= 3.0;
                            if in_tile == id && from_edge > 16.0 && deep && clear_of_labels(labels, (x, y), 4.0) {
                                let (within, near) = shown_near(scene, &tile, at, 8.0);
                                let over = |layer: &String| layer == "building" || layer == "transportation";
                                if !within.iter().any(over) && near.iter().all(|(layer, _)| layer == "waterway") {
                                    return Some((x, y));
                                }
                            }
                            x += 5.0;
                        }
                        y += 5.0;
                    }
                }
            }
        }
    }
    None
}

/// Where a road of the class `class` shows alone, and whether it's over water there: the middles
/// of its segments 10 pixels long or more, more than 16 pixels from the edges and from any other
/// line drawn over it, and clear of every label.
fn road_pixels(scene: &Scene, tiles: &TileSet, labels: &LabelsPlaced, class: &str) -> Vec<((f64, f64), bool)> {
    let (w, h) = scene.size();
    let mut found = Vec::new();
    for id in tiles_seen(scene.view, w, h, scale_of(scene)) {
        let Got::Here(tile) = tiles.get(id) else { continue };
        for layer in tile.layers.iter().filter(|layer| layer.name == "transportation") {
            for feature in layer.features.iter().filter(|feature| text_field(feature, "class") == Some(class)) {
                let TileShape::Lines(lines) = &feature.shape else { continue };
                for pair in lines.iter().flat_map(|line| line.windows(2)) {
                    let (a, b) = (scene.pixel(pair[0]), scene.pixel(pair[1]));
                    if (a.0 - b.0).hypot(a.1 - b.1) < 10.0 {
                        continue;
                    }
                    let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                    if middle.0 < 20.0 || middle.1 < 20.0 || middle.0 > f64::from(w) - 20.0 || middle.1 > f64::from(h) - 20.0 {
                        continue;
                    }
                    let at = scene.world(middle);
                    let (in_tile, from_edge) = tile_at(scene, at);
                    if in_tile != id || from_edge <= 16.0 || !clear_of_labels(labels, middle, 4.0) {
                        continue;
                    }
                    // Nothing drawn over it near: no wider road and no boundary. Areas of roads and
                    // bridges are drawn under roads.
                    let (within, near) = shown_near(scene, &tile, at, 16.0);
                    let over = |(layer, other): &(String, String)| layer == "boundary" || (layer == "transportation" && other != class && wider(other, class));
                    let alone = !near.iter().any(over);
                    if alone {
                        found.push((middle, within.iter().any(|layer| layer == "water")));
                    }
                }
            }
        }
    }
    found
}

/// Whether a road of the class `class` is drawn over one of `under`.
fn wider(class: &str, under: &str) -> bool {
    let order = ["motorway", "trunk", "primary", "secondary", "tertiary", "minor", "service"];
    let at = |class: &str| order.iter().position(|c| *c == class);
    matches!((at(class), at(under)), (Some(a), Some(b)) if a < b)
}

fn scale_of(scene: &Scene) -> f32 {
    scene.scale as f32
}

#[test]
fn none_draws_the_plain_ground_and_no_attribution() {
    let theme = Theme::default();
    let tiles = fixture_tiles();
    let data = look_data(&theme, true);
    let scene = Scene { view: area_view(14.0), scale: 1.0 };
    let plain = draw(&scene, &data, None, &theme);
    let none = draw(&scene, &data, Some(Ground { basemap: Basemap::None, tiles: &tiles }), &theme);
    assert_eq!(plain.data(), none.data(), "a background of none draws as no background at all");
    assert!(basemap_style(Basemap::None, &theme).is_none());
    let (w, h) = scene.size();
    let bare = draw(&scene, &look_data(&theme, false), Some(Ground { basemap: Basemap::None, tiles: &tiles }), &theme);
    for y in 0..h {
        for x in 0..w {
            let at = (f64::from(x), f64::from(y));
            assert!(close(pixel(&bare, at), map_ground(&theme), 0), "the plain ground at {at:?}, and no attribution");
        }
    }
    let placed = map_labels_placed(&data.0, &data.1, &scene.look(Some(Ground { basemap: Basemap::None, tiles: &tiles })), &theme, &mut Fonts::bundled_only(), w, h);
    assert!(placed.1.is_empty() && placed.2.is_none(), "no background labels and no attribution");
}

#[test]
fn each_style_draws_water_under_roads_under_data() {
    let tiles = fixture_tiles();
    let scene = Scene { view: area_view(13.0), scale: 2.0 };
    let (w, h) = scene.size();
    let mut bridges = 0;
    for (basemap, theme) in [(Basemap::Streets, Theme::default()), (Basemap::Light, Theme::default()), (Basemap::Dark, dark_theme())] {
        let style = basemap_style(basemap, &theme).unwrap();
        let ground = Some(Ground { basemap, tiles: &tiles });
        let empty = look_data(&theme, false);
        let picture = draw(&scene, &empty, ground, &theme);
        let labels = map_labels_placed(&empty.0, &empty.1, &scene.look(ground), &theme, &mut Fonts::bundled_only(), w, h);

        let water = water_pixel(&scene, &tiles, &labels).expect("the fixture shows water alone somewhere");
        assert!(close(pixel(&picture, water), style.water, 1), "{basemap:?}: water at {water:?} is {:?}, not {:?}", pixel(&picture, water), style.water);

        // A road over whatever is under it, a bridge over water among them.
        for (class, kind) in [("primary", 2), ("secondary", 3), ("tertiary", 4)] {
            let roads = road_pixels(&scene, &tiles, &labels, class);
            assert!(!roads.is_empty(), "the fixture shows a {class} road alone somewhere");
            for (at, over_water) in roads {
                assert!(close(pixel(&picture, at), style.roads[kind], 2), "{basemap:?}: the {class} road at {at:?} is {:?}, not {:?}", pixel(&picture, at), style.roads[kind]);
                bridges += usize::from(over_water);
            }
        }

        // The data over all of it: the route's line and a place's point.
        let data = look_data(&theme, true);
        let picture = draw(&scene, &data, ground, &theme);
        let on = |lon: f64, lat: f64| scene.pixel(to_world(LonLat { lon, lat }));
        let place = on(10.7830, 59.9370);
        assert!(close(pixel(&picture, place), data.1[2].fill, 2), "{basemap:?}: Hilltop's point is {:?}, not {:?}", pixel(&picture, place), data.1[2].fill);
        let route = on(10.7630, 59.9290);
        let (x, y) = route;
        assert!(x > 0.0 && y > 0.0 && x < f64::from(w) && y < f64::from(h), "the route is in the frame");
        assert!(close(pixel(&picture, route), data.1[1].line, 2), "{basemap:?}: the route is {:?}, not {:?}", pixel(&picture, route), data.1[1].line);
    }
    assert!(bridges > 0, "a road over water was sampled");
}

#[test]
fn a_missing_tile_is_drawn_from_its_ancestor_clipped_to_its_square() {
    let theme = Theme::default();
    let style = basemap_style(Basemap::Streets, &theme).unwrap();
    let missing = TileId { z: 14, x: 8680, y: 4763 };
    let full = fixture_tiles();
    let holed = fixture_without(|id| id == missing);
    let none_above = fixture_without(|id| (8..=14).any(|z| Some(id) == ancestor(missing, 14 - z)));
    let scene = Scene { view: area_view(13.0), scale: 2.0 };
    let (w, h) = scene.size();
    let empty = look_data(&theme, false);
    let draw_with = |tiles: &TileSet| {
        let ground = Some(Ground { basemap: Basemap::Streets, tiles });
        let picture = draw(&scene, &empty, ground, &theme);
        let labels = map_labels_placed(&empty.0, &empty.1, &scene.look(ground), &theme, &mut Fonts::bundled_only(), w, h);
        (picture, labels)
    };
    let (whole, whole_labels) = draw_with(&full);
    let (from_ancestor, ancestor_labels) = draw_with(&holed);
    let (blank, blank_labels) = draw_with(&none_above);

    // The missing tile's square, in pixels.
    let side = MAP_WORLD / 16384.0;
    let (west, north) = (f64::from(missing.x) * side, f64::from(missing.y) * side);
    let (left, top) = scene.pixel((west, north));
    let (right, bottom) = scene.pixel((west + side, north + side));
    let inside = |x: f64, y: f64, by: f64| x > left - by && x < right + by && y > top - by && y < bottom + by;

    let (mut drawn, mut ground, mut within) = (0, 0, 0);
    let (mut outside, mut same_outside) = (0, 0);
    for y in (0..h).step_by(3) {
        for x in (0..w).step_by(3) {
            let (xf, yf) = (f64::from(x), f64::from(y));
            // Its neighbours' roads reach into it as far as half their widest casing, and labels
            // may lie over it.
            if inside(xf, yf, -12.0) && clear_of_labels(&blank_labels, (xf, yf), 2.0) {
                within += 1;
                drawn += usize::from(!close(pixel(&from_ancestor, (xf, yf)), style.land, 0));
                ground += usize::from(close(pixel(&blank, (xf, yf)), style.land, 0));
            } else if !inside(xf, yf, 12.0) && clear_of_labels(&whole_labels, (xf, yf), 2.0) && clear_of_labels(&ancestor_labels, (xf, yf), 2.0) {
                outside += 1;
                same_outside += usize::from(pixel(&whole, (xf, yf)) == pixel(&from_ancestor, (xf, yf)));
            }
        }
    }
    assert!(within > 1000 && outside > 1000);
    assert!(drawn * 2 > within, "the ancestor's shapes fill the missing square: {drawn} of {within}");
    assert_eq!(ground, within, "with no ancestor either, the square is the ground");
    assert_eq!(same_outside, outside, "the ancestor's shapes stay within the missing square");
}

/// The tile `up` zooms out that holds `id`.
fn ancestor(id: TileId, up: u8) -> Option<TileId> {
    (0..up).try_fold(id, |id, _| id.parent())
}

#[test]
fn with_no_tiles_at_all_the_ground_and_the_attribution_are_drawn() {
    let theme = Theme::default();
    let (tiles, _) = TileSet::for_talk(&files_with(None, &[]));
    let scene = Scene { view: area_view(13.0), scale: 1.0 };
    let (w, h) = scene.size();
    let empty = look_data(&theme, false);
    for basemap in [Basemap::Streets, Basemap::Light, Basemap::Dark] {
        let style = basemap_style(basemap, &theme).unwrap();
        let ground = Some(Ground { basemap, tiles: &tiles });
        let picture = draw(&scene, &empty, ground, &theme);
        let (_, labels, credit) = map_labels_placed(&empty.0, &empty.1, &scene.look(ground), &theme, &mut Fonts::bundled_only(), w, h);
        assert!(labels.is_empty());
        let credit = credit.expect("the attribution is drawn without tiles");
        let mut text = 0;
        for y in 0..h {
            for x in 0..w {
                let colour = pixel(&picture, (f64::from(x), f64::from(y)));
                let in_credit = x as f32 >= credit[0] && x as f32 <= credit[2] && y as f32 >= credit[1] && y as f32 <= credit[3];
                if in_credit {
                    text += usize::from(!close(colour, style.land, 8));
                } else {
                    assert!(close(colour, style.land, 0), "{basemap:?}: ({x}, {y}) is {colour:?}, the ground is {:?}", style.land);
                }
            }
        }
        assert!(text > 50, "{basemap:?}: the attribution's letters are drawn");
    }
}

#[test]
fn zoom_above_14_draws_zoom_14_tiles_larger() {
    let theme = Theme::default();
    let style = basemap_style(Basemap::Streets, &theme).unwrap();
    let tiles = fixture_tiles();
    let empty = look_data(&theme, false);
    for zoom in [14.0, 15.0, 16.5] {
        let scene = Scene { view: area_view(zoom), scale: 1.0 };
        let (w, h) = scene.size();
        let seen = tiles_seen(scene.view, w, h, 1.0);
        assert!(seen.iter().all(|id| id.z == 14), "{zoom}: {seen:?}");
        let ground = Some(Ground { basemap: Basemap::Streets, tiles: &tiles });
        let picture = draw(&scene, &empty, ground, &theme);
        let labels = map_labels_placed(&empty.0, &empty.1, &scene.look(ground), &theme, &mut Fonts::bundled_only(), w, h);
        // Drawn larger: whatever is under the middle is drawn where the zoom puts it.
        let middle_tile = tiles.get(seen[seen.len() / 2]);
        assert!(matches!(middle_tile, Got::Here(_)));
        let mut checked = 0;
        for y in (24..h - 24).step_by(13) {
            for x in (24..w - 24).step_by(13) {
                let at = (f64::from(x), f64::from(y));
                let world = scene.world(at);
                let (id, from_edge) = tile_at(&scene, world);
                let Got::Here(tile) = tiles.get(id) else { continue };
                if from_edge < 16.0 || !clear_of_labels(&labels, at, 4.0) {
                    continue;
                }
                let (within, near) = shown_near(&scene, &tile, world, 12.0);
                let roads = within.iter().any(|layer| layer == "transportation");
                if near.is_empty() && !roads && within.iter().any(|layer| layer == "water") && !within.iter().any(|layer| layer == "building") {
                    assert!(close(pixel(&picture, at), style.water, 1), "{zoom}: water at {at:?}");
                    checked += 1;
                }
                let deep_building = tile.layers.iter().filter(|layer| layer.name == "building").flat_map(|layer| &layer.features).any(|feature| match &feature.shape {
                    TileShape::Polygons(polygons) => polygons.iter().any(|rings| contains(rings, world) && edge_distance(&scene, rings, at) >= 3.0),
                    _ => false,
                });
                if near.is_empty() && !roads && deep_building {
                    assert!(close(pixel(&picture, at), style.building, 1), "{zoom}: a building at {at:?} is {:?}: {within:?} {near:?}", pixel(&picture, at));
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "{zoom}: something was checked");
    }
}

/// A tile of `count` places in a grid, named `P0` on, as the `place` layer of the tile scheme has
/// them.
fn crowded_tile(count: usize) -> Vec<u8> {
    let across = (count as f64).sqrt().ceil() as i64;
    let mut keys = Vec::new();
    bytes_field(&mut keys, 3, b"name");
    bytes_field(&mut keys, 3, b"class");
    let mut layer = Vec::new();
    key(&mut layer, 15, 0);
    varint(&mut layer, 2);
    bytes_field(&mut layer, 1, b"place");
    let mut values = Vec::new();
    for at in 0..count as i64 {
        let (x, y) = (100 + (at % across) * 3900 / across, 100 + (at / across) * 3900 / across);
        let mut feature = Vec::new();
        key(&mut feature, 1, 0);
        varint(&mut feature, at as u64 + 1);
        let tags = packed(&[0, 2 * at as u64, 1, 2 * at as u64 + 1]);
        bytes_field(&mut feature, 2, &tags);
        key(&mut feature, 3, 0);
        varint(&mut feature, 1);
        bytes_field(&mut feature, 4, &packed(&[1 | 1 << 3, zigzag(x), zigzag(y)]));
        bytes_field(&mut layer, 2, &feature);
        let mut name = Vec::new();
        bytes_field(&mut name, 1, format!("P{at}").as_bytes());
        values.push(name);
        let mut class = Vec::new();
        bytes_field(&mut class, 1, b"neighbourhood");
        values.push(class);
    }
    layer.extend(keys);
    for value in values {
        bytes_field(&mut layer, 4, &value);
    }
    key(&mut layer, 5, 0);
    varint(&mut layer, 4096);
    let mut tile = Vec::new();
    bytes_field(&mut tile, 3, &layer);
    tile
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn key(out: &mut Vec<u8>, field: u64, wire: u64) {
    varint(out, field << 3 | wire);
}

fn bytes_field(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
    key(out, field, 2);
    varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn packed(values: &[u64]) -> Vec<u8> {
    let mut out = Vec::new();
    for &value in values {
        varint(&mut out, value);
    }
    out
}

fn zigzag(n: i64) -> u64 {
    ((n << 1) ^ (n >> 63)) as u64
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    !(a[0] >= b[2] || b[0] >= a[2] || a[1] >= b[3] || b[1] >= a[3])
}

#[test]
fn background_labels_never_overlap_data_labels_and_stop_at_200() {
    let theme = Theme::default();
    let tiles = fixture_tiles();
    let data = look_data(&theme, true);
    let halo = 3.0;
    for (zoom, scale) in [(13.0, 2.0), (12.0, 1.0), (14.5, 1.0)] {
        let scene = Scene { view: area_view(zoom), scale };
        let (w, h) = scene.size();
        let ground = Some(Ground { basemap: Basemap::Streets, tiles: &tiles });
        let (boxes, labels, credit) = map_labels_placed(&data.0, &data.1, &scene.look(ground), &theme, &mut Fonts::bundled_only(), w, h);
        assert!(!boxes.is_empty() && !labels.is_empty(), "{zoom}: both kinds of label are placed");
        let halo = halo * scale as f32;
        for (at, label) in labels.iter().enumerate() {
            let r = label.reach;
            assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[2] <= w as f32 && r[3] <= h as f32, "{label:?} is within the frame");
            for &(x, y, bw, bh) in &boxes {
                assert!(!overlap(r, [x - halo, y - halo, x + bw + halo, y + bh + halo]), "{label:?} overlaps a data label");
            }
            for other in &labels[..at] {
                assert!(!overlap(r, other.reach), "{label:?} overlaps {other:?}");
            }
            assert!(!overlap(r, credit.unwrap()), "{label:?} overlaps the attribution");
        }
    }

    // Crowded, they stop at 200.
    // Fewer than a tile gives a frame, so that they're spread over each tile.
    let crowded = gzip(&crowded_tile(500));
    let view = area_view(14.0);
    let (w, h) = (1920, 1080);
    let ids = tiles_seen(view, w, h, 2.0);
    let mut out = Vec::new();
    write_pmtiles(&mut ids.iter().map(|&id| (id, crowded.clone())), MAP_ATTRIBUTION, &mut out).unwrap();
    let (tiles, _) = TileSet::for_talk(&files_with(Some(out), &[]));
    let scene = Scene { view, scale: 2.0 };
    let empty = look_data(&theme, false);
    let (_, labels, _) = map_labels_placed(&empty.0, &empty.1, &scene.look(Some(Ground { basemap: Basemap::Light, tiles: &tiles })), &theme, &mut Fonts::bundled_only(), w, h);
    assert_eq!(labels.len(), 200);
}

#[test]
fn a_road_name_lies_along_its_line_and_reads_upright() {
    let theme = Theme::default();
    let tiles = fixture_tiles();
    let empty = look_data(&theme, false);
    for turn in [0.0, 35.0, -120.0] {
        let scene = Scene { view: MapView { turn, ..area_view(14.0) }, scale: 2.0 };
        let (w, h) = scene.size();
        let ground = Some(Ground { basemap: Basemap::Streets, tiles: &tiles });
        let (_, labels, _) = map_labels_placed(&empty.0, &empty.1, &scene.look(ground), &theme, &mut Fonts::bundled_only(), w, h);
        // Every road name of the tiles, and its lines in pixels.
        let mut roads: HashMap<String, Vec<Vec<(f64, f64)>>> = HashMap::new();
        for id in tiles_seen(scene.view, w, h, 2.0) {
            let Got::Here(tile) = tiles.get(id) else { continue };
            for feature in tile.layers.iter().filter(|layer| layer.name == "transportation_name").flat_map(|layer| &layer.features) {
                let (Some(name), TileShape::Lines(lines)) = (basemap_name(feature), &feature.shape) else { continue };
                roads.entry(name).or_default().extend(lines.iter().map(|line| line.iter().map(|&at| scene.pixel(at)).collect::<Vec<_>>()));
            }
        }
        let mut along = 0;
        for label in labels.iter().filter(|label| roads.contains_key(&label.text)) {
            assert!(label.turn > -90.0 && label.turn <= 90.0, "{turn}: {label:?} reads upright");
            let middle = (f64::from(label.middle.0), f64::from(label.middle.1));
            // On a segment of one of its lines, and turned as that segment runs, give or take
            // how far a straight run may bend.
            let on = roads[&label.text].iter().flat_map(|line| line.windows(2)).any(|pair| {
                let heading = (pair[1].1 - pair[0].1).atan2(pair[1].0 - pair[0].0).to_degrees();
                let apart = (heading - f64::from(label.turn)).rem_euclid(180.0);
                segment_distance(middle, pair[0], pair[1]) <= 3.0 && (apart <= 13.0 || apart >= 167.0)
            });
            assert!(on, "{turn}: {label:?} lies along its road");
            along += 1;
        }
        assert!(along >= 3, "{turn}: road names are placed: {along}");
    }
}

#[test]
fn names_prefer_name_latin_and_are_cut_to_40() {
    let named = |fields: &[(&str, &str)]| TileFeature { shape: TileShape::Points(vec![(0.0, 0.0)]), fields: fields.iter().map(|(name, value)| (name.to_string(), TileValue::Text(value.to_string()))).collect() };
    assert_eq!(basemap_name(&named(&[("name", "Москва"), ("name:latin", "Moskva")])).as_deref(), Some("Moskva"));
    assert_eq!(basemap_name(&named(&[("name", "Grünerløkka")])).as_deref(), Some("Grünerløkka"));
    assert_eq!(basemap_name(&named(&[("name:latin", " "), ("name", "Bislett")])).as_deref(), Some("Bislett"));
    assert_eq!(basemap_name(&named(&[("class", "suburb")])), None);
    assert_eq!(basemap_name(&named(&[("name", "Two\nlines")])).as_deref(), Some("Two lines"));
    let long = "Ø".repeat(60);
    let cut = basemap_name(&named(&[("name", &long)])).unwrap();
    assert_eq!(cut.chars().count(), 40);
    assert!(cut.ends_with('…'));
    assert_eq!(basemap_name(&named(&[("name", &"x".repeat(40))])).unwrap().chars().count(), 40, "40 is kept whole");
}

/// A deck of one slide holding `source`, its files `files`, laid out where its stills are drawn.
fn deck_of(source: &str, files: MemoryFiles) -> Deck {
    Deck::open(Box::new(files), Fonts::bundled_only(), format!("# One\n\n{source}"))
}

fn still_of(deck: &mut Deck) -> Arc<Pixmap> {
    deck.specs(0)
        .iter()
        .flat_map(|spec| spec.items.iter())
        .find_map(|item| match item {
            DisplayItem::Picture { pixmap, .. } => Some(pixmap.clone()),
            _ => None,
        })
        .expect("the map's still")
}

#[test]
fn the_attribution_is_bottom_right_in_every_still() {
    let theme = Theme::default();
    let middle = area_middle();
    for (basemap, packed) in [("streets", true), ("light", true), ("dark", true), ("streets", false)] {
        for (w, h) in [(960, 540), (600, 600), (1400, 700)] {
            let source = format!("<Map src=\"assets/places.csv\" basemap=\"{basemap}\" center=\"{} {}\" zoom=\"13\" x=\"0\" y=\"300\" w=\"{w}\" h=\"{h}\" />\n", middle.lat, middle.lon);
            let files = files_with(packed.then(|| fixture_bytes().to_vec()), &[("assets/places.csv", PLACES)]);
            let mut deck = deck_of(&source, files);
            assert!(deck.notices_whole(0).is_empty(), "{:?}", deck.notices_whole(0));
            let still = still_of(&mut deck);
            let style = basemap_style(match basemap { "streets" => Basemap::Streets, "light" => Basemap::Light, _ => Basemap::Dark }, &theme).unwrap();
            let scale = still.width() as f64 / f64::from(w);
            let (sw, sh) = (f64::from(still.width()), f64::from(still.height()));
            // Its letters, in the label colour, just inside its corner: 6 units in, 13 high.
            let mut letters = 0;
            for y in ((sh - 18.0 * scale) as u32)..((sh - 7.0 * scale) as u32) {
                for x in ((sw - 120.0 * scale) as u32)..((sw - 7.0 * scale) as u32) {
                    let colour = pixel(&still, (f64::from(x), f64::from(y)));
                    letters += usize::from(close(colour, style.label, 60) && !close(colour, style.land, 30));
                }
            }
            assert!(letters > 20, "{basemap} {packed} {w}x{h}: {letters}");
            // Nothing of it in the corner's last units, or far left of the corner.
            if !packed {
                for at in [(sw - 2.0, sh - 2.0), (sw * 0.3, sh - 12.0 * scale)] {
                    assert!(close(pixel(&still, at), style.land, 0), "{basemap} {w}x{h}: {at:?} is {:?}", pixel(&still, at));
                }
            }
        }
    }
}

#[test]
fn a_packed_files_attribution_replaces_the_default_stripped_and_cut() {
    let theme = Theme::default();
    let written = format!("<a href=\"https://example.org\">&copy; Example Maps</a> <b>and</b> {}", "many more contributors ".repeat(10));
    let mut out = Vec::new();
    let packed = PackedTiles::open(&files_with(Some(fixture_bytes().to_vec()), &[]), MAP_TILES_FILE).unwrap();
    let id = TileId { z: 14, x: 8680, y: 4763 };
    write_pmtiles(&mut std::iter::once((id, packed.tile(id).unwrap())), &written, &mut out).unwrap();
    let (tiles, _) = TileSet::for_talk(&files_with(Some(out), &[]));
    let said = map_attribution(&tiles);
    assert!(said.starts_with("© Example Maps and many more contributors"), "{said}");
    assert!(!said.contains('<') && !said.contains("&copy;"), "{said}");
    assert_eq!(said.chars().count(), 120);

    let (default_tiles, _) = TileSet::for_talk(&files_with(None, &[]));
    assert_eq!(map_attribution(&default_tiles), MAP_ATTRIBUTION);
    let scene = Scene { view: area_view(14.0), scale: 1.0 };
    let (w, h) = scene.size();
    let empty = look_data(&theme, false);
    let credit = |tiles: &TileSet| map_labels_placed(&empty.0, &empty.1, &scene.look(Some(Ground { basemap: Basemap::Light, tiles })), &theme, &mut Fonts::bundled_only(), w, h).2.unwrap();
    let (theirs, ours) = (credit(&tiles), credit(&default_tiles));
    assert!(theirs[2] - theirs[0] > ours[2] - ours[0], "the packed file's is drawn: {theirs:?} {ours:?}");
    assert_eq!((theirs[2], theirs[3]), (ours[2], ours[3]), "both in the same corner");
}

/// Tiles the cache gives once it's turned on: the fixture's tile 14/8680/4763 for each tile of
/// zoom 13 near 0 N 100 E, where no other test looks.
struct FarCache(AtomicBool);

impl TileCache for FarCache {
    fn cached(&self, id: TileId) -> Option<Vec<u8>> {
        let near = id.z == 13 && (6370..6390).contains(&id.x) && (4080..4110).contains(&id.y);
        if !self.0.load(Ordering::SeqCst) || !near {
            return None;
        }
        let packed = PackedTiles::open(&files_with(Some(fixture_bytes().to_vec()), &[]), MAP_TILES_FILE).unwrap();
        packed.tile(TileId { z: 14, x: 8680, y: 4763 })
    }
}

/// The tests that say tiles arrived, which every deck sees, go one at a time.
static TILES_ARRIVING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_still_is_drawn_again_when_tiles_arrive() {
    let _one = TILES_ARRIVING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let cache = Arc::new(FarCache(AtomicBool::new(false)));
    set_tile_cache(cache.clone());
    let source = "<Map src=\"assets/places.csv\" basemap=\"streets\" center=\"0.05 100.05\" zoom=\"13\" x=\"0\" y=\"0\" w=\"960\" h=\"540\" />\n";
    let mut deck = deck_of(source, files_with(None, &[("assets/places.csv", PLACES)]));
    let before = still_of(&mut deck);
    let style = basemap_style(Basemap::Streets, &Theme::default()).unwrap();
    assert!(close(pixel(&before, (480.0, 270.0)), style.land, 0), "no tiles yet");
    assert!(deck.tiles_arrived().is_empty(), "nothing has arrived since");

    cache.0.store(true, Ordering::SeqCst);
    note_tiles_arrived();
    assert_eq!(deck.tiles_arrived(), vec![0], "the slide showing it is laid out again");
    let after = still_of(&mut deck);
    assert!(!Arc::ptr_eq(&before, &after));
    let drawn = (0..540).step_by(5).flat_map(|y| (0..960).step_by(5).map(move |x| (f64::from(x), f64::from(y)))).filter(|&at| !close(pixel(&after, at), style.land, 0)).count();
    assert!(drawn > 1000, "the tiles that arrived are drawn: {drawn}");
    assert!(deck.tiles_arrived().is_empty(), "and not again");

    // A map with no background isn't drawn again.
    let mut plain = deck_of("<Map src=\"assets/places.csv\" x=\"0\" y=\"0\" />\n", files_with(None, &[("assets/places.csv", PLACES)]));
    still_of(&mut plain);
    note_tiles_arrived();
    assert!(plain.tiles_arrived().is_empty());
    cache.0.store(false, Ordering::SeqCst);
}

#[test]
fn a_still_with_all_its_tiles_isnt_drawn_again_when_tiles_arrive() {
    let _one = TILES_ARRIVING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let middle = area_middle();
    let source = format!("<Map src=\"assets/places.csv\" basemap=\"streets\" center=\"{} {}\" zoom=\"14\" x=\"0\" y=\"0\" w=\"960\" h=\"540\" />\n", middle.lat, middle.lon);
    let mut deck = deck_of(&source, files_with(Some(fixture_bytes().to_vec()), &[("assets/places.csv", PLACES)]));
    let made = stills_decoded_on_this_thread();
    let before = still_of(&mut deck);
    assert_eq!(stills_decoded_on_this_thread(), made + 1, "drawn once");
    deck.tiles_arrived();
    // Every tile it shows is packed: tiles arriving, as while Pack for travel fetches, never have
    // it drawn again.
    for _ in 0..20 {
        note_tiles_arrived();
        assert!(deck.tiles_arrived().is_empty(), "no slide is laid out again");
        assert!(Arc::ptr_eq(&before, &still_of(&mut deck)));
    }
    assert_eq!(stills_decoded_on_this_thread(), made + 1, "never drawn again");
}

#[test]
fn turned_maps_turn_the_background_with_the_data() {
    let theme = Theme::default();
    let style = basemap_style(Basemap::Streets, &theme).unwrap();
    let tiles = fixture_tiles();
    for turn in [30.0, -75.0, 180.0] {
        let scene = Scene { view: MapView { turn, ..area_view(13.0) }, scale: 2.0 };
        let (w, h) = scene.size();
        let ground = Some(Ground { basemap: Basemap::Streets, tiles: &tiles });
        let empty = look_data(&theme, false);
        let labels = map_labels_placed(&empty.0, &empty.1, &scene.look(ground), &theme, &mut Fonts::bundled_only(), w, h);
        let water = water_pixel(&scene, &tiles, &labels).unwrap_or_else(|| panic!("{turn}: water in the turned view"));
        let roads = road_pixels(&scene, &tiles, &labels, "secondary");
        assert!(!roads.is_empty());
        let data = look_data(&theme, true);
        let picture = draw(&scene, &data, ground, &theme);
        let bare = draw(&scene, &empty, ground, &theme);
        assert!(close(pixel(&bare, water), style.water, 1), "{turn}: water at {water:?}");
        for (at, _) in roads {
            assert!(close(pixel(&bare, at), style.roads[3], 2), "{turn}: the road at {at:?}");
        }
        // The data turned with it: Hilltop where the turned view puts it.
        let place = scene.pixel(to_world(LonLat { lon: 10.7830, lat: 59.9370 }));
        if place.0 > 10.0 && place.1 > 10.0 && place.0 < f64::from(w) - 10.0 && place.1 < f64::from(h) - 10.0 {
            assert!(close(pixel(&picture, place), data.1[2].fill, 2), "{turn}: Hilltop at {place:?}");
        }
    }
}

// The look: goldens, and the pictures for the owner.

/// The look data over the fixture's tiles at zoom 14, 960 by 540, drawn at `scale`.
fn look_picture(basemap: Basemap, theme: &Theme, tiles: &TileSet, zoom: f64, scale: f64) -> Pixmap {
    let data = look_data(theme, true);
    let scene = Scene { view: area_view(zoom), scale };
    draw(&scene, &data, Some(Ground { basemap, tiles }), theme)
}

#[test]
fn map_golden_streets() {
    common::assert_golden("map-streets", &look_picture(Basemap::Streets, &Theme::default(), &fixture_tiles(), 14.0, 1.0));
}

#[test]
fn map_golden_light_basemap() {
    common::assert_golden("map-light-basemap", &look_picture(Basemap::Light, &Theme::default(), &fixture_tiles(), 14.0, 1.0));
}

#[test]
fn map_golden_dark_basemap() {
    common::assert_golden("map-dark-basemap", &look_picture(Basemap::Dark, &dark_theme(), &fixture_tiles(), 14.0, 1.0));
}

/// The five pictures the owner looks at, in `docs/checks/plan-h4-look/`, drawn as a 960 by 540
/// map shows on a 1920 by 1080 screen, at tile zoom 14 but for `zoomed-out.png`, at 11: made
/// again with `STUDIO_WRITE_LOOK=1`, and otherwise only looked for.
#[test]
fn the_look_pictures_are_there() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/checks/plan-h4-look");
    let names = ["streets.png", "light.png", "dark.png", "zoomed-out.png", "missing.png"];
    if std::env::var("STUDIO_WRITE_LOOK").is_ok_and(|value| value == "1") {
        std::fs::create_dir_all(&folder).unwrap();
        let tiles = fixture_tiles();
        // Every other tile of zoom 14 missing, as a checkerboard.
        let half = fixture_without(|id| id.z == 14 && (id.x + id.y) % 2 == 0);
        let light = Theme::default();
        let pictures = [
            look_picture(Basemap::Streets, &light, &tiles, 13.0, 2.0),
            look_picture(Basemap::Light, &light, &tiles, 13.0, 2.0),
            look_picture(Basemap::Dark, &dark_theme(), &tiles, 13.0, 2.0),
            look_picture(Basemap::Streets, &light, &tiles, 10.0, 2.0),
            look_picture(Basemap::Streets, &light, &half, 13.0, 2.0),
        ];
        for (name, picture) in names.iter().zip(pictures) {
            std::fs::write(folder.join(name), picture.encode_png().unwrap()).unwrap();
        }
    }
    for name in names {
        assert!(folder.join(name).is_file(), "{name} is in {}; make it with STUDIO_WRITE_LOOK=1", folder.display());
    }
}


#[test]
fn a_tile_of_endless_names_still_draws_and_its_labels_tried_are_bounded() {
    let theme = Theme::default();
    // Far more named places than a tile gives a frame, in every tile the frame shows.
    let crowded = gzip(&crowded_tile(20_000));
    let view = area_view(14.0);
    let (w, h) = (1920, 1080);
    let ids = tiles_seen(view, w, h, 2.0);
    let mut out = Vec::new();
    write_pmtiles(&mut ids.iter().map(|&id| (id, crowded.clone())), MAP_ATTRIBUTION, &mut out).unwrap();
    let (tiles, _) = TileSet::for_talk(&files_with(Some(out), &[]));
    let scene = Scene { view, scale: 2.0 };
    let empty = look_data(&theme, false);
    let ground = Some(Ground { basemap: Basemap::Streets, tiles: &tiles });

    let before = ground_labels_tried_on_this_thread();
    let (_, labels, credit) = map_labels_placed(&empty.0, &empty.1, &scene.look(ground), &theme, &mut Fonts::bundled_only(), w, h);
    let tried = ground_labels_tried_on_this_thread() - before;
    // Those a tile gives are its first; here, its top rows.
    assert!(!labels.is_empty() && labels.len() <= 200, "{}", labels.len());
    assert!(credit.is_some());
    // At most 512 a tile reach the frame, and at most 4,000 are tried.
    assert!(tried <= (512 * ids.len()).min(4000), "{tried} tried of {} tiles", ids.len());

    let picture = draw(&scene, &empty, ground, &theme);
    assert_eq!((picture.width(), picture.height()), (w, h));
}
