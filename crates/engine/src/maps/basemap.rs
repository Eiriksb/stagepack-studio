//! A map's background: the shapes of its vector tiles in one of three styles, under the map's
//! data, the names of places, waters and roads, and the attribution over all.
//!
//! Each tile's shapes are drawn clipped to its square and a pixel more, so that neighbours meet
//! without seams. A tile that isn't at hand is drawn from its nearest ancestor that is, up to six
//! zooms out, clipped to its own square; with none, its square shows the ground. A tile's shapes
//! were made world units once, when it was read: a frame only maps them into pixels.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use tiny_skia::{Pixmap, Transform};
use toolkit::{Color, Theme};
use zeno::{Command, Scratch, Vector};

use super::draw::{Collisions, Frame, GroundLabel, LABEL_HALO, LineSink, MaskBudget, Mark, Outline, Paths, World, clip_ring, clip_segment, even_odd, round_outline};
use super::mvt::{TileFeature, TileShape, TileValue, VectorTile};
use super::tiles::{Got, TileId, TileSet, tile_zoom, tiles_seen};
use super::MAP_WORLD;
use crate::Basemap;
use crate::text::{Align, Fonts, ShapedText, TextRun, draw_text, draw_text_halo, shape_text, weight_for};

/// What's drawn over a background map, unless its packed file says otherwise.
pub const MAP_ATTRIBUTION: &str = "OpenFreeMap © OpenMapTiles Data from OpenStreetMap";
/// How far the attribution is from the box's right and bottom, how large its text is, and the
/// room round its text, across and down, in slide units.
const ATTRIBUTION_INSET: f32 = 6.0;
const ATTRIBUTION_SIZE: f32 = 13.0;
const ATTRIBUTION_ROOM: (f32, f32) = (4.0, 1.0);
/// How opaque the attribution's text is, and the ground behind it.
const ATTRIBUTION_TEXT_OPACITY: f32 = 0.7;
const ATTRIBUTION_BOX_OPACITY: f32 = 0.8;
/// The most labels of the background drawn in a frame, and the most tried, placed or not.
const MOST_GROUND_LABELS: usize = 200;
const MOST_GROUND_LABELS_TRIED: usize = 20 * MOST_GROUND_LABELS;
/// The most labels a tile gives a frame to try, those that come first.
const MOST_TILE_LABELS: usize = 512;
/// The most characters of a name.
const NAME_MOST_CHARS: usize = 40;
/// How many zooms out a missing tile is looked for.
const MOST_ANCESTORS: usize = 6;
/// The tile zoom buildings are drawn from.
const BUILDINGS_FROM: u8 = 14;
/// The view's zoom the widths in [`ROADS`] are given at, and how much wider each is a zoom nearer:
/// 2 to this power.
const WIDTHS_AT: f64 = 14.0;
const WIDTH_GROWTH: f64 = 0.6;
/// The narrowest a road, waterway or boundary is drawn, in slide units.
const LEAST_WIDTH: f32 = 0.3;
/// The widths of waterways and boundaries, in slide units, as [`ROADS`] gives roads': rivers and
/// canals, streams and the rest, and boundaries, whose width doesn't grow.
const RIVER_WIDTH: f32 = 3.0;
const STREAM_WIDTH: f32 = 1.2;
const BOUNDARY_WIDTH: f32 = 1.0;
/// The sizes of the background's labels, in slide units: of cities, towns, villages and
/// suburbs, smaller places, waters, and roads.
const CITY_SIZE: f32 = 18.0;
const TOWN_SIZE: f32 = 16.0;
const VILLAGE_SIZE: f32 = 14.0;
const PLACE_SIZE: f32 = 12.0;
const WATER_SIZE: f32 = 13.0;
const ROAD_SIZE: f32 = 11.0;
/// How far apart two road labels of one name must be, in slide units.
const SAME_NAME_APART: f32 = 256.0;
/// How far a straight run of a road may bend from its start's heading, in radians.
const MOST_BEND: f64 = 0.2;
/// How many shaped labels, and bytes of drawn ones, the background keeps.
const MOST_SHAPED_KEPT: usize = 4096;
const MOST_PICTURE_BYTES: usize = 32 << 20;

const fn rgb(hex: u32) -> Color {
    Color::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// A kind of road or track, as one row of [`ROADS`]: the classes of the tiles' `transportation`
/// layer it's drawn for; the view's zoom it's drawn from, and its casing from, below which it's
/// drawn in the casing's colour alone; its width at zoom 14 and how far its casing reaches past
/// each side, in slide units; and its colour in each style: streets, light and dark.
struct RoadLook {
    classes: &'static [&'static str],
    from: f64,
    cased_from: f64,
    width: f32,
    casing: f32,
    colours: [Color; 3],
}

/// How many kinds of road there are.
const ROAD_KINDS: usize = 10;

/// The roads, widest first. A kind with a casing has it drawn under all the roads' fills; the
/// fills are drawn from the last kind to the first, so the widest lie over the rest. The smaller
/// kinds are left out of views further out, as they'd crowd them, and are slow to draw.
const ROADS: [RoadLook; ROAD_KINDS] = [
    RoadLook { classes: &["motorway"], from: 0.0, cased_from: 0.0, width: 8.0, casing: 1.0, colours: [rgb(0xe892a2), rgb(0xffffff), rgb(0x4d576a)] },
    RoadLook { classes: &["trunk"], from: 0.0, cased_from: 0.0, width: 7.0, casing: 1.0, colours: [rgb(0xf9b29c), rgb(0xffffff), rgb(0x485163)] },
    RoadLook { classes: &["primary"], from: 0.0, cased_from: 11.0, width: 6.0, casing: 1.0, colours: [rgb(0xfcd6a4), rgb(0xffffff), rgb(0x434c5d)] },
    RoadLook { classes: &["secondary"], from: 8.0, cased_from: 12.0, width: 5.5, casing: 1.0, colours: [rgb(0xf7fabf), rgb(0xffffff), rgb(0x3e4656)] },
    RoadLook { classes: &["tertiary"], from: 10.0, cased_from: 12.0, width: 5.0, casing: 1.0, colours: [rgb(0xffffff), rgb(0xffffff), rgb(0x3a4251)] },
    RoadLook { classes: &["minor"], from: 12.0, cased_from: 14.0, width: 4.0, casing: 0.8, colours: [rgb(0xffffff), rgb(0xffffff), rgb(0x353c4a)] },
    RoadLook { classes: &["service", "busway", "raceway"], from: 14.0, cased_from: 14.5, width: 2.5, casing: 0.6, colours: [rgb(0xffffff), rgb(0xfcfcfb), rgb(0x303744)] },
    RoadLook { classes: &["track"], from: 14.0, cased_from: 0.0, width: 1.6, casing: 0.0, colours: [rgb(0xc4a87c), rgb(0xe0e0dc), rgb(0x2f3541)] },
    RoadLook { classes: &["path", "pier", "bridge"], from: 14.5, cased_from: 0.0, width: 1.2, casing: 0.0, colours: [rgb(0xd08a7a), rgb(0xe2e2de), rgb(0x2c323d)] },
    RoadLook { classes: &["rail", "transit"], from: 10.0, cased_from: 0.0, width: 1.5, casing: 0.0, colours: [rgb(0x999999), rgb(0xcfcfcc), rgb(0x3b4250)] },
];

