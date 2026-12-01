//! Reading a background map's tiles: vector tiles, the talk's packed tiles, which tiles a view
//! needs, and the tiles held in memory.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use proptest::prelude::*;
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

fn holding(path: &str, bytes: Vec<u8>) -> Held {
    Held(HashMap::from([(path.to_string(), bytes)]))
}

// A small writer of vector tiles, for the tests only.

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

#[derive(Clone, Debug)]
enum Val {
    Text(&'static str),
    Double(f64),
    Float(f32),
    Int(i64),
    Uint(u64),
    Sint(i64),
    Bool(bool),
}

fn value(val: &Val) -> Vec<u8> {
    let mut out = Vec::new();
    match *val {
        Val::Text(text) => bytes_field(&mut out, 1, text.as_bytes()),
        Val::Float(f) => {
            key(&mut out, 2, 5);
            out.extend_from_slice(&f.to_le_bytes());
        }
        Val::Double(f) => {
            key(&mut out, 3, 1);
            out.extend_from_slice(&f.to_le_bytes());
        }
        Val::Int(n) => {
            key(&mut out, 4, 0);
            varint(&mut out, n as u64);
        }
        Val::Uint(n) => {
            key(&mut out, 5, 0);
            varint(&mut out, n);
        }
        Val::Sint(n) => {
            key(&mut out, 6, 0);
            varint(&mut out, zigzag(n));
        }
        Val::Bool(b) => {
            key(&mut out, 7, 0);
            varint(&mut out, u64::from(b));
        }
    }
    out
}

/// The geometry commands for `parts`, each a run of points from a MoveTo, closed when `close`.
fn commands(parts: &[Vec<(i64, i64)>], close: bool) -> Vec<u64> {
    let mut out = Vec::new();
    let (mut cx, mut cy) = (0, 0);
    let mut to = |out: &mut Vec<u64>, (x, y): (i64, i64)| {
        out.push(zigzag(x - cx));
        out.push(zigzag(y - cy));
        (cx, cy) = (x, y);
    };
    for part in parts {
        out.push(1 | 1 << 3);
        to(&mut out, part[0]);
        if part.len() > 1 {
            out.push(2 | ((part.len() as u64 - 1) << 3));
            for &point in &part[1..] {
                to(&mut out, point);
            }
        }
        if close {
            out.push(7 | 1 << 3);
        }
    }
    out
}

/// Several points, one MoveTo of them all.
fn multipoint(points: &[(i64, i64)]) -> Vec<u64> {
    let mut out = vec![1 | (points.len() as u64) << 3];
    let (mut cx, mut cy) = (0, 0);
    for &(x, y) in points {
        out.push(zigzag(x - cx));
        out.push(zigzag(y - cy));
        (cx, cy) = (x, y);
    }
    out
}

struct Feat {
    kind: u64,
    geometry: Vec<u64>,
    fields: Vec<(&'static str, Val)>,
}

fn feat(kind: u64, geometry: Vec<u64>) -> Feat {
    Feat { kind, geometry, fields: Vec::new() }
}

fn layer(name: &str, extent: Option<u64>, features: &[Feat]) -> Vec<u8> {
    let mut out = Vec::new();
    key(&mut out, 15, 0);
    varint(&mut out, 2);
    bytes_field(&mut out, 1, name.as_bytes());
    let mut keys: Vec<&str> = Vec::new();
    let mut values: Vec<Vec<u8>> = Vec::new();
    for feature in features {
        let mut tags = Vec::new();
        for (name, val) in &feature.fields {
            let at = keys.iter().position(|k| k == name).unwrap_or_else(|| {
                keys.push(name);
                keys.len() - 1
            });
            values.push(value(val));
            tags.push(at as u64);
            tags.push(values.len() as u64 - 1);
        }
        let mut body = Vec::new();
        key(&mut body, 1, 0);
        varint(&mut body, 7);
        if !tags.is_empty() {
            bytes_field(&mut body, 2, &packed(&tags));
        }
        key(&mut body, 3, 0);
        varint(&mut body, feature.kind);
        if !feature.geometry.is_empty() {
            bytes_field(&mut body, 4, &packed(&feature.geometry));
        }
        bytes_field(&mut out, 2, &body);
    }
    for k in keys {
        bytes_field(&mut out, 3, k.as_bytes());
    }
    for v in values {
        bytes_field(&mut out, 4, &v);
    }
    if let Some(extent) = extent {
        key(&mut out, 5, 0);
        varint(&mut out, extent);
    }
    out
}

fn tile(layers: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for layer in layers {
        bytes_field(&mut out, 3, layer);
    }
    out
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn id(z: u8, x: u32, y: u32) -> TileId {
    TileId { z, x, y }
}

fn field<'a>(feature: &'a TileFeature, name: &str) -> Option<&'a TileValue> {
    feature.fields.iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
}

#[test]
fn a_tile_reads_its_layers_features_and_fields() {
    let water = layer("water", None, &[Feat {
        kind: 3,
        geometry: commands(&[vec![(0, 0), (100, 0), (100, 100)]], true),
        fields: vec![("class", Val::Text("ocean"))],
    }]);
    let place = layer("place", Some(4096), &[
        Feat {
            kind: 1,
            geometry: multipoint(&[(10, 20)]),
            fields: vec![
                ("name", Val::Text("Bergen")),
                ("rank", Val::Sint(-3)),
                ("capital", Val::Bool(true)),
                ("area", Val::Double(2.5)),
                ("pop", Val::Uint(285_000)),
                ("height", Val::Int(12)),
                ("scale", Val::Float(0.5)),
            ],
        },
        feat(1, multipoint(&[(30, 40)])),
    ]);
    let read = read_tile(&tile(&[water, place]), id(0, 0, 0)).unwrap();
    assert_eq!(read.layers.iter().map(|layer| layer.name.as_str()).collect::<Vec<_>>(), ["water", "place"]);
    assert_eq!(read.layers[0].features.len(), 1);
    assert_eq!(field(&read.layers[0].features[0], "class"), Some(&TileValue::Text("ocean".to_string())));
    let bergen = &read.layers[1].features[0];
    assert_eq!(field(bergen, "name"), Some(&TileValue::Text("Bergen".to_string())));
    assert_eq!(field(bergen, "rank"), Some(&TileValue::Number(-3.0)));
    assert_eq!(field(bergen, "capital"), Some(&TileValue::Bool(true)));
    assert_eq!(field(bergen, "area"), Some(&TileValue::Number(2.5)));
    assert_eq!(field(bergen, "pop"), Some(&TileValue::Number(285_000.0)));
    assert_eq!(field(bergen, "height"), Some(&TileValue::Number(12.0)));
    assert_eq!(field(bergen, "scale"), Some(&TileValue::Number(0.5)));
    assert_eq!(bergen.fields.len(), 7, "in the tile's order");
    assert_eq!(bergen.fields[0].0, "name");
    assert!(read.layers[1].features[1].fields.is_empty());

    // A feature with no geometry, or of no kind, is passed over; a layer of extent 0 is too.
    let odd = layer("odd", None, &[feat(2, Vec::new()), feat(0, multipoint(&[(1, 1)])), feat(1, multipoint(&[(5, 5)]))]);
    let flat = layer("flat", Some(0), &[feat(1, multipoint(&[(5, 5)]))]);
    let read = read_tile(&tile(&[odd, flat]), id(0, 0, 0)).unwrap();
    assert_eq!(read.layers.len(), 1, "the layer of extent 0 is left out");
    assert_eq!(read.layers[0].features.len(), 1);

    // Held in memory: its points at 16 bytes each, its fields' text and 32 bytes for each field,
    // and 64 bytes for the feature.
    let bergen_only = layer("place", None, &[Feat { kind: 1, geometry: multipoint(&[(1, 2), (3, 4)]), fields: vec![("name", Val::Text("Bergen")), ("n", Val::Sint(1))] }]);
    let read = read_tile(&tile(&[bergen_only]), id(0, 0, 0)).unwrap();
    assert_eq!(read.held_bytes(), 2 * 16 + "name".len() + "Bergen".len() + "n".len() + 2 * 32 + 64);

    // A tile of many empty fields counts at least 32 bytes for each, and each line and ring.
    let fields: Vec<(&'static str, Val)> = (0..1000).map(|_| ("k", Val::Text(""))).collect();
    let many = layer("f", None, &[Feat { kind: 1, geometry: multipoint(&[(1, 1)]), fields }]);
    assert!(read_tile(&tile(&[many]), id(0, 0, 0)).unwrap().held_bytes() >= 1000 * 32);
    let rings = layer("a", None, &[feat(3, commands(&[vec![(0, 0), (10, 0), (10, 10)], vec![(20, 0), (30, 0), (30, 10)]], true))]);
    assert_eq!(read_tile(&tile(&[rings]), id(0, 0, 0)).unwrap().held_bytes(), 6 * 16 + (1 + 2 + 2) * 64, "a feature, two polygons, two rings");

    // Tags pointing past the keys or values, or of an odd count, are no tile's.
    let mut bad = Vec::new();
    bytes_field(&mut bad, 1, b"x");
    let mut body = Vec::new();
    bytes_field(&mut body, 2, &packed(&[0, 5]));
    key(&mut body, 3, 0);
    varint(&mut body, 1);
    bytes_field(&mut body, 4, &packed(&multipoint(&[(1, 1)])));
    bytes_field(&mut bad, 2, &body);
    assert!(read_tile(&tile(&[bad]), id(0, 0, 0)).is_err());
}

#[test]
fn geometry_commands_move_line_and_close_into_world_units() {
    // Tile 1/1/0 is the world's north-east quarter: x from 256 to 512, y from 0 to 256.
    let at = id(1, 1, 0);
    let points = layer("p", Some(4096), &[feat(1, multipoint(&[(0, 0), (4096, 4096), (2048, 1024)]))]);
    let lines = layer("l", Some(256), &[feat(2, commands(&[vec![(0, 0), (128, 0), (128, 64)], vec![(10, 10), (20, 20)], vec![(5, 5)]], false))]);
    // A clockwise outer ring (as y runs down), a hole the other way, then a second polygon.
    let polygons = layer("a", Some(4096), &[feat(3, commands(&[
        vec![(0, 0), (4096, 0), (4096, 4096), (0, 4096)],
        vec![(1024, 1024), (1024, 2048), (2048, 2048), (2048, 1024)],
        vec![(100, 100), (200, 100), (200, 200)],
    ], true))]);
    let read = read_tile(&tile(&[points, lines, polygons]), at).unwrap();

    let TileShape::Points(points) = &read.layers[0].features[0].shape else { panic!("points") };
    assert_eq!(points.len(), 3);
    assert!(close(points[0], (256.0, 0.0)));
    assert!(close(points[1], (512.0, 256.0)));
    assert!(close(points[2], (384.0, 64.0)));

    let TileShape::Lines(lines) = &read.layers[1].features[0].shape else { panic!("lines") };
    assert_eq!(lines.len(), 2, "a line of one point is left out");
    assert_eq!(lines[0].len(), 3);
    assert!(close(lines[0][1], (256.0 + 128.0, 0.0)));
    assert!(close(lines[0][2], (384.0, 64.0)));
    assert!(close(lines[1][0], (256.0 + 10.0, 10.0)));

    let TileShape::Polygons(polygons) = &read.layers[2].features[0].shape else { panic!("polygons") };
    assert_eq!(polygons.len(), 2);
    assert_eq!(polygons[0].len(), 2, "an outer ring and its hole");
    assert_eq!(polygons[0][0].len(), 4, "a ring isn't closed by repeating its first point");
    assert!(close(polygons[0][0][2], (512.0, 256.0)));
    assert!(close(polygons[0][1][0], (320.0, 64.0)));
    assert_eq!(polygons[1].len(), 1);

    // A hole before any outer ring, or a ring of no area, is left out.
    let odd = layer("a", None, &[feat(3, commands(&[vec![(0, 0), (0, 10), (10, 10)], vec![(0, 0), (5, 5), (10, 10)]], true))]);
    assert!(read_tile(&tile(&[odd]), at).unwrap().layers[0].features.is_empty());

    // A LineTo before any MoveTo is no tile's.
    let bad = layer("l", None, &[feat(2, vec![2 | 1 << 3, 2, 2])]);
    assert!(read_tile(&tile(&[bad]), at).is_err());
}

#[test]
fn a_gzipped_tile_is_unzipped_and_a_gzip_bomb_is_refused() {
    let plain = tile(&[layer("water", None, &[feat(1, multipoint(&[(1, 1)]))])]);
    let at = id(3, 2, 1);
    assert_eq!(read_tile(&gzip(&plain), at).unwrap(), read_tile(&plain, at).unwrap());

    // 9 MB of nothing, zipped to a few kilobytes, unzips past 8 MB.
    let bomb = gzip(&vec![0u8; 9 << 20]);
    assert!(bomb.len() < 64 << 10);
    let started = Instant::now();
    assert_eq!(read_tile(&bomb, at), Err(TileUnread::TooLarge));
    assert!(started.elapsed() < Duration::from_secs(5));

    // More than 2 MB as stored is refused before it's read.
    let mut stored = plain.clone();
    let mut pad = Vec::new();
    bytes_field(&mut pad, 9, &vec![0u8; 2 << 20]);
    stored.extend(pad);
    assert_eq!(read_tile(&stored, at), Err(TileUnread::TooLarge));

    // A gzip that ends early is no tile.
    let zipped = gzip(&plain);
    assert!(read_tile(&zipped[..zipped.len() / 2], at).is_err());
}

#[test]
fn a_command_count_of_two_to_the_32_is_refused_not_looped() {
    let at = id(0, 0, 0);
    for command in [1 | (1u64 << 32) << 3, 2 | (1u64 << 32) << 3, 1 | (u64::from(u32::MAX) >> 3) << 3, 7 | (u64::from(u32::MAX) >> 3) << 3] {
        let started = Instant::now();
        let bad = layer("x", None, &[feat(2, vec![command, 2, 2])]);
        assert!(read_tile(&tile(&[bad]), at).is_err(), "{command}");
        assert!(started.elapsed() < Duration::from_secs(1), "{command}");
    }
    // A command of no kind is no tile's.
    let bad = layer("x", None, &[feat(1, vec![3 | 1 << 3, 2, 2])]);
    assert!(read_tile(&tile(&[bad]), at).is_err());
}

#[test]
fn a_tile_past_200000_vertices_is_refused() {
    let at = id(0, 0, 0);
    let line = |n: usize| commands(&[(0..n as i64).map(|i| (i % 4096, i / 4096)).collect()], false);
    let full = tile(&[layer("a", None, &[feat(2, line(150_000))]), layer("b", None, &[feat(2, line(50_000))])]);
    assert_eq!(read_tile(&full, at).unwrap().layers.len(), 2);
    let over = tile(&[layer("a", None, &[feat(2, line(150_000))]), layer("b", None, &[feat(2, line(50_001))])]);
    assert_eq!(read_tile(&over, at), Err(TileUnread::TooMuch));

    // At most 64 layers, and 100,000 features.
    let layers: Vec<Vec<u8>> = (0..65).map(|_| layer("l", None, &[])).collect();
    assert_eq!(read_tile(&tile(&layers), at), Err(TileUnread::TooMuch));
    assert!(read_tile(&tile(&layers[..64]), at).is_ok());
    let many: Vec<Feat> = (0..100_001).map(|_| feat(1, multipoint(&[(1, 1)]))).collect();
    assert_eq!(read_tile(&tile(&[layer("l", None, &many)]), at), Err(TileUnread::TooMuch));
    assert!(read_tile(&tile(&[layer("l", None, &many[..100_000])]), at).is_ok());

    // The same long text named by every feature can't be copied past what a tile may hold.
    let long: &'static str = Box::leak("x".repeat(100_000).into_boxed_str());
    let mut body = Vec::new();
    bytes_field(&mut body, 1, b"t");
    let mut feature = Vec::new();
    bytes_field(&mut feature, 2, &packed(&[0, 0]));
    key(&mut feature, 3, 0);
    varint(&mut feature, 1);
    bytes_field(&mut feature, 4, &packed(&multipoint(&[(1, 1)])));
    for _ in 0..100 {
        bytes_field(&mut body, 2, &feature);
    }
    bytes_field(&mut body, 3, b"k");
    bytes_field(&mut body, 4, &value(&Val::Text(long)));
    assert_eq!(read_tile(&tile(&[body]), at), Err(TileUnread::TooMuch));

    // Nor can a layer of a great many tiny values, each held larger than it's written.
    let mut body = Vec::new();
    bytes_field(&mut body, 1, b"t");
    for _ in 0..300_000 {
        bytes_field(&mut body, 4, &[]);
    }
    assert!(body.len() < 2 << 20);
    assert_eq!(read_tile(&tile(&[body]), at), Err(TileUnread::TooMuch));

    // Nor a feature of more tags than the fields' budget allows, refused as they're read.
    let mut body = Vec::new();
    bytes_field(&mut body, 1, b"t");
    let mut feature = Vec::new();
    bytes_field(&mut feature, 2, &vec![0u8; 600_000]);
    key(&mut feature, 3, 0);
    varint(&mut feature, 1);
    bytes_field(&mut feature, 4, &packed(&multipoint(&[(1, 1)])));
    bytes_field(&mut body, 2, &feature);
    bytes_field(&mut body, 3, b"k");
    bytes_field(&mut body, 4, &value(&Val::Bool(true)));
    assert_eq!(read_tile(&tile(&[body]), at), Err(TileUnread::TooMuch));
}

/// The bytes of the tile `id` in the round trips: each its own, of its own length.
fn tile_bytes(at: u64) -> Vec<u8> {
    (0..(at % 97 + 1)).map(|i| (at * 31 + i) as u8).collect()
}

fn written(tiles: Vec<(TileId, Vec<u8>)>, attribution: &str, in_leaves: Option<usize>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut tiles = tiles.into_iter();
    let n = match in_leaves {
        Some(entries) => write_pmtiles_in_leaves(&mut tiles, attribution, &mut out, entries).unwrap(),
        None => write_pmtiles(&mut tiles, attribution, &mut out).unwrap(),
    };
    assert_eq!(n, out.len() as u64);
    out
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[test]
fn pmtiles_round_trips_300_tiles_with_leaf_directories() {
    // Given out of order, the last ones first.
    let tiles: Vec<(TileId, Vec<u8>)> = (0..300u64).rev().map(|at| (TileId::from_hilbert(at).unwrap(), tile_bytes(at))).collect();
    let attribution = "<a href=\"https://openmaptiles.org/\" target=\"_blank\">&copy; OpenMapTiles</a>\n  <a href=\"https://www.openstreetmap.org/copyright\">&copy; OpenStreetMap contributors</a>";
    for in_leaves in [Some(64), None] {
        let bytes = written(tiles.clone(), attribution, in_leaves);
        assert_eq!(&bytes[..7], b"PMTiles");
        assert_eq!(bytes[7], 3);
        assert_eq!(bytes[99], 1, "MVT");
        assert_eq!(bytes[97], 2, "gzipped directories");
        assert_eq!(bytes[96], 1, "clustered");
        assert!(u64_at(&bytes, 8) + u64_at(&bytes, 16) <= 16_384, "the root is within the first 16 KB");
        assert_eq!(u64_at(&bytes, 48) > 0, in_leaves.is_some(), "leaf directories only when asked or needed");
        let files = holding(MAP_TILES_FILE, bytes);
        let packed = PackedTiles::open(&files, MAP_TILES_FILE).unwrap();
        for at in 0..300u64 {
            let tile = TileId::from_hilbert(at).unwrap();
            assert!(packed.covers(tile), "{tile:?}");
            assert_eq!(packed.tile(tile), Some(tile_bytes(at)), "{tile:?}");
        }
        let missing = TileId::from_hilbert(300).unwrap();
        assert!(!packed.covers(missing));
        assert_eq!(packed.tile(missing), None);
        assert_eq!(packed.attribution().as_deref(), Some("© OpenMapTiles © OpenStreetMap contributors"));
    }

    // 5,000 tiles scattered at zoom 14 have a root too large for 16 KB: they go in leaves.
    let mut seed = 12345u64;
    let mut scattered: Vec<(TileId, Vec<u8>)> = (0..5000)
        .map(|_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let at = id(14, (seed >> 20) as u32 % (1 << 14), (seed >> 40) as u32 % (1 << 14));
            (at, tile_bytes(seed >> 33))
        })
        .collect();
    scattered.sort_by_key(|(at, _)| at.hilbert());
    scattered.dedup_by_key(|(at, _)| at.hilbert());
    let bytes = written(scattered.clone(), "x", None);
    assert!(u64_at(&bytes, 48) > 0, "it needed leaves");
    let files = holding(MAP_TILES_FILE, bytes);
    let packed = PackedTiles::open(&files, MAP_TILES_FILE).unwrap();
    for (at, bytes) in &scattered {
        assert_eq!(packed.tile(*at).as_ref(), Some(bytes));
    }

    // An attribution is cut to 120 characters.
    let long = "é".repeat(200);
    let files = holding(MAP_TILES_FILE, written(tiles.clone(), &long, None));
    assert_eq!(PackedTiles::open(&files, MAP_TILES_FILE).unwrap().attribution(), Some("é".repeat(120)));
    let files = holding(MAP_TILES_FILE, written(tiles, "  <b></b> ", None));
    assert_eq!(PackedTiles::open(&files, MAP_TILES_FILE).unwrap().attribution(), None, "nothing is left of it");
}

const UNREAD: &str = "assets/basemap.pmtiles can't be read as packed background maps, so it's left out.";

fn open_of(bytes: Vec<u8>) -> Result<PackedTiles, String> {
    PackedTiles::open(&holding(MAP_TILES_FILE, bytes), MAP_TILES_FILE)
}

fn set_u64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// A directory of `entries`, (tile id, offset, length, run length), as a file writes it, zipped.
fn directory(entries: &[(u64, u64, u64, u64)]) -> Vec<u8> {
    let mut out = Vec::new();
    varint(&mut out, entries.len() as u64);
    let mut last = 0;
    for &(tile, ..) in entries {
        varint(&mut out, tile - last);
        last = tile;
    }
    for &(_, _, _, run) in entries {
        varint(&mut out, run);
    }
    for &(_, _, length, _) in entries {
        varint(&mut out, length);
    }
    for &(_, offset, ..) in entries {
        varint(&mut out, offset + 1);
    }
    gzip(&out)
}

#[test]
fn pmtiles_with_a_directory_pointing_into_itself_or_past_the_end_is_refused() {
    let tiles: Vec<(TileId, Vec<u8>)> = (0..300u64).map(|at| (TileId::from_hilbert(at).unwrap(), tile_bytes(at))).collect();
    let good = written(tiles.clone(), "x", Some(64));
    assert!(open_of(good.clone()).is_ok());

    let refused = |what: &str, change: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = good.clone();
        change(&mut bytes);
        assert_eq!(open_of(bytes).err().as_deref(), Some(UNREAD), "{what}");
    };
    refused("not PMTiles", &|b| b[0] = b'X');
    refused("version 2", &|b| b[7] = 2);
    refused("raster tiles", &|b| b[99] = 2);
    refused("brotli directories", &|b| b[97] = 3);
    refused("zstd tiles", &|b| b[98] = 4);
    refused("cut inside its header", &|b| b.truncate(100));
    refused("a root over the header", &|b| set_u64(b, 8, 0));
    refused("a root past the end", &|b| {
        let len = b.len() as u64;
        set_u64(b, 8, len - 4)
    });
    refused("a root past 16 KB", &|b| set_u64(b, 16, 20_000));
    refused("a root whose offset overflows", &|b| set_u64(b, 8, u64::MAX - 2));
    refused("a root whose length overflows", &|b| set_u64(b, 16, u64::MAX));
    refused("tile data past the end", &|b| {
        let len = b.len() as u64;
        set_u64(b, 64, len)
    });
    refused("tile data whose length overflows", &|b| set_u64(b, 64, u64::MAX - 100));
    refused("leaves over the header", &|b| set_u64(b, 40, 3));
    refused("a root that isn't a directory", &|b| {
        let at = u64_at(b, 8) as usize;
        b[at + 10] ^= 0xff;
    });

    // A leaf whose one entry is a leaf: itself, over and over. It's given up on.
    let mut length = 30;
    let mut leaf = directory(&[(0, 0, length, 0)]);
    for _ in 0..16 {
        length = leaf.len() as u64;
        leaf = directory(&[(0, 0, length, 0)]);
    }
    assert_eq!(leaf.len() as u64, length, "the leaf points at all of itself");
    let packed = open_of(file_with(&directory(&[(0, 0, length, 0)]), &leaf, &[])).unwrap();
    let started = Instant::now();
    assert_eq!(packed.tile(id(0, 0, 0)), None);
    assert!(!packed.covers(id(0, 0, 0)));
    assert!(started.elapsed() < Duration::from_secs(1));

    // Entries pointing past the tiles' end, or past the leaves', or too large, are no tile.
    let data = vec![7u8; 100];
    let root = directory(&[(0, 100, 10, 1), (1, 0, 3 << 20, 1), (2, u64::MAX - 5, 10, 1), (3, 95, 10, 1), (4, 0, 1 << 30, 0), (5, 0, 10, 1)]);
    let packed = open_of(file_with(&root, &[], &data)).unwrap();
    for at in 0..5 {
        assert_eq!(packed.tile(TileId::from_hilbert(at).unwrap()), None, "{at}");
    }
    assert_eq!(packed.tile(TileId::from_hilbert(5).unwrap()), Some(vec![7u8; 10]), "the one that fits");

    // A leaf that unzips past 1 MB is no directory.
    let bomb = gzip(&vec![0x80; 2 << 20]);
    let packed = open_of(file_with(&directory(&[(0, 0, bomb.len() as u64, 0)]), &bomb, &[])).unwrap();
    assert_eq!(packed.tile(id(0, 0, 0)), None);

    // A root of more entries than its bytes could hold, with offsets that overflow, with the first
    // offset taken from one before it, or that unzips past 1 MB.
    let mut count = Vec::new();
    varint(&mut count, u64::MAX >> 1);
    let mut overflowing = Vec::new();
    for value in [2, 0, 1, 1, 1, 5, 1, u64::MAX, 0] {
        varint(&mut overflowing, value);
    }
    let mut no_first = Vec::new();
    for value in [1, 0, 1, 5, 0] {
        varint(&mut no_first, value);
    }
    for (what, root) in [("count", gzip(&count)), ("overflow", gzip(&overflowing)), ("no first", gzip(&no_first)), ("bomb", gzip(&vec![0x80; 2 << 20]))] {
        assert_eq!(open_of(file_with(&root, &[], &[])).err().as_deref(), Some(UNREAD), "{what}");
    }
    assert!(open_of(file_with(&directory(&[]), &[], &[])).is_ok(), "no tiles at all is fine");
}

/// A PMTiles file of `root`, `leaves` and `data`, as given, in that order after the header.
fn file_with(root: &[u8], leaves: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = b"PMTiles".to_vec();
    out.push(3);
    let root_at = 127u64;
    let leaves_at = root_at + root.len() as u64;
    let data_at = leaves_at + leaves.len() as u64;
    for value in [root_at, root.len() as u64, 0, 0, leaves_at, leaves.len() as u64, data_at, data.len() as u64, 1, 1, 1] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&[1, 2, 1, 1, 0, 14]);
    for value in [-1_800_000_000i32, -850_000_000, 1_800_000_000, 850_000_000] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.push(0);
    out.extend_from_slice(&[0; 8]);
    assert_eq!(out.len(), 127);
    out.extend_from_slice(root);
    out.extend_from_slice(leaves);
    out.extend_from_slice(data);
    out
}

