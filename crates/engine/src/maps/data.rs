//! Reading a map's data: the GeoJSON, GPX and CSV files its `src` names, held to its limits.

use std::io::Read as _;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde_json::Value;
use slides_components::MAX_ASSET_PATH_BYTES;
use toolkit::asset_path_allowed;

use super::{MAP_NO_DATA, MAP_TOO_MANY_FILES, MAP_TOO_MANY_VERTICES, map_no_lat_lon, map_not_that_kind, map_outside, map_too_large};
use crate::chart::CsvRecords;
use crate::files::TalkFiles;
use crate::packed::normalise;

/// The largest file a map reads.
pub const MAP_MOST_BYTES: u64 = 64 * 1024 * 1024;
/// The most points a map's shapes hold, over all its files.
pub const MAP_MOST_VERTICES: usize = 1_000_000;
/// The most files a map shows.
pub const MAP_MOST_FILES: usize = 16;

/// How deep a GeoJSON's arrays and objects may nest. Far deeper than any geometry needs, and
/// well inside what reading it as JSON can take.
const MOST_DEPTH: usize = 64;
/// The most columns a CSV's line may have, so that one long line can't take a lot of memory.
const MOST_COLUMNS: usize = 1024;

/// What a map's files hold, and what it says of those it leaves out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapData {
    /// A layer for each file read, in `src` order.
    pub layers: Vec<MapLayer>,
    /// The points in all the layers' shapes.
    pub vertices: usize,
    /// A sentence for each file left out, and for each limit reached.
    pub notices: Vec<String>,
}

/// One file's features.
#[derive(Clone, Debug, PartialEq)]
pub struct MapLayer {
    /// The file's name without its folder or ending: `assets/routes.gpx` is `routes`.
    pub name: String,
    /// The file, as the tag wrote it.
    pub src: String,
    pub features: Vec<Feature>,
    /// Where its features lie, or `None` if it has none.
    pub bounds: Option<Bounds>,
}

/// A shape, and the fields it came with, as text.
#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    pub shape: Shape,
    pub fields: Vec<(String, String)>,
}

/// What a feature looks like.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Points(Vec<LonLat>),
    /// Each line has at least two points.
    Lines(Vec<Vec<LonLat>>),
    /// Each polygon is its rings, the first one outer and any others holes. Each ring has at
    /// least three points.
    Polygons(Vec<Vec<Vec<LonLat>>>),
}

/// A place, in degrees: longitude east and latitude north.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LonLat {
    pub lon: f64,
    pub lat: f64,
}

/// The smallest box, in degrees, that holds a layer's features.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

/// Why a file was left out.
#[derive(Debug, PartialEq)]
enum LeftOut {
    Outside,
    NotThatKind,
    TooLarge,
    NoLatLon,
    /// Its points would take the map over [`MAP_MOST_VERTICES`].
    OverBudget,
}

/// The points a file has taken, and how many it may.
struct Count {
    taken: usize,
    most: usize,
}

impl Count {
    /// Takes `n` more points, unless that goes over the most, when reading stops.
    fn take(&mut self, n: usize) -> Result<(), LeftOut> {
        self.taken = self.taken.saturating_add(n);
        if self.taken > self.most { Err(LeftOut::OverBudget) } else { Ok(()) }
    }
}

/// The map data in the files `srcs` names, in order: a layer for each, as far as the limits
/// allow. A file that can't be shown is left out with a sentence saying why, and so is a file
/// whose points would take the map over [`MAP_MOST_VERTICES`], whole, with every file after it.
pub fn read_map_data(files: &dyn TalkFiles, srcs: &[String]) -> MapData {
    let mut data = MapData::default();
    if srcs.is_empty() {
        data.notices.push(MAP_NO_DATA.to_string());
        return data;
    }
    for src in srcs.iter().take(MAP_MOST_FILES) {
        match read_layer(files, src, MAP_MOST_VERTICES - data.vertices) {
            Ok((layer, vertices)) => {
                data.layers.push(layer);
                data.vertices += vertices;
            }
            Err(LeftOut::OverBudget) => {
                data.notices.push(MAP_TOO_MANY_VERTICES.to_string());
                break;
            }
            Err(LeftOut::Outside) => data.notices.push(map_outside(src)),
            Err(LeftOut::NotThatKind) => data.notices.push(map_not_that_kind(src)),
            Err(LeftOut::TooLarge) => data.notices.push(map_too_large(src)),
            Err(LeftOut::NoLatLon) => data.notices.push(map_no_lat_lon(src)),
        }
    }
    if srcs.len() > MAP_MOST_FILES {
        data.notices.push(MAP_TOO_MANY_FILES.to_string());
    }
    data
}