/// Which background a map draws, and the talk's tiles it's drawn from.
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    pub basemap: Basemap,
    pub tiles: &'a TileSet,
}

impl fmt::Debug for Ground<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ground").field("basemap", &self.basemap).finish_non_exhaustive()
    }
}

/// How a background map looks: the ground under all, and each kind of shape's colour.
#[derive(Clone, Debug, PartialEq)]
pub struct BasemapStyle {
    pub land: Color,
    pub water: Color,
    /// Grass, farmland, parks, pitches and the like.
    pub green: Color,
    pub wood: Color,
    /// Land in other use: homes, schools, shops.
    pub landuse: Color,
    pub building: Color,
    /// Squares and other areas people walk.
    pub area: Color,
    pub casing: Color,
    /// Each kind of road's, as [`ROADS`] gives them.
    pub roads: [Color; ROAD_KINDS],
    pub boundary: Color,
    /// The labels' text: places', roads' and waters'.
    pub label: Color,
    pub road_label: Color,
    pub water_label: Color,
}

/// How the background `basemap` looks, or `None` for none. The three are colours of their own,
/// not the theme's, so that a map reads the same in any theme: `light` is the quietest under
/// data, and `dark` sits on a dark slide.
pub fn basemap_style(basemap: Basemap, _theme: &Theme) -> Option<BasemapStyle> {
    let (at, [land, water, green, wood, landuse, building, area, casing, boundary, label, road_label, water_label]) = match basemap {
        Basemap::None => return None,
        Basemap::Streets => (0, [0xf2efe9, 0xaad3df, 0xcdebb0, 0xadd19e, 0xe9e5df, 0xd9d0c9, 0xf6f4f1, 0xc4b9ab, 0x9e8fbf, 0x333333, 0x555555, 0x3d6e8f]),
        Basemap::Light => (1, [0xf6f6f4, 0xd6e1e8, 0xe6ede1, 0xdde7d8, 0xf0f0ed, 0xe6e5e1, 0xfafaf9, 0xdadad6, 0xbbb5c6, 0x6e6e6e, 0x8c8c8c, 0x7d97a8]),
        Basemap::Dark => (2, [0x1b1f27, 0x101a26, 0x1e2721, 0x1c251f, 0x20242c, 0x282c35, 0x252932, 0x14171d, 0x504b61, 0xa9b0bd, 0x87909f, 0x5f86a3]),
    };
    Some(BasemapStyle {
        land: rgb(land),
        water: rgb(water),
        green: rgb(green),
        wood: rgb(wood),
        landuse: rgb(landuse),
        building: rgb(building),
        area: rgb(area),
        casing: rgb(casing),
        roads: ROADS.each_ref().map(|road| road.colours[at]),
        boundary: rgb(boundary),
        label: rgb(label),
        road_label: rgb(road_label),
        water_label: rgb(water_label),
    })
}

/// What's drawn over the background of a map with `tiles`: their packed file's attribution if it
/// gives one, without its tags and cut to 120 characters, else [`MAP_ATTRIBUTION`].
pub fn map_attribution(tiles: &TileSet) -> String {
    tiles.attribution().unwrap_or_else(|| MAP_ATTRIBUTION.to_string())
}

/// The name a feature of the background is labelled with: its `name:latin`, else its `name`, on
/// one line, trimmed, and cut to 40 characters, the last of them `…`. `None` if it has neither.
pub fn basemap_name(feature: &TileFeature) -> Option<String> {
    let text = |name: &str| {
        feature.fields.iter().find(|(field, _)| field == name).and_then(|(_, value)| match value {
            TileValue::Text(text) => Some(text.as_str()),
            _ => None,
        })
    };
    let name = [text("name:latin"), text("name")].into_iter().flatten().map(one_line).find(|name| !name.is_empty())?;
    if name.chars().count() > NAME_MOST_CHARS {
        let cut: String = name.chars().take(NAME_MOST_CHARS - 1).collect();
        return Some(format!("{}…", cut.trim_end()));
    }
    Some(name)
}

/// `text` on one line: its spaces and controls each a space, trimmed.
fn one_line(text: &str) -> String {
    text.trim().chars().map(|c| if c.is_control() || c.is_whitespace() { ' ' } else { c }).collect()
}

fn field_text<'f>(feature: &'f TileFeature, name: &str) -> Option<&'f str> {
    feature.fields.iter().find(|(field, _)| field == name).and_then(|(_, value)| match value {
        TileValue::Text(text) => Some(text.as_str()),
        _ => None,
    })
}

fn field_number(feature: &TileFeature, name: &str) -> Option<f64> {
    feature.fields.iter().find(|(field, _)| field == name).and_then(|(_, value)| match value {
        TileValue::Number(number) => Some(*number),
        TileValue::Text(text) => text.trim().parse().ok(),
        TileValue::Bool(_) => None,
    })
}

/// The kind of road a `transportation` class is drawn as, if it's one: a class under
/// construction as the class it will be.
fn road_kind(class: &str) -> Option<usize> {
    let class = class.strip_suffix("_construction").unwrap_or(class);
    ROADS.iter().position(|road| road.classes.contains(&class))
}

/// What a group of a tile's shapes is drawn as: polygons filled, or lines stroked this many
/// slide units wide.
#[derive(Clone, Copy)]
enum Drawn {
    Fill(Color),
    Line(Color, f32),
}

/// The groups of shapes, in the order they're drawn, after the ground: each tile's in turn.
/// Water lies over land in any use, as a pond in a park does.
const LANDUSE: usize = 0;
const LANDCOVER: usize = 1;
const WOOD: usize = 2;
const PARK: usize = 3;
const WATER: usize = 4;
const RIVER: usize = 5;
const STREAM: usize = 6;
const BUILDING: usize = 7;
const AREA: usize = 8;
/// A road kind's casing, then its fill.
const CASING: usize = 9;
const FILL: usize = CASING + ROAD_KINDS;
const BOUNDARY: usize = FILL + ROAD_KINDS;
const GROUPS: usize = BOUNDARY + 1;

