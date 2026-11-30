//! Reading a map's data: the GeoJSON, GPX and CSV files its `src` names, held to its limits.

use std::cell::Cell;
use std::fmt;
use std::io::Read as _;
use std::sync::Arc;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;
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
    /// The points read from all the layers' files, counted as they're read, whether or not the
    /// shape each belongs to was kept: what [`MAP_MOST_VERTICES`] holds the map to.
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

/// A shape, and the fields it came with, as text, in the file's order. A field's name is
/// shared by every feature in the file that has it, so that a file of many rows doesn't hold
/// its column titles over and over.
#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    pub shape: Shape,
    pub fields: Vec<(Arc<str>, String)>,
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

/// The points a file has read, every one counted whether or not its shape is kept, and how
/// many it may.
struct Count {
    taken: Cell<usize>,
    most: usize,
}

impl Count {
    /// Takes `n` more points, unless that goes over the most, when reading stops.
    fn take(&self, n: usize) -> Result<(), LeftOut> {
        self.taken.set(self.taken.get().saturating_add(n));
        if self.over() { Err(LeftOut::OverBudget) } else { Ok(()) }
    }

    fn over(&self) -> bool {
        self.taken.get() > self.most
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
    let count = Count { taken: Cell::new(0), most: left };
    let features = match kind {
        Kind::GeoJson => read_geojson(&bytes, &count)?,
        Kind::Gpx => read_gpx(&bytes, &count)?,
        Kind::Csv => read_csv(&bytes, &count)?,
    };
    let bounds = bounds_of(&features);
    Ok((MapLayer { name: stem.to_string(), src: src.to_string(), features, bounds }, count.taken.get()))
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

/// The features of a GeoJSON file: a feature collection, one feature, or a bare geometry. It's
/// read as it goes, never whole into memory first: each position is counted as it's read, and
/// reading stops the moment there are more than the file may have.
fn read_geojson(bytes: &[u8], count: &Count) -> Result<Vec<Feature>, LeftOut> {
    if !shallow(bytes) {
        return Err(LeftOut::NotThatKind);
    }
    let mut json = serde_json::Deserializer::from_slice(bytes);
    let why = |_| if count.over() { LeftOut::OverBudget } else { LeftOut::NotThatKind };
    let node = NodeSeed(count).deserialize(&mut json).map_err(why)?;
    json.end().map_err(why)?;
    let mut features = Vec::new();
    match node.kind.as_deref() {
        Some("FeatureCollection") => {
            for feature in node.features.ok_or(LeftOut::NotThatKind)? {
                if feature.kind.as_deref() != Some("Feature") {
                    return Err(LeftOut::NotThatKind);
                }
                feature_of(feature, &mut features)?;
            }
        }
        Some("Feature") => feature_of(node, &mut features)?,
        Some(_) => {
            let mut parts = Parts::default();
            geometry_of(node, &mut parts)?;
            parts.into_features(&[], &mut features);
        }
        None => return Err(LeftOut::NotThatKind),
    }
    Ok(features)
}

/// A GeoJSON object as it was read: only the members a map uses. Any other is passed over
/// without being kept.
#[derive(Default)]
struct Node {
    kind: Option<String>,
    features: Option<Vec<Node>>,
    /// `Some(None)` for a `null` geometry.
    geometry: Option<Option<Box<Node>>>,
    properties: Fields,
    coordinates: Option<Coords>,
    geometries: Option<Vec<Node>>,
}

type Fields = Vec<(Arc<str>, String)>;

/// A geometry's coordinates as they nest, each position checked and counted as it's read.
enum Coords {
    Position(LonLat),
    List(Vec<Coords>),
}

/// Reading a [`Node`], counting its positions in the count.
struct NodeSeed<'c>(&'c Count);

impl<'de> DeserializeSeed<'de> for NodeSeed<'_> {
    type Value = Node;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Node, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for NodeSeed<'_> {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a GeoJSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let mut node = Node::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "type" => node.kind = Some(map.next_value()?),
                "features" => node.features = Some(map.next_value_seed(NodesSeed(self.0))?),
                "geometries" => node.geometries = Some(map.next_value_seed(NodesSeed(self.0))?),
                "geometry" => node.geometry = Some(map.next_value_seed(GeometrySeed(self.0))?),
                "coordinates" => node.coordinates = Some(map.next_value_seed(CoordsSeed(self.0))?),
                "properties" => node.properties = map.next_value_seed(FieldsSeed)?,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(node)
    }
}

/// Reading a list of [`Node`]s.
struct NodesSeed<'c>(&'c Count);