/// Files whose `assets/basemap.pmtiles` is very large, and which must never be read.
struct Huge;

impl TalkFiles for Huge {
    fn read(&self, _: &str) -> Option<Vec<u8>> {
        panic!("a file over 512 MB is never read");
    }

    fn open(&self, _: &str) -> Option<Box<dyn ReadSeek>> {
        panic!("a file over 512 MB is never opened");
    }

    fn len(&self, path: &str) -> Option<u64> {
        (path == MAP_TILES_FILE).then_some(MAP_MOST_TILES_FILE + 1)
    }
}

#[test]
fn a_pmtiles_over_512_mb_is_left_out_before_it_is_read() {
    let too_large = "assets/basemap.pmtiles is larger than 512 MB, so it's left out.";
    assert_eq!(MAP_MOST_TILES_FILE, 512 << 20);
    assert_eq!(MAP_TILES_FILE, "assets/basemap.pmtiles");
    assert_eq!(PackedTiles::open(&Huge, MAP_TILES_FILE).err().as_deref(), Some(too_large));
    let (tiles, notices) = TileSet::for_talk(&Huge);
    assert_eq!(notices, [too_large]);
    assert!(matches!(tiles.get(id(20, 0, 0)), Got::Missing), "nothing is packed, and the cache has nothing above 14");

    // A talk without the file says nothing of it, and one that can't be read says so.
    let (_, notices) = TileSet::for_talk(&Held::default());
    assert!(notices.is_empty());
    let (_, notices) = TileSet::for_talk(&holding(MAP_TILES_FILE, b"PMTiles".to_vec()));
    assert_eq!(notices, [UNREAD]);
}