/// How each group is drawn in `style` at the view's `zoom`, widths in slide units. Casings are
/// drawn from the narrowest road's to the widest's, then fills likewise.
fn groups(style: &BasemapStyle, zoom: f64) -> [Option<Drawn>; GROUPS] {
    let grown = |width: f32| (f64::from(width) * ((zoom - WIDTHS_AT) * WIDTH_GROWTH).exp2()).max(f64::from(LEAST_WIDTH)) as f32;
    let mut groups = [None; GROUPS];
    groups[WATER] = Some(Drawn::Fill(style.water));
    groups[LANDUSE] = Some(Drawn::Fill(style.landuse));
    groups[LANDCOVER] = Some(Drawn::Fill(style.green));
    groups[WOOD] = Some(Drawn::Fill(style.wood));
    groups[PARK] = Some(Drawn::Fill(style.green));
    groups[RIVER] = Some(Drawn::Line(style.water, grown(RIVER_WIDTH)));
    groups[STREAM] = Some(Drawn::Line(style.water, grown(STREAM_WIDTH)));
    groups[BUILDING] = Some(Drawn::Fill(style.building));
    groups[AREA] = Some(Drawn::Fill(style.area));
    for (kind, road) in ROADS.iter().enumerate() {
        if zoom < road.from {
            continue;
        }
        // The narrowest drawn first: their group comes first.
        let at = ROAD_KINDS - 1 - kind;
        let cased = road.casing > 0.0 && zoom >= road.cased_from;
        if cased {
            groups[CASING + at] = Some(Drawn::Line(style.casing, grown(road.width) + 2.0 * grown(road.casing)));
        }
        let colour = if cased || road.casing == 0.0 { style.roads[kind] } else { style.casing };
        groups[FILL + at] = Some(Drawn::Line(colour, grown(road.width)));
    }
    groups[BOUNDARY] = Some(Drawn::Line(style.boundary, BOUNDARY_WIDTH));
    groups
}

/// The groups a feature of the layer `layer` is drawn in, if any, at the frame's tile zoom
/// `tile_zoom`.
fn feature_groups(layer: &str, feature: &TileFeature, tile_zoom: u8) -> ([usize; 2], usize) {
    let class = field_text(feature, "class").unwrap_or_default();
    let polygons = matches!(feature.shape, TileShape::Polygons(_));
    let lines = matches!(feature.shape, TileShape::Lines(_));
    let one = |group: usize| ([group, 0], 1);
    const NONE: ([usize; 2], usize) = ([0, 0], 0);
    match layer {
        "water" if polygons => one(WATER),
        "landuse" if polygons => match class {
            "pitch" | "playground" | "cemetery" | "stadium" | "track" | "garden" | "park" => one(LANDCOVER),
            // Homes are most of a town: they're its ground.
            "residential" | "neighbourhood" | "quarter" | "suburb" => NONE,
            _ => one(LANDUSE),
        },
        "landcover" if polygons => match class {
            "wood" | "forest" => one(WOOD),
            "grass" | "farmland" | "wetland" | "meadow" => one(LANDCOVER),
            _ => one(LANDUSE),
        },
        "park" if polygons => one(PARK),
        "waterway" if lines => match class {
            "river" | "canal" => one(RIVER),
            _ => one(STREAM),
        },
        "building" if polygons && tile_zoom >= BUILDINGS_FROM => one(BUILDING),
        "transportation" if polygons => one(AREA),
        "transportation" if lines => match road_kind(class) {
            Some(kind) if ROADS[kind].casing > 0.0 => ([CASING + ROAD_KINDS - 1 - kind, FILL + ROAD_KINDS - 1 - kind], 2),
            Some(kind) => one(FILL + ROAD_KINDS - 1 - kind),
            None => NONE,
        },
        "boundary" if lines && field_number(feature, "admin_level").is_some_and(|level| level <= 4.0) && field_number(feature, "maritime") != Some(1.0) => one(BOUNDARY),
        _ => NONE,
    }
}

/// A tile a frame draws: the tile its shapes come from, which is it or an ancestor; its own
/// square, in world units, west, north, east and south; and how far it's moved east to lie by the
/// view.
pub(super) struct TileDrawn {
    tile: Arc<VectorTile>,
    square: [f64; 4],
    shift: f64,
}

/// The tile `id`, or its nearest ancestor at hand up to six zooms out, drawn for `id`'s square
/// in `frame`.
fn at_hand(tiles: &TileSet, id: TileId, frame: &Frame) -> Option<TileDrawn> {
    let mut from = Some(id);
    for _ in 0..=MOST_ANCESTORS {
        let looked = from?;
        if let Got::Here(tile) = tiles.get(looked) {
            let side = MAP_WORLD / f64::from(1u32 << id.z.min(31));
            let (west, north) = (f64::from(id.x) * side, f64::from(id.y) * side);
            return Some(TileDrawn { tile, square: [west, north, west + side, north + side], shift: frame.shift(west + side / 2.0) });
        }
        from = looked.parent();
    }
    None
}

/// The tiles a frame `size` pixels large, drawn at `scale`, shows, each as [`at_hand`] finds it.
pub(super) fn tiles_drawn(tiles: &TileSet, frame: &Frame, size: (u32, u32), scale: f32) -> Vec<TileDrawn> {
    tiles_seen(frame.view, size.0, size.1, scale).into_iter().filter_map(|id| at_hand(tiles, id, frame)).collect()
}

/// A frame's background: its marks, in the order they're drawn, and the labels it may draw, each
/// tile's in turn.
pub(super) struct TileMarks {
    pub(super) marks: Vec<Mark<'static>>,
    pub(super) labels: Vec<LabelWanted>,
}

/// The marks of the background `ground` in `style` for `frame`, `size` pixels large, drawn at
/// `scale`: each tile it shows found, from an ancestor if need be, and its shapes mapped,
/// clipped and rasterised or stroked once, the tiles shared out among the threads of the pool.
/// `meanwhile` is done on this thread, before it joins in.
pub(super) fn tile_marks(ground: Ground, style: &BasemapStyle, frame: &Frame, size: (u32, u32), scale: f32, budget: &MaskBudget, meanwhile: impl FnOnce()) -> TileMarks {
    let ids = tiles_seen(frame.view, size.0, size.1, scale);
    let zoom = tile_zoom(frame.view.zoom, scale);
    let groups = groups(style, frame.view.zoom);
    // As far as a stroke reaches past its line, and two pixels more.
    let widest = groups.iter().flatten().map(|drawn| if let Drawn::Line(_, width) = drawn { *width } else { 0.0 }).fold(0.0_f32, f32::max);
    let room = f64::from(widest / 2.0 * scale + 2.0);
    let clip = [-room, -room, f64::from(size.0) + room, f64::from(size.1) + room];
    // Each tile's shapes are drawn in parts, and its labels that may be drawn found, each by a
    // task of its own, so that the threads share out a frame of few tiles evenly. The first of a
    // tile's tasks finds it, decoding it if need be, and the rest wait for it.
    let found: Vec<std::sync::OnceLock<Option<TileDrawn>>> = ids.iter().map(|_| std::sync::OnceLock::new()).collect();
    let made: Vec<Mutex<Vec<Vec<Mark<'static>>>>> = (0..ids.len() * PARTS).map(|_| Mutex::new(Vec::new())).collect();
    let labels: Vec<Mutex<Vec<LabelWanted>>> = ids.iter().map(|_| Mutex::new(Vec::new())).collect();
    super::pool::each_after(ids.len() * (PARTS + 1), meanwhile, &|task| {
        let (tile, part) = (task / (PARTS + 1), task % (PARTS + 1));
        let Some(drawn) = found[tile].get_or_init(|| at_hand(ground.tiles, ids[tile], frame)) else { return };
        if part == PARTS {
            *labels[tile].lock().unwrap_or_else(PoisonError::into_inner) = tile_labels(drawn, frame);
        } else {
            *made[tile * PARTS + part].lock().unwrap_or_else(PoisonError::into_inner) = tile_shapes(drawn, part, &groups, zoom, frame, clip, scale, budget);
        }
    });
    let labels = labels.into_iter().flat_map(|labels| labels.into_inner().unwrap_or_else(PoisonError::into_inner)).collect();
    let mut by_group: Vec<std::vec::IntoIter<Vec<Mark>>> = made.into_iter().map(|made| made.into_inner().unwrap_or_else(PoisonError::into_inner).into_iter()).collect();
    let mut marks = Vec::new();
    // Each group of every tile, then the next group: so a road's casing in one tile lies under
    // the fill of its neighbour's. Each part holds every group, those of other parts empty.
    for _ in 0..GROUPS {
        for groups in &mut by_group {
            marks.extend(groups.next().into_iter().flatten());
        }
    }
    TileMarks { marks, labels }
}

