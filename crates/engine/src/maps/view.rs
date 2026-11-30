//! Where a map is seen from: its middle, zoom, turn and tilt, Web Mercator, and flying between
//! views.
//!
//! Across ±180: a view's `lon` is always within −180 to 180, and [`MapView::to_box`] is a plain
//! affine map of world units, which knows nothing of the world going round. So that data across
//! the antimeridian, and data seen from a view panned across it, lands in the box:
//! - each line and ring is first made continuous with [`unwrap_ring`], whose longitudes may then
//!   run past ±180;
//! - each whole feature, never a single vertex, is then moved by
//!   [`MapView::nearest_copy`] of its first vertex's world x, to the copy of the world nearest
//!   the view's middle, before `to_box`.
//!
//! [`MapView::from_box`] may give a world x outside 0 to 512: [`from_world`] wraps its longitude
//! back within ±180, so a pan across 180 wraps the view and `nearest_copy` brings the data along.

use std::f64::consts::PI;
use std::fmt;
use std::str::FromStr;

use super::{Bounds, LonLat, MapData, Shape};
use crate::MapOn;

/// How wide the world is at zoom 0, in slide units: at zoom `z` it is `WORLD · 2^z`.
pub const MAP_WORLD: f64 = 512.0;
/// The furthest north or south a map goes, in degrees, where Web Mercator makes a square world.
pub const MAP_MOST_LATITUDE: f64 = 85.05113;
/// The nearest a map zooms in.
pub const MAP_MOST_ZOOM: f64 = 20.0;
/// The most a map tilts, in degrees.
pub const MAP_MOST_TILT: f64 = 60.0;
/// The most views a map flies through, one a click.
pub const MAP_MOST_VIEWS: usize = 256;
/// How much of a box's width and height is left on each side when a map fits its data.
const FIT_MARGIN: f64 = 0.05;

/// Where a map is seen from: the place in its middle, in degrees, how near (0 to 20), the
/// heading at its top, in degrees clockwise from north (−180 to 180), and its tilt (0 to 60).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapView {
    pub lat: f64,
    pub lon: f64,
    pub zoom: f64,
    pub turn: f64,
    pub tilt: f64,
}

/// Why a view can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapViewUnread;

/// `degrees` as a heading from −180 to 180.
fn heading(degrees: f64) -> f64 {
    let turned = (degrees + 180.0).rem_euclid(360.0) - 180.0;
    // −180 and 180 are one heading: written as it was given where it's either.
    if turned == -180.0 && degrees > 0.0 { 180.0 } else { turned }
}

impl MapView {
    /// This view with each number held within its range, and any that isn't a number made 0.
    pub fn cleaned(self) -> MapView {
        let or = |v: f64| if v.is_finite() { v } else { 0.0 };
        MapView {
            lat: or(self.lat).clamp(-MAP_MOST_LATITUDE, MAP_MOST_LATITUDE),
            lon: heading(or(self.lon)),
            zoom: or(self.zoom).clamp(0.0, MAP_MOST_ZOOM),
            turn: heading(or(self.turn)),
            tilt: or(self.tilt).clamp(0.0, MAP_MOST_TILT),
        }
    }

    /// The view `t` of the way from `a` to `b`, `t` from 0 to 1: starting and ending gently, its
    /// middle moving straight across Web Mercator the short way round the world, its zoom evenly,
    /// and turning the short way round.
    pub fn between(a: MapView, b: MapView, t: f64) -> MapView {
        let (a, b) = (a.cleaned(), b.cleaned());
        if t.is_nan() || t <= 0.0 {
            return a;
        }
        if t >= 1.0 {
            return b;
        }
        let s = t * t * (3.0 - 2.0 * t);
        let (from, to) = (to_world(LonLat { lon: a.lon, lat: a.lat }), to_world(LonLat { lon: b.lon, lat: b.lat }));
        let across = (to.0 - from.0 + MAP_WORLD / 2.0).rem_euclid(MAP_WORLD) - MAP_WORLD / 2.0;
        let place = from_world((from.0 + across * s, from.1 + (to.1 - from.1) * s));
        let turn = (b.turn - a.turn + 180.0).rem_euclid(360.0) - 180.0;
        MapView {
            lat: place.lat,
            lon: place.lon,
            zoom: a.zoom + (b.zoom - a.zoom) * s,
            turn: a.turn + turn * s,
            tilt: a.tilt + (b.tilt - a.tilt) * s,
        }
        .cleaned()
    }

