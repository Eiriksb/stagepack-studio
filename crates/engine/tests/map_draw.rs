//! Drawing a map: its layers, styles, labels, highlight and panel, hit-testing, and its still on
//! the slide.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use slides_engine::*;
use tiny_skia::{PixmapPaint, Transform};
use toolkit::{Color, Theme};

/// A talk's files, held in memory.
#[derive(Default)]
struct Held(HashMap<String, Vec<u8>>);

impl TalkFiles for Held {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }

    fn len(&self, path: &str) -> Option<u64> {
        self.0.get(path).map(|bytes| bytes.len() as u64)
    }
}

fn held(files: &[(&str, &[u8])]) -> Held {
    Held(files.iter().map(|(path, bytes)| (path.to_string(), bytes.to_vec())).collect())
}

fn map_on(srcs: &[&str], style: StyleAttrs) -> MapOn {
    MapOn {
        srcs: srcs.iter().map(|src| src.to_string()).collect(),
        start: None,
        views: Vec::new(),
        basemap: Basemap::None,
        online: false,
        style,
        rect: Rect { x: 0.0, y: 0.0, w: 960.0, h: 540.0 },
        rotate: 0.0,
    }
}

/// A FeatureCollection of polygons, each a list of rings of `(lon, lat)`, named in order.
fn polygons(shapes: &[&[&[(f64, f64)]]]) -> Vec<u8> {
    let features: Vec<String> = shapes
        .iter()
        .enumerate()
        .map(|(at, rings)| {
            let rings: Vec<String> = rings
                .iter()
                .map(|ring| {
                    let points: Vec<String> = ring.iter().chain(ring.first()).map(|(lon, lat)| format!("[{lon},{lat}]")).collect();
                    format!("[{}]", points.join(","))
                })
                .collect();
            format!(r#"{{"type":"Feature","properties":{{"name":"Shape {at}"}},"geometry":{{"type":"Polygon","coordinates":[{}]}}}}"#, rings.join(","))
        })
        .collect();
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(",")).into_bytes()
}

/// A CSV of points named as given, at `(lon, lat)`.
fn points(places: &[(String, f64, f64)]) -> Vec<u8> {
    let mut csv = String::from("name,lat,lon\n");
    for (name, lon, lat) in places {
        csv.push_str(&format!("{name},{lat},{lon}\n"));
    }
    csv.into_bytes()
}

fn square(lon: f64, lat: f64, half: f64) -> Vec<(f64, f64)> {
    vec![(lon - half, lat - half), (lon + half, lat - half), (lon + half, lat + half), (lon - half, lat + half)]
}

/// The colour at `(x, y)`, its alpha taken out.
fn pixel(pixmap: &Pixmap, x: f64, y: f64) -> Color {
    let c = pixmap.pixel(x.round() as u32, y.round() as u32).expect("inside the pixmap").demultiply();
    Color { r: c.red(), g: c.green(), b: c.blue(), a: c.alpha() }
}

/// `from` taken `amount` of the way to `to`.
fn blend(from: Color, to: Color, amount: f32) -> Color {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    Color { r: channel(from.r, to.r), g: channel(from.g, to.g), b: channel(from.b, to.b), a: 255 }
}

fn close(a: Color, b: Color, within: i32) -> bool {
    let apart = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
    apart(a.r, b.r) <= within && apart(a.g, b.g) <= within && apart(a.b, b.b) <= within
}

/// What the map's box is filled with under the data.
fn ground(theme: &Theme) -> Color {
    blend(theme.background, theme.text, 0.06)
}

fn look(view: MapView) -> MapLook<'static> {
    MapLook { view, hidden: &[], highlight: &[], scale: 1.0, ground: None, attribution: true }
}

/// The map of `files`' `srcs` with the tag's `style`, styled for `theme`, and a view fitting its
/// data in a box `w` by `h`.
struct Drawn {
    data: MapData,
    projected: Projected,
    styles: Vec<MapStyle>,
    notices: Vec<String>,
    view: MapView,
}

fn drawn(files: &Held, srcs: &[&str], style: StyleAttrs, theme: &Theme, w: f64, h: f64) -> Drawn {
    let on = map_on(srcs, style);
    let data = read_map_data(files, &on.srcs);
    let (styles, notices) = layer_styles(&on, &data, files, theme);
    let view = MapView::fitting(map_bounds(&data).expect("the data has places"), w, h);
    let projected = Projected::new(&data, &styles);
    Drawn { data, projected, styles, notices, view }
}

/// Where `(lon, lat)` lies in a box `w` by `h` showing `view`.
fn at(view: &MapView, lon: f64, lat: f64, w: f64, h: f64) -> (f64, f64) {
    view.to_box(to_world(LonLat { lon, lat }), w, h)
}

#[test]
fn a_polygon_with_a_hole_leaves_the_hole_empty() {
    let ring = square(0.0, 0.0, 1.0);
    let hole = square(0.0, 0.0, 0.4);
    let files = held(&[("assets/field.geojson", &polygons(&[&[&ring, &hole]]))]);
    let theme = Theme::default();
    let map = drawn(&files, &["assets/field.geojson"], StyleAttrs::default(), &theme, 400.0, 400.0);
    let mut fonts = Fonts::bundled_only();
    let picture = draw_map(&map.projected, &map.styles, &look(map.view), &theme, &mut fonts, 400, 400);
    let (cx, cy) = at(&map.view, 0.0, 0.0, 400.0, 400.0);
    assert!(close(pixel(&picture, cx, cy), ground(&theme), 1), "the hole is empty: {:?}", pixel(&picture, cx, cy));
    let (x, y) = at(&map.view, 0.7, 0.0, 400.0, 400.0);
    let filled = blend(ground(&theme), map.styles[0].fill, 0.35);
    assert!(close(pixel(&picture, x, y), filled, 2), "the ring is filled: {:?} not {filled:?}", pixel(&picture, x, y));
    assert!(close(pixel(&picture, 2.0, 2.0), ground(&theme), 1), "outside is the ground");
}

