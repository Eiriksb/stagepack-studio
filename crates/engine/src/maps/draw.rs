//! Drawing a view of a map's data into a pixmap of its box, its labels and its feature panel,
//! and finding the feature under a point.
//!
//! The data is projected to world units once, in [`Projected`]. Each frame then moves each
//! feature whose world bounds meet the view to the copy of the world nearest the view's middle,
//! as a whole, and maps it into the box: see the antimeridian contract in `view.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapMut, Shader, Stroke, Transform};
use zeno::{Command, Mask, Scratch, Vector};
use toolkit::{Color, Theme};

use super::basemap::{self, Ground, GroundLabelsKept, basemap_style};
use super::{Bounds, Feature, LonLat, MAP_WORLD, MapData, MapStyle, MapView, Shape, from_world, to_world, unwrap_ring};
use crate::builtins::mixed;
use crate::text::{Align, Fonts, ShapedText, TextRun, draw_text, draw_text_halo, shape_text, weight_for};

/// How large a map's labels are, in slide units.
pub const MAP_LABEL_SIZE: f32 = 22.0;
/// How far a label's halo reaches past its letters, in slide units.
pub(super) const LABEL_HALO: f32 = 3.0;
/// The most labels drawn in a frame.
const MOST_LABELS: usize = 300;
/// The most labels tried in a frame, placed or not: a frame of crowded labels stops there.
const MOST_LABELS_TRIED: usize = 20 * MOST_LABELS;
/// How many shaped labels a map keeps before it lets go of them all.
const MOST_LABELS_KEPT: usize = 8192;
/// How far right of its point a point's label starts, in slide units.
const LABEL_GAP: f32 = 4.0;
/// How wide the ring round a point is, in slide units.
const POINT_RING: f32 = 1.5;
/// How much further than a feature's own edge a press still hits it, in slide units.
const HIT_SLACK: f32 = 6.0;
/// How much wider a highlighted feature's outline is, in slide units.
const HIGHLIGHT_WIDER: f32 = 2.0;
/// How opaque a polygon's fill is, and a highlighted polygon's.
const FILL_OPACITY: f32 = 0.35;
const HIGHLIGHT_FILL_OPACITY: f32 = 0.55;
/// How far the map's ground is from the background toward the text colour.
const GROUND_TOWARD_TEXT: f32 = 0.06;
/// The nearest two vertices kept in a frame are, in pixels.
const LEAST_STEP: f32 = 0.5;
/// The most fields a feature's panel lists, and the most characters of each value and each name.
const PANEL_MOST_FIELDS: usize = 12;
const PANEL_MOST_CHARS: usize = 80;
const PANEL_NAME_MOST_CHARS: usize = 40;

/// A place in world units at zoom 0.
pub(super) type World = (f64, f64);

/// A feature's shape in world units.
#[derive(Clone)]
pub(super) enum Parts {
    Points(Vec<World>),
    Lines(Vec<Vec<World>>),
    Polygons(Vec<Vec<Vec<World>>>),
}

/// A feature projected once: its shape, made continuous across ±180, the world x of its first
/// vertex, which the whole of it is moved by, its world bounds, where its label goes, and the
/// text of its label, if its layer's style names a field it has: none of its other fields.
#[derive(Clone)]
pub(super) struct Placed {
    pub(super) parts: Parts,
    pub(super) reference: f64,
    /// West, north, east, south: least x, least y, most x, most y.
    pub(super) bounds: [f64; 4],
    label_at: Option<World>,
    label: Option<Box<str>>,
}

/// What a label is shaped from, the theme's font and text colour being the same for all of a
/// frame's: its text.
type LabelKey = Box<str>;

/// The labels a map has shaped and drawn so far, all in one font and colour.
#[derive(Default)]
struct LabelsKept {
    /// The font and colour they're shaped in.
    style: Option<(String, [u8; 4])>,
    shaped: HashMap<LabelKey, ShapedText>,
    /// Each drawn, halo and all, at the scale it was drawn at, and how many bytes they take.
    pictures: HashMap<(LabelKey, u32), Arc<Pixmap>>,
    bytes: usize,
}

/// A map's data projected to world units once, with each feature's world bounds, and the
/// labels shaped for it so far.
pub struct Projected {
    pub(super) layers: Vec<Vec<Placed>>,
    labels: Mutex<LabelsKept>,
    /// The background's labels shaped and drawn so far, and its attribution.
    pub(super) ground_labels: Mutex<GroundLabelsKept>,
}

impl Projected {
    /// `data` projected to Web Mercator world units at zoom 0: each line and ring made
    /// continuous across ±180, each point and each part of a feature moved by whole worlds to lie
    /// by its first, and each feature's label kept from the field its layer's style in `styles`
    /// names, if any. Only the labels are kept of the fields.
    pub fn new(data: &MapData, styles: &[MapStyle]) -> Projected {
        let layers = data
            .layers
            .iter()
            .enumerate()
            .map(|(at, layer)| {
                let field = styles.get(at).and_then(|style| style.label.as_deref());
                layer.features.iter().map(|feature| place(feature, field)).collect()
            })
            .collect();
        Projected { layers, labels: Mutex::new(LabelsKept::default()), ground_labels: Mutex::new(GroundLabelsKept::default()) }
    }

    /// The same features with those of `left_out`, as (layer, feature), shapeless and unlabelled,
    /// each in its place, so that the rest keep their numbers: what a tilted map's ground is drawn
    /// from, its raised shapes standing on it instead.
    pub fn without(&self, left_out: &[(usize, usize)]) -> Projected {
        let mut layers = self.layers.clone();
        for &(layer, feature) in left_out {
            if let Some(placed) = layers.get_mut(layer).and_then(|layer| layer.get_mut(feature)) {
                placed.parts = Parts::Polygons(Vec::new());
                placed.label = None;
                placed.label_at = None;
            }
        }
        Projected { layers, labels: Mutex::new(LabelsKept::default()), ground_labels: Mutex::new(GroundLabelsKept::default()) }
    }

    /// How many features each layer has.
    pub fn features(&self) -> Vec<usize> {
        self.layers.iter().map(Vec::len).collect()
    }

    /// The features `features`, as (layer, feature), that have a place, each moved by whole worlds
    /// to lie by the first's: their world bounds, west, north, east, south.
    fn bounds_of(&self, features: &[(usize, usize)]) -> Option<[f64; 4]> {
        let placed = features.iter().filter_map(|&(layer, feature)| self.layers.get(layer)?.get(feature)).filter(|placed| placed.bounds[0].is_finite());
        let mut near: Option<MapView> = None;
        let mut union: Option<[f64; 4]> = None;
        for placed in placed {
            // Each is unwrapped beside the first, as a feature's parts are beside its first vertex.
            let near = *near.get_or_insert_with(|| {
                let place = from_world((placed.reference, MAP_WORLD / 2.0));
                MapView { lat: 0.0, lon: place.lon, zoom: 0.0, turn: 0.0, tilt: 0.0 }
            });
            let shift = near.nearest_copy(placed.reference);
            let [w, n, e, s] = placed.bounds;
            let u = union.get_or_insert([w + shift, n, e + shift, s]);
            *u = [u[0].min(w + shift), u[1].min(n), u[2].max(e + shift), u[3].max(s)];
        }
        union
    }

    /// The view, turned to north and flat, that fits all of `features`, as (layer, feature), in a
    /// box `box_w` by `box_h`, as [`MapView::fitting`] fits data: those across ±180 the narrow way,
    /// its longitude within ±180. Features at one place alone are seen from `zoom`. `None` if none
    /// of them has a place.
    pub fn fitting(&self, features: &[(usize, usize)], box_w: f64, box_h: f64, zoom: f64) -> Option<MapView> {
        let [west, north, east, south] = self.bounds_of(features)?;
        if east <= west && south <= north {
            let place = from_world((west, north));
            return Some(MapView { lat: place.lat, lon: place.lon, zoom, turn: 0.0, tilt: 0.0 }.cleaned());
        }
        let lon = |x: f64| x / MAP_WORLD * 360.0 - 180.0;
        let lat = |y: f64| from_world((0.0, y)).lat;
        // Moved a world east if it starts west of the world, so that only its east runs past 180.
        let worlds = if lon(west) < -180.0 { 360.0 } else { 0.0 };
        let bounds = Bounds { west: lon(west) + worlds, south: lat(south), east: lon(east) + worlds, north: lat(north) };
        Some(MapView::fitting(bounds, box_w, box_h))
    }

    /// Whether all of `features`, as (layer, feature), lie within a box `box_w` by `box_h` seen
    /// from `view`, each the copy of it nearest the view's middle.
    pub fn within(&self, features: &[(usize, usize)], view: MapView, box_w: f64, box_h: f64) -> bool {
        let inside = |(x, y): (f64, f64)| (-0.5..=box_w + 0.5).contains(&x) && (-0.5..=box_h + 0.5).contains(&y);
        features.iter().filter_map(|&(layer, feature)| self.layers.get(layer)?.get(feature)).filter(|placed| placed.bounds[0].is_finite()).all(|placed| {
            let shift = view.nearest_copy(placed.reference);
            let [w, n, e, s] = placed.bounds;
            [(w, n), (e, n), (e, s), (w, s)].into_iter().all(|(x, y)| inside(view.to_box((x + shift, y), box_w, box_h)))
        })
    }

    /// Where the feature `(layer, feature)` is, in a box `box_w` by `box_h` seen from `view`: where
    /// its label goes, or the middle of its bounds. `None` if it has no place.
    pub fn anchor_in_box(&self, (layer, feature): (usize, usize), view: MapView, box_w: f64, box_h: f64) -> Option<(f64, f64)> {
        let placed = self.layers.get(layer)?.get(feature).filter(|placed| placed.bounds[0].is_finite())?;
        let [w, n, e, s] = placed.bounds;
        let (x, y) = placed.label_at.unwrap_or(((w + e) / 2.0, (n + s) / 2.0));
        Some(view.to_box((x + view.nearest_copy(placed.reference), y), box_w, box_h))
    }
}

/// `points` made continuous across ±180, in world units.
fn unwrapped(points: &[LonLat]) -> Vec<World> {
    let mut points = points.to_vec();
    unwrap_ring(&mut points);
    points.into_iter().map(to_world).collect()
}