#[test]
fn hilbert_ids_match_the_spec_for_zooms_0_to_3() {
    assert_eq!(id(0, 0, 0).hilbert(), 0);
    assert_eq!(id(1, 0, 0).hilbert(), 1);
    assert_eq!(id(1, 0, 1).hilbert(), 2);
    assert_eq!(id(1, 1, 1).hilbert(), 3);
    assert_eq!(id(1, 1, 0).hilbert(), 4);
    assert_eq!(id(2, 0, 0).hilbert(), 5);
    assert_eq!(id(3, 0, 0).hilbert(), 21);
    assert_eq!(id(3, 7, 0).hilbert(), 84);
    // The spec's reference implementation's example.
    assert_eq!(id(12, 3423, 1763).hilbert(), 19_078_479);
    assert_eq!(TileId::from_hilbert(19_078_479), Some(id(12, 3423, 1763)));

    // Zooms 0 to 3 are ids 0 to 84, each a tile, each tile once, each next to the one before.
    let mut seen = std::collections::HashSet::new();
    for at in 0..85u64 {
        let tile = TileId::from_hilbert(at).unwrap();
        assert_eq!(tile.hilbert(), at);
        assert!(tile.x < 1 << tile.z && tile.y < 1 << tile.z);
        assert!(seen.insert(tile));
        let expected_zoom = match at {
            0 => 0,
            1..=4 => 1,
            5..=20 => 2,
            _ => 3,
        };
        assert_eq!(tile.z, expected_zoom);
        if at > 0 {
            let before = TileId::from_hilbert(at - 1).unwrap();
            if before.z == tile.z {
                assert_eq!(before.x.abs_diff(tile.x) + before.y.abs_diff(tile.y), 1, "{before:?} {tile:?}");
            }
        }
    }
    assert_eq!(TileId::from_hilbert(u64::MAX), None);

    // A tile's parent and children, and one taken round the world.
    assert_eq!(id(3, 5, 6).parent(), Some(id(2, 2, 3)));
    assert_eq!(id(0, 0, 0).parent(), None);
    assert_eq!(id(2, 1, 3).children(), [id(3, 2, 6), id(3, 3, 6), id(3, 2, 7), id(3, 3, 7)]);
    assert_eq!(id(2, 5, 1).wrapped(), id(2, 1, 1));
    assert_eq!(id(2, 1, 9).wrapped(), id(2, 1, 3), "y is held within the world");
}

