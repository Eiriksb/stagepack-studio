//! The `<Map>` tag: its layer, its view, its notices and its click steps.

use std::collections::HashMap;

use slides_engine::*;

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

/// A deck of one slide holding `source`, its files `files`.
fn deck(source: &str, files: &[(&str, &[u8])]) -> Deck {
    let files = Held(files.iter().map(|(path, bytes)| (path.to_string(), bytes.to_vec())).collect());
    Deck::open(Box::new(files), Fonts::bundled_only(), format!("# One\n\n{source}"))
}

fn map_layer(deck: &mut Deck) -> LayerSpec {
    deck.specs(0).iter().find(|spec| spec.map.is_some()).expect("the map has a layer").clone()
}

fn map_on(deck: &mut Deck) -> MapOn {
    map_layer(deck).map.unwrap()
}

fn notices(deck: &mut Deck) -> Vec<String> {
    deck.notices_whole(0)
}

/// Two points, made-up places, as GeoJSON.
const TWO_PLACES: &[u8] = br#"{"type":"FeatureCollection","features":[
{"type":"Feature","properties":{"name":"Hilltop"},"geometry":{"type":"Point","coordinates":[10.0,59.0]}},
{"type":"Feature","properties":{"name":"Lakeside"},"geometry":{"type":"Point","coordinates":[11.0,60.0]}}]}"#;

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn a_placed_map_becomes_a_map_layer_with_its_files() {
    let mut deck = deck("<Map src=\"assets/places.geojson; assets/routes.gpx\" x=\"100\" y=\"50\" />\n", &[("assets/places.geojson", TWO_PLACES)]);
    let layer = map_layer(&mut deck);
    let on = layer.map.clone().unwrap();
    assert_eq!(on.srcs, ["assets/places.geojson", "assets/routes.gpx"]);
    assert_eq!((layer.rect.w, layer.rect.h), (960.0, 540.0), "a map is as large as a model unless it says");
    assert_eq!(on.rect, layer.rect);
    assert_eq!(on.basemap, Basemap::None);
    assert!(!on.online);
    assert_eq!(on.start, None);
    assert!(!layer.items.is_empty(), "the map shows a placeholder while it's drawn");
    // Commas set files apart too.
    let mut deck = self::deck("<Map src=\"assets/a.csv,assets/b.csv\" x=\"0\" y=\"0\" w=\"640\" h=\"360\" />\n", &[]);
    let layer = map_layer(&mut deck);
    assert_eq!(layer.map.unwrap().srcs, ["assets/a.csv", "assets/b.csv"]);
    assert_eq!((layer.rect.w, layer.rect.h), (640.0, 360.0));
    let maps = deck.maps_at(0, Moment::START);
    assert_eq!(maps.len(), 1);
    assert_eq!(maps[0].on.srcs, ["assets/a.csv", "assets/b.csv"]);
    // The registry knows it.
    let schema = (builtin_registry().get(MAP_TAG).expect("Map is a built-in").schema)();
    let names: Vec<&str> = schema.props.iter().map(|prop| prop.name.as_str()).collect();
    for name in ["src", "center", "zoom", "tilt", "turn", "views", "basemap", "online", "fill", "line", "width", "point-size", "label", "height"] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
}

#[test]
fn center_is_latitude_then_longitude() {
    let mut deck = deck("<Map src=\"assets/places.geojson\" center=\"59.9 10.75\" zoom=\"11\" turn=\"-30\" x=\"0\" y=\"300\" />\n", &[("assets/places.geojson", TWO_PLACES)]);
    let start = map_on(&mut deck).start.expect("a center and a zoom give the start");
    assert!(near(start.lat, 59.9) && near(start.lon, 10.75), "{start:?}");
    assert!(near(start.zoom, 11.0) && near(start.turn, -30.0) && near(start.tilt, 0.0), "{start:?}");
    assert!(notices(&mut deck).is_empty(), "{:?}", notices(&mut deck));
}

