//! Reading a talk's own map data: GeoJSON, GPX and CSV, held to the map's limits.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use proptest::prelude::*;
use slides_engine::*;

/// A talk's files, held in memory.
#[derive(Default)]
struct Held(HashMap<String, Vec<u8>>);

impl Held {
    fn with(files: &[(&str, &[u8])]) -> Held {
        Held(files.iter().map(|(path, bytes)| (path.to_string(), bytes.to_vec())).collect())
    }
}

impl TalkFiles for Held {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }

    fn len(&self, path: &str) -> Option<u64> {
        self.0.get(path).map(|bytes| bytes.len() as u64)
    }
}

fn srcs(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn at(lon: f64, lat: f64) -> LonLat {
    LonLat { lon, lat }
}

fn field<'a>(feature: &'a Feature, name: &str) -> Option<&'a str> {
    feature.fields.iter().find(|(key, _)| &**key == name).map(|(_, value)| value.as_str())
}

/// Fields as a feature holds them.
fn fields(pairs: &[(&str, &str)]) -> Vec<(Arc<str>, String)> {
    pairs.iter().map(|(key, value)| (Arc::from(*key), value.to_string())).collect()
}

const COLLECTION: &str = r#"{
  "type": "FeatureCollection",
  "features": [
    {"type": "Feature", "geometry": {"type": "Point", "coordinates": [10.5, 59.9]},
     "properties": {"name": "Larkspur Hut", "beds": 12, "height": 1.5, "open": true, "tags": ["a", "b"], "owner": {"kind": "club"}}},
    {"type": "Feature", "geometry": {"type": "LineString", "coordinates": [[10, 60], [11, 61], [12, 60.5]]},
     "properties": {"name": "Fernway"}},
    {"type": "Feature", "geometry": {"type": "Polygon", "coordinates": [
        [[0, 0], [4, 0], [4, 4], [0, 4], [0, 0]],
        [[1, 1], [2, 1], [2, 2], [1, 1]]
     ]}, "properties": {"name": "Moss Lake"}},
    {"type": "Feature", "geometry": {"type": "MultiPoint", "coordinates": [[1, 2], [3, 4]]}, "properties": null}
  ]
}"#;

