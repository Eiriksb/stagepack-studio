//! Reading a vector tile: a Mapbox Vector Tile, version 2.1, which is a protobuf. It's read over
//! its bytes, every length checked against what's left, and held to the tile's limits. Its places
//! are made world units once, as it's read, so that a frame never works them out again.

use std::io::Read as _;

use super::MAP_WORLD;
use super::tiles::TileId;

/// The most bytes a tile may be as stored, zipped or not.
const MOST_STORED: usize = 2 << 20;
/// The most bytes a tile may unzip to.
const MOST_UNZIPPED: usize = 8 << 20;
/// The most layers a tile may have.
const MOST_LAYERS: usize = 64;
/// The most features a tile may have, over all its layers.
const MOST_FEATURES: usize = 100_000;
/// The most points a tile's shapes may have, over all its features.
const MOST_VERTICES: usize = 200_000;
/// The most a tile's layers' keys and values, and the fields each feature keeps its own copy of,
/// may hold: each one's text, and [`FIELD_COST`] more for each.
const MOST_FIELD_BYTES: usize = MOST_UNZIPPED;
/// What each key, value and field is charged, beyond its text, against [`MOST_FIELD_BYTES`].
const FIELD_COST: usize = 32;
/// What a feature, and each of its lines, rings and polygons, is counted as holding in memory
/// beyond its points and fields: its struct and its lists' headers.
const PART_COST: usize = 64;
/// The most numbers a feature's tags may have: two for each field the fields' budget allows.
const MOST_TAGS: usize = MOST_FIELD_BYTES / FIELD_COST * 2;
/// What a point held in memory is counted as: its two numbers.
const VERTEX_BYTES: usize = 16;

/// A tile's layers, in the tile's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VectorTile {
    pub layers: Vec<TileLayer>,
}

/// A layer of a tile, by its name in the tile's scheme: `water`, `transportation`, `place`.
#[derive(Clone, Debug, PartialEq)]
pub struct TileLayer {
    pub name: String,
    pub features: Vec<TileFeature>,
}

/// A shape of a layer, and its fields, in the tile's order.
#[derive(Clone, Debug, PartialEq)]
pub struct TileFeature {
    pub shape: TileShape,
    pub fields: Vec<(String, TileValue)>,
}

/// What a feature looks like, in world units at zoom 0, as [`super::to_world`] gives them.
#[derive(Clone, Debug, PartialEq)]
pub enum TileShape {
    Points(Vec<(f64, f64)>),
    /// Each line has at least two points.
    Lines(Vec<Vec<(f64, f64)>>),
    /// Each polygon is its rings, the first one outer and any others holes. Each ring has at
    /// least three points, and isn't closed by repeating its first.
    Polygons(Vec<Vec<Vec<(f64, f64)>>>),
}

/// A polygon's rings, the first one outer.
type Polygon = Vec<Vec<(f64, f64)>>;

/// A field's value.
#[derive(Clone, Debug, PartialEq)]
pub enum TileValue {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// Why a tile can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileUnread {
    /// It's over 2 MB as stored, or unzips past 8 MB.
    TooLarge,
    /// It holds more than a tile may: layers, features, points or fields.
    TooMuch,
    /// It isn't a vector tile.
    NotATile,
}

impl VectorTile {
    /// What it's counted as holding in memory: its points at 16 bytes each; its fields' names
    /// and text, and [`FIELD_COST`] more for each field; and [`PART_COST`] for each feature and
    /// each of its lines, rings and polygons, for what holding them takes.
    pub fn held_bytes(&self) -> usize {
        let mut bytes = 0usize;
        for feature in self.layers.iter().flat_map(|layer| &layer.features) {
            let (vertices, parts) = match &feature.shape {
                TileShape::Points(points) => (points.len(), 0),
                TileShape::Lines(lines) => (lines.iter().map(Vec::len).sum(), lines.len()),
                TileShape::Polygons(polygons) => {
                    (polygons.iter().flatten().map(Vec::len).sum(), polygons.len() + polygons.iter().map(Vec::len).sum::<usize>())
                }
            };
            bytes += vertices * VERTEX_BYTES + (1 + parts) * PART_COST;
            bytes += feature.fields.iter().map(|(name, value)| name.len() + text_len(value) + FIELD_COST).sum::<usize>();
        }
        bytes
    }
}

fn text_len(value: &TileValue) -> usize {
    match value {
        TileValue::Text(text) => text.len(),
        TileValue::Number(_) | TileValue::Bool(_) => 0,
    }
}