#[test]
fn views_read_three_to_five_numbers_and_keep_at_most_256() {
    let view: MapView = "59.9 10.75 11".parse().unwrap();
    assert_eq!(view, MapView { lat: 59.9, lon: 10.75, zoom: 11.0, turn: 0.0, tilt: 0.0 });
    let view: MapView = "59.9 10.75 11 45 30".parse().unwrap();
    assert_eq!(view, MapView { lat: 59.9, lon: 10.75, zoom: 11.0, turn: 45.0, tilt: 30.0 });
    for bad in ["59.9 10.75", "59.9 10.75 11 45 30 1", "a b c", "59.9 10.75 21", "91 0 3", "0 181 3", "0 0 3 190", "0 0 3 0 61", "0 NaN 3"] {
        assert!(bad.parse::<MapView>().is_err(), "{bad} read");
    }
    // What's written reads back the same.
    for view in ["59.9 10.75 11", "-33.5 151.25 4.5 -90", "0 0 0 10 20"] {
        assert_eq!(view.parse::<MapView>().unwrap().to_string(), view);
    }

    let mut deck = deck("<Map src=\"assets/places.geojson\" views=\"59.9 10.75 11; 60 11 12 45 ; 1 2\" x=\"0\" y=\"0\" />\n", &[("assets/places.geojson", TWO_PLACES)]);
    assert_eq!(map_on(&mut deck).views.len(), 2);
    assert!(notices(&mut deck).contains(&MAP_VIEWS_UNREAD.to_string()), "{:?}", notices(&mut deck));

    let many = vec!["1 2 3"; 300].join("; ");
    let mut deck = self::deck(&format!("<Map src=\"assets/places.geojson\" views=\"{many}\" x=\"0\" y=\"0\" />\n"), &[("assets/places.geojson", TWO_PLACES)]);
    assert_eq!(map_on(&mut deck).views.len(), 256);
    assert!(notices(&mut deck).contains(&MAP_VIEWS_UNREAD.to_string()));
}

#[test]
fn a_bad_center_is_a_notice_and_the_map_fits_its_data() {
    for attrs in ["center=\"north\" zoom=\"3\"", "center=\"59.9 10.75\" zoom=\"far\"", "center=\"59.9 10.75\" zoom=\"3\" turn=\"auto\"", "tilt=\"steep\""] {
        let mut deck = deck(&format!("<Map src=\"assets/places.geojson\" {attrs} x=\"0\" y=\"0\" />\n"), &[("assets/places.geojson", TWO_PLACES)]);
        assert_eq!(map_on(&mut deck).start, None, "{attrs}");
        assert!(notices(&mut deck).contains(&MAP_VIEW_UNREAD.to_string()), "{attrs}: {:?}", notices(&mut deck));
        let source = map_layer(&mut deck).source.unwrap();
        assert_eq!(deck.map_problem(0, &source), Some(MAP_VIEW_UNREAD.to_string()), "{attrs}");
    }
}

#[test]
fn tilt_above_zero_says_nothing_and_is_kept() {
    let mut deck = deck("<Map src=\"assets/places.geojson\" center=\"59.9 10.75\" zoom=\"11\" tilt=\"45\" x=\"0\" y=\"300\" />\n", &[("assets/places.geojson", TWO_PLACES)]);
    assert_eq!(map_on(&mut deck).start.unwrap().tilt, 45.0, "tilt is kept");
    assert_eq!(notices(&mut deck), Vec::<String>::new(), "a tilt is a 3D map, with nothing to say");

    for basemap in ["streets", "light", "dark"] {
        let mut deck = self::deck(&format!("<Map src=\"assets/places.geojson\" basemap=\"{basemap}\" online=\"true\" x=\"0\" y=\"300\" />\n"), &[("assets/places.geojson", TWO_PLACES)]);
        let on = map_on(&mut deck);
        assert_ne!(on.basemap, Basemap::None);
        assert!(on.online);
        assert!(notices(&mut deck).is_empty(), "{basemap}: {:?}", notices(&mut deck));
    }

    // A value neither choice has is a notice, and the default is used.
    let mut deck = self::deck("<Map src=\"assets/places.geojson\" basemap=\"satellite\" online=\"maybe\" x=\"0\" y=\"300\" />\n", &[("assets/places.geojson", TWO_PLACES)]);
    let on = map_on(&mut deck);
    assert_eq!(on.basemap, Basemap::None);
    assert!(!on.online);
    assert_eq!(notices(&mut deck).len(), 2, "{:?}", notices(&mut deck));
}