/// `part` moved by whole worlds so that its first vertex lies within half a world of `reference`.
fn beside(mut part: Vec<World>, reference: Option<f64>) -> Vec<World> {
    if let (Some(reference), Some(first)) = (reference, part.first()) {
        let worlds = ((reference - first.0) / MAP_WORLD).round();
        if worlds != 0.0 && worlds.is_finite() {
            part.iter_mut().for_each(|vertex| vertex.0 += worlds * MAP_WORLD);
        }
    }
    part
}

fn place(feature: &Feature, label_field: Option<&str>) -> Placed {
    let mut reference = None;
    let mut next = |points: &[LonLat]| {
        let part = beside(unwrapped(points), reference);
        if reference.is_none() {
            reference = part.first().map(|first| first.0);
        }
        part
    };
    let parts = match &feature.shape {
        // Points aren't a line: each is moved by whole worlds to lie by the first, alone.
        Shape::Points(points) => {
            let first = points.first().map(|first| to_world(*first).0);
            reference = first;
            Parts::Points(points.iter().map(|point| beside(vec![to_world(*point)], first)[0]).collect())
        }
        Shape::Lines(lines) => Parts::Lines(lines.iter().map(|line| next(line)).collect()),
        Shape::Polygons(polygons) => Parts::Polygons(polygons.iter().map(|rings| rings.iter().map(|ring| next(ring)).collect()).collect()),
    };
    let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut add = |&(x, y): &World| {
        bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
    };
    match &parts {
        Parts::Points(points) => points.iter().for_each(&mut add),
        Parts::Lines(lines) => lines.iter().flatten().for_each(&mut add),
        Parts::Polygons(polygons) => polygons.iter().flatten().flatten().for_each(&mut add),
    }
    let label_at = match &parts {
        Parts::Points(points) => points.first().copied(),
        Parts::Lines(lines) => lines.first().and_then(|line| line.get(line.len() / 2)).copied(),
        Parts::Polygons(polygons) => polygons.first().and_then(|rings| {
            let outer = rings.first()?;
            centroid(outer).filter(|middle| contains(rings, *middle)).or_else(|| outer.first().copied())
        }),
    };
    let label = label_field
        .and_then(|field| feature.fields.iter().find(|(name, _)| &**name == field))
        .map(|(_, value)| label_text(value))
        .filter(|text| !text.is_empty())
        .map(Box::from);
    Placed { parts, reference: reference.unwrap_or(0.0), bounds, label_at, label }
}

/// The most characters of a label.
const LABEL_MOST_CHARS: usize = 80;

/// What a label of the field value `value` says: on one line, its spaces and controls each a
/// space, trimmed, and cut to [`LABEL_MOST_CHARS`], the last of them `…`.
fn label_text(value: &str) -> String {
    let one_line: String = value.trim().chars().map(|c| if c.is_control() || c.is_whitespace() { ' ' } else { c }).collect();
    if one_line.chars().count() > LABEL_MOST_CHARS {
        let cut: String = one_line.chars().take(LABEL_MOST_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    } else {
        one_line
    }
}

/// The middle of the area `ring` encloses, if it encloses any.
fn centroid(ring: &[World]) -> Option<World> {
    let (x0, y0) = *ring.first()?;
    let (mut area, mut cx, mut cy) = (0.0, 0.0, 0.0);
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        // About the first vertex, so that large world numbers lose nothing.
        let (ax, ay, bx, by) = (a.0 - x0, a.1 - y0, b.0 - x0, b.1 - y0);
        let cross = ax * by - bx * ay;
        area += cross;
        cx += (ax + bx) * cross;
        cy += (ay + by) * cross;
    }
    (area.abs() > f64::EPSILON * 16.0).then(|| (x0 + cx / (3.0 * area), y0 + cy / (3.0 * area)))
}

/// Whether `at` is inside `rings`, even-odd.
pub(super) fn contains<P: Copy + Into<(f64, f64)>>(rings: &[Vec<P>], at: (f64, f64)) -> bool {
    let mut inside = false;
    for ring in rings {
        let Some(&last) = ring.last() else { continue };
        let mut before: (f64, f64) = last.into();
        for &vertex in ring {
            let now: (f64, f64) = vertex.into();
            if (now.1 > at.1) != (before.1 > at.1) && at.0 < (before.0 - now.0) * (at.1 - now.1) / (before.1 - now.1) + now.0 {
                inside = !inside;
            }
            before = now;
        }
    }
    inside
}

/// How a view of a map is looked at in a frame: where from, which layers are hidden, which
/// features, as (layer, feature), are highlighted, how many pixels a slide unit is, the
/// background map under the data, if it has one, and whether that background's attribution is
/// drawn: always, but on a tilted map's ground picture, where it's drawn upright afterwards.
#[derive(Clone, Copy, Debug)]
pub struct MapLook<'a> {
    pub view: MapView,
    pub hidden: &'a [bool],
    pub highlight: &'a [(usize, usize)],
    pub scale: f32,
    pub ground: Option<Ground<'a>>,
    pub attribution: bool,
}

impl MapLook<'_> {
    pub(super) fn hides(&self, layer: usize) -> bool {
        self.hidden.get(layer).copied().unwrap_or(false)
    }
}

/// A view mapped into a box in pixels: [`MapView::to_box`], at a scale, worked out once a frame.
pub(super) struct Frame {
    pub(super) view: MapView,
    middle: World,
    /// Pixels a world unit.
    pub(super) k: f64,
    sin: f64,
    cos: f64,
    pub(super) half: (f64, f64),
}

impl Frame {
    pub(super) fn new(view: MapView, scale: f32, w: u32, h: u32) -> Frame {
        let view = view.cleaned();
        let middle = to_world(LonLat { lon: view.lon, lat: view.lat });
        let scale = if scale.is_finite() && scale > 0.0 { f64::from(scale) } else { 1.0 };
        let (sin, cos) = view.turn.to_radians().sin_cos();
        Frame { view, middle, k: view.zoom.exp2() * scale, sin, cos, half: (f64::from(w) / 2.0, f64::from(h) / 2.0) }
    }

    /// How far a feature whose first vertex is at world x `reference` is moved: to the copy of
    /// the world nearest the view's middle, as [`MapView::nearest_copy`] says.
    pub(super) fn shift(&self, reference: f64) -> f64 {
        self.view.nearest_copy(reference)
    }

    /// Where `vertex`, moved `shift` east, lies in the box, in pixels: kept in f64, as at zoom 20
    /// a far vertex is a billion pixels away, until it's clipped to the box.
    pub(super) fn to_pixel(&self, (x, y): World, shift: f64) -> (f64, f64) {
        let (dx, dy) = ((x + shift - self.middle.0) * self.k, (y - self.middle.1) * self.k);
        (self.half.0 + dx * self.cos + dy * self.sin, self.half.1 - dx * self.sin + dy * self.cos)
    }

    fn to_world(&self, (px, py): (f64, f64)) -> World {
        let (u, v) = (px - self.half.0, py - self.half.1);
        (self.middle.0 + (u * self.cos - v * self.sin) / self.k, self.middle.1 + (u * self.sin + v * self.cos) / self.k)
    }

    /// The world bounds of the pixels from `-pad` to the box's size and `pad` more.
    fn seen(&self, pad: f64) -> [f64; 4] {
        let (w, h) = (self.half.0 * 2.0, self.half.1 * 2.0);
        let corners = [(-pad, -pad), (w + pad, -pad), (-pad, h + pad), (w + pad, h + pad)].map(|corner| self.to_world(corner));
        corners.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, &(x, y)| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])
    }
}

/// Whether `bounds` moved `shift` east meets `seen`.
fn meets(bounds: &[f64; 4], shift: f64, seen: &[f64; 4]) -> bool {
    bounds[0] + shift <= seen[2] && bounds[2] + shift >= seen[0] && bounds[1] <= seen[3] && bounds[3] >= seen[1]
}

/// What the map's box is filled with under its data: the background a little toward the text.
pub fn map_ground(theme: &Theme) -> Color {
    mixed(theme.background, theme.text, GROUND_TOWARD_TEXT)
}

pub(super) fn paint(colour: Color, opacity: f32) -> Paint<'static> {
    let alpha = (f32::from(colour.a) * opacity.clamp(0.0, 1.0)).round() as u8;
    Paint { shader: Shader::SolidColor(tiny_skia::Color::from_rgba8(colour.r, colour.g, colour.b, alpha)), anti_alias: true, ..Paint::default() }
}

pub(super) fn round_stroke(width: f32) -> Stroke {
    Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }
}

/// Builds a frame's paths in pixels: each part's vertices mapped, those nearer the last kept
/// than [`LEAST_STEP`] left out, and clipped to the box with room to spare.
pub(super) struct Paths<'f> {
    frame: &'f Frame,
    /// The box and its room, in pixels: left, top, right, bottom.
    clip: [f64; 4],
    mapped: Vec<(f64, f64)>,
    clipped: Vec<(f64, f64)>,
    /// Room for clipping a ring, kept from one ring to the next.
    from: Vec<(f64, f64)>,
    /// How far a vertex left out may be from what's drawn, in pixels.
    astray: f64,
}

impl<'f> Paths<'f> {
    /// Paths mapped into `frame`, clipped to `clip`, in pixels: left, top, right, bottom.
    pub(super) fn new(frame: &'f Frame, clip: [f64; 4]) -> Paths<'f> {
        Paths { frame, clip, mapped: Vec::new(), clipped: Vec::new(), from: Vec::new(), astray: MOST_ASTRAY }
    }

    /// These paths, a vertex left out where it's at most `astray` pixels from what's drawn.
    pub(super) fn astray(self, astray: f64) -> Paths<'f> {
        Paths { astray, ..self }
    }

    /// `part` moved `shift` east and mapped into pixels, into `self.mapped`.
    fn map(&mut self, part: &[World], shift: f64, ring: bool) {
        self.mapped.clear();
        for &vertex in part {
            let at = self.frame.to_pixel(vertex, shift);
            match self.mapped.last() {
                Some(last) if (at.0 - last.0).powi(2) + (at.1 - last.1).powi(2) < f64::from(LEAST_STEP * LEAST_STEP) => {}
                _ => self.mapped.push(at),
            }
        }
        // A line keeps its end, however near the vertex before it.
        if !ring && let (Some(&end), Some(&kept)) = (part.last(), self.mapped.last()) {
            let end = self.frame.to_pixel(end, shift);
            if end != kept {
                self.mapped.push(end);
            }
        }
        simplify(&mut self.mapped, self.astray);
    }