    /// The view, turned to north and flat, that shows all of `bounds` in a box `box_w` by
    /// `box_h`, with a twentieth of the box left on each side, as near as zoom 20. `bounds` may
    /// run east past 180, as [`map_bounds`] gives it for data across the antimeridian.
    pub fn fitting(bounds: Bounds, box_w: f64, box_h: f64) -> MapView {
        let side = |v: f64| if v.is_finite() && v > 0.0 { v } else { 1.0 };
        let (box_w, box_h) = (side(box_w), side(box_h));
        let (_, north) = to_world(LonLat { lon: 0.0, lat: bounds.north });
        let (_, south) = to_world(LonLat { lon: 0.0, lat: bounds.south });
        // Not held to the world, so that an east past 180 lies past its edge. Data of no width or
        // height fits at any zoom, so it's as near as can be.
        let west = world_x(bounds.west);
        let east = world_x(bounds.east).max(west);
        let room = 1.0 - 2.0 * FIT_MARGIN;
        let fits = |data: f64, room: f64| if data > 0.0 { (room / data).log2() } else { f64::INFINITY };
        let zoom = fits(east - west, box_w * room).min(fits(south - north, box_h * room));
        let middle = from_world(((west + east) / 2.0, (north + south) / 2.0));
        MapView { lat: middle.lat, lon: middle.lon, zoom: if zoom.is_nan() { 0.0 } else { zoom.min(MAP_MOST_ZOOM) }, turn: 0.0, tilt: 0.0 }.cleaned()
    }

    /// How far to move `world_x`, in world units at zoom 0, a whole number of worlds, so that it
    /// lies within half a world of this view's middle: what a whole feature is moved by, its
    /// first vertex's world x given, before [`Self::to_box`].
    pub fn nearest_copy(&self, world_x: f64) -> f64 {
        let middle = self::world_x(self.cleaned().lon);
        let worlds = ((middle - world_x) / MAP_WORLD).round();
        if worlds.is_finite() { worlds * MAP_WORLD } else { 0.0 }
    }

    /// Where `world`, a place in world units at zoom 0, lies in a box `box_w` by `box_h` showing
    /// this view, in the box's units from its top-left corner.
    pub fn to_box(&self, world: (f64, f64), box_w: f64, box_h: f64) -> (f64, f64) {
        let view = self.cleaned();
        let middle = to_world(LonLat { lon: view.lon, lat: view.lat });
        let scale = view.zoom.exp2();
        let (dx, dy) = ((world.0 - middle.0) * scale, (world.1 - middle.1) * scale);
        let (sin, cos) = view.turn.to_radians().sin_cos();
        (box_w / 2.0 + dx * cos + dy * sin, box_h / 2.0 - dx * sin + dy * cos)
    }

    /// The place in world units at zoom 0 that lies at `at` in a box `box_w` by `box_h` showing
    /// this view: [`Self::to_box`] undone.
    pub fn from_box(&self, at: (f64, f64), box_w: f64, box_h: f64) -> (f64, f64) {
        let view = self.cleaned();
        let middle = to_world(LonLat { lon: view.lon, lat: view.lat });
        let scale = view.zoom.exp2();
        let (sin, cos) = view.turn.to_radians().sin_cos();
        let (u, v) = (at.0 - box_w / 2.0, at.1 - box_h / 2.0);
        (middle.0 + (u * cos - v * sin) / scale, middle.1 + (u * sin + v * cos) / scale)
    }
}

/// Reads `<lat> <lon> <zoom> [<turn> [<tilt>]]`, as `Display` writes it: each a number within
/// its range, a latitude past ±85.05113 held there.
impl FromStr for MapView {
    type Err = MapViewUnread;

    fn from_str(text: &str) -> Result<MapView, MapViewUnread> {
        let numbers: Vec<f64> = text.split_whitespace().map(|word| word.parse::<f64>().ok().filter(|n| n.is_finite())).collect::<Option<_>>().ok_or(MapViewUnread)?;
        if !(3..=5).contains(&numbers.len()) {
            return Err(MapViewUnread);
        }
        let get = |at: usize| numbers.get(at).copied().unwrap_or(0.0);
        let view = MapView { lat: get(0), lon: get(1), zoom: get(2), turn: get(3), tilt: get(4) };
        let within = (-90.0..=90.0).contains(&view.lat)
            && (-180.0..=180.0).contains(&view.lon)
            && (0.0..=MAP_MOST_ZOOM).contains(&view.zoom)
            && (-180.0..=180.0).contains(&view.turn)
            && (0.0..=MAP_MOST_TILT).contains(&view.tilt);
        if !within {
            return Err(MapViewUnread);
        }
        Ok(MapView { lat: view.lat.clamp(-MAP_MOST_LATITUDE, MAP_MOST_LATITUDE), ..view })
    }
}