fn view(lat: f64, lon: f64, zoom: f64) -> MapView {
    MapView { lat, lon, zoom, turn: 0.0, tilt: 0.0 }
}

#[test]
fn tiles_seen_uses_the_rounded_zoom_and_wraps_x() {
    let near_180 = view(0.0, 179.9, 2.4);
    let seen = tiles_seen(near_180, 256, 256, 1.0);
    assert!(seen.iter().all(|tile| tile.z == 2), "{seen:?}");
    assert!(seen.contains(&id(2, 3, 1)) && seen.contains(&id(2, 0, 1)), "both sides of 180: {seen:?}");
    assert!(seen.contains(&id(2, 3, 2)) && seen.contains(&id(2, 0, 2)), "{seen:?}");
    assert!(seen.iter().all(|tile| tile.x < 4 && tile.y < 4));
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), seen.len(), "each tile once");

    assert!(tiles_seen(near_180, 256, 256, 1.5).iter().all(|tile| tile.z == 3), "2.4 + log2 1.5 rounds to 3");
    assert!(tiles_seen(view(0.0, 0.0, 2.6), 256, 256, 1.0).iter().all(|tile| tile.z == 3));
    assert!(tiles_seen(view(0.0, 0.0, 0.0), 256, 256, 0.25).iter().all(|tile| tile.z == 0));

    // A box wider than the world has each tile once.
    let world = tiles_seen(view(0.0, 0.0, 1.0), 4000, 4000, 1.0);
    let mut all = world.clone();
    all.sort();
    assert_eq!(all, [id(1, 0, 0), id(1, 0, 1), id(1, 1, 0), id(1, 1, 1)]);

    // A turned view sees the tiles its turned box reaches.
    let turned = tiles_seen(MapView { turn: 45.0, ..view(60.0, 5.0, 8.0) }, 800, 200, 1.0);
    let flat = tiles_seen(view(60.0, 5.0, 8.0), 800, 200, 1.0);
    assert!(turned.len() > flat.len());
}