#[test]
fn basemap_none_and_no_tilt_say_nothing() {
    let mut deck = deck(
        "<Map src=\"assets/places.geojson\" basemap=\"none\" online=\"false\" tilt=\"0\" fill=\"#ff0000\" width=\"4\" label=\"name\" height=\"floors\" x=\"0\" y=\"300\" />\n",
        &[("assets/places.geojson", TWO_PLACES)],
    );
    assert!(notices(&mut deck).is_empty(), "{:?}", notices(&mut deck));
    let source = map_layer(&mut deck).source.unwrap();
    assert_eq!(deck.map_problem(0, &source), None);
    let on = map_on(&mut deck);
    assert_eq!(on.style.fill, Some(toolkit::Color::rgb(255, 0, 0)));
    assert_eq!(on.style.width, Some(4.0));
    assert_eq!(on.style.label.as_deref(), Some("name"));
    assert_eq!(on.style.height.as_deref(), Some("floors"));
}

#[test]
fn a_map_in_the_text_flow_says_it_must_be_placed() {
    let mut deck = deck("<Map src=\"assets/places.geojson\" />\n", &[("assets/places.geojson", TWO_PLACES)]);
    assert!(deck.specs(0).iter().all(|spec| spec.map.is_none()));
    assert!(notices(&mut deck).contains(&MAP_IN_TEXT.to_string()), "{:?}", notices(&mut deck));
}

#[test]
fn a_map_with_no_files_or_two_of_one_name_says_so() {
    let mut deck = deck("<Map x=\"0\" y=\"0\" />\n", &[]);
    assert!(notices(&mut deck).contains(&MAP_NO_DATA.to_string()));
    let source = map_layer(&mut deck).source.unwrap();
    assert_eq!(deck.map_problem(0, &source), Some(MAP_NO_DATA.to_string()));

    let mut deck = self::deck("<Map src=\"assets/places.geojson; assets/old/places.csv\" x=\"0\" y=\"0\" />\n", &[("assets/places.geojson", TWO_PLACES)]);
    assert!(notices(&mut deck).contains(&MAP_LAYER_NAMED_TWICE.to_string()), "{:?}", notices(&mut deck));
    // The file that can't be read is the first refusal, before what the tag says.
    let source = map_layer(&mut deck).source.unwrap();
    assert_eq!(deck.map_problem(0, &source), Some(map_outside("assets/old/places.csv")));
}

#[test]
fn each_view_adds_a_click_step() {
    let source = "<Map src=\"assets/places.geojson\" views=\"59.9 10.75 11; 60 11 12; 61 12 13\" click=\"2\" x=\"0\" y=\"0\" />\n";
    let mut deck = deck(source, &[("assets/places.geojson", TWO_PLACES)]);
    assert_eq!(deck.timeline(0).steps, 5);
    let maps = deck.maps_at(0, Moment::START);
    let on = &maps[0].on;
    assert_eq!(maps[0].click, Some(2));
    assert_eq!(map_aim(on, 0), MapAim::Start);
    assert_eq!(map_aim(on, 1), MapAim::View(on.views[0]));
    assert_eq!(map_aim(on, 3), MapAim::View(on.views[2]));
    assert_eq!(map_aim(on, 9), MapAim::View(on.views[2]), "past the last view it stays there");
}