#[test]
fn a_feature_collection_gives_one_layer_named_after_the_file() {
    let files = Held::with(&[("assets/huts.geojson", COLLECTION.as_bytes())]);
    let data = read_map_data(&files, &srcs(&["assets/huts.geojson"]));
    assert_eq!(data.notices, Vec::<String>::new());
    assert_eq!(data.layers.len(), 1);
    let layer = &data.layers[0];
    assert_eq!(layer.name, "huts");
    assert_eq!(layer.src, "assets/huts.geojson");
    assert_eq!(layer.features.len(), 4);
    assert_eq!(data.vertices, 1 + 3 + 9 + 2);

    let hut = &layer.features[0];
    assert_eq!(hut.shape, Shape::Points(vec![at(10.5, 59.9)]));
    assert_eq!(field(hut, "name"), Some("Larkspur Hut"));
    assert_eq!(field(hut, "beds"), Some("12"));
    assert_eq!(field(hut, "height"), Some("1.5"));
    assert_eq!(field(hut, "open"), Some("true"));
    assert_eq!(field(hut, "tags"), Some(r#"["a","b"]"#));
    assert_eq!(field(hut, "owner"), Some(r#"{"kind":"club"}"#));

    assert_eq!(layer.features[1].shape, Shape::Lines(vec![vec![at(10.0, 60.0), at(11.0, 61.0), at(12.0, 60.5)]]));
    let Shape::Polygons(polygons) = &layer.features[2].shape else { panic!("a polygon") };
    assert_eq!(polygons.len(), 1);
    assert_eq!(polygons[0].len(), 2, "the outer ring and its hole");
    assert_eq!(polygons[0][0][1], at(4.0, 0.0));
    assert_eq!(polygons[0][1][0], at(1.0, 1.0));
    assert_eq!(layer.features[3].shape, Shape::Points(vec![at(1.0, 2.0), at(3.0, 4.0)]));
    assert!(layer.features[3].fields.is_empty());

    assert_eq!(layer.bounds, Some(Bounds { west: 0.0, south: 0.0, east: 12.0, north: 61.0 }));
}

#[test]
fn a_bare_geometry_and_a_geometry_collection_are_features_too() {
    let bare = br#"{"type": "MultiLineString", "coordinates": [[[0, 0], [1, 1]], [[2, 2], [3, 3]]]}"#;
    let collection = br#"{"type": "Feature", "properties": {"name": "Mixed"}, "geometry": {"type": "GeometryCollection", "geometries": [
        {"type": "Point", "coordinates": [5, 5]},
        {"type": "MultiPolygon", "coordinates": [[[[0, 0], [1, 0], [1, 1], [0, 0]]]]}
    ]}}"#;
    let files = Held::with(&[("assets/bare.geojson", bare), ("assets/mixed.geojson", collection)]);
    let data = read_map_data(&files, &srcs(&["assets/bare.geojson", "assets/mixed.geojson"]));
    assert_eq!(data.notices, Vec::<String>::new());
    assert_eq!(data.layers[0].features.len(), 1);
    assert!(matches!(&data.layers[0].features[0].shape, Shape::Lines(lines) if lines.len() == 2));
    let mixed = &data.layers[1].features;
    assert_eq!(mixed.len(), 2, "one feature for each kind of shape it holds");
    assert!(mixed.iter().all(|feature| field(feature, "name") == Some("Mixed")));
    assert!(mixed.iter().any(|feature| matches!(feature.shape, Shape::Points(_))));
    assert!(mixed.iter().any(|feature| matches!(feature.shape, Shape::Polygons(_))));
}

const GPX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="test" xmlns="http://www.topografix.com/GPX/1/1">
  <wpt lat="59.5" lon="10.25"><name>Rowan Spring</name><desc>Water &amp; shade</desc><type>spring</type></wpt>
  <trk>
    <name>Bramble Loop</name>
    <trkseg><trkpt lat="60" lon="10"><name>not the track's</name></trkpt><trkpt lat="60.5" lon="10.5"/></trkseg>
    <trkseg><trkpt lat="61" lon="11"/><trkpt lat="61.5" lon="11.5"/><trkpt lat="62" lon="12"/></trkseg>
  </trk>
  <rte><name>Heather Way</name><rtept lat="58" lon="9"/><rtept lat="58.5" lon="9.5"/></rte>
</gpx>"#;

#[test]
fn gpx_tracks_routes_and_waypoints_become_features() {
    let files = Held::with(&[("assets/walks.gpx", GPX.as_bytes())]);
    let data = read_map_data(&files, &srcs(&["assets/walks.gpx"]));
    assert_eq!(data.notices, Vec::<String>::new());
    let layer = &data.layers[0];
    assert_eq!(layer.name, "walks");
    assert_eq!(layer.features.len(), 3);
    assert_eq!(data.vertices, 1 + 5 + 2);

    let spring = &layer.features[0];
    assert_eq!(spring.shape, Shape::Points(vec![at(10.25, 59.5)]));
    assert_eq!(spring.fields, fields(&[("name", "Rowan Spring"), ("desc", "Water & shade"), ("type", "spring")]));

    let track = &layer.features[1];
    assert_eq!(field(track, "name"), Some("Bramble Loop"));
    assert_eq!(track.fields.len(), 1);
    assert_eq!(
        track.shape,
        Shape::Lines(vec![vec![at(10.0, 60.0), at(10.5, 60.5)], vec![at(11.0, 61.0), at(11.5, 61.5), at(12.0, 62.0)]])
    );

    let route = &layer.features[2];
    assert_eq!(field(route, "name"), Some("Heather Way"));
    assert_eq!(route.shape, Shape::Lines(vec![vec![at(9.0, 58.0), at(9.5, 58.5)]]));
    assert_eq!(layer.bounds, Some(Bounds { west: 9.0, south: 58.0, east: 12.0, north: 62.0 }));
}

#[test]
fn csv_points_come_from_lat_and_lon_columns_in_any_case() {
    let plain = b"name,LAT,Lon,kind\nOak Hollow,59.1,10.2,camp\n\"Birch, East\",59.2,10.3,\"cabin\"\n";
    let longer = b"LONGITUDE,latitude,note\n10,60,a\n";
    let lng = b"lat,lng\n1,2\n";
    let files = Held::with(&[("assets/camps.csv", plain), ("assets/long.csv", longer), ("assets/lng.csv", lng)]);
    let data = read_map_data(&files, &srcs(&["assets/camps.csv", "assets/long.csv", "assets/lng.csv"]));
    assert_eq!(data.notices, Vec::<String>::new());
    let camps = &data.layers[0];
    assert_eq!(camps.name, "camps");
    assert_eq!(camps.features.len(), 2);
    assert_eq!(camps.features[0].shape, Shape::Points(vec![at(10.2, 59.1)]));
    assert_eq!(camps.features[0].fields, fields(&[("name", "Oak Hollow"), ("kind", "camp")]));
    assert_eq!(field(&camps.features[1], "name"), Some("Birch, East"));
    assert_eq!(data.layers[1].features[0].shape, Shape::Points(vec![at(10.0, 60.0)]));
    assert_eq!(data.layers[1].features[0].fields, fields(&[("note", "a")]));
    assert_eq!(data.layers[2].features[0].shape, Shape::Points(vec![at(2.0, 1.0)]));
    assert_eq!(data.vertices, 4);
}

#[test]
fn a_csv_without_lat_and_lon_is_left_out_in_one_sentence() {
    let files = Held::with(&[("assets/sales.csv", b"month,total\njan,3\n"), ("assets/ok.csv", b"lat,lon\n1,1\n")]);
    let data = read_map_data(&files, &srcs(&["assets/sales.csv", "assets/ok.csv"]));
    assert_eq!(data.notices, [map_no_lat_lon("assets/sales.csv")]);
    assert_eq!(map_no_lat_lon("assets/sales.csv"), "assets/sales.csv has no lat and lon columns, so this map leaves it out.");
    assert_eq!(data.layers.len(), 1);
    assert_eq!(data.layers[0].name, "ok");
}

#[test]
fn a_file_outside_assets_or_a_link_is_outside_the_talk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("talk");
    std::fs::create_dir_all(root.join("assets")).unwrap();
    std::fs::write(root.join("slides.md"), "# One\n").unwrap();
    std::fs::write(root.join("notes.csv"), "lat,lon\n1,1\n").unwrap();
    std::fs::write(root.join("assets/here.csv"), "lat,lon\n1,1\n").unwrap();
    std::fs::write(dir.path().join("secret.geojson"), r#"{"type": "Point", "coordinates": [1, 1]}"#).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join("secret.geojson"), root.join("assets/secret.geojson")).unwrap();
    let files = FolderFiles::new(root);
    let names = [
        "notes.csv",
        "../secret.geojson",
        "/etc/passwd.csv",
        "https://example.com/huts.geojson",
        "assets/missing.gpx",
        "assets/secret.geojson",
        "assets/here.csv",
    ];
    let data = read_map_data(&files, &srcs(&names));
    let expected: Vec<String> = names[..6].iter().map(|name| map_outside(name)).collect();
    assert_eq!(data.notices, expected);
    assert_eq!(map_outside("notes.csv"), "notes.csv is outside the talk, so this map can't show it.");
    assert_eq!(data.layers.len(), 1);
    assert_eq!(data.layers[0].src, "assets/here.csv");
}

/// Files that say they're 65 MB and must never be read.
struct Huge;

impl TalkFiles for Huge {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        panic!("{path} was read");
    }

    fn open(&self, path: &str) -> Option<Box<dyn ReadSeek>> {
        panic!("{path} was opened");
    }

    fn len(&self, _path: &str) -> Option<u64> {
        Some(65 * 1024 * 1024)
    }
}