/// The kinds of file a map reads.
#[derive(Clone, Copy)]
enum Kind {
    GeoJson,
    Gpx,
    Csv,
}

/// The layer in the file `src`, and the points in it, which may be at most `left`.
fn read_layer(files: &dyn TalkFiles, src: &str, left: usize) -> Result<(MapLayer, usize), LeftOut> {
    // Only a plain path into `assets/`: never one out of the talk, nor a web address.
    let path = normalise(src).filter(|path| path.len() <= MAX_ASSET_PATH_BYTES && asset_path_allowed(path)).ok_or(LeftOut::Outside)?;
    let file = path.rsplit_once('/').map_or(path.as_str(), |(_, file)| file);
    let (stem, ending) = file.rsplit_once('.').ok_or(LeftOut::NotThatKind)?;
    let kind = match ending.to_ascii_lowercase().as_str() {
        "geojson" => Kind::GeoJson,
        "gpx" => Kind::Gpx,
        "csv" => Kind::Csv,
        _ => return Err(LeftOut::NotThatKind),
    };
    // Told by its length before it's read, where the files can say; and held to it as it's read.
    if files.len(&path).is_some_and(|len| len > MAP_MOST_BYTES) {
        return Err(LeftOut::TooLarge);
    }
    let reader = files.open(&path).ok_or(LeftOut::Outside)?;
    let mut bytes = Vec::new();
    reader.take(MAP_MOST_BYTES + 1).read_to_end(&mut bytes).map_err(|_| LeftOut::Outside)?;
    if bytes.len() as u64 > MAP_MOST_BYTES {
        return Err(LeftOut::TooLarge);
    }
    let mut count = Count { taken: 0, most: left };
    let features = match kind {
        Kind::GeoJson => read_geojson(&bytes, &mut count)?,
        Kind::Gpx => read_gpx(&bytes, &mut count)?,
        Kind::Csv => read_csv(&bytes, &mut count)?,
    };
    let bounds = bounds_of(&features);
    Ok((MapLayer { name: stem.to_string(), src: src.to_string(), features, bounds }, count.taken))
}

/// `lon` and `lat` as a place, if they're numbers on the globe: anything else makes the file not
/// the kind its name says.
fn place(lon: f64, lat: f64) -> Result<LonLat, LeftOut> {
    if (-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat) { Ok(LonLat { lon, lat }) } else { Err(LeftOut::NotThatKind) }
}

/// Where `features` lie, or `None` if they have no points.
fn bounds_of(features: &[Feature]) -> Option<Bounds> {
    let mut bounds: Option<Bounds> = None;
    let mut add = |point: &LonLat| {
        let b = bounds.get_or_insert(Bounds { west: point.lon, south: point.lat, east: point.lon, north: point.lat });
        b.west = b.west.min(point.lon);
        b.east = b.east.max(point.lon);
        b.south = b.south.min(point.lat);
        b.north = b.north.max(point.lat);
    };
    for feature in features {
        match &feature.shape {
            Shape::Points(points) => points.iter().for_each(&mut add),
            Shape::Lines(lines) => lines.iter().flatten().for_each(&mut add),
            Shape::Polygons(polygons) => polygons.iter().flatten().flatten().for_each(&mut add),
        }
    }
    bounds
}

// GeoJSON.