#[test]
fn tiles_seen_clamps_to_14_above_it() {
    assert_eq!(MAP_MOST_TILE_ZOOM, 14);
    let bergen = view(60.3967, 5.3233, 16.0);
    let seen = tiles_seen(bergen, 1920, 1080, 1.0);
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|tile| tile.z == 14), "{seen:?}");
    assert!(seen.len() <= 4, "at zoom 16 a zoom 14 tile is 2048 pixels: {seen:?}");
    let (x, y) = to_world(LonLat { lon: 5.3233, lat: 60.3967 });
    let middle = id(14, (x / 512.0 * 16384.0) as u32, (y / 512.0 * 16384.0) as u32);
    assert!(seen.contains(&middle));
    assert!(tiles_seen(view(60.3967, 5.3233, 13.6), 1920, 1080, 2.0).iter().all(|tile| tile.z == 14));
    assert!(tiles_seen(bergen, 0, 0, f32::NAN).iter().all(|tile| tile.z == 14));
}

/// The cache the tests set for the whole program: zoom 14 tiles of 12,500 points each, and
/// lower ones of one point in a layer named `cached`, but none above 14. It counts what it's
/// asked, apart for zoom 14, so that the tests asking it at once don't count each other's.
struct Cached {
    asked_14: AtomicUsize,
    asked_lower: AtomicUsize,
}