    fn inside(&self, (x, y): (f64, f64)) -> bool {
        x >= self.clip[0] && x <= self.clip[2] && y >= self.clip[1] && y <= self.clip[3]
    }

    /// Adds the ring `part`, moved `shift` east, to `path`, clipped to the box.
    pub(super) fn ring(&mut self, path: &mut Outline, part: &[World], shift: f64) {
        self.map(part, shift, true);
        let ring: &[(f64, f64)] = if self.mapped.iter().all(|at| self.inside(*at)) {
            &self.mapped
        } else {
            clip_ring(&self.mapped, self.clip, &mut self.clipped, &mut self.from);
            &self.clipped
        };
        if ring.len() < 3 {
            return;
        }
        path.push(Command::MoveTo(vector(ring[0])));
        path.extend(ring[1..].iter().map(|&at| Command::LineTo(vector(at))));
        path.push(Command::Close);
    }

    /// Adds the line `part`, moved `shift` east, to `path`, clipped to the box: in pieces where
    /// it leaves the box and comes back.
    pub(super) fn line(&mut self, path: &mut impl LineSink, part: &[World], shift: f64) {
        self.map(part, shift, false);
        if self.mapped.len() < 2 {
            if let Some(&(x, y)) = self.mapped.first().filter(|at| self.inside(**at)) {
                // A line of one place, all its points within half a pixel, is a dot.
                path.move_to(x as f32, y as f32);
                path.line_to(x as f32, y as f32);
            }
            return;
        }
        if self.mapped.iter().all(|at| self.inside(*at)) {
            path.move_to(self.mapped[0].0 as f32, self.mapped[0].1 as f32);
            for at in &self.mapped[1..] {
                path.line_to(at.0 as f32, at.1 as f32);
            }
            return;
        }
        let mut drawn_to: Option<(f64, f64)> = None;
        for pair in self.mapped.windows(2) {
            let Some((from, to)) = clip_segment(pair[0], pair[1], self.clip) else {
                drawn_to = None;
                continue;
            };
            if drawn_to != Some(from) {
                path.move_to(from.0 as f32, from.1 as f32);
            }
            path.line_to(to.0 as f32, to.1 as f32);
            drawn_to = (to == pair[1]).then_some(to);
        }
    }
}

/// What a line is drawn into, in pixels: a path, or pieces of one.
pub(super) trait LineSink {
    fn move_to(&mut self, x: f32, y: f32);
    fn line_to(&mut self, x: f32, y: f32);
}

impl LineSink for PathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        PathBuilder::move_to(self, x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        PathBuilder::line_to(self, x, y);
    }
}

/// How far from where it is a vertex may be drawn, in pixels, as a frame leaves out those it can.
const MOST_ASTRAY: f64 = 0.25;
/// The most vertices in a row left out of a frame.
const MOST_SKIPPED: usize = 32;

/// Leaves out of `points`, a line or ring in pixels, the vertices that lie within
/// [`MOST_ASTRAY`] of the straight line the vertices kept either side of them make: so that what
/// is drawn is never further than that from the whole, and a line many pixels long of vertices a
/// pixel apart is drawn as a few. Its first and last stay.
fn simplify(points: &mut Vec<(f64, f64)>, astray: f64) {
    let n = points.len();
    if n < 3 {
        return;
    }
    let most = astray * astray;
    let (mut anchor, mut kept, mut start) = (points[0], 1, 1);
    for end in 2..n {
        let to = points[end];
        let fits = end - start < MOST_SKIPPED && points[start..end].iter().all(|&at| squared_distance(at, anchor, to) <= most);
        if !fits {
            // The one before is kept, and those after it are measured from it. Every vertex
            // from `start` on is still where it was, as no more than `start - 1` are kept.
            anchor = points[end - 1];
            points[kept] = anchor;
            kept += 1;
            start = end;
        }
    }
    points[kept] = points[n - 1];
    points.truncate(kept + 1);
}

/// How far `at` is from the segment `a` to `b`, squared.
fn squared_distance(at: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let along = dx * dx + dy * dy;
    let t = if along > 0.0 { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / along).clamp(0.0, 1.0) } else { 0.0 };
    (a.0 + dx * t - at.0).powi(2) + (a.1 + dy * t - at.1).powi(2)
}

/// `ring` clipped to the box `clip`, into `out`: Sutherland and Hodgman, an edge at a time.
pub(super) fn clip_ring(ring: &[(f64, f64)], clip: [f64; 4], out: &mut Vec<(f64, f64)>, from: &mut Vec<(f64, f64)>) {
    out.clear();
    out.extend_from_slice(ring);
    // Each edge as: which coordinate, the edge's value, and whether inside is above it.
    for (axis, edge, above) in [(0, clip[0], true), (0, clip[2], false), (1, clip[1], true), (1, clip[3], false)] {
        std::mem::swap(from, out);
        out.clear();
        let Some(&last) = from.last() else { return };
        let get = |at: (f64, f64)| if axis == 0 { at.0 } else { at.1 };
        let keeps = |at: (f64, f64)| if above { get(at) >= edge } else { get(at) <= edge };
        let mut before = last;
        for &now in from.iter() {
            if keeps(now) != keeps(before) {
                let t = (edge - get(before)) / (get(now) - get(before));
                out.push((before.0 + (now.0 - before.0) * t, before.1 + (now.1 - before.1) * t));
            }
            if keeps(now) {
                out.push(now);
            }
            before = now;
        }
    }
}

/// The part of the segment `a` to `b` inside the box `clip`, if any: Liang and Barsky.
pub(super) fn clip_segment(a: (f64, f64), b: (f64, f64), clip: [f64; 4]) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [(-dx, a.0 - clip[0]), (dx, clip[2] - a.0), (-dy, a.1 - clip[1]), (dy, clip[3] - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    if t0 > t1 {
        return None;
    }
    let at = |t: f64| if t == 0.0 { a } else if t == 1.0 { b } else { (a.0 + dx * t, a.1 + dy * t) };
    Some((at(t0), at(t1)))
}

/// Draws the map `projected` styled `styles`, one a layer, as `look` looks at it, into a pixmap
/// `w` by `h` pixels: its ground, or its background map and the background's labels if `look`
/// gives one; then each layer not hidden, earlier files first, its polygons filled even-odd and
/// outlined, then its lines, then its points; then the highlighted features in the accent; then
/// the labels; then, over a background map, its attribution, if `look` says it's drawn. The
/// data's labels are placed first, and the background's kept clear of them.
///
/// Each feature's vertices are mapped, thinned, clipped and stroked once, its features shared out
/// among the threads of the pool; then the frame is filled in bands of its rows, again shared out,
/// each band drawing what reaches into it.
pub fn draw_map(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, w: u32, h: u32) -> Pixmap {
    draw_map_within(projected, styles, look, theme, fonts, (w, h), MAP_MASK_BUDGET).0
}

/// The most bytes of polygon masks a frame holds at once, whatever its polygons: past it, a
/// polygon is laid by tiny-skia in each band it reaches, which holds only its path.
pub const MAP_MASK_BUDGET: usize = 32 << 20;

/// [`draw_map`], holding at most `budget` bytes of masks at once, and the most it held: for the
/// tests of that budget.
#[doc(hidden)]
pub fn draw_map_within(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, size: (u32, u32), budget: usize) -> (Pixmap, usize) {
    let (pixmap, (masks, _)) = draw_map_holding(projected, styles, look, theme, fonts, size, (budget, MAP_POINT_BUDGET));
    (pixmap, masks)
}

/// The most bytes of points' places a frame holds at once, whatever its points: past it, a
/// point's place is worked out again in each band it may reach.
pub const MAP_POINT_BUDGET: usize = 32 << 20;

/// [`draw_map`], holding at most `budgets` bytes of masks and of points' places at once, and the
/// most of each it held: for the tests of those budgets.
#[doc(hidden)]
pub fn draw_map_holding(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, (w, h): (u32, u32), budgets: (usize, usize)) -> (Pixmap, (usize, usize)) {
    let masks = MaskBudget::new(budgets.0);
    let points = MaskBudget::new(budgets.1);
    let Some(mut pixmap) = Pixmap::new(w.max(1), h.max(1)) else {
        return (Pixmap::new(1, 1).expect("a pixel"), (0, 0));
    };
    let scale = if look.scale.is_finite() && look.scale > 0.0 { look.scale } else { 1.0 };
    let frame = Frame::new(look.view, scale, pixmap.width(), pixmap.height());
    let size = (pixmap.width(), pixmap.height());
    let data_labels = |fonts: &mut Fonts, placed: Vec<PlacedLabel>| -> Vec<Mark<'static>> {
        placed
            .into_iter()
            .filter_map(|(shaped, (x, y, _, _), key)| label_picture(projected, &shaped, key, theme, fonts, scale, (x, y)))
            .map(|(picture, x, y)| Mark::stamp(picture, x, y))
            .collect()
    };
    let Some((ground, style)) = look.ground.and_then(|ground| Some((ground, basemap_style(ground.basemap, theme)?))) else {
        // The labels are placed and drawn on this thread, which has the fonts, while the pool's
        // threads make the shapes' marks.
        let mut labels = Vec::new();
        let marks = shape_marks(projected, styles, look, theme, &frame, scale, (&masks, &points), || {
            let placed = placed_labels(projected, styles, look, theme, fonts, &frame, size);
            labels = data_labels(fonts, placed);
        });
        fill_bands(&mut pixmap, map_ground(theme), &[&marks, &labels]);
        return (pixmap, (masks.peak.load(Ordering::SeqCst), points.peak.load(Ordering::SeqCst)));
    };
    // The data's marks are made on the pool while this thread has the background's made there
    // too, placing the data's labels meanwhile; then it places the background's labels clear of
    // the data's, and of the attribution's place.
    let (mut tiles, mut labels, mut ground_labels, mut attribution) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let marks = shape_marks(projected, styles, look, theme, &frame, scale, (&masks, &points), || {
        let mut collisions = Collisions::new(size.0, size.1);
        let mut placed = Vec::new();
        let made = basemap::tile_marks(ground, &style, &frame, size, scale, &masks, || {
            placed = placed_labels_in(projected, styles, look, theme, fonts, &frame, size, &mut collisions);
        });
        labels = data_labels(fonts, placed);
        let (credit, placed) = background_labels(projected, ground, &style, made.labels, theme, fonts, &mut collisions, (scale, size, look.attribution));
        ground_labels = placed.into_iter().map(|(mark, _)| mark).collect();
        attribution.extend(credit.map(|(mark, _)| mark));
        tiles = made.marks;
    });
    fill_bands(&mut pixmap, style.land, &[&tiles, &ground_labels, &marks, &labels, &attribution]);
    (pixmap, (masks.peak.load(Ordering::SeqCst), points.peak.load(Ordering::SeqCst)))
}