#[test]
fn geometry_outside_the_box_is_clipped_not_grown() {
    // A field 10,000 km away, and one far larger than the box around its middle.
    let far = square(100.0, 0.0, 0.5);
    let huge = square(0.0, 0.0, 80.0);
    let files = held(&[("assets/far.geojson", &polygons(&[&[&far], &[&huge]]))]);
    let theme = Theme::default();
    let on = map_on(&["assets/far.geojson"], StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let view = MapView { lat: 0.0, lon: 0.0, zoom: 12.0, turn: 0.0, tilt: 0.0 };
    let mut fonts = Fonts::bundled_only();
    let picture = draw_map(&projected, &styles, &look(view), &theme, &mut fonts, 320, 200);
    assert_eq!((picture.width(), picture.height()), (320, 200));
    let inside = blend(ground(&theme), styles[0].fill, 0.35);
    assert!(close(pixel(&picture, 160.0, 100.0), inside, 2), "the huge field covers the box: {:?}", pixel(&picture, 160.0, 100.0));
    assert!(close(pixel(&picture, 1.0, 1.0), inside, 2), "to its corners");
}

#[test]
fn style_json_beats_the_tag_and_the_tag_beats_the_theme() {
    let one = square(0.0, 0.0, 1.0);
    let files = held(&[
        ("assets/a.geojson", &polygons(&[&[&one]])),
        ("assets/a.style.json", br##"{"line": "#00ff00", "width": 7, "label": "name"}"##),
        ("assets/b.geojson", &polygons(&[&[&one]])),
    ]);
    let theme = Theme::default();
    let tag = StyleAttrs { fill: Some(Color::rgb(255, 0, 0)), line: Some(Color::rgb(0, 0, 255)), width: Some(2.0), ..StyleAttrs::default() };
    let on = map_on(&["assets/a.geojson", "assets/b.geojson"], tag);
    let data = read_map_data(&files, &on.srcs);
    let (styles, notices) = layer_styles(&on, &data, &files, &theme);
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(styles.len(), 2);
    assert_eq!(styles[0].line, Color::rgb(0, 255, 0), "the style file's line");
    assert_eq!(styles[0].width, 7.0);
    assert_eq!(styles[0].label.as_deref(), Some("name"));
    assert_eq!(styles[0].fill, Color::rgb(255, 0, 0), "the tag's fill where the file gives none");
    assert_eq!(styles[0].point_size, 10.0, "the theme's point size where neither gives one");
    assert_eq!(styles[1].line, Color::rgb(0, 0, 255), "the tag's line");
    assert_eq!(styles[1].width, 2.0);
    assert_eq!(styles[1].label, None);

    // With neither, the theme's.
    let on = map_on(&["assets/b.geojson"], StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    assert_eq!(styles[0].line, theme.accent);
    assert_eq!(styles[0].fill, theme.accent);
    assert_eq!((styles[0].width, styles[0].point_size), (3.0, 10.0));
    assert_eq!((styles[0].label.clone(), styles[0].height.clone()), (None, None));
}

#[test]
fn an_unknown_style_key_makes_the_style_unreadable_in_one_sentence() {
    let one = square(0.0, 0.0, 1.0);
    for bad in [&br##"{"colour": "#00ff00"}"##[..], br#"{"width": "wide"}"#, br#"{"fill": "not a colour"}"#, br"[1, 2]", b"{ not json"] {
        let files = held(&[("assets/a.geojson", &polygons(&[&[&one]])), ("assets/a.style.json", bad)]);
        let theme = Theme::default();
        let tag = StyleAttrs { width: Some(5.0), ..StyleAttrs::default() };
        let on = map_on(&["assets/a.geojson"], tag);
        let data = read_map_data(&files, &on.srcs);
        let (styles, notices) = layer_styles(&on, &data, &files, &theme);
        assert_eq!(notices, [map_style_unread("assets/a.style.json")], "{}", String::from_utf8_lossy(bad));
        assert_eq!(notices[0], "assets/a.style.json can't be read as a map style, so its layer uses the theme's style.");
        assert_eq!(styles[0].line, theme.accent, "none of the file is used");
        assert_eq!(styles[0].width, 5.0, "the tag still is");
    }
    // The map says so where its problems are told.
    let files = held(&[("assets/a.geojson", &polygons(&[&[&one]])), ("assets/a.style.json", br#"{"colour": "red"}"#)]);
    let mut deck = Deck::open(Box::new(files), Fonts::bundled_only(), "# One\n\n<Map src=\"assets/a.geojson\" x=\"0\" y=\"0\" />\n".to_string());
    let source = map_spec(&mut deck).source.unwrap();
    assert_eq!(deck.map_problem(0, &source), Some(map_style_unread("assets/a.style.json")));
}

/// `colour`'s hue, in degrees.
fn hue(colour: Color) -> f32 {
    let (r, g, b) = (f32::from(colour.r) / 255.0, f32::from(colour.g) / 255.0, f32::from(colour.b) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let range = most - least;
    let hue = if range == 0.0 {
        0.0
    } else if most == r {
        60.0 * ((g - b) / range).rem_euclid(6.0)
    } else if most == g {
        60.0 * ((b - r) / range + 2.0)
    } else {
        60.0 * ((r - g) / range + 4.0)
    };
    hue.rem_euclid(360.0)
}

#[test]
fn layer_colours_cycle_from_the_accent() {
    let one = square(0.0, 0.0, 1.0);
    let bytes = polygons(&[&[&one]]);
    let names: Vec<String> = (0..7).map(|at| format!("assets/layer{at}.geojson")).collect();
    let files = Held(names.iter().map(|name| (name.clone(), bytes.clone())).collect());
    let theme = Theme::default();
    let srcs: Vec<&str> = names.iter().map(String::as_str).collect();
    let on = map_on(&srcs, StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    assert_eq!(styles.len(), 7);
    assert_eq!(styles[0].line, theme.accent, "the first layer is the accent");
    let turns = [0.0, 150.0, 60.0, 210.0, 120.0, 270.0];
    for (at, style) in styles.iter().enumerate() {
        assert_eq!(style.fill, style.line, "filled with it and outlined with it");
        let wanted = (hue(theme.accent) + turns[at % 6]).rem_euclid(360.0);
        let apart = (hue(style.line) - wanted + 180.0).rem_euclid(360.0) - 180.0;
        assert!(apart.abs() < 2.0, "layer {at}: hue {} not {wanted}", hue(style.line));
    }
    assert_eq!(styles[6].line, styles[0].line, "and round again");
}

#[test]
fn labels_never_overlap_and_stop_at_300() {
    let theme = Theme::default();
    let view = MapView { lat: 0.0, lon: 0.0, zoom: 10.0, turn: 0.0, tilt: 0.0 };
    let (w, h) = (3000.0, 1000.0);
    // 600 points, 100 by 50 units apart: room for every label, but only 300 are drawn.
    let mut grid = Vec::new();
    for row in 0..20 {
        for column in 0..30 {
            let world = view.from_box((50.0 + 100.0 * column as f64, 25.0 + 50.0 * row as f64), w, h);
            let place = from_world(world);
            grid.push((format!("P{}", grid.len()), place.lon, place.lat));
        }
    }
    // And 50 more in one place, which have room for one label among them.
    let crowd: Vec<(String, f64, f64)> = (0..50).map(|at| (format!("Crowd {at}"), 0.0, 0.0)).collect();
    let label = StyleAttrs { label: Some("name".to_string()), ..StyleAttrs::default() };
    let mut fonts = Fonts::bundled_only();

    let files = held(&[("assets/grid.csv", &points(&grid))]);
    let on = map_on(&["assets/grid.csv"], label.clone());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let boxes = label_boxes(&projected, &styles, &look(view), &theme, &mut fonts, w as u32, h as u32);
    assert_eq!(boxes.len(), 300, "at most 300 a frame");
    for (at, a) in boxes.iter().enumerate() {
        for b in &boxes[..at] {
            let apart = a.0 >= b.0 + b.2 || b.0 >= a.0 + a.2 || a.1 >= b.1 + b.3 || b.1 >= a.1 + a.3;
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }

    let files = held(&[("assets/crowd.csv", &points(&crowd))]);
    let on = map_on(&["assets/crowd.csv"], label);
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    assert_eq!(label_boxes(&projected, &styles, &look(view), &theme, &mut fonts, 800, 600).len(), 1, "later labels are skipped");
    // A layer without a label field has none.
    let (styles, _) = layer_styles(&map_on(&["assets/crowd.csv"], StyleAttrs::default()), &data, &files, &theme);
    assert!(label_boxes(&projected, &styles, &look(view), &theme, &mut fonts, 800, 600).is_empty());
}

/// Two layers, a field in each, side by side.
fn two_fields() -> Held {
    let west = square(-1.0, 0.0, 0.6);
    let east = square(1.0, 0.0, 0.6);
    held(&[("assets/west.geojson", &polygons(&[&[&west]])), ("assets/east.geojson", &polygons(&[&[&east]]))])
}

#[test]
fn a_highlighted_feature_is_drawn_in_the_accent() {
    let files = two_fields();
    let theme = Theme::default();
    let map = drawn(&files, &["assets/west.geojson", "assets/east.geojson"], StyleAttrs::default(), &theme, 600.0, 300.0);
    let mut fonts = Fonts::bundled_only();
    let (x, y) = at(&map.view, 1.0, 0.0, 600.0, 300.0);
    let plain = draw_map(&map.projected, &map.styles, &look(map.view), &theme, &mut fonts, 600, 300);
    let wanted = blend(ground(&theme), map.styles[1].fill, 0.35);
    assert!(close(pixel(&plain, x, y), wanted, 2), "{:?} not {wanted:?}", pixel(&plain, x, y));
    assert_ne!(map.styles[1].fill, theme.accent, "the east layer isn't the accent");

    let lit = draw_map(&map.projected, &map.styles, &MapLook { highlight: &[(1, 0)], ..look(map.view) }, &theme, &mut fonts, 600, 300);
    let wanted = blend(ground(&theme), theme.accent, 0.55);
    assert!(close(pixel(&lit, x, y), wanted, 2), "{:?} not {wanted:?}", pixel(&lit, x, y));
    let (wx, wy) = at(&map.view, -1.0, 0.0, 600.0, 300.0);
    assert_eq!(pixel(&lit, wx, wy), pixel(&plain, wx, wy), "the other field is as it was");
}

#[test]
fn hidden_layers_are_not_drawn_and_not_hit() {
    let files = two_fields();
    let theme = Theme::default();
    let map = drawn(&files, &["assets/west.geojson", "assets/east.geojson"], StyleAttrs::default(), &theme, 600.0, 300.0);
    let mut fonts = Fonts::bundled_only();
    let east = at(&map.view, 1.0, 0.0, 600.0, 300.0);
    let west = at(&map.view, -1.0, 0.0, 600.0, 300.0);
    let hidden = [false, true];
    let look = MapLook { hidden: &hidden, ..look(map.view) };
    let picture = draw_map(&map.projected, &map.styles, &look, &theme, &mut fonts, 600, 300);
    assert!(close(pixel(&picture, east.0, east.1), ground(&theme), 1), "the hidden field isn't drawn");
    assert!(!close(pixel(&picture, west.0, west.1), ground(&theme), 4), "the other is");
    let at = |p: (f64, f64)| (p.0 as f32, p.1 as f32);
    assert_eq!(feature_at(&map.projected, &map.styles, &look, 600, 300, at(east)), None);
    assert_eq!(feature_at(&map.projected, &map.styles, &look, 600, 300, at(west)), Some((0, 0)));
}

#[test]
fn feature_at_prefers_the_later_file_and_later_feature() {
    let first = square(0.0, 0.0, 1.0);
    let second = square(0.3, 0.0, 1.0);
    let over = square(-0.3, 0.0, 1.0);
    let files = held(&[("assets/under.geojson", &polygons(&[&[&first], &[&second]])), ("assets/over.geojson", &polygons(&[&[&over]]))]);
    let theme = Theme::default();
    let map = drawn(&files, &["assets/under.geojson", "assets/over.geojson"], StyleAttrs::default(), &theme, 600.0, 400.0);
    let (x, y) = at(&map.view, 0.0, 0.0, 600.0, 400.0);
    let middle = (x as f32, y as f32);
    assert_eq!(feature_at(&map.projected, &map.styles, &look(map.view), 600, 400, middle), Some((1, 0)), "the later file");
    let hidden = [false, true];
    let look = MapLook { hidden: &hidden, ..look(map.view) };
    assert_eq!(feature_at(&map.projected, &map.styles, &look, 600, 400, middle), Some((0, 1)), "the later feature");
    // A hole isn't the polygon: even-odd.
    let ring = square(0.0, 0.0, 1.0);
    let hole = square(0.0, 0.0, 0.4);
    let files = held(&[("assets/field.geojson", &polygons(&[&[&ring, &hole]]))]);
    let map = drawn(&files, &["assets/field.geojson"], StyleAttrs::default(), &theme, 400.0, 400.0);
    let (x, y) = at(&map.view, 0.0, 0.0, 400.0, 400.0);
    assert_eq!(feature_at(&map.projected, &map.styles, &self::look(map.view), 400, 400, (x as f32, y as f32)), None);
    let (x, y) = at(&map.view, 0.7, 0.0, 400.0, 400.0);
    assert_eq!(feature_at(&map.projected, &map.styles, &self::look(map.view), 400, 400, (x as f32, y as f32)), Some((0, 0)));
}

#[test]
fn a_point_is_hit_within_its_radius_plus_6() {
    let files = held(&[("assets/one.csv", &points(&[("Old mill".to_string(), 0.0, 0.0)]))]);
    let theme = Theme::default();
    let on = map_on(&["assets/one.csv"], StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let view = MapView { lat: 0.0, lon: 0.0, zoom: 5.0, turn: 0.0, tilt: 0.0 };
    // A point 10 units across: hit within 5 + 6 units of its middle.
    let one = look(view);
    assert_eq!(feature_at(&projected, &styles, &one, 400, 400, (210.5, 200.0)), Some((0, 0)));
    assert_eq!(feature_at(&projected, &styles, &one, 400, 400, (200.0, 189.5)), Some((0, 0)));
    assert_eq!(feature_at(&projected, &styles, &one, 400, 400, (211.5, 200.0)), None);
    // In pixels, at twice the scale.
    let two = MapLook { scale: 2.0, ..look(view) };
    assert_eq!(feature_at(&projected, &styles, &two, 800, 800, (421.0, 400.0)), Some((0, 0)));
    assert_eq!(feature_at(&projected, &styles, &two, 800, 800, (423.0, 400.0)), None);
    // A line within half its width and 6 more.
    let line = br#"{"type":"Feature","properties":{},"geometry":{"type":"LineString","coordinates":[[-1,0],[1,0]]}}"#;
    let files = held(&[("assets/line.geojson", line)]);
    let on = map_on(&["assets/line.geojson"], StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    assert_eq!(feature_at(&projected, &styles, &one, 400, 400, (230.0, 207.0)), Some((0, 0)));
    assert_eq!(feature_at(&projected, &styles, &one, 400, 400, (230.0, 208.0)), None);
}

fn feature_with(fields: usize, long: usize) -> Feature {
    let mut list: Vec<(Arc<str>, String)> = (0..fields).map(|at| (Arc::from(format!("field {at}").as_str()), format!("value {at}"))).collect();
    if let Some(first) = list.first_mut() {
        first.1 = "x".repeat(long);
    }
    Feature { shape: Shape::Points(vec![LonLat { lon: 0.0, lat: 0.0 }]), fields: list }
}

#[test]
fn the_panel_lists_at_most_12_fields_and_cuts_long_values() {
    let lines = panel_lines(&feature_with(20, 200));
    assert_eq!(lines.len(), 12, "{lines:?}");
    assert_eq!(lines[1], "field 1: value 1", "in file order");
    let (name, value) = lines[0].split_once(": ").unwrap();
    assert_eq!(name, "field 0");
    assert_eq!(value.chars().count(), 80, "cut to 80 characters");
    assert!(value.ends_with('…'));
    assert_eq!(panel_lines(&feature_with(3, 80))[0], format!("field 0: {}", "x".repeat(80)), "80 is not cut");

    let theme = Theme::default();
    let mut fonts = Fonts::bundled_only();
    let many = feature_panel(&feature_with(20, 10), "North field", &theme, &mut fonts, 1.0);
    let twelve = feature_panel(&feature_with(12, 10), "North field", &theme, &mut fonts, 1.0);
    let few = feature_panel(&feature_with(3, 10), "North field", &theme, &mut fonts, 1.0);
    assert_eq!(many.height(), twelve.height(), "no more than 12 lines");
    assert!(few.height() < twelve.height());
    let double = feature_panel(&feature_with(3, 10), "North field", &theme, &mut fonts, 2.0);
    assert!(double.width().abs_diff(few.width() * 2) <= 2 && double.height().abs_diff(few.height() * 2) <= 2, "drawn at the scale");
    // A rounded box: its corner is clear, and its middle is the background.
    assert_eq!(few.pixel(0, 0).unwrap().alpha(), 0, "the corner is rounded");
    let middle = few.pixel(few.width() / 2, few.height() - 4).unwrap().demultiply();
    assert_eq!((middle.red(), middle.green(), middle.blue(), middle.alpha()), (255, 255, 255, 255));
}

#[test]
fn turn_rotates_the_map_about_its_centre() {
    let files = held(&[("assets/north.csv", &points(&[("Hilltop".to_string(), 0.0, 0.5)]))]);
    let theme = Theme::default();
    let tag = StyleAttrs { point_size: Some(20.0), ..StyleAttrs::default() };
    let on = map_on(&["assets/north.csv"], tag);
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let mut fonts = Fonts::bundled_only();
    let north = MapView { lat: 0.0, lon: 0.0, zoom: 7.0, turn: 0.0, tilt: 0.0 };
    let east = MapView { turn: 90.0, ..north };
    let (x, y) = at(&north, 0.0, 0.5, 400.0, 400.0);
    assert!((x - 200.0).abs() < 0.5 && y < 150.0, "north is up: {x},{y}");
    let (tx, ty) = at(&east, 0.0, 0.5, 400.0, 400.0);
    assert!(tx < 150.0 && (ty - 200.0).abs() < 0.5, "heading east, north is to the left: {tx},{ty}");
    let up = draw_map(&projected, &styles, &look(north), &theme, &mut fonts, 400, 400);
    let turned = draw_map(&projected, &styles, &look(east), &theme, &mut fonts, 400, 400);
    assert!(close(pixel(&up, x, y), theme.accent, 2));
    assert!(close(pixel(&up, tx, ty), ground(&theme), 1));
    assert!(close(pixel(&turned, tx, ty), theme.accent, 2), "{:?}", pixel(&turned, tx, ty));
    assert!(close(pixel(&turned, x, y), ground(&theme), 1));
}

#[test]
fn antimeridian_data_draws_as_one_shape() {
    let across = [(179.0, -1.0), (-179.0, -1.0), (-179.0, 1.0), (179.0, 1.0)];
    let files = held(&[("assets/across.geojson", &polygons(&[&[&across]]))]);
    let theme = Theme::default();
    let map = drawn(&files, &["assets/across.geojson"], StyleAttrs::default(), &theme, 400.0, 400.0);
    let mut fonts = Fonts::bundled_only();
    let filled = blend(ground(&theme), map.styles[0].fill, 0.35);
    for view in [map.view, MapView { lon: -179.5, ..map.view }, MapView { lon: 179.5, ..map.view }] {
        let picture = draw_map(&map.projected, &map.styles, &look(view), &theme, &mut fonts, 400, 400);
        let (x, y) = at(&view, 180.0, 0.0, 400.0, 400.0);
        let (x, y) = if (0.0..400.0).contains(&x) { (x, y) } else { at(&view, -180.0, 0.0, 400.0, 400.0) };
        assert!(close(pixel(&picture, x, y), filled, 2), "{view:?}: the middle at 180 is filled: {:?}", pixel(&picture, x, y));
        assert!(close(pixel(&picture, 2.0, 2.0), ground(&theme), 1), "{view:?}: and the corner isn't");
        assert_eq!(feature_at(&map.projected, &map.styles, &look(view), 400, 400, (x as f32, y as f32)), Some((0, 0)), "{view:?}");
    }

    // Scattered points of one feature are each drawn in the copy of the world nearest the view,
    // never moved a world away by being taken as a line.
    let scattered = br#"{"type":"Feature","properties":{"name":"Harbours"},"geometry":{"type":"MultiPoint","coordinates":[[0,0],[170,0],[-20,0],[150,0]]}}"#;
    let files = held(&[("assets/harbours.geojson", scattered)]);
    let theme = Theme::default();
    let on = map_on(&["assets/harbours.geojson"], StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    for lon in [0.0, 170.0, -20.0, 150.0] {
        let view = MapView { lat: 0.0, lon, zoom: 4.0, turn: 0.0, tilt: 0.0 };
        let picture = draw_map(&projected, &styles, &look(view), &theme, &mut fonts, 400, 400);
        assert!(close(pixel(&picture, 200.0, 200.0), theme.accent, 2), "the point at {lon} is drawn: {:?}", pixel(&picture, 200.0, 200.0));
        assert_eq!(feature_at(&projected, &styles, &look(view), 400, 400, (200.0, 200.0)), Some((0, 0)), "and hit at {lon}");
    }
}

#[test]
fn a_continent_polygon_at_zoom_20_clips_without_drift() {
    let continent = square(10.0, 50.0, 20.0);
    let files = held(&[("assets/continent.geojson", &polygons(&[&[&continent]]))]);
    let theme = Theme::default();
    let on = map_on(&["assets/continent.geojson"], StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let mut fonts = Fonts::bundled_only();
    let filled = blend(ground(&theme), styles[0].fill, 0.35);
    for (lat, lon) in [(50.0, 10.0), (44.123456, -3.987654), (55.5, 23.25)] {
        let view = MapView { lat, lon, zoom: 20.0, turn: 0.0, tilt: 0.0 };
        let look = MapLook { scale: 2.0, ..look(view) };
        let picture = draw_map(&projected, &styles, &look, &theme, &mut fonts, 640, 400);
        for (x, y) in [(0.0, 0.0), (639.0, 0.0), (0.0, 399.0), (639.0, 399.0), (320.0, 200.0)] {
            assert!(close(pixel(&picture, x, y), filled, 2), "{lat},{lon}: {x},{y} is {:?}", pixel(&picture, x, y));
        }
    }

    // A triangle the size of the world whose long edge crosses the box: its edge is where it is,
    // to the pixel, though its corners are a billion pixels away.
    // Each step under 180 degrees, so that nothing is taken across the antimeridian.
    let (a, b, c) = ((80.0, -80.0), (-80.0, 80.0), (-80.0, -80.0));
    let files = held(&[("assets/world.geojson", &polygons(&[&[&[a, b, c]]]))]);
    let on = map_on(&["assets/world.geojson"], StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let filled = blend(ground(&theme), styles[0].fill, 0.35);
    let (w, h) = (640.0, 400.0);
    for (lat, lon) in [(0.0, 0.0), (0.0012345, 0.0054321), (-0.002, 0.0031)] {
        let view = MapView { lat, lon, zoom: 20.0, turn: 0.0, tilt: 0.0 };
        let look = MapLook { scale: 2.0, ..look(view) };
        let picture = draw_map(&projected, &styles, &look, &theme, &mut fonts, w as u32, h as u32);
        // Where the corners are, in pixels: at twice the box's units.
        let pixel_of = |(lon, lat): (f64, f64)| {
            let (x, y) = view.to_box(to_world(LonLat { lon, lat }), w / 2.0, h / 2.0);
            (x * 2.0, y * 2.0)
        };
        let (pa, pb, pc) = (pixel_of(a), pixel_of(b), pixel_of(c));
        let side = |p: (f64, f64)| (pb.0 - pa.0) * (p.1 - pa.1) - (pb.1 - pa.1) * (p.0 - pa.0);
        let length = ((pb.0 - pa.0).powi(2) + (pb.1 - pa.1).powi(2)).sqrt();
        let inside = side(pc).signum();
        let mut checked = 0;
        for y in (0..400).step_by(7) {
            for x in (0..640).step_by(7) {
                let p = (f64::from(x), f64::from(y));
                let apart = side(p) / length;
                if apart.abs() < 6.0 {
                    continue;
                }
                checked += 1;
                let wanted = if apart.signum() == inside { filled } else { ground(&theme) };
                assert!(close(pixel(&picture, p.0, p.1), wanted, 2), "{lat},{lon}: {x},{y}, {apart:.1} px from the edge, is {:?} not {wanted:?}", pixel(&picture, p.0, p.1));
            }
        }
        assert!(checked > 1000);
    }
}

/// A deck of one slide holding `source`, with `files` shared, as the app shares them.
fn shared_deck(source: &str, files: &[(&str, &[u8])]) -> Deck {
    let files: Arc<dyn TalkFiles + Send + Sync> = Arc::new(held(files));
    Deck::open(Box::new(files), Fonts::bundled_only(), format!("# One\n\n{source}"))
}

fn map_spec(deck: &mut Deck) -> LayerSpec {
    deck.specs(0).iter().find(|spec| spec.map.is_some()).expect("the map has a layer").clone()
}

fn still_of(spec: &LayerSpec) -> Option<(Arc<Pixmap>, Rect)> {
    spec.items.iter().find_map(|item| match item {
        DisplayItem::Picture { pixmap, rect, .. } => Some((pixmap.clone(), *rect)),
        _ => None,
    })
}

fn slide_picture(deck: &mut Deck) -> Pixmap {
    let mut target = Pixmap::new(1920, 1080).unwrap();
    for layer in &deck.layers(0, 1.0) {
        target.draw_pixmap(layer.x, layer.y, Pixmap::as_ref(&layer.pixmap), &PixmapPaint::default(), Transform::identity(), None);
    }
    target
}

const PLACES: &[u8] = include_bytes!("fixtures/map-look/places.csv");

#[test]
fn a_map_still_appears_on_the_slide_and_in_the_slide_picture() {
    let source = "<Map src=\"assets/places.csv\" x=\"100\" y=\"200\" w=\"960\" h=\"540\" />\n";
    let mut deck = shared_deck(source, &[("assets/places.csv", PLACES)]);
    deck.make_stills_aside(Arc::new(|| {}), Arc::new(|_: &str| None));
    let spec = map_spec(&mut deck);
    assert!(still_of(&spec).is_none(), "a placeholder until the still is made");
    assert!(!spec.items.is_empty());

    let made_here = stills_decoded_on_this_thread();
    let mut jobs = deck.still_jobs();
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].is_map() && !jobs[0].is_model() && !jobs[0].reads_a_file());
    let job = jobs.pop().unwrap();
    let made = std::thread::spawn(move || job.make(None)).join().unwrap();
    assert_eq!(stills_decoded_on_this_thread(), made_here, "nothing of the map is read or drawn on this thread");
    assert_eq!(deck.take_still(made), vec![0]);

    let spec = map_spec(&mut deck);
    let (still, rect) = still_of(&spec).expect("the still is on the slide");
    assert_eq!((still.width(), still.height()), (960, 540));
    assert_eq!((rect.w, rect.h), (960.0, 540.0));
    assert!(deck.still_jobs().is_empty(), "it's made once");

    // The slide's picture shows it: the old mill's point in the accent.
    let data = read_map_data(&held(&[("assets/places.csv", PLACES)]), &["assets/places.csv".to_string()]);
    let view = MapView::fitting(map_bounds(&data).unwrap(), 960.0, 540.0);
    let (x, y) = at(&view, 10.7200, 59.9140, 960.0, 540.0);
    let picture = slide_picture(&mut deck);
    let theme = Theme::default();
    assert!(close(pixel(&picture, 100.0 + x, 200.0 + y), theme.accent, 2), "{:?}", pixel(&picture, 100.0 + x, 200.0 + y));
    assert!(close(pixel(&picture, 102.0, 202.0), ground(&theme), 1), "the box's ground");

    // Made where the slide is laid out, when nothing makes stills aside: as an export does.
    let mut deck = shared_deck(source, &[("assets/places.csv", PLACES)]);
    let spec = map_spec(&mut deck);
    assert!(still_of(&spec).is_some(), "drawn as it's laid out");
}

// The look: goldens, and the pictures for the owner.

const FIELDS: &[u8] = include_bytes!("fixtures/map-look/fields.geojson");
const ROUTE: &[u8] = include_bytes!("fixtures/map-look/route.gpx");
const FIELDS_STYLE: &[u8] = include_bytes!("fixtures/map-look/styled/fields.style.json");
const ROUTE_STYLE: &[u8] = include_bytes!("fixtures/map-look/styled/route.style.json");
const LOOK_SRCS: [&str; 3] = ["assets/fields.geojson", "assets/route.gpx", "assets/places.csv"];

fn dark_theme() -> Theme {
    Theme { background: Color::rgb(0x0f, 0x17, 0x2a), text: Color::rgb(0xe2, 0xe8, 0xf0), accent: Color::rgb(0x38, 0xbd, 0xf8), ..Theme::default() }
}

/// The look data: three fields, a route and five places, labelled by name, in a map box 960 by
/// 540 units drawn at `scale`.
fn look_map(theme: &Theme, styled: bool, highlight: &[(usize, usize)], scale: f32) -> (Pixmap, Drawn) {
    let mut files = vec![("assets/fields.geojson", FIELDS), ("assets/route.gpx", ROUTE), ("assets/places.csv", PLACES)];
    if styled {
        files.extend([("assets/fields.style.json", FIELDS_STYLE), ("assets/route.style.json", ROUTE_STYLE)]);
    }
    let files = held(&files);
    let label = StyleAttrs { label: Some("name".to_string()), ..StyleAttrs::default() };
    let map = drawn(&files, &LOOK_SRCS, label, theme, 960.0, 540.0);
    assert!(map.notices.is_empty() && map.data.notices.is_empty(), "{:?} {:?}", map.notices, map.data.notices);
    let (w, h) = ((960.0 * scale) as u32, (540.0 * scale) as u32);
    let look = MapLook { view: map.view, hidden: &[], highlight, scale, ground: None, attribution: true };
    let mut fonts = Fonts::bundled_only();
    (draw_map(&map.projected, &map.styles, &look, theme, &mut fonts, w, h), map)
}

/// The look map with South field highlighted and its panel open by where it was clicked.
fn look_panel(scale: f32) -> Pixmap {
    let theme = Theme::default();
    let (mut picture, map) = look_map(&theme, false, &[(0, 1)], scale);
    let feature = &map.data.layers[0].features[1];
    let mut fonts = Fonts::bundled_only();
    let panel = feature_panel(feature, "South field", &theme, &mut fonts, scale);
    let (x, y) = at(&map.view, 10.7360, 59.9070, 960.0, 540.0);
    let click = ((x as f32) * scale, (y as f32) * scale);
    let (px, py) = panel_place(click, (panel.width(), panel.height()), picture.width(), picture.height(), scale);
    picture.draw_pixmap(px, py, panel.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    picture
}

#[test]
fn map_golden_light_theme() {
    common::assert_golden("map-light", &look_map(&Theme::default(), false, &[], 1.0).0);
}

#[test]
fn map_golden_dark_theme() {
    common::assert_golden("map-dark", &look_map(&dark_theme(), false, &[], 1.0).0);
}

#[test]
fn map_golden_panel() {
    let files = held(&[("assets/fields.geojson", FIELDS)]);
    let data = read_map_data(&files, &["assets/fields.geojson".to_string()]);
    let mut fonts = Fonts::bundled_only();
    common::assert_golden("map-panel", &feature_panel(&data.layers[0].features[1], "South field", &Theme::default(), &mut fonts, 1.0));
}

/// The four pictures the owner looks at, in `docs/checks/plan-h3-look/`, drawn as a 960 by 540
/// map shows on a 1920 by 1080 screen: made again with `STUDIO_WRITE_LOOK=1`, and otherwise only
/// looked for.
#[test]
fn the_look_pictures_are_there() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/checks/plan-h3-look");
    let names = ["light.png", "dark.png", "panel.png", "styled.png"];
    if std::env::var("STUDIO_WRITE_LOOK").is_ok_and(|value| value == "1") {
        std::fs::create_dir_all(&folder).unwrap();
        let pictures = [look_map(&Theme::default(), false, &[], 2.0).0, look_map(&dark_theme(), false, &[], 2.0).0, look_panel(2.0), look_map(&Theme::default(), true, &[], 2.0).0];
        for (name, picture) in names.iter().zip(pictures) {
            std::fs::write(folder.join(name), picture.encode_png().unwrap()).unwrap();
        }
    }
    for name in names {
        assert!(folder.join(name).is_file(), "{name} is in {}; make it with STUDIO_WRITE_LOOK=1", folder.display());
    }
}

#[test]
fn a_still_is_not_drawn_on_the_layout_thread_when_files_cannot_be_shared() {
    // Files that can't be read on another thread, while stills are made aside.
    let files = held(&[("assets/places.csv", PLACES)]);
    let mut deck = Deck::open(Box::new(files), Fonts::bundled_only(), "# One\n\n<Map src=\"assets/places.csv\" x=\"0\" y=\"0\" />\n".to_string());
    deck.make_stills_aside(Arc::new(|| {}), Arc::new(|_: &str| None));
    let made_here = stills_decoded_on_this_thread();
    let spec = map_spec(&mut deck);
    assert!(still_of(&spec).is_none(), "the placeholder shows");
    assert!(!spec.items.is_empty());
    assert_eq!(stills_decoded_on_this_thread(), made_here, "nothing was read or drawn here");
    assert!(deck.still_jobs().is_empty(), "nothing can make it aside");
    assert!(!deck.stills_coming(), "and nothing waits for it");
}

#[test]
fn a_very_long_label_is_cut_and_bounded() {
    let theme = Theme::default();
    // Ten thousand characters, on many lines, as a hostile file might give.
    let long: String = (0..10_000).map(|at| if at % 50 == 49 { "\\n".to_string() } else { "W".to_string() }).collect();
    let json = format!(r#"{{"type":"FeatureCollection","features":[{{"type":"Feature","properties":{{"name":"{long}"}},"geometry":{{"type":"Point","coordinates":[0,0]}}}}]}}"#);
    let files = held(&[("assets/long.geojson", json.as_bytes())]);
    let label = StyleAttrs { label: Some("name".to_string()), ..StyleAttrs::default() };
    let on = map_on(&["assets/long.geojson"], label);
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let view = MapView { lat: 0.0, lon: 0.0, zoom: 2.0, turn: 0.0, tilt: 0.0 };
    let mut fonts = Fonts::bundled_only();
    let boxes = label_boxes(&projected, &styles, &look(view), &theme, &mut fonts, 960, 540);
    assert_eq!(boxes.len(), 1);
    let (_, _, w, h) = boxes[0];
    // 80 characters at most, on one line.
    assert!(w <= 80.0 * MAP_LABEL_SIZE, "{w}");
    assert!(h <= 2.0 * MAP_LABEL_SIZE, "{h}");
    // Drawn large, its picture is held to its most, and the frame is drawn.
    let large = MapLook { view, hidden: &[], highlight: &[], scale: 8.0, ground: None, attribution: true };
    let pixmap = draw_map(&projected, &styles, &large, &theme, &mut fonts, 1920, 1080);
    assert_eq!((pixmap.width(), pixmap.height()), (1920, 1080));
}

#[test]
fn many_view_covering_polygons_stay_within_the_mask_budget() {
    let theme = Theme::default();
    // 200 squares, each larger than the view, on top of each other.
    let shapes: Vec<Vec<(f64, f64)>> = (0..200).map(|at| square(0.0, 0.0, 40.0 + at as f64 * 0.1)).collect();
    let rings: Vec<[&[(f64, f64)]; 1]> = shapes.iter().map(|ring| [ring.as_slice()]).collect();
    let rings: Vec<&[&[(f64, f64)]]> = rings.iter().map(|ring| ring.as_slice()).collect();
    let files = held(&[("assets/cover.geojson", &polygons(&rings))]);
    let on = map_on(&["assets/cover.geojson"], StyleAttrs::default());
    let data = read_map_data(&files, &on.srcs);
    let (styles, _) = layer_styles(&on, &data, &files, &theme);
    let projected = Projected::new(&data, &styles);
    let view = MapView { lat: 0.0, lon: 0.0, zoom: 3.0, turn: 0.0, tilt: 0.0 };
    let mut fonts = Fonts::bundled_only();

    // At 1080p each polygon's fill and outline would be a mask as large as the frame.
    let look = MapLook { view, hidden: &[], highlight: &[], scale: 2.0, ground: None, attribution: true };
    let (_, peak) = draw_map_within(&projected, &styles, &look, &theme, &mut fonts, (1920, 1080), MAP_MASK_BUDGET);
    assert!(peak > 0, "masks were made");
    assert!(peak <= MAP_MASK_BUDGET, "{peak} bytes of masks held at once");

    // What's laid past the budget looks as the masks would, within the goldens' sub-pixel
    // difference: drawn small, with no budget and with one.
    let look = MapLook { view, hidden: &[], highlight: &[], scale: 0.5, ground: None, attribution: true };
    let (unbounded, _) = draw_map_within(&projected, &styles, &look, &theme, &mut fonts, (480, 270), usize::MAX);
    let (bounded, peak) = draw_map_within(&projected, &styles, &look, &theme, &mut fonts, (480, 270), 4 << 20);
    assert!(peak <= 4 << 20, "{peak}");
    let differences: Vec<u8> = unbounded.data().iter().zip(bounded.data()).map(|(a, b)| a.abs_diff(*b)).collect();
    let most = *differences.iter().max().unwrap();
    let off = differences.iter().filter(|d| **d > 4).count();
    assert!(most <= 40, "at most {most} apart");
    assert!(off * 100 <= differences.len(), "{off} of {} channels more than 4 apart", differences.len());
}

#[test]
fn a_panel_with_a_huge_title_and_field_name_is_bounded() {
    let theme = Theme::default();
    let mut fonts = Fonts::bundled_only();
    // A megabyte each, as a hostile file might give: words, so they'd wrap to many lines.
    let huge = "Wide ".repeat(1 << 18);
    assert!(huge.len() >= 1 << 20);
    let feature = Feature { shape: Shape::Points(vec![LonLat { lon: 0.0, lat: 0.0 }]), fields: vec![(Arc::from(huge.as_str()), "a value".to_string()), (Arc::from("crop"), "Oats".to_string())] };
    let lines = panel_lines(&feature);
    let (name, value) = lines[0].split_once(": ").unwrap();
    assert_eq!(name.chars().count(), 40, "a field's name is cut to 40 characters");
    assert!(name.ends_with('…'));
    assert_eq!(value, "a value");
    assert_eq!(lines[1], "crop: Oats");
    // As wide as a panel can be: its widest text and its padding.
    let widest = |scale: f32| ((560.0 + 2.0 * 16.0) * scale).ceil() as u32;
    for scale in [1.0, 2.0] {
        let panel = feature_panel(&feature, &huge, &theme, &mut fonts, scale);
        assert!(panel.height() <= (1024.0 * scale) as u32, "{} pixels high at {scale}", panel.height());
        assert!(panel.width() <= widest(scale), "{} pixels wide at {scale}", panel.width());
    }

    // Twelve values of 40 short lines each, one of which fills most of a panel: the lines past its
    // most height are dropped, and a last line says so.
    let tall = |fields: usize| Feature {
        shape: Shape::Points(vec![LonLat { lon: 0.0, lat: 0.0 }]),
        fields: (0..fields).map(|at| (Arc::from(format!("field {at}").as_str()), "a\n".repeat(40))).collect(),
    };
    for scale in [1.0, 2.0] {
        let twelve = feature_panel(&tall(12), "Tall", &theme, &mut fonts, scale);
        let one = feature_panel(&tall(1), "Tall", &theme, &mut fonts, scale);
        assert!(twelve.height() <= (1024.0 * scale) as u32, "{} pixels high at {scale}", twelve.height());
        assert!(twelve.height() > one.height() && twelve.height() < one.height() + (40.0 * scale) as u32, "one line more than the first field alone: {} and {}", twelve.height(), one.height());
        assert!(twelve.width() <= widest(scale));
    }
}

/// A map of `count` points spread over most of the world, as a CSV of only `lat` and `lon` gives:
/// its data, styles and a view fitting it.
fn scattered_points(count: usize, theme: &Theme) -> (Projected, Vec<MapStyle>, MapView) {
    let features = (0..count)
        .map(|at| {
            let lon = -170.0 + 340.0 * ((at * 7919) % count) as f64 / count as f64;
            let lat = -60.0 + 120.0 * ((at * 104_729) % count) as f64 / count as f64;
            Feature { shape: Shape::Points(vec![LonLat { lon, lat }]), fields: Vec::new() }
        })
        .collect();
    let bounds = Bounds { west: -170.0, south: -60.0, east: 170.0, north: 60.0 };
    let data = MapData { layers: vec![MapLayer { name: "towns".to_string(), src: "assets/towns.csv".to_string(), features, bounds: Some(bounds) }], vertices: count, notices: Vec::new() };
    let on = map_on(&["assets/towns.csv"], StyleAttrs::default());
    let (styles, _) = layer_styles(&on, &data, &Held::default(), theme);
    let view = MapView::fitting(map_bounds(&data).expect("the points have places"), 960.0, 540.0);
    (Projected::new(&data, &styles), styles, view)
}

#[test]
fn a_million_points_stay_within_the_point_budget() {
    let theme = Theme::default();
    let mut fonts = Fonts::bundled_only();
    let (projected, styles, view) = scattered_points(1_000_000, &theme);
    let look = MapLook { view, hidden: &[], highlight: &[], scale: 2.0, ground: None, attribution: true };
    let (pixmap, (_, peak)) = draw_map_holding(&projected, &styles, &look, &theme, &mut fonts, (1920, 1080), (MAP_MASK_BUDGET, MAP_POINT_BUDGET));
    assert_eq!((pixmap.width(), pixmap.height()), (1920, 1080));
    assert!(peak > 0, "the points' places were held");
    assert!(peak <= MAP_POINT_BUDGET, "{peak} bytes of points held at once");
    eprintln!("a million points held {peak} bytes of places at most");

    // Past the budget, points are drawn just as within it.
    let (projected, styles, view) = scattered_points(20_000, &theme);
    let look = MapLook { view, hidden: &[], highlight: &[], scale: 0.5, ground: None, attribution: true };
    let (unbounded, _) = draw_map_holding(&projected, &styles, &look, &theme, &mut fonts, (480, 270), (MAP_MASK_BUDGET, usize::MAX));
    let (bounded, (_, peak)) = draw_map_holding(&projected, &styles, &look, &theme, &mut fonts, (480, 270), (MAP_MASK_BUDGET, 64 << 10));
    assert!(peak <= 64 << 10, "{peak}");
    assert!(unbounded.data() == bounded.data(), "the same pixels past the budget");
}