fn big_tile() -> Vec<u8> {
    let points: Vec<(i64, i64)> = (0..12_500).map(|i| (i % 4096, i / 4096)).collect();
    tile(&[layer("big", None, &[Feat { kind: 2, geometry: commands(&[points], false), fields: vec![("name", Val::Text("long"))] }])])
}

impl TileCache for Cached {
    fn cached(&self, id: TileId) -> Option<Vec<u8>> {
        if id.z > 14 {
            return None;
        }
        if id.z == 14 {
            self.asked_14.fetch_add(1, Ordering::SeqCst);
            static BIG: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
            return Some(BIG.get_or_init(big_tile).clone());
        }
        self.asked_lower.fetch_add(1, Ordering::SeqCst);
        if id.z == 5 && id.x == 31 {
            return Some(b"not a tile".to_vec());
        }
        Some(tile(&[layer("cached", None, &[feat(1, multipoint(&[(1, 1)]))])]))
    }
}

fn the_cache() -> &'static Cached {
    static CACHE: std::sync::OnceLock<Arc<Cached>> = std::sync::OnceLock::new();
    static SET: Once = Once::new();
    let cache = CACHE.get_or_init(|| Arc::new(Cached { asked_14: AtomicUsize::new(0), asked_lower: AtomicUsize::new(0) }));
    SET.call_once(|| set_tile_cache(cache.clone()));
    cache
}