/// The tile `id`, from its bytes: unzipped first if they're gzipped, and refused if they're over
/// 2 MB, unzip past 8 MB, or hold more than 64 layers, 100,000 features or 200,000 points. A
/// feature of no shape a tile has, or with none, is passed over, as is a layer of extent 0.
pub fn read_tile(bytes: &[u8], id: TileId) -> Result<VectorTile, TileUnread> {
    if bytes.len() > MOST_STORED {
        return Err(TileUnread::TooLarge);
    }
    let unzipped;
    let bytes = if is_gzip(bytes) {
        unzipped = gunzip(bytes, MOST_UNZIPPED).map_err(|too_large| if too_large { TileUnread::TooLarge } else { TileUnread::NotATile })?;
        &unzipped[..]
    } else {
        bytes
    };
    let mut count = Count::default();
    let mut layers = Vec::new();
    let mut tile = Proto::new(bytes);
    while let Some((number, wire)) = tile.field()? {
        if let (3, Wire::Bytes(layer)) = (number, wire) {
            count.layers += 1;
            if count.layers > MOST_LAYERS {
                return Err(TileUnread::TooMuch);
            }
            if let Some(layer) = read_layer(layer, id, &mut count)? {
                layers.push(layer);
            }
        }
    }
    Ok(VectorTile { layers })
}

/// Whether `bytes` start as gzip does.
pub(super) fn is_gzip(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b])
}

/// `bytes` unzipped, if they unzip whole to at most `most` bytes. `Err(true)` if they'd be more,
/// and `Err(false)` if they aren't gzip or end early.
pub(super) fn gunzip(bytes: &[u8], most: usize) -> Result<Vec<u8>, bool> {
    let mut out = Vec::new();
    let decoder = flate2::read::GzDecoder::new(bytes);
    decoder.take(most as u64 + 1).read_to_end(&mut out).map_err(|_| false)?;
    if out.len() > most { Err(true) } else { Ok(out) }
}

/// What a tile has read so far, against what it may.
#[derive(Default)]
struct Count {
    layers: usize,
    features: usize,
    vertices: usize,
    field_bytes: usize,
}

impl Count {
    /// Charges a key, value or field of `text` bytes, about to be kept, to the fields' budget.
    fn take_fields(&mut self, text: usize) -> Result<(), TileUnread> {
        self.field_bytes = self.field_bytes.saturating_add(text + FIELD_COST);
        if self.field_bytes > MOST_FIELD_BYTES { Err(TileUnread::TooMuch) } else { Ok(()) }
    }
}

/// A layer's parts, found before its features are read, as its extent may come after them.
fn read_layer(bytes: &[u8], id: TileId, count: &mut Count) -> Result<Option<TileLayer>, TileUnread> {
    let mut name = String::new();
    let mut features = Vec::new();
    let mut keys = Vec::new();
    let mut values = Vec::new();
    let mut extent = 4096u64;
    let mut layer = Proto::new(bytes);
    while let Some((number, wire)) = layer.field()? {
        match (number, wire) {
            (1, Wire::Bytes(text)) => name = String::from_utf8_lossy(text).into_owned(),
            (2, Wire::Bytes(feature)) => {
                count.features += 1;
                if count.features > MOST_FEATURES {
                    return Err(TileUnread::TooMuch);
                }
                features.push(feature);
            }
            (3, Wire::Bytes(text)) => {
                count.take_fields(text.len())?;
                keys.push(String::from_utf8_lossy(text).into_owned());
            }
            (4, Wire::Bytes(value)) => {
                let value = read_value(value)?;
                count.take_fields(text_len(&value))?;
                values.push(value);
            }
            (5, Wire::Varint(n)) => extent = n,
            _ => {}
        }
    }
    if extent == 0 {
        return Ok(None);
    }
    let place = Place::new(id, extent as f64);
    let mut read = Vec::new();
    for feature in features {
        if let Some(feature) = read_feature(feature, &keys, &values, &place, count)? {
            read.push(feature);
        }
    }
    Ok(Some(TileLayer { name, features: read }))
}