#[test]
fn a_file_over_64_mb_is_left_out_before_it_is_read() {
    assert_eq!(MAP_MOST_BYTES, 64 * 1024 * 1024);
    let data = read_map_data(&Huge, &srcs(&["assets/big.geojson"]));
    assert_eq!(data.notices, [map_too_large("assets/big.geojson")]);
    assert_eq!(map_too_large("assets/big.geojson"), "assets/big.geojson is larger than 64 MB, so this map leaves it out.");
    assert!(data.layers.is_empty());
}

/// A CSV of `rows` points.
fn points_csv(rows: usize) -> Vec<u8> {
    let mut text = String::from("lat,lon\n");
    for _ in 0..rows {
        text.push_str("1,2\n");
    }
    text.into_bytes()
}

#[test]
fn the_vertex_budget_keeps_the_files_that_fit_in_src_order() {
    assert_eq!(MAP_MOST_VERTICES, 1_000_000);
    let first = points_csv(600_000);
    let second = points_csv(400_000);
    let third = points_csv(1);
    let fourth = points_csv(1);
    let files = Held::with(&[("assets/a.csv", &first), ("assets/b.csv", &second), ("assets/c.csv", &third), ("assets/d.csv", &fourth)]);
    // Exactly the budget fits.
    let data = read_map_data(&files, &srcs(&["assets/a.csv", "assets/b.csv"]));
    assert_eq!(data.notices, Vec::<String>::new());
    assert_eq!(data.vertices, 1_000_000);
    // One more is over it: that file is left out whole, and so is every one after it.
    let data = read_map_data(&files, &srcs(&["assets/c.csv", "assets/a.csv", "assets/b.csv", "assets/d.csv"]));
    assert_eq!(data.notices, [MAP_TOO_MANY_VERTICES]);
    assert_eq!(MAP_TOO_MANY_VERTICES, "This map has more than 1 million points in its shapes, so it shows only the files that fit.");
    let kept: Vec<&str> = data.layers.iter().map(|layer| layer.name.as_str()).collect();
    assert_eq!(kept, ["c", "a"]);
    assert_eq!(data.vertices, 600_001);
}