fn layer_name(got: Got) -> Option<String> {
    match got {
        Got::Here(tile) => Some(tile.layers.first().map(|layer| layer.name.clone()).unwrap_or_default()),
        Got::Missing => None,
    }
}

#[test]
fn decoded_tiles_stay_within_96_mb_across_1000_tiles() {
    assert_eq!(MAP_TILE_MEMORY, 96 << 20);
    let cache = the_cache();
    let (tiles, _) = TileSet::for_talk(&Held::default());
    let mut most = 0;
    for at in 0..1000u32 {
        let got = tiles.get(id(14, 8000 + at % 40, 4000 + at / 40));
        assert!(matches!(got, Got::Here(_)));
        most = most.max(tiles.held_bytes());
    }
    assert!(most <= MAP_TILE_MEMORY, "{most}");
    let one = 12_500 * 16 + "name".len() + "long".len() + 32 + 2 * 64;
    assert!(tiles.held_bytes() > MAP_TILE_MEMORY - one, "full, not emptied: {}", tiles.held_bytes());

    // The newest are kept, and the oldest dropped.
    let before = cache.asked_14.load(Ordering::SeqCst);
    assert!(matches!(tiles.get(id(14, 8000 + 999 % 40, 4000 + 999 / 40)), Got::Here(_)));
    assert_eq!(cache.asked_14.load(Ordering::SeqCst), before, "the newest was in memory");
    assert!(matches!(tiles.get(id(14, 8000, 4000)), Got::Here(_)));
    assert_eq!(cache.asked_14.load(Ordering::SeqCst), before + 1, "the oldest had gone");
}