/// How many parts a tile's shapes are drawn in, each by a task of its own.
const PARTS: usize = 4;

/// The layers of the tile scheme each part draws from.
const PART_LAYERS: [&[&str]; PARTS] = [&["water", "landuse", "landcover", "park", "transportation"], &["building"], &["waterway", "boundary"], &["transportation"]];

/// Which part of a tile's shapes the group `group` is drawn in: areas, buildings, waterways and
/// boundaries, and roads.
fn part_of(group: usize) -> usize {
    match group {
        BUILDING => 1,
        RIVER | STREAM | BOUNDARY => 2,
        _ if group >= CASING => 3,
        _ => 0,
    }
}

/// The marks of the shapes of `drawn`'s tile in the part `part`, in each of `groups`, clipped to
/// its square and a pixel more: its polygons filled even-odd, each its own mark, but buildings,
/// those near each other filled together non-zero; and each group's lines with round joins and
/// ends, in pieces at most [`PIECE_LENGTH`] pixels long, so that each piece's mask is small.
#[allow(clippy::too_many_arguments)]
fn tile_shapes(drawn: &TileDrawn, part: usize, groups: &[Option<Drawn>; GROUPS], zoom: u8, frame: &Frame, clip: [f64; 4], scale: f32, budget: &MaskBudget) -> Vec<Vec<Mark<'static>>> {
    let pad = 1.0 / frame.k;
    let [west, north, east, south] = drawn.square;
    let square = [west - pad, north - pad, east + pad, south + pad];
    let mut paths = Paths::new(frame, clip).astray(BACKGROUND_ASTRAY);
    let mut marks: Vec<Vec<Mark<'static>>> = (0..GROUPS).map(|_| Vec::new()).collect();
    let mut lines: Vec<Pieces> = (0..GROUPS).map(|_| Pieces::default()).collect();
    let (mut ring, mut scratch) = (Outline::new(), Scratch::new());
    let mut buildings: HashMap<(i64, i64), Outline> = HashMap::new();
    let (mut clipped, mut from, mut pieces) = (Vec::new(), Vec::new(), Vec::new());
    for layer in drawn.tile.layers.iter().filter(|layer| PART_LAYERS[part].contains(&layer.name.as_str())) {
        for feature in &layer.features {
            let (wanted, count) = feature_groups(&layer.name, feature, zoom);
            for &group in wanted[..count].iter().filter(|&&group| part_of(group) == part) {
                match (&feature.shape, groups[group]) {
                    (TileShape::Polygons(polygons), Some(Drawn::Fill(colour))) => {
                        for rings in polygons {
                            // Buildings are many and small: they're drawn together, those near
                            // each other, into the outline of their cell.
                            let ring = if group == BUILDING {
                                let Some(first) = rings.first().and_then(|ring| ring.first()) else { continue };
                                let (x, y) = frame.to_pixel(*first, drawn.shift);
                                let cell = ((x / BUILDING_CELL).floor() as i64, (y / BUILDING_CELL).floor() as i64);
                                buildings.entry(cell).or_default()
                            } else {
                                ring.clear();
                                &mut ring
                            };
                            for points in rings {
                                let points: &[World] = if points.iter().all(|at| inside(*at, square)) {
                                    points
                                } else {
                                    clip_ring(points, square, &mut clipped, &mut from);
                                    &clipped
                                };
                                if points.len() >= 3 {
                                    paths.ring(ring, points, drawn.shift);
                                }
                            }
                            if group != BUILDING {
                                marks[group].extend(Mark::shape(ring, even_odd(), colour, 1.0, &mut scratch, budget));
                            }
                        }
                    }
                    // A road's casing is drawn from its fill's lines.
                    (TileShape::Lines(_), Some(Drawn::Line(..))) if (CASING..FILL).contains(&group) => {}
                    (TileShape::Lines(parts), Some(Drawn::Line(..))) => {
                        let path = &mut lines[group];
                        for points in parts {
                            if points.iter().all(|at| inside(*at, square)) {
                                paths.line(path, points, drawn.shift);
                                continue;
                            }
                            clip_line(points, square, &mut pieces);
                            for piece in &pieces {
                                paths.line(path, piece, drawn.shift);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if let (false, Some(Drawn::Fill(colour))) = (buildings.is_empty(), groups[BUILDING]) {
        let mut cells: Vec<((i64, i64), Outline)> = buildings.into_iter().collect();
        cells.sort_unstable_by_key(|(cell, _)| *cell);
        for (_, outline) in &cells {
            marks[BUILDING].extend(Mark::shape(outline, non_zero(), colour, 1.0, &mut scratch, budget));
        }
    }
    for (group, mut pieces) in lines.into_iter().enumerate() {
        let Some(Drawn::Line(colour, width)) = groups[group] else { continue };
        pieces.end();
        // A road's casing is drawn with its fill, from the fill's pieces.
        let casing = (FILL..FILL + ROAD_KINDS).contains(&group).then(|| groups[group - ROAD_KINDS]).flatten();
        let mut lines = Vec::with_capacity(2);
        if let Some(Drawn::Line(colour, width)) = casing {
            lines.push((width * scale, colour));
        }
        lines.push((width * scale, colour));
        for piece in &pieces.done {
            let [first, second] = LINE_ROOMS.with_borrow_mut(|rooms| round_lines(piece, &lines, budget, &mut scratch, rooms));
            match second {
                Some(fill) => {
                    marks[group - ROAD_KINDS].extend(first);
                    marks[group].push(fill);
                }
                None if lines.len() == 2 => marks[group - ROAD_KINDS].extend(first),
                None => marks[group].extend(first),
            }
        }
    }
    marks
}

thread_local! {
    /// The room each thread draws a piece of line in, and its casing, kept from one piece and
    /// frame to the next, so that it isn't asked of the system again.
    static LINE_ROOMS: std::cell::RefCell<[Vec<u8>; 2]> = const { std::cell::RefCell::new([Vec::new(), Vec::new()]) };
}

/// How long a piece of a line is at most, in pixels.
const PIECE_LENGTH: f32 = 64.0;

/// A group's lines in pixels, cut into pieces at most [`PIECE_LENGTH`] long, each a path of its
/// own: the one being made, how long it is, where it's got to, and those done.
#[derive(Default)]
struct Pieces {
    now: Outline,
    length: f32,
    at: (f32, f32),
    done: Vec<Outline>,
}

impl Pieces {
    /// Ends the piece being made, if it has a line.
    fn end(&mut self) {
        if self.now.len() > 1 {
            self.done.push(std::mem::take(&mut self.now));
        }
        self.now.clear();
        self.length = 0.0;
    }
}

impl LineSink for Pieces {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.length >= PIECE_LENGTH {
            self.end();
        }
        self.now.push(Command::MoveTo(Vector::new(x, y)));
        self.at = (x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (from, to) = (self.at, (x, y));
        let long = (to.0 - from.0).hypot(to.1 - from.1);
        // A long segment is cut where each piece is full.
        let mut done = 0.0;
        while self.length + (long - done) > PIECE_LENGTH && long > 0.0 {
            done += PIECE_LENGTH - self.length;
            let t = done / long;
            let cut = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.now.push(Command::LineTo(Vector::new(cut.0, cut.1)));
            self.end();
            self.now.push(Command::MoveTo(Vector::new(cut.0, cut.1)));
        }
        self.now.push(Command::LineTo(Vector::new(x, y)));
        self.length += long - done;
        self.at = to;
    }
}

/// The piece of line `piece` as a mask for each of `lines`, a width in pixels and a colour, the
/// widest first: its joins and ends round, each pixel covered as far as the nearest of its
/// segments is within half the width of the pixel's middle, give or take half a pixel, so that
/// the segments' round ends make its joins. A road's casing and fill are drawn so together, each
/// pixel's distance found once. Past `budget`, each is stroked by zeno's rasteriser, or kept as
/// a path laid in each band.
fn round_lines(piece: &[Command], lines: &[(f32, Color)], budget: &MaskBudget, scratch: &mut Scratch, rooms: &mut [Vec<u8>; 2]) -> [Option<Mark<'static>>; 2] {
    let lines = &lines[..lines.len().min(2)];
    let Some(&(widest, _)) = lines.first() else { return [None, None] };
    let points = || piece.iter().filter_map(|command| match *command {
        Command::MoveTo(at) | Command::LineTo(at) => Some(at),
        _ => None,
    });
    // How far each reaches, and within what, squared, a pixel is wholly covered.
    let reaches: Vec<(f32, f32, f32)> = lines.iter().map(|&(width, _)| {
        let reach = width / 2.0 + 0.5;
        (reach, reach * reach, (reach - 1.0).max(0.0).powi(2))
    }).collect();
    let reach = widest / 2.0 + 0.5;
    let (left, top, right, bottom) = points().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), at| (l.min(at.x), t.min(at.y), r.max(at.x), b.max(at.y)));
    if left > right || !(left.is_finite() && top.is_finite() && right.is_finite() && bottom.is_finite()) {
        return [None, None];
    }
    let (x0, y0) = ((left - reach).floor() as i64, (top - reach).floor() as i64);
    let (w, h) = (((right + reach).ceil() as i64 - x0).max(1) as usize, ((bottom + reach).ceil() as i64 - y0).max(1) as usize);
    // Drawn into room kept from one piece to the next, all of it nothing between pieces; then
    // kept only where each row covers anything, and the room made nothing again.
    for room in rooms.iter_mut().take(lines.len()) {
        if room.len() < w * h {
            room.resize(w * h, 0);
        }
    }
    let mut spans = vec![(u32::MAX, 0u32); h];
    let mut segment = |a: (f32, f32), b: (f32, f32)| {
        // In the mask's pixels, each pixel's middle at a half.
        let (ax, ay, bx, by) = (a.0 - x0 as f32, a.1 - y0 as f32, b.0 - x0 as f32, b.1 - y0 as f32);
        let (dx, dy) = (bx - ax, by - ay);
        let along = dx * dx + dy * dy;
        let first_row = ((ay.min(by) - reach).floor().max(0.0)) as usize;
        let last_row = ((ay.max(by) + reach).ceil() as usize).min(h);
        for row in first_row..last_row {
            let py = row as f32 + 0.5;
            // Only the part of the segment within reach of this row can cover it.
            let (t0, t1) = if dy.abs() > f32::EPSILON {
                let (ta, tb) = ((py - reach - ay) / dy, (py + reach - ay) / dy);
                (ta.min(tb).clamp(0.0, 1.0), ta.max(tb).clamp(0.0, 1.0))
            } else {
                (0.0, 1.0)
            };
            let (xa, xb) = (ax + dx * t0, ax + dx * t1);
            let from = ((xa.min(xb) - reach).floor().max(0.0)) as usize;
            let to = ((xa.max(xb) + reach).ceil() as usize).min(w);
            if from >= to {
                continue;
            }
            // Along the row, the place along the segment nearest each pixel moves evenly, until
            // it's held at an end.
            let (step, start) = if along > 0.0 { (dx / along, ((from as f32 + 0.5 - ax) * dx + (py - ay) * dy) / along) } else { (0.0, 0.0) };
            for at in from..to {
                let px = at as f32 + 0.5;
                let t = (start + step * (at - from) as f32).clamp(0.0, 1.0);
                let (ex, ey) = (ax + dx * t - px, ay + dy * t - py);
                let apart = ex * ex + ey * ey;
                for (room, &(reach, far, inside)) in rooms.iter_mut().zip(&reaches) {
                    // Wholly in or out without a square root, where it's clear.
                    if apart >= far {
                        break;
                    }
                    let cover = if apart <= inside { 255 } else { ((reach - apart.sqrt()).clamp(0.0, 1.0) * 255.0 + 0.5) as u8 };
                    let cell = &mut room[row * w + at];
                    *cell = (*cell).max(cover);
                }
            }
            let span = &mut spans[row];
            *span = (span.0.min(from as u32), span.1.max(to as u32));
        }
    };
    // Where the line has got to, and whether it's there alone: a line of one place is a dot.
    let (mut at, mut alone) = ((0.0, 0.0), false);
    for command in piece {
        match *command {
            Command::MoveTo(to) => {
                if alone {
                    segment(at, at);
                }
                (at, alone) = ((to.x, to.y), true);
            }
            Command::LineTo(to) => {
                segment(at, (to.x, to.y));
                (at, alone) = ((to.x, to.y), false);
            }
            _ => {}
        }
    }
    if alone {
        segment(at, at);
    }
    let mut made = [None, None];
    for ((room, &(width, colour)), made) in rooms.iter_mut().zip(lines).zip(&mut made) {
        // Each row kept from its first pixel covered to its last.
        let mut rows = Vec::with_capacity(h);
        let mut kept = 0u32;
        for (row, &(from, to)) in spans.iter().enumerate() {
            let cells = if from < to { &room[row * w + from as usize..row * w + to as usize] } else { &[][..] };
            let (first, past) = match cells.iter().position(|&c| c != 0) {
                Some(first) => (first, cells.iter().rposition(|&c| c != 0).map_or(first, |last| last + 1)),
                None => (0, 0),
            };
            rows.push((from.min(to) + first as u32, from.min(to) + past as u32, kept));
            kept += (past - first) as u32;
        }
        let fits = kept > 0 && budget.take(kept as usize + rows.len() * std::mem::size_of::<(u32, u32, u32)>());
        let mut held = Vec::with_capacity(if fits { kept as usize } else { 0 });
        for (row, &(from, to, _)) in rows.iter().enumerate() {
            if fits {
                held.extend_from_slice(&room[row * w + from as usize..row * w + to as usize]);
            }
        }
        // Made nothing again where it was drawn.
        for (row, &(from, to)) in spans.iter().enumerate() {
            if from < to {
                room[row * w + from as usize..row * w + to as usize].fill(0);
            }
        }
        *made = match (kept, fits) {
            (0, _) => None,
            (_, true) => Some(Mark::rows(held, rows, colour, (x0, y0))),
            (_, false) => Mark::shape(piece, round_outline(width), colour, 1.0, scratch, budget),
        };
    }
    made
}

/// How far a vertex of the background left out may be from what's drawn, in pixels: twice the
/// data's, as the background is quieter and has far more of them.
const BACKGROUND_ASTRAY: f64 = 0.5;

/// How wide and high the cells buildings are drawn together in are, in pixels.
const BUILDING_CELL: f64 = 64.0;

/// Polygons drawn together filled non-zero: as each filled even-odd, as a tile's outer rings
/// wind one way and its holes the other, without one over another of the same colour cutting
/// it.
fn non_zero() -> zeno::Style<'static> {
    zeno::Style::Fill(zeno::Fill::NonZero)
}

fn inside((x, y): World, [west, north, east, south]: [f64; 4]) -> bool {
    x >= west && x <= east && y >= north && y <= south
}

/// The pieces of the line `part` inside `square`, into `pieces`: Liang and Barsky, a segment at a
/// time, the pieces split where it leaves the square and comes back.
fn clip_line(part: &[World], square: [f64; 4], pieces: &mut Vec<Vec<World>>) {
    pieces.clear();
    let mut drawn_to: Option<World> = None;
    for pair in part.windows(2) {
        let Some((from, to)) = clip_segment(pair[0], pair[1], square) else {
            drawn_to = None;
            continue;
        };
        if drawn_to != Some(from) {
            pieces.push(vec![from]);
        }
        if let Some(piece) = pieces.last_mut() {
            piece.push(to);
        }
        drawn_to = (to == pair[1]).then_some(to);
    }
}

/// A kind of label of the background, which sets its size and colour.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LabelKind {
    City,
    Town,
    Village,
    Place,
    Water,
    Road,
    Attribution,
}

impl LabelKind {
    fn size(self) -> f32 {
        match self {
            LabelKind::City => CITY_SIZE,
            LabelKind::Town => TOWN_SIZE,
            LabelKind::Village => VILLAGE_SIZE,
            LabelKind::Place => PLACE_SIZE,
            LabelKind::Water => WATER_SIZE,
            LabelKind::Road => ROAD_SIZE,
            LabelKind::Attribution => ATTRIBUTION_SIZE,
        }
    }

    fn colour(self, style: &BasemapStyle) -> Color {
        match self {
            LabelKind::Water => style.water_label,
            LabelKind::Road => style.road_label,
            LabelKind::Attribution => Color { a: (255.0 * ATTRIBUTION_TEXT_OPACITY).round() as u8, ..style.label },
            _ => style.label,
        }
    }

    fn bold(self) -> bool {
        matches!(self, LabelKind::City | LabelKind::Town)
    }
}

/// What a background's label is shaped from: its text, kind, and colour.
type ShapeKey = (Box<str>, LabelKind, [u8; 4]);

/// The background's labels shaped and drawn so far, in one font.
#[derive(Default)]
pub(super) struct GroundLabelsKept {
    font: Option<String>,
    shaped: HashMap<ShapeKey, ShapedText>,
    /// Each drawn at a scale, with its halo or box in a colour, and how many bytes they take.
    pictures: HashMap<(ShapeKey, u32, [u8; 4]), Arc<Pixmap>>,
    /// Those of roads drawn turned, by their text, kind, scale and turn in quarters of a degree.
    turned: HashMap<(Box<str>, LabelKind, u32, i32), Arc<Pixmap>>,
    bytes: usize,
}

impl GroundLabelsKept {
    /// `text` shaped as a label of `kind` in `style`, from those kept or shaped now.
    fn shaped(&mut self, text: &str, kind: LabelKind, style: &BasemapStyle, theme: &Theme, fonts: &mut Fonts) -> (ShapedText, ShapeKey) {
        if self.font.as_deref() != Some(theme.font.as_str()) {
            *self = GroundLabelsKept { font: Some(theme.font.clone()), ..GroundLabelsKept::default() };
        }
        let colour = kind.colour(style);
        let key: ShapeKey = (Box::from(text), kind, [colour.r, colour.g, colour.b, colour.a]);
        if let Some(shaped) = self.shaped.get(&key) {
            return (shaped.clone(), key);
        }
        if self.shaped.len() >= MOST_SHAPED_KEPT {
            self.shaped.clear();
        }
        let run = TextRun { text: text.to_string(), size: kind.size(), weight: weight_for(kind.bold()), italic: kind == LabelKind::Water, underline: false, color: colour, family: theme.font.clone(), caps: false, spacing: 0.0 };
        let shaped = shape_text(fonts, &[run], None, Align::Left);
        self.shaped.insert(key.clone(), shaped.clone());
        (shaped, key)
    }

    /// The picture of `shaped` at `scale`, its letters `pad` pixels in, behind them a halo in
    /// `behind`, or for the attribution a box filled with it: from those kept or drawn now.
    fn picture(&mut self, shaped: &ShapedText, key: ShapeKey, behind: Color, fonts: &mut Fonts, scale: f32, pad: (f32, f32)) -> Option<Arc<Pixmap>> {
        let picture_key = (key, scale.to_bits(), [behind.r, behind.g, behind.b, behind.a]);
        if let Some(picture) = self.pictures.get(&picture_key) {
            return Some(picture.clone());
        }
        let w = (shaped.width * scale + 2.0 * pad.0).ceil().clamp(1.0, 2048.0) as u32;
        let h = (shaped.height * scale + 2.0 * pad.1).ceil().clamp(1.0, 256.0) as u32;
        let mut picture = Pixmap::new(w, h)?;
        let transform = Transform::from_translate(pad.0, pad.1).pre_scale(scale, scale);
        if picture_key.0.1 == LabelKind::Attribution {
            let fill = tiny_skia::Color::from_rgba8(behind.r, behind.g, behind.b, behind.a);
            picture.fill(fill);
            draw_text(&mut picture.as_mut(), shaped, fonts, transform);
        } else {
            let mut target = picture.as_mut();
            draw_text_halo(&mut target, shaped, fonts, transform, behind, 2.0 * LABEL_HALO);
            draw_text(&mut target, shaped, fonts, transform);
        }
        let picture = Arc::new(picture);
        let bytes = picture.data().len();
        if self.bytes + bytes > MOST_PICTURE_BYTES {
            self.pictures.clear();
            self.turned.clear();
            self.bytes = 0;
        }
        self.pictures.insert(picture_key, picture.clone());
        self.bytes += bytes;
        Some(picture)
    }

    /// `picture`, the label `text` of `kind` drawn at `scale`, turned `quarters` quarters of a
    /// degree clockwise about its middle: from those kept or drawn now.
    fn turned(&mut self, picture: &Pixmap, text: &str, kind: LabelKind, scale: f32, quarters: i32) -> Option<Arc<Pixmap>> {
        let key = (Box::from(text), kind, scale.to_bits(), quarters);
        if let Some(turned) = self.turned.get(&key) {
            return Some(turned.clone());
        }
        let (sin, cos) = (quarters as f32 / 4.0).to_radians().sin_cos();
        let (pw, ph) = (picture.width() as f32, picture.height() as f32);
        let (w, h) = ((cos.abs() * pw + sin.abs() * ph).ceil() + 2.0, (sin.abs() * pw + cos.abs() * ph).ceil() + 2.0);
        let mut turned = Pixmap::new(w as u32, h as u32)?;
        let transform = Transform::from_translate(w / 2.0, h / 2.0).pre_rotate(quarters as f32 / 4.0).pre_translate(-pw / 2.0, -ph / 2.0);
        let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..tiny_skia::PixmapPaint::default() };
        turned.draw_pixmap(0, 0, picture.as_ref(), &paint, transform, None);
        let turned = Arc::new(turned);
        let bytes = turned.data().len();
        if self.bytes + bytes > MOST_PICTURE_BYTES {
            self.pictures.clear();
            self.turned.clear();
            self.bytes = 0;
        }
        self.turned.insert(key, turned.clone());
        self.bytes += bytes;
        Some(turned)
    }
}

/// The attribution `text` drawn in `style` for a frame `size` pixels large at `scale`: its mark,
/// bottom-right, 6 units in, and what it keeps clear.
pub(super) fn attribution(text: &str, style: &BasemapStyle, theme: &Theme, fonts: &mut Fonts, kept: &mut GroundLabelsKept, scale: f32, size: (u32, u32)) -> Option<(Mark<'static>, [f32; 4])> {
    let (shaped, key) = kept.shaped(text, LabelKind::Attribution, style, theme, fonts);
    let behind = Color { a: (255.0 * ATTRIBUTION_BOX_OPACITY).round() as u8, ..style.land };
    let room = (ATTRIBUTION_ROOM.0 * scale, ATTRIBUTION_ROOM.1 * scale);
    let picture = kept.picture(&shaped, key, behind, fonts, scale, room)?;
    let inset = ATTRIBUTION_INSET * scale;
    let x = (size.0 as f32 - inset - picture.width() as f32).round();
    let y = (size.1 as f32 - inset - picture.height() as f32).round();
    let clear = [x, y, x + picture.width() as f32, y + picture.height() as f32];
    Some((Mark::stamp(picture, x as i64, y as i64), clear))
}

/// A label the background may draw: what it says, its kind, which comes first, its middle in
/// pixels, its turn in radians, and how long the straight run of line it lies along is, in
/// pixels: endless for one at a place.
pub(super) struct LabelWanted {
    text: String,
    kind: LabelKind,
    first: (u8, i64),
    middle: (f32, f32),
    turn: f32,
    run: f32,
}

/// The labels `tile` may draw in `frame`: names of places and waters at their places, and of
/// roads along the longest straight run of their longest line, those whose middles lie in its
/// own square.
pub(super) fn tile_labels(tile: &TileDrawn, frame: &Frame) -> Vec<LabelWanted> {
    let own = |at: World| inside(at, tile.square) && at.0 < tile.square[2] && at.1 < tile.square[3];
    let at = |place: World| {
        let (x, y) = frame.to_pixel(place, tile.shift);
        ((x as f32, y as f32), 0.0, f32::INFINITY)
    };
    let mut wanted = Vec::new();
    for layer in tile.tile.layers.iter().filter(|layer| matches!(layer.name.as_str(), "place" | "water_name" | "transportation_name")) {
        for feature in &layer.features {
            let Some((kind, first)) = label_kind(&layer.name, feature) else { continue };
            let (middle, turn, run) = match (&feature.shape, kind) {
                (TileShape::Points(points), _) => match points.first() {
                    Some(&place) if own(place) => at(place),
                    _ => continue,
                },
                (TileShape::Lines(lines), LabelKind::Road) => match lines.iter().max_by(|a, b| line_length(a).total_cmp(&line_length(b))).and_then(|line| along(line, tile.shift, tile.square, frame)) {
                    Some(found) => found,
                    None => continue,
                },
                // A water's name along a line is put at its middle.
                (TileShape::Lines(lines), _) => match lines.first().and_then(|line| line.get(line.len() / 2)) {
                    Some(&place) if own(place) => at(place),
                    _ => continue,
                },
                (TileShape::Polygons(_), _) => continue,
            };
            let Some(text) = basemap_name(feature) else { continue };
            if middle.0.is_finite() && middle.1.is_finite() {
                wanted.push(LabelWanted { text, kind, first, middle, turn, run });
            }
        }
    }
    // A hostile tile of many names gives only those that come first.
    if wanted.len() > MOST_TILE_LABELS {
        wanted.select_nth_unstable_by_key(MOST_TILE_LABELS - 1, |label| label.first);
        wanted.truncate(MOST_TILE_LABELS);
    }
    wanted
}

/// How long `line` is, in world units.
fn line_length(line: &[World]) -> f64 {
    line.windows(2).map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1)).sum()
}