fn read_value(bytes: &[u8]) -> Result<TileValue, TileUnread> {
    let mut value = TileValue::Text(String::new());
    let mut message = Proto::new(bytes);
    while let Some((number, wire)) = message.field()? {
        value = match (number, wire) {
            (1, Wire::Bytes(text)) => TileValue::Text(String::from_utf8_lossy(text).into_owned()),
            (2, Wire::Fixed32(bits)) => TileValue::Number(f64::from(f32::from_bits(bits))),
            (3, Wire::Fixed64(bits)) => TileValue::Number(f64::from_bits(bits)),
            (4, Wire::Varint(n)) => TileValue::Number(n as i64 as f64),
            (5, Wire::Varint(n)) => TileValue::Number(n as f64),
            (6, Wire::Varint(n)) => TileValue::Number(unzigzag(n) as f64),
            (7, Wire::Varint(n)) => TileValue::Bool(n != 0),
            _ => continue,
        };
    }
    Ok(value)
}

/// Where a tile's points lie in the world: the tile's own corner and size, and its extent.
struct Place {
    left: f64,
    top: f64,
    /// World units in one of the tile's own.
    unit: f64,
}

impl Place {
    fn new(id: TileId, extent: f64) -> Place {
        let size = MAP_WORLD / f64::from(id.z).exp2();
        Place { left: f64::from(id.x) * size, top: f64::from(id.y) * size, unit: size / extent }
    }

    fn world(&self, (x, y): (i64, i64)) -> (f64, f64) {
        (self.left + x as f64 * self.unit, self.top + y as f64 * self.unit)
    }
}

fn read_feature(bytes: &[u8], keys: &[String], values: &[TileValue], place: &Place, count: &mut Count) -> Result<Option<TileFeature>, TileUnread> {
    let mut tags: Vec<u32> = Vec::new();
    let mut kind = 0;
    let mut geometry: Vec<u32> = Vec::new();
    let mut feature = Proto::new(bytes);
    while let Some((number, wire)) = feature.field()? {
        match (number, wire) {
            (2, wire) => packed_into(wire, &mut tags, MOST_TAGS)?,
            (3, Wire::Varint(n)) => kind = n,
            // Each point takes at least two numbers and its command a share of one more: a
            // geometry of more than four for each point a tile may have is more than it may.
            (4, wire) => packed_into(wire, &mut geometry, 4 * MOST_VERTICES)?,
            _ => {}
        }
    }
    if !tags.len().is_multiple_of(2) {
        return Err(TileUnread::NotATile);
    }
    let parts = read_geometry(&geometry, count)?;
    let shape = match kind {
        1 => {
            let points: Vec<(f64, f64)> = parts.iter().flat_map(|part| &part.points).map(|&point| place.world(point)).collect();
            (!points.is_empty()).then_some(TileShape::Points(points))
        }
        2 => {
            let lines: Vec<Vec<(f64, f64)>> =
                parts.iter().filter(|part| part.points.len() >= 2).map(|part| part.points.iter().map(|&point| place.world(point)).collect()).collect();
            (!lines.is_empty()).then_some(TileShape::Lines(lines))
        }
        3 => polygons(&parts, place).map(TileShape::Polygons),
        _ => None,
    };
    let Some(shape) = shape else {
        return Ok(None);
    };
    let mut fields = Vec::new();
    for &[key, value] in tags.as_chunks::<2>().0 {
        let key = keys.get(key as usize).ok_or(TileUnread::NotATile)?;
        let value = values.get(value as usize).ok_or(TileUnread::NotATile)?;
        count.take_fields(key.len() + text_len(value))?;
        fields.push((key.clone(), value.clone()));
    }
    Ok(Some(TileFeature { shape, fields }))
}

/// A run of points from a MoveTo, in the tile's own units.
struct Part {
    points: Vec<(i64, i64)>,
}

const MOVE_TO: u32 = 1;
const LINE_TO: u32 = 2;
const CLOSE_PATH: u32 = 7;

/// The runs of points `geometry`'s commands draw, each from a MoveTo. A command of no kind, a
/// count that's 0 or more than what's left, a LineTo before any MoveTo, or a ClosePath of a
/// count but 1 is no tile's. The points are counted against the tile's most before they're read.
fn read_geometry(geometry: &[u32], count: &mut Count) -> Result<Vec<Part>, TileUnread> {
    let mut parts: Vec<Part> = Vec::new();
    let (mut x, mut y) = (0i64, 0i64);
    let mut at = 0;
    while at < geometry.len() {
        let command = geometry[at];
        at += 1;
        let (kind, times) = (command & 7, (command >> 3) as usize);
        match kind {
            MOVE_TO | LINE_TO => {
                let left = geometry.len() - at;
                if times == 0 || times > left / 2 {
                    return Err(TileUnread::NotATile);
                }
                count.vertices += times;
                if count.vertices > MOST_VERTICES {
                    return Err(TileUnread::TooMuch);
                }
                for _ in 0..times {
                    x += unzigzag(u64::from(geometry[at]));
                    y += unzigzag(u64::from(geometry[at + 1]));
                    at += 2;
                    if kind == MOVE_TO {
                        parts.push(Part { points: vec![(x, y)] });
                    } else {
                        parts.last_mut().ok_or(TileUnread::NotATile)?.points.push((x, y));
                    }
                }
            }
            CLOSE_PATH if times == 1 && !parts.is_empty() => {}
            _ => return Err(TileUnread::NotATile),
        }
    }
    Ok(parts)
}