impl<'de> DeserializeSeed<'de> for NodesSeed<'_> {
    type Value = Vec<Node>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Vec<Node>, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for NodesSeed<'_> {
    type Value = Vec<Node>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a list of GeoJSON objects")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<Node>, A::Error> {
        let mut nodes = Vec::new();
        while let Some(node) = seq.next_element_seed(NodeSeed(self.0))? {
            nodes.push(node);
        }
        Ok(nodes)
    }
}

/// Reading a feature's geometry, which may be `null`.
struct GeometrySeed<'c>(&'c Count);

impl<'de> DeserializeSeed<'de> for GeometrySeed<'_> {
    type Value = Option<Box<Node>>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_option(self)
    }
}

impl<'de> Visitor<'de> for GeometrySeed<'_> {
    type Value = Option<Box<Node>>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a geometry or null")
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        NodeSeed(self.0).deserialize(deserializer).map(|node| Some(Box::new(node)))
    }
}

/// Reading coordinates, at any depth.
struct CoordsSeed<'c>(&'c Count);

impl<'de> DeserializeSeed<'de> for CoordsSeed<'_> {
    type Value = Coords;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Coords, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

/// One thing in a list of coordinates: a number of a position, or a list further in.
enum Element {
    Number(f64),
    Nested(Coords),
}

struct ElementSeed<'c>(&'c Count);

impl<'de> DeserializeSeed<'de> for ElementSeed<'_> {
    type Value = Element;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Element, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for ElementSeed<'_> {
    type Value = Element;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a number or a list of coordinates")
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Element, E> {
        Ok(Element::Number(value))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Element, E> {
        Ok(Element::Number(value as f64))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Element, E> {
        Ok(Element::Number(value as f64))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Element, A::Error> {
        CoordsSeed(self.0).visit_seq(seq).map(Element::Nested)
    }
}

impl<'de> Visitor<'de> for CoordsSeed<'_> {
    type Value = Coords;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("coordinates")
    }

    /// A list of numbers is a position: longitude, latitude, and any height, which is left out.
    /// A list of lists is a list. Nothing else is coordinates.
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Coords, A::Error> {
        let (mut numbers, mut first) = (0usize, [0.0; 2]);
        let mut nested = Vec::new();
        while let Some(element) = seq.next_element_seed(ElementSeed(self.0))? {
            match element {
                Element::Number(number) if nested.is_empty() => {
                    if let Some(slot) = first.get_mut(numbers) {
                        *slot = number;
                    }
                    numbers += 1;
                }
                Element::Nested(coords) if numbers == 0 => nested.push(coords),
                _ => return Err(de::Error::custom("numbers and lists mixed")),
            }
        }
        if numbers == 0 {
            return Ok(Coords::List(nested));
        }
        if numbers < 2 {
            return Err(de::Error::custom("a position of one number"));
        }
        let point = place(first[0], first[1]).map_err(|_| de::Error::custom("off the globe"))?;
        self.0.take(1).map_err(|_| de::Error::custom("over the budget"))?;
        Ok(Coords::Position(point))
    }
}

/// Reading a feature's properties, in the order the file gives them.
struct FieldsSeed;

impl<'de> DeserializeSeed<'de> for FieldsSeed {
    type Value = Fields;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Fields, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for FieldsSeed {
    type Value = Fields;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("properties or null")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Fields, E> {
        Ok(Vec::new())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Fields, A::Error> {
        let mut fields = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            let raw: Box<RawValue> = map.next_value()?;
            if let Some(text) = field_text(raw.get()) {
                fields.push((Arc::from(key), text));
            }
        }
        Ok(fields)
    }
}

/// A property's value as text: a string as it says, a number as written, `true` or `false`, and
/// an object or array as compact JSON, as written. `null` is no value.
fn field_text(raw: &str) -> Option<String> {
    let raw = raw.trim();
    match raw.as_bytes().first() {
        Some(b'"') => serde_json::from_str(raw).ok(),
        _ if raw == "null" => None,
        Some(b'{' | b'[') => Some(compact(raw)),
        _ => Some(raw.to_string()),
    }
}

/// JSON text without the blank space between its parts: strings are left as they are.
fn compact(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in raw.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
        } else if c.is_ascii_whitespace() {
            continue;
        }
        out.push(c);
    }
    out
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
    fn into_features(self, fields: &[(Arc<str>, String)], out: &mut Vec<Feature>) {
        let shapes = [
            (!self.points.is_empty()).then_some(Shape::Points(self.points)),
            (!self.lines.is_empty()).then_some(Shape::Lines(self.lines)),
            (!self.polygons.is_empty()).then_some(Shape::Polygons(self.polygons)),
        ];
        out.extend(shapes.into_iter().flatten().map(|shape| Feature { shape, fields: fields.to_vec() }));
    }
}