thread_local! {
    /// How many labels of the background this thread has shaped or looked up, for the tests of
    /// its bounds.
    static LABELS_TRIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many labels of the background this thread has tried to place so far: for the tests that
/// it's bounded however many a tile names.
#[doc(hidden)]
pub fn ground_labels_tried_on_this_thread() -> usize {
    LABELS_TRIED.get()
}

/// The labels of the background, of those `wanted`, in `style`, for a frame `size` pixels large
/// at `scale`: names of places first, by their class and rank, then of waters, then of roads,
/// the widest first; each clear of `collisions`, and added to them, wholly within the frame, and
/// at most 200. A road's name lies along its line's longest straight run if it fits it, turned
/// to read upright, and isn't drawn again within 256 units of itself.
#[allow(clippy::too_many_arguments)]
pub(super) fn ground_labels(mut wanted: Vec<LabelWanted>, style: &BasemapStyle, theme: &Theme, fonts: &mut Fonts, kept: &mut GroundLabelsKept, collisions: &mut Collisions, scale: f32, size: (u32, u32)) -> Vec<(Mark<'static>, GroundLabel)> {
    wanted.sort_by_key(|label| label.first);
    let halo = LABEL_HALO * scale;
    let (w, h) = (size.0 as f32, size.1 as f32);
    let apart = SAME_NAME_APART * scale;
    let mut placed: Vec<(Mark<'static>, GroundLabel)> = Vec::new();
    let mut tried = 0;
    for label in wanted {
        if placed.len() >= MOST_GROUND_LABELS || tried >= MOST_GROUND_LABELS_TRIED {
            break;
        }
        let (middle, turn) = (label.middle, label.turn);
        if middle.0 < 0.0 || middle.1 < 0.0 || middle.0 > w || middle.1 > h {
            continue;
        }
        // Every label shaped counts, placed or not.
        tried += 1;
        LABELS_TRIED.set(LABELS_TRIED.get() + 1);
        let (shaped, key) = kept.shaped(&label.text, label.kind, style, theme, fonts);
        let (lw, lh) = (shaped.width * scale, shaped.height * scale);
        if label.run < lw + 2.0 * halo {
            continue;
        }
        let (sin, cos) = turn.sin_cos();
        let (half_w, half_h) = (lw / 2.0 + halo, lh / 2.0 + halo);
        let (reach_x, reach_y) = (cos.abs() * half_w + sin.abs() * half_h, sin.abs() * half_w + cos.abs() * half_h);
        let reach = [middle.0 - reach_x, middle.1 - reach_y, middle.0 + reach_x, middle.1 + reach_y];
        if reach[0] < 0.0 || reach[1] < 0.0 || reach[2] > w || reach[3] > h || !collisions.clear(reach) {
            continue;
        }
        if label.kind == LabelKind::Road
            && placed.iter().any(|(_, other)| other.text == label.text && (other.middle.0 - middle.0).hypot(other.middle.1 - middle.1) < apart)
        {
            continue;
        }
        let pad = (LABEL_HALO * scale).ceil() + 1.0;
        let Some(picture) = kept.picture(&shaped, key, style.land, fonts, scale, (pad, pad)) else { continue };
        // A turned label is drawn turned once, to the nearest quarter of a degree, and kept.
        let quarters = (turn.to_degrees() * 4.0).round() as i32;
        let picture = if quarters == 0 { Some(picture) } else { kept.turned(&picture, &label.text, label.kind, scale, quarters) };
        let Some(picture) = picture else { continue };
        let (pw, ph) = (picture.width() as f32, picture.height() as f32);
        let mark = Mark::stamp(picture, (middle.0 - pw / 2.0).round() as i64, (middle.1 - ph / 2.0).round() as i64);
        collisions.add(reach);
        placed.push((mark, GroundLabel { text: label.text, middle, turn: turn.to_degrees(), reach }));
    }
    placed
}

/// The kind of label a feature of the layer `layer` has, and where it comes among the rest, if
/// it has one.
fn label_kind(layer: &str, feature: &TileFeature) -> Option<(LabelKind, (u8, i64))> {
    let class = field_text(feature, "class").unwrap_or_default();
    let rank = field_number(feature, "rank").map_or(i64::MAX, |rank| rank as i64);
    match layer {
        "place" => Some(match class {
            "city" => (LabelKind::City, (0, rank)),
            "town" => (LabelKind::Town, (1, rank)),
            "village" | "suburb" => (LabelKind::Village, (2, rank)),
            "continent" | "country" | "state" | "province" => return None,
            _ => (LabelKind::Place, (3, rank)),
        }),
        "water_name" => Some((LabelKind::Water, (4, rank))),
        "transportation_name" => road_kind(class).map(|kind| (LabelKind::Road, (5, kind as i64))),
        _ => None,
    }
}

/// Where a label goes on `line`, moved `shift` east, in `frame`: halfway along the line's
/// longest straight run, if that lies in `square`; its turn, the run's from end to end, in
/// radians, made to read upright; and how long the run is, in pixels.
fn along(line: &[World], shift: f64, square: [f64; 4], frame: &Frame) -> Option<((f32, f32), f32, f32)> {
    let pixels: Vec<(f64, f64)> = line.iter().map(|&at| frame.to_pixel(at, shift)).collect();
    let mut best: Option<(f64, usize, usize)> = None;
    let mut start = 0;
    while start + 1 < pixels.len() {
        let heading = |a: (f64, f64), b: (f64, f64)| (b.1 - a.1).atan2(b.0 - a.0);
        let first = heading(pixels[start], pixels[start + 1]);
        let mut end = start + 1;
        while end + 1 < pixels.len() {
            let next = heading(pixels[end], pixels[end + 1]);
            let bend = (next - first + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
            if bend.abs() > MOST_BEND {
                break;
            }
            end += 1;
        }
        let length = (pixels[end].0 - pixels[start].0).hypot(pixels[end].1 - pixels[start].1);
        if best.is_none_or(|(most, ..)| length > most) {
            best = Some((length, start, end));
        }
        start = end;
    }
    let (_, start, end) = best?;
    // The middle is halfway along the run, on the line.
    let lengths: Vec<f64> = pixels[start..=end].windows(2).map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1)).collect();
    let mut left = lengths.iter().sum::<f64>() / 2.0;
    let mut middle = (pixels[start], line[start]);
    for (at, &length) in lengths.iter().enumerate() {
        let (from, to) = (start + at, start + at + 1);
        if left <= length || at + 1 == lengths.len() {
            let t = if length > 0.0 { (left / length).min(1.0) } else { 0.0 };
            let between = |a: (f64, f64), b: (f64, f64)| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            middle = (between(pixels[from], pixels[to]), between(line[from], line[to]));
            break;
        }
        left -= length;
    }
    let (middle_pixel, middle_world) = middle;
    if !(inside(middle_world, square) && middle_world.0 < square[2] && middle_world.1 < square[3]) {
        return None;
    }
    let (a, b) = (pixels[start], pixels[end]);
    let mut turn = (b.1 - a.1).atan2(b.0 - a.0);
    if turn > std::f64::consts::FRAC_PI_2 {
        turn -= std::f64::consts::PI;
    } else if turn <= -std::f64::consts::FRAC_PI_2 {
        turn += std::f64::consts::PI;
    }
    Some(((middle_pixel.0 as f32, middle_pixel.1 as f32), turn as f32, (b.0 - a.0).hypot(b.1 - a.1) as f32))
}