/// Whether `bytes` nest their arrays and objects no deeper than [`MOST_DEPTH`], counting only
/// brackets outside strings. Asked before they're read as JSON, which goes deeper by recursion.
fn shallow(bytes: &[u8]) -> bool {
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    for &byte in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > MOST_DEPTH {
                    return false;
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    true
}

fn type_of(value: &Value) -> Result<&str, LeftOut> {
    value.get("type").and_then(Value::as_str).ok_or(LeftOut::NotThatKind)
}

/// The features of a GeoJSON file: a feature collection, one feature, or a bare geometry.
fn read_geojson(bytes: &[u8], count: &mut Count) -> Result<Vec<Feature>, LeftOut> {
    if !shallow(bytes) {
        return Err(LeftOut::NotThatKind);
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|_| LeftOut::NotThatKind)?;
    let mut features = Vec::new();
    match type_of(&value)? {
        "FeatureCollection" => {
            let list = value.get("features").and_then(Value::as_array).ok_or(LeftOut::NotThatKind)?;
            for feature in list {
                if type_of(feature)? != "Feature" {
                    return Err(LeftOut::NotThatKind);
                }
                read_feature(feature, count, &mut features)?;
            }
        }
        "Feature" => read_feature(&value, count, &mut features)?,
        _ => {
            let mut parts = Parts::default();
            read_geometry(&value, count, &mut parts)?;
            parts.into_features(&[], &mut features);
        }
    }
    Ok(features)
}

/// A feature's shapes, sorted by kind.
#[derive(Default)]
struct Parts {
    points: Vec<LonLat>,
    lines: Vec<Vec<LonLat>>,
    polygons: Vec<Vec<Vec<LonLat>>>,
}

impl Parts {
    /// A feature for each kind of shape there is, each with `fields`.
    fn into_features(self, fields: &[(String, String)], out: &mut Vec<Feature>) {
        let shapes = [
            (!self.points.is_empty()).then_some(Shape::Points(self.points)),
            (!self.lines.is_empty()).then_some(Shape::Lines(self.lines)),
            (!self.polygons.is_empty()).then_some(Shape::Polygons(self.polygons)),
        ];
        out.extend(shapes.into_iter().flatten().map(|shape| Feature { shape, fields: fields.to_vec() }));
    }
}

fn read_feature(value: &Value, count: &mut Count, out: &mut Vec<Feature>) -> Result<(), LeftOut> {
    let fields: Vec<(String, String)> = match value.get("properties") {
        Some(Value::Object(properties)) => {
            properties.iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| (key.clone(), as_text(value))).collect()
        }
        _ => Vec::new(),
    };
    match value.get("geometry") {
        None | Some(Value::Null) => Ok(()),
        Some(geometry) => {
            let mut parts = Parts::default();
            read_geometry(geometry, count, &mut parts)?;
            parts.into_features(&fields, out);
            Ok(())
        }
    }
}

/// A property as text: a number as written, `true` or `false`, and an object or array as compact
/// JSON.
fn as_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn coordinates(value: &Value) -> Result<&Vec<Value>, LeftOut> {
    value.get("coordinates").and_then(Value::as_array).ok_or(LeftOut::NotThatKind)
}

fn list(value: &Value) -> Result<&Vec<Value>, LeftOut> {
    value.as_array().ok_or(LeftOut::NotThatKind)
}

/// A GeoJSON position: longitude, latitude, and any height, which is left out.
fn position(value: &Value) -> Result<LonLat, LeftOut> {
    match list(value)?.as_slice() {
        [lon, lat, ..] => place(lon.as_f64().ok_or(LeftOut::NotThatKind)?, lat.as_f64().ok_or(LeftOut::NotThatKind)?),
        _ => Err(LeftOut::NotThatKind),
    }
}

fn positions(value: &Value) -> Result<Vec<LonLat>, LeftOut> {
    list(value)?.iter().map(position).collect()
}

/// A line, if it has at least two points: one of fewer is skipped.
fn line(value: &Value, count: &mut Count) -> Result<Option<Vec<LonLat>>, LeftOut> {
    let points = positions(value)?;
    if points.len() < 2 {
        return Ok(None);
    }
    count.take(points.len())?;
    Ok(Some(points))
}

/// A polygon's rings, leaving out any of fewer than three points; and if that's its outer ring,
/// the whole polygon.
fn polygon(value: &Value, count: &mut Count) -> Result<Option<Vec<Vec<LonLat>>>, LeftOut> {
    let mut rings = Vec::new();
    for (index, ring) in list(value)?.iter().enumerate() {
        let points = positions(ring)?;
        if points.len() >= 3 {
            rings.push(points);
        } else if index == 0 {
            return Ok(None);
        }
    }
    if rings.is_empty() {
        return Ok(None);
    }
    count.take(rings.iter().map(Vec::len).sum())?;
    Ok(Some(rings))
}