/// The features of the GeoJSON feature `node`: none if its geometry is `null`.
fn feature_of(node: Node, out: &mut Vec<Feature>) -> Result<(), LeftOut> {
    if let Some(Some(geometry)) = node.geometry {
        let mut parts = Parts::default();
        geometry_of(*geometry, &mut parts)?;
        parts.into_features(&node.properties, out);
    }
    Ok(())
}

fn list(coords: Coords) -> Result<Vec<Coords>, LeftOut> {
    match coords {
        Coords::List(list) => Ok(list),
        Coords::Position(_) => Err(LeftOut::NotThatKind),
    }
}

fn positions(coords: Coords) -> Result<Vec<LonLat>, LeftOut> {
    list(coords)?
        .into_iter()
        .map(|coords| match coords {
            Coords::Position(point) => Ok(point),
            Coords::List(_) => Err(LeftOut::NotThatKind),
        })
        .collect()
}

/// A line, if it has at least two points: one of fewer is skipped.
fn line(coords: Coords) -> Result<Option<Vec<LonLat>>, LeftOut> {
    let points = positions(coords)?;
    Ok((points.len() >= 2).then_some(points))
}

/// A polygon's rings, leaving out any of fewer than three points; and if that's its outer ring,
/// the whole polygon.
fn polygon(coords: Coords) -> Result<Option<Vec<Vec<LonLat>>>, LeftOut> {
    let mut rings = Vec::new();
    for (index, ring) in list(coords)?.into_iter().enumerate() {
        let points = positions(ring)?;
        if points.len() >= 3 {
            rings.push(points);
        } else if index == 0 {
            return Ok(None);
        }
    }
    Ok((!rings.is_empty()).then_some(rings))
}

fn geometry_of(node: Node, parts: &mut Parts) -> Result<(), LeftOut> {
    let kind = node.kind.ok_or(LeftOut::NotThatKind)?;
    if kind == "GeometryCollection" {
        for geometry in node.geometries.ok_or(LeftOut::NotThatKind)? {
            geometry_of(geometry, parts)?;
        }
        return Ok(());
    }
    let coords = node.coordinates.ok_or(LeftOut::NotThatKind)?;
    match kind.as_str() {
        "Point" => match coords {
            Coords::Position(point) => parts.points.push(point),
            // An empty point is no point.
            Coords::List(list) if list.is_empty() => {}
            Coords::List(_) => return Err(LeftOut::NotThatKind),
        },
        "MultiPoint" => parts.points.extend(positions(coords)?),
        "LineString" => parts.lines.extend(line(coords)?),
        "MultiLineString" => {
            for each in list(coords)? {
                parts.lines.extend(line(each)?);
            }
        }
        "Polygon" => parts.polygons.extend(polygon(coords)?),
        "MultiPolygon" => {
            for each in list(coords)? {
                parts.polygons.extend(polygon(each)?);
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
    fields: Fields,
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
fn read_gpx(bytes: &[u8], count: &Count) -> Result<Vec<Feature>, LeftOut> {
    let text = std::str::from_utf8(bytes).map_err(|_| LeftOut::NotThatKind)?;
    let mut reader = Reader::from_str(text);
    let mut features = Vec::new();
    let mut depth = 0usize;
    let mut has_root = false;
    let mut open: Option<Open> = None;
    // The names of the fields, made once for the whole file.
    let names: [Arc<str>; 3] = ["name", "desc", "type"].map(Arc::from);
    // A field being read: its name, how deep it is, and its text so far.
    let mut field: Option<(Arc<str>, usize, String)> = None;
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
                        let key = names.iter().find(|key| key.as_bytes() == name).expect("one of the three");
                        field = Some((key.clone(), depth, String::new()));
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
fn ended(name: &[u8], depth: usize, open: &mut Option<Open>, field: &mut Option<(Arc<str>, usize, String)>, features: &mut Vec<Feature>) {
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
fn read_csv(bytes: &[u8], count: &Count) -> Result<Vec<Feature>, LeftOut> {
    let text = std::str::from_utf8(bytes).map_err(|_| LeftOut::NotThatKind)?;
    let mut records = CsvRecords::new(text, MOST_COLUMNS);
    let header = match records.next() {
        None => return Err(LeftOut::NoLatLon),
        Some(record) => record.map_err(|_| LeftOut::NotThatKind)?,
    };
    // Each title made once, and shared by every row's fields.
    let titles: Vec<Arc<str>> = header.iter().map(|title| Arc::from(title.as_str())).collect();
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
        let fields = titles
            .iter()
            .zip(row)
            .enumerate()
            .filter(|(index, _)| *index != lat && *index != lon)
            .map(|(_, (title, cell))| (title.clone(), cell))
            .collect();
        features.push(Feature { shape: Shape::Points(vec![point]), fields });
    }
    Ok(features)
}