/// The bytes of masks, or of points' places, a frame may hold, holds, and has held at most.
pub(super) struct MaskBudget {
    most: usize,
    held: AtomicUsize,
    peak: AtomicUsize,
}

impl MaskBudget {
    fn new(most: usize) -> MaskBudget {
        MaskBudget { most, held: AtomicUsize::new(0), peak: AtomicUsize::new(0) }
    }

    /// Takes `bytes` of it, if there's room.
    pub(super) fn take(&self, bytes: usize) -> bool {
        let held = self.held.fetch_add(bytes, Ordering::SeqCst) + bytes;
        if held > self.most {
            self.held.fetch_sub(bytes, Ordering::SeqCst);
            return false;
        }
        self.peak.fetch_max(held, Ordering::SeqCst);
        true
    }
}

/// A picture to lay over a frame, and where its corner goes, in whole pixels.
type Stamp = (Arc<Pixmap>, i64, i64);

/// How far past a label's letters its picture reaches, in pixels at `scale`: its halo and a pixel.
fn label_pad(scale: f32) -> f32 {
    (LABEL_HALO * scale).ceil() + 1.0
}

/// The widest and highest a label's picture is, in pixels.
const LABEL_MOST_WIDTH: u32 = 2048;
const LABEL_MOST_HEIGHT: u32 = 256;

/// The most bytes of drawn labels a map keeps.
const MOST_LABEL_BYTES: usize = 48 << 20;

/// The picture of the label `shaped`, its halo in the background colour, drawn at `scale`, from
/// those kept or drawn now, and where it goes for the label's letters to start at `at`.
fn label_picture(projected: &Projected, shaped: &ShapedText, key: LabelKey, theme: &Theme, fonts: &mut Fonts, scale: f32, at: (f32, f32)) -> Option<Stamp> {
    let pad = label_pad(scale);
    let corner = ((at.0 - pad).round() as i64, (at.1 - pad).round() as i64);
    let mut kept = projected.labels.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let key = (key, scale.to_bits());
    if let Some(picture) = kept.pictures.get(&key) {
        return Some((picture.clone(), corner.0, corner.1));
    }
    // Held to a size, however its text came to be shaped.
    let w = (shaped.width * scale + 2.0 * pad).ceil().clamp(1.0, LABEL_MOST_WIDTH as f32) as u32;
    let h = (shaped.height * scale + 2.0 * pad).ceil().clamp(1.0, LABEL_MOST_HEIGHT as f32) as u32;
    let mut picture = Pixmap::new(w, h)?;
    let transform = Transform::from_translate(pad, pad).pre_scale(scale, scale);
    let mut target = picture.as_mut();
    draw_text_halo(&mut target, shaped, fonts, transform, theme.background, 2.0 * LABEL_HALO);
    draw_text(&mut target, shaped, fonts, transform);
    let bytes = picture.data().len();
    let picture_alone = Arc::new(picture);
    // One too large to keep among the rest is drawn for this frame only.
    if bytes > MOST_LABEL_BYTES / 16 {
        return Some((picture_alone, corner.0, corner.1));
    }
    let picture = picture_alone;
    if kept.bytes + bytes > MOST_LABEL_BYTES {
        kept.pictures.clear();
        kept.bytes = 0;
    }
    kept.pictures.insert(key, picture.clone());
    kept.bytes += bytes;
    Some((picture, corner.0, corner.1))
}

/// Something a frame draws, in pixels, and the rows it reaches from and to.
pub(super) struct Mark<'p> {
    what: Marked<'p>,
    top: f32,
    bottom: f32,
}

enum Marked<'p> {
    /// A path filled: a polygon, or a line or outline already stroked.
    Fill { path: Path, paint: Paint<'static>, rule: FillRule },
    /// A path stroked as it's laid: one a pixel wide or less, which is drawn as a hairline.
    Stroke { path: Path, paint: Paint<'static>, stroke: Stroke },
    /// A picture laid over the frame with its corner here, in whole pixels.
    Stamp { picture: Arc<Pixmap>, x: i64, y: i64 },
    /// How much of each pixel a shape covers, `width` a row, with its corner here, and where each
    /// row covers anything, filled with a colour, premultiplied.
    Mask { coverage: Vec<u8>, width: u32, spans: Vec<(u32, u32)>, colour: [u8; 4], x: i64, y: i64 },
    /// Rows of coverage, each only where it covers anything: where it starts and ends across and
    /// where its bytes start, the first row's corner here, filled with a colour, premultiplied.
    Rows { coverage: Vec<u8>, rows: Vec<(u32, u32, u32)>, colour: [u8; 4], x: i64, y: i64 },
    /// Dots stamped from `dots`' pictures at the places `run` of `places`, which a task of
    /// [`shape_marks`] holds for all its runs: `None` only until it's done.
    Dots { dots: Arc<Dots>, places: Option<Arc<Vec<DotAt>>>, run: std::ops::Range<usize> },
    /// Dots stamped from `dots`' pictures at the points of the features `features` of `layer`,
    /// those past the frame's budget of points: each band works out their places again.
    Far { dots: Arc<Dots>, layer: &'p [Placed], features: std::ops::Range<usize>, frame: &'p Frame, clip: [f64; 4] },
}

impl<'p> Mark<'p> {
    pub(super) fn fill(path: Path, paint: Paint<'static>, rule: FillRule) -> Mark<'p> {
        let bounds = path.bounds();
        Mark { top: bounds.top(), bottom: bounds.bottom(), what: Marked::Fill { path, paint, rule } }
    }

    /// `path` stroked with `paint` as `stroke` says: made into the outline of its sides here,
    /// once, or kept to be drawn as a hairline.
    pub(super) fn stroke(path: &Path, paint: Paint<'static>, stroke: Stroke) -> Option<Mark<'p>> {
        if stroke.width <= 1.0 {
            let bounds = path.bounds();
            let reach = stroke.width;
            return Some(Mark { top: bounds.top() - reach, bottom: bounds.bottom() + reach, what: Marked::Stroke { path: path.clone(), paint, stroke } });
        }
        Some(Mark::fill(path.stroke(&stroke, 1.0)?, paint, FillRule::Winding))
    }

    pub(super) fn stamp(picture: Arc<Pixmap>, x: i64, y: i64) -> Mark<'p> {
        Mark { top: y as f32, bottom: (y + i64::from(picture.height())) as f32, what: Marked::Stamp { picture, x, y } }
    }

    /// Rows of coverage `coverage`, each where it starts and ends across and where its bytes
    /// start, the first row's corner at `at`, filled with `colour`.
    pub(super) fn rows(coverage: Vec<u8>, rows: Vec<(u32, u32, u32)>, colour: Color, (x, y): (i64, i64)) -> Mark<'p> {
        let alpha = u32::from(colour.a);
        let premultiplied = |channel: u8| ((u32::from(channel) * alpha + 127) / 255) as u8;
        let colour = [premultiplied(colour.r), premultiplied(colour.g), premultiplied(colour.b), colour.a];
        let height = rows.len() as i64;
        Mark { top: y as f32, bottom: (y + height) as f32, what: Marked::Rows { coverage, rows, colour, x, y } }
    }

    /// Lays it over the band of rows from `top` held by `band`.
    fn draw(&self, band: &mut PixmapMut, top: u32) {
        let moved = Transform::from_translate(0.0, -(top as f32));
        match &self.what {
            Marked::Fill { path, paint, rule } => band.fill_path(path, paint, *rule, moved, None),
            Marked::Stroke { path, paint, stroke } => band.stroke_path(path, paint, stroke, moved, None),
            Marked::Stamp { picture, x, y } => stamp(band, picture, *x, *y - i64::from(top)),
            Marked::Mask { coverage, width, spans, colour, x, y } => blend_mask(band, coverage, *width, spans, *colour, (*x, *y - i64::from(top))),
            Marked::Rows { coverage, rows, colour, x, y } => blend_rows(band, coverage, rows, *colour, (*x, *y - i64::from(top))),
            Marked::Dots { dots, places, run } => {
                for &at in places.as_ref().and_then(|places| places.get(run.clone())).unwrap_or_default() {
                    dots.lay(band, at, top);
                }
            }
            Marked::Far { dots, layer, features, frame, clip } => {
                for placed in layer.get(features.clone()).unwrap_or_default() {
                    if let Parts::Points(points) = &placed.parts {
                        let shift = frame.shift(placed.reference);
                        points.iter().filter_map(|&point| dots.place(frame, point, shift, *clip)).for_each(|at| dots.lay(band, at, top));
                    }
                }
            }
        }
    }

    /// `path` rasterised once, here, as `style` says, filled with `colour` at `opacity`: a
    /// polygon's fill or outline, which is quicker so than laid by tiny-skia. `None` where it
    /// covers nothing.
    /// Past `budget`, it's kept as its path, which tiny-skia lays in each band it reaches.
    pub(super) fn shape(path: &[Command], style: zeno::Style, colour: Color, opacity: f32, scratch: &mut Scratch, budget: &MaskBudget) -> Option<Mark<'p>> {
        if path.is_empty() {
            return None;
        }
        // As large as the mask can be, its row spans and all: its path's bounds, and as far as a
        // stroke reaches past them.
        let reach = match &style {
            zeno::Style::Stroke(stroke) => stroke.width / 2.0 + 2.0,
            zeno::Style::Fill(_) => 2.0,
        };
        let points = path.iter().filter_map(|command| match *command {
            Command::MoveTo(at) | Command::LineTo(at) => Some(at),
            Command::QuadTo(_, at) | Command::CurveTo(_, _, at) => Some(at),
            Command::Close => None,
        });
        let (left, top, right, bottom) = points.fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), at| (l.min(at.x), t.min(at.y), r.max(at.x), b.max(at.y)));
        let (w, h) = (((right - left) + 2.0 * reach).max(1.0) as usize, ((bottom - top) + 2.0 * reach).max(1.0) as usize);
        let bytes = w * h + h * std::mem::size_of::<(u32, u32)>();
        if !budget.take(bytes) {
            return Mark::laid(path, style, colour, opacity);
        }
        let (coverage, placed) = Mask::with_scratch(path, scratch).style(style).render();
        if placed.width == 0 || placed.height == 0 {
            return None;
        }
        let alpha = (f32::from(colour.a) * opacity.clamp(0.0, 1.0)).round() as u32;
        let premultiplied = |channel: u8| ((u32::from(channel) * alpha + 127) / 255) as u8;
        let colour = [premultiplied(colour.r), premultiplied(colour.g), premultiplied(colour.b), alpha as u8];
        // Where each row covers anything, so that laying it skips what it doesn't.
        let spans = coverage
            .chunks(placed.width as usize)
            .map(|row| match row.iter().position(|&c| c != 0) {
                Some(first) => (first as u32, (row.len() - row.iter().rev().position(|&c| c != 0).unwrap_or(0)) as u32),
                None => (0, 0),
            })
            .collect();
        let (x, y) = (i64::from(placed.left), i64::from(placed.top));
        Some(Mark { top: y as f32, bottom: (y + i64::from(placed.height)) as f32, what: Marked::Mask { coverage, width: placed.width, spans, colour, x, y } })
    }
}