fn read_geometry(value: &Value, count: &mut Count, parts: &mut Parts) -> Result<(), LeftOut> {
    match type_of(value)? {
        "Point" => {
            // An empty point is no point.
            if !coordinates(value)?.is_empty() {
                let point = position(value.get("coordinates").ok_or(LeftOut::NotThatKind)?)?;
                count.take(1)?;
                parts.points.push(point);
            }
        }
        "MultiPoint" => {
            let points = positions(value.get("coordinates").ok_or(LeftOut::NotThatKind)?)?;
            count.take(points.len())?;
            parts.points.extend(points);
        }
        "LineString" => {
            coordinates(value)?;
            parts.lines.extend(line(&value["coordinates"], count)?);
        }
        "MultiLineString" => {
            for each in coordinates(value)? {
                parts.lines.extend(line(each, count)?);
            }
        }
        "Polygon" => {
            coordinates(value)?;
            parts.polygons.extend(polygon(&value["coordinates"], count)?);
        }
        "MultiPolygon" => {
            for each in coordinates(value)? {
                parts.polygons.extend(polygon(each, count)?);
            }
        }
        "GeometryCollection" => {
            for geometry in value.get("geometries").and_then(Value::as_array).ok_or(LeftOut::NotThatKind)? {
                read_geometry(geometry, count, parts)?;
            }
        }
        _ => return Err(LeftOut::NotThatKind),
    }
    Ok(())
}

// GPX.

/// What a GPX element being read becomes.
enum Item {
    Waypoint(LonLat),
    /// A track's segments, and the one being read.
    Track(Vec<Vec<LonLat>>, Option<Vec<LonLat>>),
    Route(Vec<LonLat>),
}

/// An item being read: what it is, how deep it starts, and its fields so far.
struct Open {
    item: Item,
    depth: usize,
    fields: Vec<(String, String)>,
}

/// The point a GPX element's `lat` and `lon` give: one without them isn't GPX.
fn gpx_point(element: &BytesStart) -> Result<LonLat, LeftOut> {
    let number = |name: &str| -> Result<f64, LeftOut> {
        let attribute = element.try_get_attribute(name).ok().flatten().ok_or(LeftOut::NotThatKind)?;
        let text = std::str::from_utf8(&attribute.value).map_err(|_| LeftOut::NotThatKind)?;
        text.trim().parse::<f64>().ok().filter(|n| n.is_finite()).ok_or(LeftOut::NotThatKind)
    };
    place(number("lon")?, number("lat")?)
}

/// The features of a GPX file: a line for each track, of all its segments, and each route, and a
/// point for each waypoint, each with its `name`, `desc` and `type`. A document type, which could
/// bring in other files or define entities, makes it not GPX; and only XML's own entities are
/// read.
fn read_gpx(bytes: &[u8], count: &mut Count) -> Result<Vec<Feature>, LeftOut> {
    let text = std::str::from_utf8(bytes).map_err(|_| LeftOut::NotThatKind)?;
    let mut reader = Reader::from_str(text);
    let mut features = Vec::new();
    let mut depth = 0usize;
    let mut has_root = false;
    let mut open: Option<Open> = None;
    // A field being read: its name, how deep it is, and its text so far.
    let mut field: Option<(String, usize, String)> = None;
    loop {
        let event = reader.read_event().map_err(|_| LeftOut::NotThatKind)?;
        let (element, ends) = match event {
            Event::Start(element) => (element, false),
            Event::Empty(element) => (element, true),
            Event::End(element) => {
                ended(element.local_name().as_ref(), depth, &mut open, &mut field, &mut features);
                depth = depth.saturating_sub(1);
                continue;
            }
            Event::Text(words) => {
                if let Some((_, _, text)) = &mut field {
                    text.push_str(&words.decode().map_err(|_| LeftOut::NotThatKind)?);
                }
                continue;
            }
            Event::CData(words) => {
                if let Some((_, _, text)) = &mut field {
                    text.push_str(&words.decode().map_err(|_| LeftOut::NotThatKind)?);
                }
                continue;
            }
            Event::GeneralRef(reference) => {
                let resolved = match reference.resolve_char_ref().map_err(|_| LeftOut::NotThatKind)? {
                    Some(character) => character.to_string(),
                    None => {
                        let name = reference.decode().map_err(|_| LeftOut::NotThatKind)?;
                        quick_xml::escape::resolve_predefined_entity(&name).ok_or(LeftOut::NotThatKind)?.to_string()
                    }
                };
                if let Some((_, _, text)) = &mut field {
                    text.push_str(&resolved);
                }
                continue;
            }
            Event::DocType(_) => return Err(LeftOut::NotThatKind),
            Event::Eof => break,
            _ => continue,
        };
        depth += 1;
        let name = element.local_name();
        let name = name.as_ref();
        if depth == 1 {
            if name != b"gpx" || has_root {
                return Err(LeftOut::NotThatKind);
            }
            has_root = true;
        }
        match &mut open {
            None if depth == 2 => {
                let item = match name {
                    b"wpt" => {
                        let point = gpx_point(&element)?;
                        count.take(1)?;
                        Some(Item::Waypoint(point))
                    }
                    b"trk" => Some(Item::Track(Vec::new(), None)),
                    b"rte" => Some(Item::Route(Vec::new())),
                    _ => None,
                };
                open = item.map(|item| Open { item, depth, fields: Vec::new() });
            }
            Some(Open { item, depth: at, .. }) => {
                let child = depth == *at + 1;
                match (item, name) {
                    (_, b"name" | b"desc" | b"type") if child && field.is_none() => {
                        field = Some((String::from_utf8_lossy(name).into_owned(), depth, String::new()));
                    }
                    (Item::Track(_, segment @ None), b"trkseg") if child => *segment = Some(Vec::new()),
                    (Item::Track(_, Some(segment)), b"trkpt") if depth == *at + 2 => {
                        segment.push(gpx_point(&element)?);
                        count.take(1)?;
                    }
                    (Item::Route(points), b"rtept") if child => {
                        points.push(gpx_point(&element)?);
                        count.take(1)?;
                    }
                    _ => {}
                }
            }
            None => {}
        }
        if ends {
            ended(name, depth, &mut open, &mut field, &mut features);
            depth -= 1;
        }
    }
    if has_root { Ok(features) } else { Err(LeftOut::NotThatKind) }
}