/// Files that note what's opened.
struct Noted {
    held: Held,
    opened: RefCell<Vec<String>>,
}

impl TalkFiles for Noted {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.opened.borrow_mut().push(path.to_string());
        self.held.read(path)
    }

    fn len(&self, path: &str) -> Option<u64> {
        self.held.len(path)
    }
}

#[test]
fn the_seventeenth_file_is_left_out() {
    assert_eq!(MAP_MOST_FILES, 16);
    let names: Vec<String> = (1..=17).map(|n| format!("assets/p{n}.csv")).collect();
    let held = Held(names.iter().map(|name| (name.clone(), b"lat,lon\n1,1\n".to_vec())).collect());
    let files = Noted { held, opened: RefCell::new(Vec::new()) };
    let data = read_map_data(&files, &names);
    assert_eq!(data.layers.len(), 16);
    assert_eq!(data.layers[15].name, "p16");
    assert_eq!(data.notices, [MAP_TOO_MANY_FILES]);
    assert_eq!(MAP_TOO_MANY_FILES, "A map can show at most 16 files, so the rest are left out.");
    assert!(!files.opened.borrow().contains(&"assets/p17.csv".to_string()));
}

#[test]
fn a_map_without_files_has_no_data() {
    let data = read_map_data(&Held::default(), &[]);
    assert_eq!(data.notices, [MAP_NO_DATA]);
    assert_eq!(MAP_NO_DATA, "This map has no data. Give it a file with src.");
    assert!(data.layers.is_empty());
}