impl<'p> Mark<'p> {
    /// `path` kept to be laid by tiny-skia in each band, as `style` says: stroked into its
    /// outline here, once.
    fn laid(path: &[Command], style: zeno::Style, colour: Color, opacity: f32) -> Option<Mark<'p>> {
        let mut builder = PathBuilder::new();
        for command in path {
            match *command {
                Command::MoveTo(at) => builder.move_to(at.x, at.y),
                Command::LineTo(at) => builder.line_to(at.x, at.y),
                Command::QuadTo(a, b) => builder.quad_to(a.x, a.y, b.x, b.y),
                Command::CurveTo(a, b, c) => builder.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y),
                Command::Close => builder.close(),
            }
        }
        let path = builder.finish()?;
        match style {
            zeno::Style::Fill(fill) => {
                let rule = if fill == zeno::Fill::EvenOdd { FillRule::EvenOdd } else { FillRule::Winding };
                Some(Mark::fill(path, paint(colour, opacity), rule))
            }
            zeno::Style::Stroke(stroke) => Mark::stroke(&path, paint(colour, opacity), round_stroke(stroke.width)),
        }
    }
}

/// A path in pixels, as the rasteriser of polygons takes it.
pub(super) type Outline = Vec<Command>;

fn vector((x, y): (f64, f64)) -> Vector {
    Vector::new(x as f32, y as f32)
}

/// A polygon's fill, even-odd.
pub(super) fn even_odd() -> zeno::Style<'static> {
    zeno::Style::Fill(zeno::Fill::EvenOdd)
}

/// A polygon's outline, `width` pixels wide, its corners round.
pub(super) fn round_outline(width: f32) -> zeno::Style<'static> {
    let mut stroke = zeno::Stroke::new(width);
    stroke.join(zeno::Join::Round).cap(zeno::Cap::Round);
    zeno::Style::Stroke(stroke)
}

/// Lays `coverage`, a mask `width` a row covering each row's `spans`, with its corner at `at`,
/// over `pixmap` filled with `colour`, premultiplied: source over.
fn blend_mask(pixmap: &mut PixmapMut, coverage: &[u8], width: u32, spans: &[(u32, u32)], colour: [u8; 4], (x, y): (i64, i64)) {
    let (w, h) = (i64::from(pixmap.width()), i64::from(pixmap.height()));
    let mw = i64::from(width);
    let mh = coverage.len() as i64 / mw.max(1);
    let (top, bottom) = (y.max(0), (y + mh).min(h));
    if top >= bottom || colour[3] == 0 {
        return;
    }
    let row_bytes = (w * 4) as usize;
    let to = pixmap.data_mut();
    let source = colour.map(u32::from);
    for row in top..bottom {
        let (first, past) = spans.get((row - y) as usize).copied().unwrap_or((0, width));
        let (left, right) = ((x + i64::from(first)).max(0), (x + i64::from(past)).min(w));
        if left >= right {
            continue;
        }
        let from = ((row - y) * mw + (left - x)) as usize;
        let target = row as usize * row_bytes + left as usize * 4;
        let count = (right - left) as usize;
        blend_row(&mut to[target..target + count * 4], &coverage[from..from + count], colour, source);
    }
}

/// Lays the coverage `coverage` over the pixels `pixels`, filled with `colour`, premultiplied,
/// whose channels are `source`: source over.
fn blend_row(pixels: &mut [u8], coverage: &[u8], colour: [u8; 4], source: [u32; 4]) {
    for (dst, &cover) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(coverage) {
        if cover == 0 {
            continue;
        }
        // Wholly covered by an opaque colour, it's the colour, as the blend below would make it.
        if cover == 255 && colour[3] == 255 {
            *dst = colour;
            continue;
        }
        let cover = u32::from(cover);
        // The colour at this pixel's coverage, then over what's there.
        let mut src = [0u32; 4];
        for channel in 0..4 {
            let scaled = source[channel] * cover + 128;
            src[channel] = (scaled + (scaled >> 8)) >> 8;
        }
        let keep = 255 - src[3];
        for channel in 0..4 {
            let kept = u32::from(dst[channel]) * keep + 128;
            dst[channel] = (src[channel] + ((kept + (kept >> 8)) >> 8)) as u8;
        }
    }
}

/// Lays the rows `rows` of coverage, each where it starts and ends across and where its bytes
/// start in `coverage`, with the first row's corner at `at`, over `pixmap`, filled with
/// `colour`, premultiplied.
fn blend_rows(pixmap: &mut PixmapMut, coverage: &[u8], rows: &[(u32, u32, u32)], colour: [u8; 4], (x, y): (i64, i64)) {
    let (w, h) = (i64::from(pixmap.width()), i64::from(pixmap.height()));
    let (top, bottom) = (y.max(0), (y + rows.len() as i64).min(h));
    if top >= bottom || colour[3] == 0 {
        return;
    }
    let row_bytes = (w * 4) as usize;
    let to = pixmap.data_mut();
    let source = colour.map(u32::from);
    for row in top..bottom {
        let (first, past, start) = rows[(row - y) as usize];
        let (left, right) = ((x + i64::from(first)).max(0), (x + i64::from(past)).min(w));
        if left >= right {
            continue;
        }
        let from = start as usize + (left - x - i64::from(first)) as usize;
        let target = row as usize * row_bytes + left as usize * 4;
        let count = (right - left) as usize;
        blend_row(&mut to[target..target + count * 4], &coverage[from..from + count], colour, source);
    }
}

/// How many features' marks are made in one task.
const FEATURES_A_TASK: usize = 64;