/// Writes the latitude, longitude and zoom, then the turn and the tilt only as far as they're
/// more than nothing, each as briefly as reads back the same.
impl fmt::Display for MapView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let view = self.cleaned();
        // Adding nothing makes a minus nothing plain nothing.
        write!(f, "{} {} {}", view.lat + 0.0, view.lon + 0.0, view.zoom + 0.0)?;
        if view.turn != 0.0 || view.tilt != 0.0 {
            write!(f, " {}", view.turn + 0.0)?;
        }
        if view.tilt != 0.0 {
            write!(f, " {}", view.tilt + 0.0)?;
        }
        Ok(())
    }
}

/// How far east `lon` lies in world units at zoom 0, not held to the world.
fn world_x(lon: f64) -> f64 {
    (lon + 180.0) / 360.0 * MAP_WORLD
}

/// Where `place` lies on the Web Mercator world at zoom 0, 512 units a side, west and north
/// at 0: its latitude held within ±85.05113.
pub fn to_world(place: LonLat) -> (f64, f64) {
    let lat = place.lat.clamp(-MAP_MOST_LATITUDE, MAP_MOST_LATITUDE).to_radians();
    let y = (1.0 - (PI / 4.0 + lat / 2.0).tan().ln() / PI) / 2.0 * MAP_WORLD;
    (world_x(place.lon), y)
}

/// The place at `world` on the Web Mercator world at zoom 0: [`to_world`] undone, its latitude
/// held within ±85.05113 and its longitude wrapped within ±180, so that a place past the world's
/// east edge is on the world's west.
pub fn from_world(world: (f64, f64)) -> LonLat {
    let lon = heading(world.0 / MAP_WORLD * 360.0 - 180.0);
    let lat = (PI * (1.0 - 2.0 * world.1 / MAP_WORLD)).sinh().atan().to_degrees();
    LonLat { lon, lat: lat.clamp(-MAP_MOST_LATITUDE, MAP_MOST_LATITUDE) }
}

/// Where all of `data` lies, or `None` if it has no places. Data across the antimeridian is
/// taken the narrow way: where it's narrower with the places west of 0 moved a world east,
/// its bounds run east past 180, and [`unwrapped_lon`] moves each place as they do.
pub fn map_bounds(data: &MapData) -> Option<Bounds> {
    let mut plain: Option<Bounds> = None;
    // The furthest west of the places east of 0, and the furthest east of those west of it.
    let (mut east_side, mut west_side) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut add = |place: &LonLat| {
        let b = plain.get_or_insert(Bounds { west: place.lon, south: place.lat, east: place.lon, north: place.lat });
        b.west = b.west.min(place.lon);
        b.east = b.east.max(place.lon);
        b.south = b.south.min(place.lat);
        b.north = b.north.max(place.lat);
        if place.lon >= 0.0 {
            east_side = east_side.min(place.lon);
        } else {
            west_side = west_side.max(place.lon);
        }
    };
    for feature in data.layers.iter().flat_map(|layer| &layer.features) {
        match &feature.shape {
            Shape::Points(points) => points.iter().for_each(&mut add),
            Shape::Lines(lines) => lines.iter().flatten().for_each(&mut add),
            Shape::Polygons(polygons) => polygons.iter().flatten().flatten().for_each(&mut add),
        }
    }
    let plain = plain?;
    let across = west_side + 360.0 - east_side;
    let both_sides = east_side.is_finite() && west_side.is_finite();
    Some(if both_sides && across < plain.east - plain.west { Bounds { west: east_side, east: west_side + 360.0, ..plain } } else { plain })
}

/// Makes the line or ring `points` continuous across ±180: each longitude is moved by whole
/// worlds of 360 degrees so that it's at most 180 from the one before, and may then run past ±180.
pub fn unwrap_ring(points: &mut [LonLat]) {
    for at in 1..points.len() {
        let before = points[at - 1].lon;
        let apart = points[at].lon - before;
        if apart.is_finite() {
            points[at].lon -= 360.0 * (apart / 360.0).round();
        }
    }
}

/// `lon` as it lies within `bounds` as [`map_bounds`] gives them: a world east of where it is
/// if they run past 180 and it's west of 0, so that data across the antimeridian is one piece.
pub fn unwrapped_lon(lon: f64, bounds: &Bounds) -> f64 {
    if bounds.east > 180.0 && lon < 0.0 { lon + 360.0 } else { lon }
}

/// Where a map's view goes in the show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MapAim {
    /// To the view it starts at.
    Start,
    /// To one of its views.
    View(MapView),
}

/// Where the map `on` goes when the show is `step_past_click` clicks past the one it appears
/// on: its start until then, then a view a click, staying at the last.
pub fn map_aim(on: &MapOn, step_past_click: usize) -> MapAim {
    match step_past_click.min(on.views.len()) {
        0 => MapAim::Start,
        at => MapAim::View(on.views[at - 1]),
    }
}