#[test]
fn coordinates_out_of_range_make_the_file_not_what_it_says() {
    let files = Held::with(&[
        ("assets/far.geojson", br#"{"type": "Point", "coordinates": [200, 10]}"#),
        ("assets/pole.gpx", br#"<gpx><wpt lat="95" lon="10"/></gpx>"#),
        ("assets/north.csv", b"lat,lon\n1,1\n91,1\n"),
        ("assets/fine.csv", b"lat,lon\n90,-180\n-90,180\n"),
    ]);
    let names = ["assets/far.geojson", "assets/pole.gpx", "assets/north.csv", "assets/fine.csv"];
    let data = read_map_data(&files, &srcs(&names));
    let expected: Vec<String> = names[..3].iter().map(|name| map_not_that_kind(name)).collect();
    assert_eq!(data.notices, expected);
    assert_eq!(map_not_that_kind("assets/far.geojson"), "assets/far.geojson isn't the kind of file its name says, so this map leaves it out.");
    assert_eq!(data.layers.len(), 1);
    assert_eq!(data.layers[0].bounds, Some(Bounds { west: -180.0, south: -90.0, east: 180.0, north: 90.0 }));
}

#[test]
fn a_file_that_is_not_what_its_name_says_is_left_out() {
    let files = Held::with(&[
        ("assets/text.geojson", b"just some words"),
        ("assets/list.geojson", b"[1, 2, 3]"),
        ("assets/odd.geojson", br#"{"type": "Circle", "coordinates": [1, 1]}"#),
        ("assets/page.gpx", b"<html><body>hello</body></html>"),
        ("assets/binary.csv", &[0xFF, 0xFE, 0x00]),
        ("assets/huts.json", br#"{"type": "Point", "coordinates": [1, 1]}"#),
    ]);
    let names = ["assets/text.geojson", "assets/list.geojson", "assets/odd.geojson", "assets/page.gpx", "assets/binary.csv", "assets/huts.json"];
    let data = read_map_data(&files, &srcs(&names));
    let expected: Vec<String> = names.iter().map(|name| map_not_that_kind(name)).collect();
    assert_eq!(data.notices, expected);
    assert!(data.layers.is_empty());
}

#[test]
fn deep_nesting_and_xml_entities_are_refused_not_followed() {
    let mut deep = String::from(r#"{"type": "Feature", "geometry": null, "properties": {"a": "#);
    deep.push_str(&"[".repeat(10_000));
    deep.push_str(&"]".repeat(10_000));
    deep.push_str("}}");
    // Brackets in a string don't count.
    let quoted = format!(r#"{{"type": "Feature", "geometry": {{"type": "Point", "coordinates": [1, 1]}}, "properties": {{"a": "{}\"{}"}}}}"#, "[".repeat(1000), "{".repeat(1000));
    let entity = br#"<?xml version="1.0"?>
<!DOCTYPE gpx SYSTEM "file:///etc/passwd">
<gpx><wpt lat="1" lon="1"><name>&xxe;</name></wpt></gpx>"#;
    let internal = br#"<?xml version="1.0"?>
<!DOCTYPE gpx [<!ENTITY boom "boom">]>
<gpx><wpt lat="1" lon="1"><name>&boom;</name></wpt></gpx>"#;
    let undeclared = br#"<gpx><wpt lat="1" lon="1"><name>&boom;</name></wpt></gpx>"#;
    let files = Held::with(&[
        ("assets/deep.geojson", deep.as_bytes()),
        ("assets/entity.gpx", entity),
        ("assets/internal.gpx", internal),
        ("assets/undeclared.gpx", undeclared),
        ("assets/quoted.geojson", quoted.as_bytes()),
    ]);
    let names = ["assets/deep.geojson", "assets/entity.gpx", "assets/internal.gpx", "assets/undeclared.gpx", "assets/quoted.geojson"];
    let data = read_map_data(&files, &srcs(&names));
    let expected: Vec<String> = names[..4].iter().map(|name| map_not_that_kind(name)).collect();
    assert_eq!(data.notices, expected);
    assert_eq!(data.layers.len(), 1);
    assert_eq!(data.layers[0].name, "quoted");
}

#[test]
fn a_ring_of_one_point_and_a_null_geometry_are_skipped() {
    let text = br#"{"type": "FeatureCollection", "features": [
        {"type": "Feature", "geometry": null, "properties": {"name": "Nowhere"}},
        {"type": "Feature", "geometry": {"type": "Polygon", "coordinates": [[[1, 1]]]}, "properties": {"name": "Dot"}},
        {"type": "Feature", "geometry": {"type": "Polygon", "coordinates": [[[0, 0], [1, 0], [1, 1], [0, 0]], [[0.5, 0.5]]]}, "properties": {"name": "Holed"}},
        {"type": "Feature", "geometry": {"type": "LineString", "coordinates": [[1, 1]]}, "properties": {"name": "Stub"}},
        {"type": "Feature", "geometry": {"type": "MultiPoint", "coordinates": []}, "properties": {"name": "Empty"}}
    ]}"#;
    let files = Held::with(&[("assets/odd.geojson", text)]);
    let data = read_map_data(&files, &srcs(&["assets/odd.geojson"]));
    assert_eq!(data.notices, Vec::<String>::new());
    let features = &data.layers[0].features;
    assert_eq!(features.len(), 1);
    assert_eq!(field(&features[0], "name"), Some("Holed"));
    let Shape::Polygons(polygons) = &features[0].shape else { panic!("a polygon") };
    assert_eq!(polygons[0].len(), 1, "the ring of one point is left out");
    // Every position read is counted, kept or not, and each skipped ring and empty list counts
    // one more: the holed polygon's 4, 1 and its skipped ring; the dot's 1 and its skipped ring;
    // the stub's 1; and the empty multipoint's list.
    assert_eq!(data.vertices, 10);

    let none = Held::with(&[("assets/none.geojson", br#"{"type": "Feature", "geometry": null, "properties": {}}"#)]);
    let data = read_map_data(&none, &srcs(&["assets/none.geojson"]));
    assert_eq!(data.layers.len(), 1);
    assert!(data.layers[0].features.is_empty());
    assert_eq!(data.layers[0].bounds, None);
}

#[test]
fn nan_and_huge_numbers_in_csv_are_skipped_rows() {
    let text = b"lat,lon,name\nNaN,1,a\n1e400,1,b\n1,inf,c\n,1,d\nnorth,1,e\n2,3,f\n1\n";
    let files = Held::with(&[("assets/odd.csv", text)]);
    let data = read_map_data(&files, &srcs(&["assets/odd.csv"]));
    assert_eq!(data.notices, Vec::<String>::new());
    let features = &data.layers[0].features;
    assert_eq!(features.len(), 1);
    assert_eq!(field(&features[0], "name"), Some("f"));
    assert_eq!(features[0].shape, Shape::Points(vec![at(3.0, 2.0)]));
}

#[test]
fn fields_keep_file_order() {
    let text = br#"{"type": "Feature", "geometry": {"type": "Point", "coordinates": [1, 1]},
        "properties": {"zebra": "z", "apple": "a", "mango": null, "kiwi": 3, "banana": {"b": 1, "a": [2, 1]}}}"#;
    let gpx = br#"<gpx><wpt lat="1" lon="1"><type>t</type><name>n</name><desc>d</desc></wpt></gpx>"#;
    let csv = b"zone,lon,beta,lat,alpha
z,1,b,2,a
";
    let files = Held::with(&[("assets/f.geojson", text), ("assets/w.gpx", gpx), ("assets/c.csv", csv)]);
    let data = read_map_data(&files, &srcs(&["assets/f.geojson", "assets/w.gpx", "assets/c.csv"]));
    assert_eq!(data.notices, Vec::<String>::new());
    assert_eq!(data.layers[0].features[0].fields, fields(&[("zebra", "z"), ("apple", "a"), ("kiwi", "3"), ("banana", r#"{"b":1,"a":[2,1]}"#)]));
    assert_eq!(data.layers[1].features[0].fields, fields(&[("type", "t"), ("name", "n"), ("desc", "d")]));
    assert_eq!(data.layers[2].features[0].fields, fields(&[("zone", "z"), ("beta", "b"), ("alpha", "a")]));
}

#[test]
fn numbers_keep_their_written_text() {
    let text = br#"{"type": "Feature", "geometry": {"type": "Point", "coordinates": [1, 1]},
        "properties": {"price": 1.50, "big": 1e3, "neg": -0.0, "long": 12345678901234567890123, "nested": {"x": 2.50, "s": "a b"}, "word": "say \"hi\"\n"}}"#;
    let files = Held::with(&[("assets/n.geojson", text)]);
    let data = read_map_data(&files, &srcs(&["assets/n.geojson"]));
    assert_eq!(data.notices, Vec::<String>::new());
    let feature = &data.layers[0].features[0];
    assert_eq!(field(feature, "price"), Some("1.50"));
    assert_eq!(field(feature, "big"), Some("1e3"));
    assert_eq!(field(feature, "neg"), Some("-0.0"));
    assert_eq!(field(feature, "long"), Some("12345678901234567890123"));
    assert_eq!(field(feature, "nested"), Some(r#"{"x":2.50,"s":"a b"}"#), "compact, with its strings as they are");
    assert_eq!(field(feature, "word"), Some("say \"hi\"\n"), "a string's escapes are read");
}

#[test]
fn long_csv_titles_are_shared_not_copied_per_row() {
    let title = "t".repeat(10_000);
    let text = format!("lat,lon,{title}\n1,1,a\n2,2,b\n");
    let files = Held::with(&[("assets/long.csv", text.as_bytes())]);
    let data = read_map_data(&files, &srcs(&["assets/long.csv"]));
    let features = &data.layers[0].features;
    assert_eq!(features.len(), 2);
    assert_eq!(&*features[0].fields[0].0, title);
    assert!(Arc::ptr_eq(&features[0].fields[0].0, &features[1].fields[0].0), "one title, shared by both rows");

    let gpx = br#"<gpx><wpt lat="1" lon="1"><name>a</name></wpt><wpt lat="2" lon="2"><name>b</name></wpt></gpx>"#;
    let files = Held::with(&[("assets/w.gpx", gpx)]);
    let data = read_map_data(&files, &srcs(&["assets/w.gpx"]));
    let features = &data.layers[0].features;
    assert!(Arc::ptr_eq(&features[0].fields[0].0, &features[1].fields[0].0));
}

/// A GeoJSON multipoint of `points` positions, followed by `tail`.
fn multipoint(points: usize, tail: &str) -> Vec<u8> {
    let mut text = String::from(r#"{"type": "MultiPoint", "coordinates": ["#);
    text.push_str(&"[1,1],".repeat(points));
    text.push_str("[1,1]");
    text.push_str(tail);
    text.into_bytes()
}

#[test]
fn a_geojson_over_the_vertex_budget_stops_while_reading() {
    // What follows the positions isn't JSON: a reader that went on to the end would find that,
    // and say the file isn't GeoJSON.
    let broken_end = "]} and then this is not JSON at all";
    let within = multipoint(MAP_MOST_VERTICES - 1, broken_end);
    let over = multipoint(MAP_MOST_VERTICES, broken_end);
    let files = Held::with(&[("assets/within.geojson", &within), ("assets/over.geojson", &over)]);
    let data = read_map_data(&files, &srcs(&["assets/within.geojson"]));
    assert_eq!(data.notices, [map_not_that_kind("assets/within.geojson")], "read to its end, which is broken");
    let data = read_map_data(&files, &srcs(&["assets/over.geojson"]));
    assert_eq!(data.notices, [MAP_TOO_MANY_VERTICES], "stopped at the budget, before the broken end");
    assert!(data.layers.is_empty());
    assert_eq!(data.vertices, 0);
}

#[test]
fn many_empty_features_keep_nothing() {
    let mut text = String::from(r#"{"type": "FeatureCollection", "features": ["#);
    text.push_str(&r#"{"type": "Feature", "geometry": null, "properties": {"a": 1, "b": "two"}},"#.repeat(100_000));
    text.push_str(r#"{"type": "Feature", "geometry": null}]}"#);
    let files = Held::with(&[("assets/empty.geojson", text.as_bytes())]);
    let data = read_map_data(&files, &srcs(&["assets/empty.geojson"]));
    assert_eq!(data.notices, Vec::<String>::new());
    assert!(data.layers[0].features.is_empty());
    assert_eq!(data.vertices, 0);
    assert!(most_geojson_objects_held() <= 3, "each feature is let go once read: {} held at once", most_geojson_objects_held());

    // Objects with nothing in them at all aren't features: the file is refused at the first.
    let mut bare = String::from(r#"{"type": "FeatureCollection", "features": ["#);
    bare.push_str(&"{},".repeat(1_000_000));
    bare.push_str("{}]}");
    let files = Held::with(&[("assets/bare.geojson", bare.as_bytes())]);
    let data = read_map_data(&files, &srcs(&["assets/bare.geojson"]));
    assert_eq!(data.notices, [map_not_that_kind("assets/bare.geojson")]);
    assert!(most_geojson_objects_held() <= 3);
}

#[test]
fn empty_coordinate_lists_count_against_the_budget() {
    let lines = |empty: usize| format!(r#"{{"type": "MultiLineString", "coordinates": [{}[]]}}"#, "[],".repeat(empty - 1)).into_bytes();
    let fits = lines(MAP_MOST_VERTICES);
    let over = lines(MAP_MOST_VERTICES + 1);
    let files = Held::with(&[("assets/fits.geojson", &fits), ("assets/over.geojson", &over)]);
    let data = read_map_data(&files, &srcs(&["assets/fits.geojson"]));
    assert_eq!(data.notices, Vec::<String>::new());
    assert_eq!(data.vertices, MAP_MOST_VERTICES);
    assert!(data.layers[0].features.is_empty(), "an empty line is no line");
    let data = read_map_data(&files, &srcs(&["assets/over.geojson"]));
    assert_eq!(data.notices, [MAP_TOO_MANY_VERTICES]);
}

#[test]
fn a_wide_csv_of_empty_cells_keeps_no_empty_fields() {
    let titles: Vec<String> = (0..1000).map(|n| format!("c{n}")).collect();
    let mut text = format!("lat,lon,{}\n", titles.join(","));
    for _ in 0..1000 {
        text.push_str(&format!("1,1{}\n", ",".repeat(1000)));
    }
    text.push_str(&format!("2,2,,,,,,x{}\n", ",".repeat(994)));
    let files = Held::with(&[("assets/wide.csv", text.as_bytes())]);
    let data = read_map_data(&files, &srcs(&["assets/wide.csv"]));
    assert_eq!(data.notices, Vec::<String>::new());
    let features = &data.layers[0].features;
    assert_eq!(features.len(), 1001);
    assert!(features[..1000].iter().all(|feature| feature.fields.is_empty()));
    assert_eq!(features[1000].fields, fields(&[("c5", "x")]));
}

#[test]
fn one_feature_with_very_many_properties_keeps_64() {
    let properties: Vec<String> = (0..1000).map(|n| format!(r#""p{n}": {n}"#)).collect();
    let text = format!(r#"{{"type": "Feature", "geometry": {{"type": "Point", "coordinates": [1, 1]}}, "properties": {{{}}}}}"#, properties.join(", "));
    let titles: Vec<String> = (0..100).map(|n| format!("c{n}")).collect();
    let cells: Vec<String> = (0..100).map(|n| n.to_string()).collect();
    let csv = format!("lat,lon,{}\n1,1,{}\n", titles.join(","), cells.join(","));
    // A GPX item's repeated name, description or type: the first of each is kept.
    let gpx = br#"<gpx><wpt lat="1" lon="1"><name>first</name><name>second</name><type>a</type><type>b</type></wpt></gpx>"#;
    let files = Held::with(&[("assets/many.geojson", text.as_bytes()), ("assets/many.csv", csv.as_bytes()), ("assets/w.gpx", gpx)]);
    let data = read_map_data(&files, &srcs(&["assets/many.geojson", "assets/many.csv", "assets/w.gpx"]));
    assert_eq!(data.notices, Vec::<String>::new());
    let kept = &data.layers[0].features[0].fields;
    assert_eq!(kept.len(), 64);
    assert_eq!((&*kept[0].0, kept[0].1.as_str()), ("p0", "0"));
    assert_eq!((&*kept[63].0, kept[63].1.as_str()), ("p63", "63"));
    let kept = &data.layers[1].features[0].fields;
    assert_eq!(kept.len(), 64);
    assert_eq!(&*kept[63].0, "c63");
    assert_eq!(data.layers[2].features[0].fields, fields(&[("name", "first"), ("type", "a")]));
}

/// A CSV of one point whose `note` is `bytes` long.
fn noted_csv(bytes: usize) -> Vec<u8> {
    format!("lat,lon,note\n1,1,{}\n", "n".repeat(bytes)).into_bytes()
}

#[test]
fn the_fields_budget_leaves_out_the_file_that_passes_it() {
    assert_eq!(MAP_MOST_FIELD_BYTES, 32 * 1024 * 1024);
    let (first, second, small) = (noted_csv(20 * 1024 * 1024), noted_csv(20 * 1024 * 1024), noted_csv(10));
    let files = Held::with(&[("assets/a.csv", &first), ("assets/b.csv", &second), ("assets/c.csv", &small)]);
    let data = read_map_data(&files, &srcs(&["assets/a.csv", "assets/c.csv"]));
    assert_eq!(data.notices, Vec::<String>::new(), "within the budget");
    let data = read_map_data(&files, &srcs(&["assets/a.csv", "assets/b.csv", "assets/c.csv"]));
    assert_eq!(data.notices, [MAP_TOO_MANY_FIELDS]);
    assert_eq!(MAP_TOO_MANY_FIELDS, "This map's files hold more than 32 MB of fields, so it shows only the files that fit.");
    let kept: Vec<&str> = data.layers.iter().map(|layer| layer.name.as_str()).collect();
    assert_eq!(kept, ["a"], "the file that passes it, and every one after, is left out");
}

#[test]
fn a_geometry_collection_charges_each_copy_of_its_fields() {
    let note = "n".repeat(12 * 1024 * 1024);
    let collection = format!(
        r#"{{"type": "Feature", "properties": {{"note": "{note}"}}, "geometry": {{"type": "GeometryCollection", "geometries": [
            {{"type": "Point", "coordinates": [1, 1]}},
            {{"type": "LineString", "coordinates": [[0, 0], [1, 1]]}},
            {{"type": "Polygon", "coordinates": [[[0, 0], [1, 0], [1, 1], [0, 0]]]}}
        ]}}}}"#
    );
    let point = format!(r#"{{"type": "Feature", "properties": {{"note": "{note}"}}, "geometry": {{"type": "Point", "coordinates": [1, 1]}}}}"#);
    let files = Held::with(&[("assets/three.geojson", collection.as_bytes()), ("assets/one.geojson", point.as_bytes())]);
    let data = read_map_data(&files, &srcs(&["assets/one.geojson"]));
    assert_eq!(data.notices, Vec::<String>::new(), "one copy of 12 MB fits");
    let data = read_map_data(&files, &srcs(&["assets/three.geojson"]));
    assert_eq!(data.notices, [MAP_TOO_MANY_FIELDS], "three copies of 12 MB don't");
    assert!(data.layers.is_empty());
}

#[test]
fn coordinates_deeper_than_a_multipolygon_are_not_read() {
    // A multipolygon's positions are four lists in: one deeper is no geometry's, wherever it is,
    // and is refused as it's read rather than held.
    let deep = |coordinates: &str| {
        format!(r#"{{"type": "Feature", "coordinates": {coordinates}, "geometry": {{"type": "Point", "coordinates": [1, 1]}}, "properties": null}}"#)
    };
    let four = deep("[[[[1, 1]]]]");
    let five = deep("[[[[[1, 1]]]]]");
    let files = Held::with(&[("assets/four.geojson", four.as_bytes()), ("assets/five.geojson", five.as_bytes())]);
    let data = read_map_data(&files, &srcs(&["assets/four.geojson", "assets/five.geojson"]));
    assert_eq!(data.notices, [map_not_that_kind("assets/five.geojson")]);
    assert_eq!(data.layers.len(), 1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn proptest_random_bytes_never_panic_any_reader(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        for name in ["assets/r.geojson", "assets/r.gpx", "assets/r.csv"] {
            let files = Held::with(&[(name, &bytes)]);
            let data = read_map_data(&files, &srcs(&[name]));
            prop_assert!(data.layers.len() + data.notices.len() == 1);
            prop_assert!(data.vertices <= MAP_MOST_VERTICES);
        }
    }

    #[test]
    fn proptest_random_text_of_their_own_signs_never_panics_any_reader(text in "[\\[\\]{}\",:<>/=?!a-z0-9 .&#;-]{0,4096}") {
        for name in ["assets/r.geojson", "assets/r.gpx", "assets/r.csv"] {
            let files = Held::with(&[(name, text.as_bytes())]);
            let data = read_map_data(&files, &srcs(&[name]));
            prop_assert!(data.layers.len() + data.notices.len() == 1);
        }
    }
}