/// The marks of a frame's shapes, in the order they're drawn: each layer not hidden, then the
/// highlighted features. Each feature is mapped, thinned, clipped and rasterised or stroked once,
/// the features shared out among the threads of the pool.
/// `meanwhile` is done on this thread, before it joins in.
#[allow(clippy::too_many_arguments)]
fn shape_marks<'p>(projected: &'p Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, frame: &'p Frame, scale: f32, (budget, point_budget): (&MaskBudget, &MaskBudget), meanwhile: impl FnOnce()) -> Vec<Mark<'p>> {
    // As far as anything drawn reaches past its shape's edge, and two pixels more: what's clipped
    // away beyond it can't show.
    let reach = styles.iter().map(|style| (style.width / 2.0).max(style.point_size / 2.0 + POINT_RING) + HIGHLIGHT_WIDER).fold(0.0_f32, f32::max);
    let room = f64::from(reach * scale + 2.0);
    let (w, h) = (frame.half.0 * 2.0, frame.half.1 * 2.0);
    let clip = [-room, -room, w + room, h + room];
    let seen = frame.seen(room);
    let lit: HashSet<(usize, usize)> = look.highlight.iter().copied().collect();

    // Each layer's dots, drawn once at each step of a quarter pixel.
    let dots: Vec<Option<Arc<Dots>>> = projected.layers.iter().zip(styles).enumerate().map(|(at, (_, style))| (!look.hides(at)).then(|| Arc::new(Dots::new(style, theme, scale)))).collect();
    let tasks: Vec<(usize, std::ops::Range<usize>)> = projected
        .layers
        .iter()
        .enumerate()
        .filter(|(at, _)| !look.hides(*at) && *at < styles.len())
        .flat_map(|(at, layer)| (0..layer.len()).step_by(FEATURES_A_TASK).map(move |first| (at, first..(first + FEATURES_A_TASK).min(layer.len()))))
        .collect();
    let made: Vec<Mutex<Vec<Mark>>> = tasks.iter().map(|_| Mutex::new(Vec::new())).collect();
    super::pool::each_after(tasks.len(), meanwhile, &|task| {
        let (at, range) = &tasks[task];
        let (style, layer) = (&styles[*at], &projected.layers[*at]);
        let mut paths = Paths::new(frame, clip);
        let mut marks = Vec::new();
        let line = paint(style.line, 1.0);
        let outline = round_stroke(style.width * scale);
        // The task's lines are stroked together, as one path, after its polygons, as the
        // whole layer's were.
        let mut lines = PathBuilder::new();
        let (mut ring, mut scratch) = (Outline::new(), Scratch::new());
        // The places of the task's points are held, if the frame's budget has room for them all,
        // and otherwise worked out again in each band. A run of point features is one mark.
        let shown = |number: usize| !lit.contains(&(*at, number)) && meets(&layer[number].bounds, frame.shift(layer[number].reference), &seen);
        let wanted: usize = if dots[*at].is_some() { range.clone().filter(|&number| shown(number)).map(|number| if let Parts::Points(points) = &layer[number].parts { points.len() } else { 0 }).sum() } else { 0 };
        let held = wanted > 0 && point_budget.take(wanted * std::mem::size_of::<DotAt>());
        let mut places: Vec<DotAt> = if held { Vec::with_capacity(wanted) } else { Vec::new() };
        let far = (!held).then_some((layer.as_slice(), frame, clip));
        let mut run: Option<DotRun> = None;
        for number in range.clone() {
            let placed = &layer[number];
            let shift = frame.shift(placed.reference);
            let lit_here = lit.contains(&(*at, number));
            if lit_here || !matches!(placed.parts, Parts::Points(_)) {
                let end = if held { places.len() } else { number };
                end_run(&mut run, &mut marks, dots[*at].as_ref(), far, end);
            }
            if lit_here || !meets(&placed.bounds, shift, &seen) {
                continue;
            }
            match &placed.parts {
                Parts::Polygons(polygons) => {
                    for rings in polygons {
                        ring.clear();
                        for part in rings {
                            paths.ring(&mut ring, part, shift);
                        }
                        marks.extend(Mark::shape(&ring, even_odd(), style.fill, FILL_OPACITY, &mut scratch, budget));
                        marks.extend(Mark::shape(&ring, round_outline(outline.width), style.line, 1.0, &mut scratch, budget));
                    }
                }
                Parts::Lines(parts) => parts.iter().for_each(|part| paths.line(&mut lines, part, shift)),
                Parts::Points(points) => {
                    if let Some(dots) = &dots[*at] {
                        if held {
                            let from = places.len();
                            places.extend(points.iter().filter_map(|&point| dots.place(frame, point, shift, clip)));
                            let run = run.get_or_insert(DotRun { first: from, top: i32::MAX, bottom: i32::MIN });
                            for &(_, y) in &places[from..] {
                                let (top, bottom) = dots.rows(y);
                                (run.top, run.bottom) = (run.top.min(top), run.bottom.max(bottom));
                            }
                        } else {
                            run.get_or_insert(DotRun { first: number, top: i32::MIN, bottom: i32::MAX });
                        }
                    }
                }
            }
        }
        let end = if held { places.len() } else { range.end };
        end_run(&mut run, &mut marks, dots[*at].as_ref(), far, end);
        if held {
            let places = Arc::new(places);
            for mark in &mut marks {
                if let Marked::Dots { places: none @ None, .. } = &mut mark.what {
                    *none = Some(places.clone());
                }
            }
        }
        if let Some(path) = lines.finish() {
            marks.extend(Mark::stroke(&path, line.clone(), outline.clone()));
        }
        *made[task].lock().unwrap_or_else(std::sync::PoisonError::into_inner) = marks;
    });
    let made: Vec<Vec<Mark>> = made.into_iter().map(|marks| marks.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)).collect();
    let mut marks = Vec::with_capacity(made.iter().map(Vec::len).sum::<usize>() + 2 * look.highlight.len().min(1 << 16));
    made.into_iter().for_each(|made| marks.extend(made));

    // The highlighted features, over the rest, in the order given.
    let mut paths = Paths::new(frame, clip);
    let mut scratch = Scratch::new();
    let accent = theme.accent;
    let mut done = HashSet::new();
    for &(at, number) in look.highlight {
        let (Some(style), Some(placed)) = (styles.get(at), projected.layers.get(at).and_then(|layer| layer.get(number))) else { continue };
        if look.hides(at) || !done.insert((at, number)) {
            continue;
        }
        let shift = frame.shift(placed.reference);
        if !meets(&placed.bounds, shift, &seen) {
            continue;
        }
        let line = paint(accent, 1.0);
        let outline = round_stroke((style.width + HIGHLIGHT_WIDER) * scale);
        let mut path = PathBuilder::new();
        match &placed.parts {
            Parts::Polygons(polygons) => {
                for rings in polygons {
                    let mut ring = Outline::new();
                    for part in rings {
                        paths.ring(&mut ring, part, shift);
                    }
                    marks.extend(Mark::shape(&ring, even_odd(), accent, HIGHLIGHT_FILL_OPACITY, &mut scratch, budget));
                    marks.extend(Mark::shape(&ring, round_outline(outline.width), accent, 1.0, &mut scratch, budget));
                }
            }
            Parts::Lines(parts) => {
                parts.iter().for_each(|part| paths.line(&mut path, part, shift));
                if let Some(path) = path.finish() {
                    marks.extend(Mark::stroke(&path, line, outline));
                }
            }
            Parts::Points(points) => {
                add_dots(&mut path, frame, points, shift, style.point_size / 2.0 * scale, clip);
                if let Some(path) = path.finish() {
                    let ring = Mark::stroke(&path, paint(theme.background, 1.0), round_stroke((POINT_RING + HIGHLIGHT_WIDER) * scale));
                    marks.push(Mark::fill(path, line, FillRule::Winding));
                    marks.extend(ring);
                }
            }
        }
    }
    marks
}

/// How many bands of rows each thread fills, as they're shared out.
const BANDS_A_THREAD: u32 = 2;

/// Fills `pixmap` with `ground`, then lays each of `layers` of marks over it in turn: in bands of
/// its rows, shared out among the threads of the pool, each band laying what reaches into it.
fn fill_bands(pixmap: &mut Pixmap, ground: Color, layers: &[&[Mark]]) {
    let (w, h) = (pixmap.width(), pixmap.height());
    let bands = (super::pool::threads() as u32 * BANDS_A_THREAD).clamp(1, h.max(1));
    let rows = h.div_ceil(bands).max(1);
    let row_bytes = w as usize * 4;
    let chunks: Vec<Mutex<Option<&mut [u8]>>> = pixmap.data_mut().chunks_mut(rows as usize * row_bytes).map(|chunk| Mutex::new(Some(chunk))).collect();
    let ground = tiny_skia::Color::from_rgba8(ground.r, ground.g, ground.b, 255);
    super::pool::each(chunks.len(), &|at| {
        let Some(chunk) = chunks[at].lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() else { return };
        let band_rows = (chunk.len() / row_bytes) as u32;
        let top = at as u32 * rows;
        let Some(mut band) = PixmapMut::from_bytes(chunk, w, band_rows) else { return };
        band.fill(ground);
        let (from, to) = (top as f32, (top + band_rows) as f32);
        for mark in layers.iter().flat_map(|marks| marks.iter()) {
            if mark.bottom >= from && mark.top <= to {
                mark.draw(&mut band, top);
            }
        }
    });
}

/// How many steps of a pixel a dot is placed at, across and down: its pictures are drawn at
/// each, once a frame, and each point stamped with the nearest.
const DOT_PHASES: usize = 4;

/// A layer's points, each a dot filled in its style and ringed in the background colour, stamped
/// from pictures of one drawn once a frame: as each would be drawn, to a quarter of a pixel.
struct Dots {
    /// The pictures, one at each step across and down.
    pictures: Vec<Arc<Pixmap>>,
    /// How far a picture reaches each way from its dot's middle, in whole pixels.
    reach: i32,
}

impl Dots {
    fn new(style: &MapStyle, theme: &Theme, scale: f32) -> Dots {
        let radius = (style.point_size / 2.0 * scale).max(0.25);
        let ring_width = POINT_RING * scale;
        let reach = (radius + ring_width / 2.0 + 2.0).ceil() as i32;
        let side = (2 * reach + 1) as u32;
        let (fill, ring) = (paint(style.fill, 1.0), paint(theme.background, 1.0));
        let pictures = (0..DOT_PHASES * DOT_PHASES)
            .map(|phase| {
                let mut picture = Pixmap::new(side, side).expect("a dot's picture is small");
                let (fx, fy) = ((phase % DOT_PHASES) as f32 / DOT_PHASES as f32, (phase / DOT_PHASES) as f32 / DOT_PHASES as f32);
                let middle = reach as f32;
                if let Some(path) = PathBuilder::from_circle(middle + fx, middle + fy, radius) {
                    picture.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
                    picture.stroke_path(&path, &ring, &round_stroke(ring_width), Transform::identity(), None);
                }
                Arc::new(picture)
            })
            .collect();
        Dots { pictures, reach }
    }

    /// Where a dot of `point`, moved `shift` east, goes, if it's near the box `clip`.
    fn place(&self, frame: &Frame, point: World, shift: f64, clip: [f64; 4]) -> Option<DotAt> {
        let r = f64::from(self.reach);
        let (x, y) = frame.to_pixel(point, shift);
        if !(x + r >= clip[0] && x - r <= clip[2] && y + r >= clip[1] && y - r <= clip[3]) {
            return None;
        }
        let steps = DOT_PHASES as f64;
        Some(((x * steps).round() as i32, (y * steps).round() as i32))
    }

    /// The rows a dot at `y`, in quarter pixels, reaches from and to.
    fn rows(&self, y: i32) -> (i32, i32) {
        let top = y.div_euclid(DOT_PHASES as i32) - self.reach;
        (top, top + 2 * self.reach + 1)
    }

    /// Lays a dot at `at` over the band of rows from `top` held by `band`: the picture drawn at
    /// the nearest step of a pixel.
    fn lay(&self, band: &mut PixmapMut, (x, y): DotAt, top: u32) {
        let steps = DOT_PHASES as i32;
        let (row, _) = self.rows(y);
        let row = i64::from(row) - i64::from(top);
        if row >= i64::from(band.height()) || row + i64::from(2 * self.reach + 1) <= 0 {
            return;
        }
        let phase = (x.rem_euclid(steps) + steps * y.rem_euclid(steps)) as usize;
        stamp(band, &self.pictures[phase], i64::from(x.div_euclid(steps) - self.reach), row);
    }
}

/// A dot's place in a frame, in steps of a quarter pixel across and down.
type DotAt = (i32, i32);

/// A run of a task's dots, which become one mark: where it starts, among the task's places or
/// its features, and the rows it reaches from and to.
struct DotRun {
    first: usize,
    top: i32,
    bottom: i32,
}

/// Ends `run`, if there is one, at `end`, among the task's places, or among its features if it's
/// `far`, past the budget: its mark is added to `marks`.
fn end_run<'p>(run: &mut Option<DotRun>, marks: &mut Vec<Mark<'p>>, dots: Option<&Arc<Dots>>, far: Option<(&'p [Placed], &'p Frame, [f64; 4])>, end: usize) {
    let (Some(ended), Some(dots)) = (run.take(), dots) else { return };
    if ended.first >= end {
        return;
    }
    let what = match far {
        None => Marked::Dots { dots: dots.clone(), places: None, run: ended.first..end },
        Some((layer, frame, clip)) => Marked::Far { dots: dots.clone(), layer, features: ended.first..end, frame, clip },
    };
    marks.push(Mark { what, top: ended.top as f32, bottom: ended.bottom as f32 });
}