/// The polygons `parts` make as a tile's rings: each ring of positive area, as y runs down, is
/// outer and starts a polygon, and each of negative area is a hole in the one before. A ring of
/// fewer than three points or no area, or a hole before any outer ring, is left out.
fn polygons(parts: &[Part], place: &Place) -> Option<Vec<Polygon>> {
    let mut polygons: Vec<Polygon> = Vec::new();
    for part in parts.iter().filter(|part| part.points.len() >= 3) {
        let points = &part.points;
        let area: i128 = (0..points.len())
            .map(|at| {
                let (a, b) = (points[at], points[(at + 1) % points.len()]);
                i128::from(a.0) * i128::from(b.1) - i128::from(b.0) * i128::from(a.1)
            })
            .sum();
        let ring: Vec<(f64, f64)> = points.iter().map(|&point| place.world(point)).collect();
        if area > 0 {
            polygons.push(vec![ring]);
        } else if area < 0
            && let Some(polygon) = polygons.last_mut()
        {
            polygon.push(ring);
        }
    }
    (!polygons.is_empty()).then_some(polygons)
}

fn unzigzag(n: u64) -> i64 {
    (n >> 1) as i64 ^ -((n & 1) as i64)
}

/// A protobuf field's value, as its wire type gives it.
enum Wire<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

/// `wire`, a packed list of whole numbers or a single one, added to `into`: each must fit in 32
/// bits, and `into` may come to hold at most `most`.
fn packed_into(wire: Wire<'_>, into: &mut Vec<u32>, most: usize) -> Result<(), TileUnread> {
    let mut push = |n: u64| {
        let n = u32::try_from(n).map_err(|_| TileUnread::NotATile)?;
        if into.len() >= most {
            return Err(TileUnread::TooMuch);
        }
        into.push(n);
        Ok(())
    };
    match wire {
        Wire::Varint(n) => push(n),
        Wire::Bytes(bytes) => {
            let mut at = 0;
            while at < bytes.len() {
                push(varint(bytes, &mut at).ok_or(TileUnread::NotATile)?)?;
            }
            Ok(())
        }
        Wire::Fixed64(_) | Wire::Fixed32(_) => Err(TileUnread::NotATile),
    }
}

/// The varint at `at` in `bytes`, moving `at` past it: `None` if it runs past their end or past
/// 64 bits.
pub(super) fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// A protobuf message, read a field at a time.
struct Proto<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Proto<'a> {
    fn new(bytes: &'a [u8]) -> Proto<'a> {
        Proto { bytes, at: 0 }
    }

    /// The next field's number and value, or `None` at the end. A field of a wire type that
    /// isn't one of these four, or that runs past the end, is no tile's.
    fn field(&mut self) -> Result<Option<(u64, Wire<'a>)>, TileUnread> {
        if self.at >= self.bytes.len() {
            return Ok(None);
        }
        let key = varint(self.bytes, &mut self.at).ok_or(TileUnread::NotATile)?;
        let wire = match key & 7 {
            0 => Wire::Varint(varint(self.bytes, &mut self.at).ok_or(TileUnread::NotATile)?),
            1 => Wire::Fixed64(u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| TileUnread::NotATile)?)),
            2 => {
                let len = varint(self.bytes, &mut self.at).ok_or(TileUnread::NotATile)?;
                Wire::Bytes(self.take(usize::try_from(len).map_err(|_| TileUnread::NotATile)?)?)
            }
            5 => Wire::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| TileUnread::NotATile)?)),
            _ => return Err(TileUnread::NotATile),
        };
        Ok(Some((key >> 3, wire)))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], TileUnread> {
        let left = self.bytes.len() - self.at;
        if len > left {
            return Err(TileUnread::NotATile);
        }
        let taken = &self.bytes[self.at..self.at + len];
        self.at += len;
        Ok(taken)
    }
}