#[test]
fn mercator_round_trips_and_clamps_at_85_05113() {
    let (x, y) = to_world(LonLat { lon: -180.0, lat: 0.0 });
    assert!(near(x, 0.0) && near(y, 256.0));
    let (x, y) = to_world(LonLat { lon: 0.0, lat: 0.0 });
    assert!(near(x, 256.0) && near(y, 256.0));
    for (lon, lat) in [(10.75, 59.9), (-122.4, 37.8), (151.2, -33.9), (179.9, 85.0), (-179.9, -85.0)] {
        let back = from_world(to_world(LonLat { lon, lat }));
        assert!((back.lon - lon).abs() < 1e-9 && (back.lat - lat).abs() < 1e-9, "{lon} {lat}: {back:?}");
    }
    assert_eq!(to_world(LonLat { lon: 0.0, lat: 89.0 }), to_world(LonLat { lon: 0.0, lat: 85.05113 }));
    assert_eq!(to_world(LonLat { lon: 0.0, lat: -90.0 }), to_world(LonLat { lon: 0.0, lat: -85.05113 }));
    assert!(near(from_world((256.0, -1000.0)).lat, 85.05113));
    assert!(near(from_world((256.0, 5000.0)).lat, -85.05113));
    // A view's middle is where its center is, and the box's corners go back to where they came from.
    let view = MapView { lat: 59.9, lon: 10.75, zoom: 11.0, turn: 30.0, tilt: 0.0 };
    let middle = view.to_box(to_world(LonLat { lon: 10.75, lat: 59.9 }), 960.0, 540.0);
    assert!(near(middle.0, 480.0) && near(middle.1, 270.0), "{middle:?}");
    let world = view.from_box((10.0, 20.0), 960.0, 540.0);
    let again = view.to_box(world, 960.0, 540.0);
    assert!(near(again.0, 10.0) && near(again.1, 20.0), "{again:?}");
    // Turned to face east, a place to the east is straight up.
    let east = MapView { turn: 90.0, ..view };
    let centre = to_world(LonLat { lon: 10.75, lat: 59.9 });
    let up = east.to_box((centre.0 + 1.0, centre.1), 960.0, 540.0);
    assert!(near(up.0, 480.0) && up.1 < 270.0, "{up:?}");
}

#[test]
fn fitting_a_single_point_stays_within_zoom_20() {
    let view = MapView::fitting(Bounds { west: 10.0, south: 59.0, east: 10.0, north: 59.0 }, 960.0, 540.0);
    assert_eq!(view.zoom, 20.0);
    assert!(near(view.lon, 10.0) && near(view.lat, 59.0), "{view:?}");
    assert_eq!((view.turn, view.tilt), (0.0, 0.0));
    // The whole world fits at zoom 0 at most.
    let world = MapView::fitting(Bounds { west: -180.0, south: -85.0, east: 180.0, north: 85.0 }, 960.0, 540.0);
    assert_eq!(world.zoom, 0.0);
    // A box of nothing still gives a view of numbers.
    let none = MapView::fitting(Bounds { west: 10.0, south: 59.0, east: 11.0, north: 60.0 }, 0.0, 0.0);
    assert!(none.zoom.is_finite() && none.lat.is_finite() && none.lon.is_finite(), "{none:?}");
}

#[test]
fn fitting_features_on_one_meridian_has_no_nan() {
    let view = MapView::fitting(Bounds { west: 10.0, south: 50.0, east: 10.0, north: 60.0 }, 960.0, 540.0);
    for number in [view.lat, view.lon, view.zoom, view.turn, view.tilt] {
        assert!(number.is_finite(), "{view:?}");
    }
    assert!(view.zoom > 0.0 && view.zoom < 20.0, "{view:?}");
    // With 5 % left above and below, the features take nine tenths of the height.
    let (_, top) = view.to_box(to_world(LonLat { lon: 10.0, lat: 60.0 }), 960.0, 540.0);
    let (_, bottom) = view.to_box(to_world(LonLat { lon: 10.0, lat: 50.0 }), 960.0, 540.0);
    assert!(((bottom - top) - 540.0 * 0.9).abs() < 0.01, "{top} {bottom}");
}