/// Lays `picture` over `pixmap` with its corner at `x`, `y`: source over, as a fill would.
fn stamp(pixmap: &mut PixmapMut, picture: &Pixmap, x: i64, y: i64) {
    let (w, h) = (i64::from(pixmap.width()), i64::from(pixmap.height()));
    let (pw, ph) = (i64::from(picture.width()), i64::from(picture.height()));
    let (left, right) = (x.max(0), (x + pw).min(w));
    let (top, bottom) = (y.max(0), (y + ph).min(h));
    if left >= right || top >= bottom {
        return;
    }
    let from = picture.data();
    let row_bytes = (w * 4) as usize;
    let to = pixmap.data_mut();
    for row in top..bottom {
        let source = ((row - y) * pw + (left - x)) as usize * 4;
        let target = row as usize * row_bytes + left as usize * 4;
        let count = (right - left) as usize * 4;
        for (dst, src) in to[target..target + count].as_chunks_mut::<4>().0.iter_mut().zip(from[source..source + count].as_chunks::<4>().0) {
            let alpha = u32::from(src[3]);
            if alpha == 0 {
                continue;
            }
            if alpha == 255 {
                *dst = *src;
                continue;
            }
            let keep = 255 - alpha;
            for channel in 0..4 {
                // `dst · keep / 255`, rounded, without dividing.
                let kept = u32::from(dst[channel]) * keep + 128;
                dst[channel] = (u32::from(src[channel]) + ((kept + (kept >> 8)) >> 8)) as u8;
            }
        }
    }
}

/// Adds a circle of `radius` pixels at each of `points`, moved `shift` east, that's near the box.
fn add_dots(path: &mut PathBuilder, frame: &Frame, points: &[World], shift: f64, radius: f32, clip: [f64; 4]) {
    for &point in points {
        let (x, y) = frame.to_pixel(point, shift);
        let r = f64::from(radius);
        if x + r >= clip[0] && x - r <= clip[2] && y + r >= clip[1] && y - r <= clip[3] {
            path.push_circle(x as f32, y as f32, radius.max(0.25));
        }
    }
}

/// The labels a frame draws, in order, each shaped and its box in pixels: `x`, `y`, width and
/// height. Earlier layers' and features' labels come first, a later one that would overlap one
/// before it, halo and all, is left out, and there are at most 300.
fn placed_labels(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, frame: &Frame, (w, h): (u32, u32)) -> Vec<PlacedLabel> {
    placed_labels_in(projected, styles, look, theme, fonts, frame, (w, h), &mut Collisions::new(w, h))
}

/// [`placed_labels`], each kept clear of those in `collisions`, and added to them.
#[allow(clippy::too_many_arguments)]
fn placed_labels_in(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, frame: &Frame, (w, h): (u32, u32), collisions: &mut Collisions) -> Vec<PlacedLabel> {
    let scale = if look.scale.is_finite() && look.scale > 0.0 { look.scale } else { 1.0 };
    let halo = LABEL_HALO * scale;
    let mut placed: Vec<PlacedLabel> = Vec::new();
    let mut tried = 0;
    let mut kept = projected.labels.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Shaped and drawn in another font or colour, they're shaped and drawn again.
    let style = (theme.font.clone(), [theme.text.r, theme.text.g, theme.text.b, theme.text.a]);
    if kept.style.as_ref() != Some(&style) {
        *kept = LabelsKept { style: Some(style), ..LabelsKept::default() };
    }
    'layers: for (at, (layer, style)) in projected.layers.iter().zip(styles).enumerate() {
        if style.label.is_none() || look.hides(at) {
            continue;
        }
        for feature in layer {
            if placed.len() >= MOST_LABELS || tried >= MOST_LABELS_TRIED {
                break 'layers;
            }
            let Some(anchor) = feature.label_at else { continue };
            let Some(text) = feature.label.as_deref() else { continue };
            let (ax, ay) = frame.to_pixel(anchor, frame.shift(feature.reference));
            let (w, h) = (f64::from(w), f64::from(h));
            if !(ax.is_finite() && ay.is_finite()) || ax < -w || ay < -h || ax > 2.0 * w || ay > 2.0 * h {
                continue;
            }
            let (ax, ay) = (ax as f32, ay as f32);
            tried += 1;
            if !kept.shaped.contains_key(text) {
                if kept.shaped.len() >= MOST_LABELS_KEPT {
                    kept.shaped.clear();
                }
                let run = TextRun { text: text.to_string(), size: MAP_LABEL_SIZE, weight: 400, italic: false, underline: false, color: theme.text, family: theme.font.clone(), caps: false, spacing: 0.0 };
                kept.shaped.insert(Box::from(text), shape_text(fonts, &[run], None, Align::Left));
            }
            let Some(shaped) = kept.shaped.get(text) else { continue };
            let (lw, lh) = (shaped.width * scale, shaped.height * scale);
            let (x, y) = match feature.parts {
                Parts::Points(_) => (ax + (style.point_size / 2.0 + LABEL_GAP) * scale, ay - lh / 2.0),
                _ => (ax - lw / 2.0, ay - lh / 2.0),
            };
            if x + lw < 0.0 || y + lh < 0.0 || x > w as f32 || y > h as f32 {
                continue;
            }
            let reach = [x - halo, y - halo, x + lw + halo, y + lh + halo];
            if collisions.clear(reach) {
                collisions.add(reach);
                placed.push((shaped.clone(), (x, y, lw, lh), Box::from(text)));
            }
        }
    }
    placed
}

/// A label placed in a frame: shaped, its box in pixels (`x`, `y`, width and height), and its text.
type PlacedLabel = (ShapedText, (f32, f32, f32, f32), LabelKey);

/// What the labels placed in a frame keep clear: each one's box with its halo, in pixels, left,
/// top, right and bottom, found by the cells of a grid it covers.
pub(super) struct Collisions {
    grid: LabelGrid,
    reaches: Vec<[f32; 4]>,
}

impl Collisions {
    pub(super) fn new(w: u32, h: u32) -> Collisions {
        Collisions { grid: LabelGrid::new(w, h), reaches: Vec::new() }
    }

    /// Whether `reach` overlaps none of those kept clear: only those in the cells it covers can.
    pub(super) fn clear(&self, reach: [f32; 4]) -> bool {
        self.grid.cells((reach[0], reach[1], reach[2], reach[3])).all(|cell| {
            self.grid.held[cell].iter().all(|&at| {
                let other = &self.reaches[at];
                reach[0] >= other[2] || other[0] >= reach[2] || reach[1] >= other[3] || other[1] >= reach[3]
            })
        })
    }

    /// Keeps `reach` clear from now on.
    pub(super) fn add(&mut self, reach: [f32; 4]) {
        let at = self.reaches.len();
        for cell in self.grid.cells((reach[0], reach[1], reach[2], reach[3])) {
            self.grid.held[cell].push(at);
        }
        self.reaches.push(reach);
    }
}

/// The labels placed in a frame, by the cells of a grid over it that each covers: a label partly
/// outside the frame is in the cells at its edge.
struct LabelGrid {
    across: usize,
    down: usize,
    held: Vec<Vec<usize>>,
}

/// How wide and high a cell of a [`LabelGrid`] is, in pixels.
const LABEL_CELL: f32 = 128.0;

impl LabelGrid {
    fn new(w: u32, h: u32) -> LabelGrid {
        let (across, down) = ((w as f32 / LABEL_CELL).ceil().max(1.0) as usize, (h as f32 / LABEL_CELL).ceil().max(1.0) as usize);
        LabelGrid { across, down, held: vec![Vec::new(); across * down] }
    }

    /// The cells the box from `left`, `top` to `right`, `bottom` covers.
    fn cells(&self, (left, top, right, bottom): (f32, f32, f32, f32)) -> impl Iterator<Item = usize> + Clone + use<> {
        let cell = |at: f32, cells: usize| ((at / LABEL_CELL).floor().max(0.0) as usize).min(cells - 1);
        let (x0, x1, y0, y1) = (cell(left, self.across), cell(right, self.across), cell(top, self.down), cell(bottom, self.down));
        let across = self.across;
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| y * across + x))
    }
}

/// The boxes of the labels [`draw_map`] draws for the same, in pixels: `x`, `y`, width and height.
pub fn label_boxes(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, w: u32, h: u32) -> Vec<(f32, f32, f32, f32)> {
    let frame = Frame::new(look.view, look.scale, w, h);
    placed_labels(projected, styles, look, theme, fonts, &frame, (w, h)).into_iter().map(|(_, at, _)| at).collect()
}

/// A label of a background map placed in a frame, in pixels: its text, its middle, its turn in
/// degrees clockwise, and what it keeps clear, its halo and all, left, top, right and bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundLabel {
    pub text: String,
    pub middle: (f32, f32),
    pub turn: f32,
    pub reach: [f32; 4],
}

/// The labels placed in a frame, as [`map_labels_placed`] gives them.
pub type LabelsPlaced = (Vec<(f32, f32, f32, f32)>, Vec<GroundLabel>, Option<[f32; 4]>);

/// Where [`draw_map`] puts the labels of a frame `w` by `h` pixels that `look` looks at, as it
/// places them: the data's boxes, as [`label_boxes`] gives them; then the background's, if it has
/// one; and what the attribution keeps clear, if it's drawn. For the tests of where they go.
#[doc(hidden)]
pub fn map_labels_placed(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, w: u32, h: u32) -> LabelsPlaced {
    let scale = if look.scale.is_finite() && look.scale > 0.0 { look.scale } else { 1.0 };
    let frame = Frame::new(look.view, scale, w.max(1), h.max(1));
    let size = (w.max(1), h.max(1));
    let mut collisions = Collisions::new(size.0, size.1);
    let data = placed_labels_in(projected, styles, look, theme, fonts, &frame, size, &mut collisions).into_iter().map(|(_, at, _)| at).collect();
    let Some((ground, style)) = look.ground.and_then(|ground| Some((ground, basemap_style(ground.basemap, theme)?))) else {
        return (data, Vec::new(), None);
    };
    let wanted = basemap::tiles_drawn(ground.tiles, &frame, size, scale).iter().flat_map(|tile| basemap::tile_labels(tile, &frame)).collect();
    let (credit, placed) = background_labels(projected, ground, &style, wanted, theme, fonts, &mut collisions, (scale, size, look.attribution));
    (data, placed.into_iter().map(|(_, label)| label).collect(), credit.map(|(_, clear)| clear))
}