#[test]
fn the_packed_file_comes_before_the_cache() {
    let cache = the_cache();
    let packed_tile = tile(&[layer("packed", None, &[feat(1, multipoint(&[(1, 1)]))])]);
    let bytes = written(vec![(id(5, 3, 3), gzip(&packed_tile)), (id(5, 4, 4), b"not a tile".to_vec())], "Bergen", None);
    let (tiles, notices) = TileSet::for_talk(&holding(MAP_TILES_FILE, bytes));
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(tiles.attribution().as_deref(), Some("Bergen"));
    assert_eq!(layer_name(tiles.get(id(5, 3, 3))).as_deref(), Some("packed"));
    assert_eq!(layer_name(tiles.get(id(5, 3, 3))).as_deref(), Some("packed"), "and again, from memory");
    assert_eq!(layer_name(tiles.get(id(5, 3 + 32, 3))).as_deref(), Some("packed"), "x is taken round the world");
    assert_eq!(layer_name(tiles.get(id(5, 6, 6))).as_deref(), Some("cached"));
    // A packed tile that can't be read is missing; so is a cached one.
    assert_eq!(layer_name(tiles.get(id(5, 31, 0))), None);
    let before = cache.asked_lower.load(Ordering::SeqCst);
    assert_eq!(layer_name(tiles.get(id(5, 31, 0))), None);
    assert_eq!(cache.asked_lower.load(Ordering::SeqCst), before, "it isn't read again until tiles change");
    note_tiles_arrived();
    assert_eq!(layer_name(tiles.get(id(5, 31, 0))), None);
    assert!(cache.asked_lower.load(Ordering::SeqCst) > before, "tiles changed, so it's asked again");
    // A tile no zoom can have is missing.
    assert_eq!(layer_name(tiles.get(id(40, 0, 0))), None);

    let changed = tiles_changed();
    note_tiles_arrived();
    assert!(tiles_changed() > changed);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn proptest_random_bytes_never_panic_either_reader(bytes in proptest::collection::vec(any::<u8>(), 0..8192), z in 0u8..20, x in any::<u32>(), y in any::<u32>()) {
        let _ = read_tile(&bytes, TileId { z, x, y });
        let _ = read_tile(&gzip(&bytes), TileId { z, x, y });
        if let Ok(packed) = open_of(bytes.clone()) {
            for at in 0..16 {
                let _ = packed.tile(TileId::from_hilbert(at).unwrap());
            }
        }
    }

    #[test]
    fn proptest_changed_bytes_never_panic_either_reader(changes in proptest::collection::vec((any::<u16>(), any::<u8>()), 1..64), cut in any::<u16>()) {
        let good_tile = tile(&[layer("a", None, &[Feat { kind: 3, geometry: commands(&[vec![(0, 0), (100, 0), (100, 100)]], true), fields: vec![("k", Val::Text("v")), ("n", Val::Double(1.0))] }])]);
        let mut changed = good_tile.clone();
        for &(at, byte) in &changes {
            let at = at as usize % changed.len();
            changed[at] = byte;
        }
        if cut % 4 == 0 {
            changed.truncate(usize::from(cut) % changed.len() + 1);
        }
        let _ = read_tile(&changed, TileId { z: 2, x: 1, y: 1 });

        let tiles: Vec<(TileId, Vec<u8>)> = (0..40u64).map(|at| (TileId::from_hilbert(at).unwrap(), tile_bytes(at))).collect();
        let good = written(tiles, "x", Some(8));
        let mut changed = good.clone();
        for &(at, byte) in &changes {
            let at = at as usize % changed.len();
            changed[at] = byte;
        }
        if cut % 4 == 1 {
            changed.truncate(usize::from(cut) % changed.len() + 1);
        }
        if let Ok(packed) = open_of(changed) {
            for at in 0..48 {
                let tile = TileId::from_hilbert(at).unwrap();
                let _ = packed.tile(tile);
                let _ = packed.covers(tile);
            }
        }
    }
}