#[test]
fn between_takes_the_short_way_round_the_turn() {
    let a = MapView { lat: 10.0, lon: 170.0, zoom: 2.0, turn: 170.0, tilt: 0.0 };
    let b = MapView { lat: 20.0, lon: -170.0, zoom: 6.0, turn: -170.0, tilt: 0.0 };
    assert_eq!(MapView::between(a, b, 0.0), a);
    assert_eq!(MapView::between(a, b, 1.0), b);
    let half = MapView::between(a, b, 0.5);
    assert!(near(half.turn.abs(), 180.0), "the turn goes through 180, not 0: {half:?}");
    assert!(near(half.lon.abs(), 180.0), "and so does the place: {half:?}");
    assert!(near(half.zoom, 4.0), "{half:?}");
    // Smoothstep: a quarter of the time is less than a quarter of the way.
    let quarter = MapView::between(a, b, 0.25);
    assert!(quarter.zoom > 2.0 && quarter.zoom < 3.0, "{quarter:?}");
    for t in [0.1, 0.3, 0.7, 0.9] {
        let turn = MapView::between(a, b, t).turn;
        assert!(turn.abs() >= 170.0 - 1e-9, "{t}: {turn}");
    }
}

#[test]
fn data_across_the_antimeridian_fits_the_narrow_way() {
    let points = br#"{"type":"FeatureCollection","features":[
{"type":"Feature","properties":{"name":"East Reef"},"geometry":{"type":"Point","coordinates":[179.0,-17.0]}},
{"type":"Feature","properties":{"name":"West Reef"},"geometry":{"type":"Point","coordinates":[-179.0,-16.0]}}]}"#;
    let files = Held([("assets/reefs.geojson".to_string(), points.to_vec())].into_iter().collect());
    let data = read_map_data(&files, &["assets/reefs.geojson".to_string()]);
    let bounds = map_bounds(&data).expect("the data has places");
    assert!(near(bounds.east - bounds.west, 2.0), "{bounds:?}");
    assert!(near(bounds.west, 179.0) && near(bounds.east, 181.0), "{bounds:?}");
    assert!(near(unwrapped_lon(-179.0, &bounds), 181.0) && near(unwrapped_lon(179.0, &bounds), 179.0));
    let view = MapView::fitting(bounds, 960.0, 540.0);
    assert!(near(view.lon.abs(), 180.0), "{view:?}");
    assert!(view.zoom > 6.0, "a box 2 degrees wide is near: {view:?}");

    // Data that doesn't cross keeps its plain bounds.
    let plain = br#"{"type":"Feature","properties":{},"geometry":{"type":"LineString","coordinates":[[-10.0,0.0],[30.0,5.0]]}}"#;
    let files = Held([("assets/line.geojson".to_string(), plain.to_vec())].into_iter().collect());
    let bounds = map_bounds(&read_map_data(&files, &["assets/line.geojson".to_string()])).unwrap();
    assert_eq!(bounds, Bounds { west: -10.0, south: 0.0, east: 30.0, north: 5.0 });
    assert_eq!(unwrapped_lon(-10.0, &bounds), -10.0);
}

/// Where `place` lands in a box `w` by `h` showing `view`, moved to the copy of the world nearest it.
fn in_box(view: &MapView, place: LonLat, w: f64, h: f64) -> (f64, f64) {
    let (x, y) = to_world(place);
    view.to_box((x + view.nearest_copy(x), y), w, h)
}

fn inside((x, y): (f64, f64), w: f64, h: f64) -> bool {
    (0.0..=w).contains(&x) && (0.0..=h).contains(&y)
}

#[test]
fn an_off_180_midpoint_puts_the_data_inside_the_box() {
    let points = br#"{"type":"FeatureCollection","features":[
{"type":"Feature","properties":{"name":"East Reef"},"geometry":{"type":"Point","coordinates":[179.0,-17.0]}},
{"type":"Feature","properties":{"name":"West Reef"},"geometry":{"type":"Point","coordinates":[-178.0,-16.0]}}]}"#;
    let files = Held([("assets/reefs.geojson".to_string(), points.to_vec())].into_iter().collect());
    let data = read_map_data(&files, &["assets/reefs.geojson".to_string()]);
    let bounds = map_bounds(&data).unwrap();
    let view = MapView::fitting(bounds, 960.0, 540.0);
    assert!((-180.0..=180.0).contains(&view.lon), "{view:?}");
    for place in [LonLat { lon: 179.0, lat: -17.0 }, LonLat { lon: -178.0, lat: -16.0 }, LonLat { lon: unwrapped_lon(-178.0, &bounds), lat: -16.0 }] {
        let at = in_box(&view, place, 960.0, 540.0);
        assert!(inside(at, 960.0, 540.0), "{place:?} lands at {at:?} in {view:?}");
    }
}