/// The attribution of the background `ground` in `style`, if it's drawn, and what it keeps
/// clear, added to `collisions`; then the background's labels of those `wanted`, placed clear of
/// `collisions`, as [`draw_map`] and [`map_labels_placed`] both place them.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn background_labels(projected: &Projected, ground: Ground, style: &basemap::BasemapStyle, wanted: Vec<basemap::LabelWanted>, theme: &Theme, fonts: &mut Fonts, collisions: &mut Collisions, (scale, size, attribution): (f32, (u32, u32), bool)) -> (Option<(Mark<'static>, [f32; 4])>, Vec<(Mark<'static>, GroundLabel)>) {
    let mut kept = projected.ground_labels.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let credit = if attribution { basemap::attribution(&basemap::map_attribution(ground.tiles), style, theme, fonts, &mut kept, scale, size) } else { None };
    if let Some((_, clear)) = &credit {
        collisions.add(*clear);
    }
    let placed = basemap::ground_labels(wanted, style, theme, fonts, &mut kept, collisions, scale, size);
    (credit, placed)
}

/// Draws the attribution of the background `ground` alone over `pixmap`, a frame drawn at `scale`
/// pixels a slide unit: in the place, size and colours [`draw_map`] gives it. A tilted map's
/// ground picture is drawn without it, and this lays it upright over the finished frame. Nothing
/// is drawn for a map with no background.
pub fn draw_map_attribution(pixmap: &mut Pixmap, ground: &Ground, theme: &Theme, fonts: &mut Fonts, scale: f32) {
    let Some(style) = basemap_style(ground.basemap, theme) else { return };
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let size = (pixmap.width(), pixmap.height());
    let mut kept = GroundLabelsKept::default();
    if let Some((mark, _)) = basemap::attribution(&basemap::map_attribution(ground.tiles), &style, theme, fonts, &mut kept, scale, size) {
        mark.draw(&mut pixmap.as_mut(), 0);
    }
}

/// The topmost feature at `at`, in pixels of a box `w` by `h` that `look` is drawn in, as
/// (layer, feature): later files before earlier ones, and later features before earlier ones in
/// a file, hidden layers never. A point is hit within its radius and 6 units more, a line within
/// half its width and 6 units more, and a polygon by even-odd containment.
pub fn feature_at(projected: &Projected, styles: &[MapStyle], look: &MapLook, w: u32, h: u32, at: (f32, f32)) -> Option<(usize, usize)> {
    let scale = if look.scale.is_finite() && look.scale > 0.0 { look.scale } else { 1.0 };
    let frame = Frame::new(look.view, scale, w, h);
    let world = frame.to_world((f64::from(at.0), f64::from(at.1)));
    let at = (f64::from(at.0), f64::from(at.1));
    for (layer_at, (layer, style)) in projected.layers.iter().zip(styles).enumerate().rev() {
        if look.hides(layer_at) {
            continue;
        }
        let reach = f64::from((style.point_size / 2.0).max(style.width / 2.0) + HIT_SLACK) * f64::from(scale);
        let slack = reach / frame.k;
        for (number, placed) in layer.iter().enumerate().rev() {
            let shift = frame.shift(placed.reference);
            let b = &placed.bounds;
            let (x, y) = world;
            if x < b[0] + shift - slack || x > b[2] + shift + slack || y < b[1] - slack || y > b[3] + slack {
                continue;
            }
            let pixel = |vertex: World| frame.to_pixel(vertex, shift);
            let hit = match &placed.parts {
                Parts::Points(points) => {
                    let reach = f64::from(style.point_size / 2.0 + HIT_SLACK) * f64::from(scale);
                    points.iter().any(|&point| {
                        let (x, y) = pixel(point);
                        (x - at.0).powi(2) + (y - at.1).powi(2) <= reach * reach
                    })
                }
                Parts::Lines(lines) => {
                    let reach = f64::from(style.width / 2.0 + HIT_SLACK) * f64::from(scale);
                    lines.iter().any(|line| line.windows(2).any(|pair| segment_distance(at, pixel(pair[0]), pixel(pair[1])) <= reach))
                }
                Parts::Polygons(polygons) => polygons.iter().any(|rings| {
                    let rings: Vec<Vec<(f64, f64)>> = rings.iter().map(|ring| ring.iter().map(|&vertex| pixel(vertex)).collect()).collect();
                    contains(&rings, at)
                }),
            };
            if hit {
                return Some((layer_at, number));
            }
        }
    }
    None
}

/// How far `at` is from the segment `a` to `b`.
fn segment_distance(at: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let along = dx * dx + dy * dy;
    let t = if along > 0.0 { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / along).clamp(0.0, 1.0) } else { 0.0 };
    ((a.0 + dx * t - at.0).powi(2) + (a.1 + dy * t - at.1).powi(2)).sqrt()
}

/// The lines a feature's panel lists below its title: `field: value` for its first 12 fields,
/// in file order, each name cut to 40 characters and each value to 80, the last of them `…`.
pub fn panel_lines(feature: &Feature) -> Vec<String> {
    feature.fields.iter().take(PANEL_MOST_FIELDS).map(|(name, value)| format!("{}: {}", cut(name, PANEL_NAME_MOST_CHARS), cut(value.trim(), PANEL_MOST_CHARS))).collect()
}

/// `text`, or if it has more than `most` characters, its first `most - 1` and `…`.
fn cut(text: &str, most: usize) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(most) {
        None => text.into(),
        Some(_) => {
            let end = text.char_indices().nth(most.saturating_sub(1)).map_or(text.len(), |(at, _)| at);
            format!("{}…", &text[..end]).into()
        }
    }
}

/// The panel's sizes, in slide units: its padding, its corners' radius, its title's and its
/// lines' text, the room between them, its widest text, and its outline.
const PANEL_PAD: f32 = 16.0;
const PANEL_RADIUS: f32 = 10.0;
const PANEL_TITLE_SIZE: f32 = 22.0;
const PANEL_LINE_SIZE: f32 = 17.0;
const PANEL_GAP: f32 = 8.0;
const PANEL_MOST_WIDTH: f32 = 560.0;
const PANEL_MOST_HEIGHT: f32 = 1024.0;
const PANEL_OUTLINE: f32 = 1.0;

/// A feature's panel, drawn `scale` pixels a slide unit: a rounded box in the background colour,
/// with `title`, on one line and cut to 80 characters as a label is, above the fields
/// [`panel_lines`] lists. It's at most 1024 units high: the lines past that are dropped, and a
/// last line `…` says so.
pub fn feature_panel(feature: &Feature, title: &str, theme: &Theme, fonts: &mut Fonts, scale: f32) -> Pixmap {
    let scale = if scale.is_finite() && scale > 0.0 { scale.min(8.0) } else { 1.0 };
    let run = |text: String, size: f32, bold: bool, color: Color| TextRun { text, size, weight: weight_for(bold), italic: false, underline: false, color, family: theme.font.clone(), caps: false, spacing: 0.0 };
    // Only as much of the title as a label would show is made one line.
    let title = label_text(&cut(title.trim_start(), LABEL_MOST_CHARS + 1));
    let title = shape_text(fonts, &[run(title, PANEL_TITLE_SIZE, true, theme.text)], Some(PANEL_MOST_WIDTH), Align::Left);
    let mut lines = panel_lines(feature);
    let soft = mixed(theme.text, theme.background, 0.2);
    let mut shape_body = |lines: &[String]| (!lines.is_empty()).then(|| shape_text(fonts, &[run(lines.join("\n"), PANEL_LINE_SIZE, false, soft)], Some(PANEL_MOST_WIDTH), Align::Left));
    let height = |body: &Option<ShapedText>| PANEL_PAD + title.height + body.as_ref().map_or(0.0, |body| PANEL_GAP + body.height) + PANEL_PAD;
    let mut body = shape_body(&lines);
    // Too high, the lines are dropped from the last until those left and a last `…` fit.
    while height(&body) > PANEL_MOST_HEIGHT && !lines.is_empty() {
        lines.pop();
        let mut kept = lines.clone();
        kept.push("…".to_string());
        body = shape_body(&kept);
    }
    let text_w = title.width.max(body.as_ref().map_or(0.0, |body| body.width));
    let (w, h) = (text_w + 2.0 * PANEL_PAD, height(&body).min(PANEL_MOST_HEIGHT));
    let Some(mut pixmap) = Pixmap::new((w * scale).ceil().max(1.0) as u32, (h * scale).ceil().max(1.0) as u32) else {
        return Pixmap::new(1, 1).expect("a pixel");
    };
    let transform = Transform::from_scale(scale, scale);
    let inset = PANEL_OUTLINE / 2.0;
    if let Some(path) = crate::flow::rounded_rect(inset, inset, w - 2.0 * inset, h - 2.0 * inset, PANEL_RADIUS) {
        pixmap.fill_path(&path, &paint(theme.background, 1.0), FillRule::Winding, transform, None);
        let outline = mixed(theme.background, theme.text, 0.2);
        pixmap.stroke_path(&path, &paint(outline, 1.0), &Stroke { width: PANEL_OUTLINE, ..Stroke::default() }, transform, None);
    }
    let mut target = pixmap.as_mut();
    draw_text(&mut target, &title, fonts, transform.pre_translate(PANEL_PAD, PANEL_PAD));
    if let Some(body) = &body {
        draw_text(&mut target, body, fonts, transform.pre_translate(PANEL_PAD, PANEL_PAD + title.height + PANEL_GAP));
    }
    pixmap
}

/// Where a panel `panel` pixels large goes for a press at `at` in a box `w` by `h` pixels, drawn
/// `scale` pixels a unit: its corner a little below and right of the press, or left of it or
/// above it where there's no room, and always inside the box as far as it fits.
pub fn panel_place(at: (f32, f32), panel: (u32, u32), w: u32, h: u32, scale: f32) -> (i32, i32) {
    let gap = 12.0 * if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let along = |at: f32, size: u32, room: u32| {
        let (size, room) = (size as f32, room as f32);
        let mut start = at + gap;
        if start + size > room {
            start = at - gap - size;
        }
        start.clamp(0.0, (room - size).max(0.0)).round() as i32
    };
    (along(at.0, panel.0, w), along(at.1, panel.1, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_projected_map_can_be_drawn_on_another_thread() {
        fn shared<T: Send + Sync>() {}
        shared::<Projected>();
        shared::<MapStyle>();
    }
}