/// What ends with the element `name` at `depth`: a field, a track's segment, or an item, which
/// becomes a feature if it has a shape.
fn ended(name: &[u8], depth: usize, open: &mut Option<Open>, field: &mut Option<(String, usize, String)>, features: &mut Vec<Feature>) {
    if field.as_ref().is_some_and(|(_, at, _)| *at == depth) {
        let (key, _, text) = field.take().expect("asked above");
        if let Some(open) = open {
            open.fields.push((key, text.trim().to_string()));
        }
        return;
    }
    let Some(Open { item, depth: at, .. }) = open else {
        return;
    };
    if let (Item::Track(lines, segment), b"trkseg") = (&mut *item, name)
        && depth == *at + 1
    {
        lines.extend(segment.take().filter(|segment| segment.len() >= 2));
        return;
    }
    if depth != *at {
        return;
    }
    let Some(Open { item, fields, .. }) = open.take() else {
        return;
    };
    let shape = match item {
        Item::Waypoint(point) => Some(Shape::Points(vec![point])),
        Item::Track(lines, _) => (!lines.is_empty()).then_some(Shape::Lines(lines)),
        Item::Route(points) => (points.len() >= 2).then(|| Shape::Lines(vec![points])),
    };
    features.extend(shape.map(|shape| Feature { shape, fields }));
}

// CSV.

/// A CSV cell as a number, if it's a finite one.
fn number(cell: &str) -> Option<f64> {
    cell.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

/// The features of a CSV file: a point for each row, from its `lat` and `lon` columns, whatever
/// their case, or `latitude` and `longitude`, or `lng`. Every other column is a field. A row whose
/// latitude or longitude isn't a number is skipped.
fn read_csv(bytes: &[u8], count: &mut Count) -> Result<Vec<Feature>, LeftOut> {
    let text = std::str::from_utf8(bytes).map_err(|_| LeftOut::NotThatKind)?;
    let mut records = CsvRecords::new(text, MOST_COLUMNS);
    let header = match records.next() {
        None => return Err(LeftOut::NoLatLon),
        Some(record) => record.map_err(|_| LeftOut::NotThatKind)?,
    };
    let column = |names: &[&str]| header.iter().position(|title| names.iter().any(|name| title.eq_ignore_ascii_case(name)));
    let (Some(lat), Some(lon)) = (column(&["lat", "latitude"]), column(&["lon", "lng", "longitude"])) else {
        return Err(LeftOut::NoLatLon);
    };
    let mut features = Vec::new();
    for record in records {
        let row = record.map_err(|_| LeftOut::NotThatKind)?;
        let (Some(y), Some(x)) = (row.get(lat).map(String::as_str).and_then(number), row.get(lon).map(String::as_str).and_then(number)) else {
            continue;
        };
        let point = place(x, y)?;
        count.take(1)?;
        let fields = header
            .iter()
            .zip(&row)
            .enumerate()
            .filter(|(index, _)| *index != lat && *index != lon)
            .map(|(_, (title, cell))| (title.clone(), cell.clone()))
            .collect();
        features.push(Feature { shape: Shape::Points(vec![point]), fields });
    }
    Ok(features)
}