#[test]
fn a_line_across_180_stays_continuous() {
    let mut line = [LonLat { lon: 179.0, lat: 0.0 }, LonLat { lon: -179.0, lat: 1.0 }];
    unwrap_ring(&mut line);
    assert!(near(line[0].lon, 179.0) && near(line[1].lon, 181.0), "{line:?}");
    let mut back = [LonLat { lon: -179.0, lat: 0.0 }, LonLat { lon: 179.0, lat: 0.0 }, LonLat { lon: -179.5, lat: 0.0 }];
    unwrap_ring(&mut back);
    assert!(near(back[1].lon, -181.0) && near(back[2].lon, -179.5), "{back:?}");
}

#[test]
fn a_pan_across_180_keeps_the_data_in_view() {
    let start = MapView { lat: 0.0, lon: 179.9, zoom: 5.0, turn: 0.0, tilt: 0.0 };
    // A drag that brings the point 300 units east of the middle to the middle.
    let world = start.from_box((480.0 + 300.0, 270.0), 960.0, 540.0);
    let place = from_world(world);
    assert!((-180.0..=180.0).contains(&place.lon) && place.lon < -170.0, "{place:?}");
    let panned = MapView { lat: place.lat, lon: place.lon, ..start };
    let at = in_box(&panned, LonLat { lon: -179.9, lat: 0.0 }, 960.0, 540.0);
    assert!(inside(at, 960.0, 540.0), "{at:?} in {panned:?}");
    let at = in_box(&panned, LonLat { lon: 179.9, lat: 0.0 }, 960.0, 540.0);
    assert!(inside(at, 960.0, 540.0) && near(at.0, 180.0), "the old middle is 300 west: {at:?}");
}

#[test]
fn a_tilted_map_with_too_many_raised_corners_says_so() {
    // 700 made-up round blocks of 1,000 points, each about 5,000 corners raised: more than a
    // scene holds.
    let mut features = Vec::new();
    for at in 0..700 {
        let (lon, lat) = (10.75 + (at % 30) as f64 * 0.01, 59.91 + (at / 30) as f64 * 0.01);
        let ring: Vec<String> = (0..=1000)
            .map(|k| {
                let turn = (k % 1000) as f64 / 1000.0 * std::f64::consts::TAU;
                format!("[{:.6},{:.6}]", lon + 0.003 * turn.cos(), lat + 0.003 * turn.sin())
            })
            .collect();
        features.push(format!(r#"{{"type":"Feature","properties":{{"height":20}},"geometry":{{"type":"Polygon","coordinates":[[{}]]}}}}"#, ring.join(",")));
    }
    let blocks = format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(","));
    let files: &[(&str, &[u8])] = &[("assets/blocks.geojson", blocks.as_bytes())];
    let tag = |attrs: &str| format!("<Map src=\"assets/blocks.geojson\" center=\"59.93 10.9\" zoom=\"16\" height=\"height\" {attrs} x=\"0\" y=\"0\" w=\"960\" h=\"540\" />\n");
    let mut tilted = deck(&tag("tilt=\"45\""), files);
    let source = map_layer(&mut tilted).source.unwrap();
    assert_eq!(tilted.map_problem(0, &source), Some(MAP_TOO_MANY_RAISED.to_string()));
    // A view that's tilted counts as the starting view does; a flat map raises nothing.
    let mut later = deck(&tag("views=\"59.93 10.9 16 0 30\""), files);
    let source = map_layer(&mut later).source.unwrap();
    assert_eq!(later.map_problem(0, &source), Some(MAP_TOO_MANY_RAISED.to_string()));
    let mut flat = deck(&tag(""), files);
    let source = map_layer(&mut flat).source.unwrap();
    assert_eq!(flat.map_problem(0, &source), None);
}
