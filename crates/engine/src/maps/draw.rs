//! Drawing a view of a map's data into a pixmap of its box, its labels and its feature panel,
//! and finding the feature under a point.
//!
//! The data is projected to world units once, in [`Projected`]. Each frame then moves each
//! feature whose world bounds meet the view to the copy of the world nearest the view's middle,
//! as a whole, and maps it into the box: see the antimeridian contract in `view.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Shader, Stroke, Transform};
use toolkit::{Color, Theme};

use super::{Feature, LonLat, MAP_WORLD, MapData, MapStyle, MapView, Shape, to_world, unwrap_ring};
use crate::builtins::mixed;
use crate::text::{Align, Fonts, ShapedText, TextRun, draw_text, draw_text_halo, shape_text};

/// How large a map's labels are, in slide units.
pub const MAP_LABEL_SIZE: f32 = 22.0;
/// How far a label's halo reaches past its letters, in slide units.
const LABEL_HALO: f32 = 3.0;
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
/// The most fields a feature's panel lists, and the most characters of each value.
const PANEL_MOST_FIELDS: usize = 12;
const PANEL_MOST_CHARS: usize = 80;

/// A place in world units at zoom 0.
type World = (f64, f64);

/// A feature's shape in world units.
enum Parts {
    Points(Vec<World>),
    Lines(Vec<Vec<World>>),
    Polygons(Vec<Vec<Vec<World>>>),
}

/// A feature projected once: its shape, made continuous across ±180, the world x of its first
/// vertex, which the whole of it is moved by, its world bounds, where its label goes, and the
/// text of its label, if its layer's style names a field it has: none of its other fields.
struct Placed {
    parts: Parts,
    reference: f64,
    /// West, north, east, south: least x, least y, most x, most y.
    bounds: [f64; 4],
    label_at: Option<World>,
    label: Option<Box<str>>,
}

/// What a label is shaped from: its text, its size's bits, its font and its colour.
type LabelKey = (String, u32, String, [u8; 4]);

/// A map's data projected to world units once, with each feature's world bounds, and the
/// labels shaped for it so far.
pub struct Projected {
    layers: Vec<Vec<Placed>>,
    labels: Mutex<HashMap<LabelKey, ShapedText>>,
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
        Projected { layers, labels: Mutex::new(HashMap::new()) }
    }

    /// How many features each layer has.
    pub fn features(&self) -> Vec<usize> {
        self.layers.iter().map(Vec::len).collect()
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
        .map(|(_, value)| value.trim())
        .filter(|text| !text.is_empty())
        .map(Box::from);
    Placed { parts, reference: reference.unwrap_or(0.0), bounds, label_at, label }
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
fn contains<P: Copy + Into<(f64, f64)>>(rings: &[Vec<P>], at: (f64, f64)) -> bool {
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
/// features, as (layer, feature), are highlighted, and how many pixels a slide unit is.
#[derive(Clone, Copy, Debug)]
pub struct MapLook<'a> {
    pub view: MapView,
    pub hidden: &'a [bool],
    pub highlight: &'a [(usize, usize)],
    pub scale: f32,
}

impl MapLook<'_> {
    fn hides(&self, layer: usize) -> bool {
        self.hidden.get(layer).copied().unwrap_or(false)
    }
}

/// A view mapped into a box in pixels: [`MapView::to_box`], at a scale, worked out once a frame.
struct Frame {
    view: MapView,
    middle: World,
    /// Pixels a world unit.
    k: f64,
    sin: f64,
    cos: f64,
    half: (f64, f64),
}

impl Frame {
    fn new(view: MapView, scale: f32, w: u32, h: u32) -> Frame {
        let view = view.cleaned();
        let middle = to_world(LonLat { lon: view.lon, lat: view.lat });
        let scale = if scale.is_finite() && scale > 0.0 { f64::from(scale) } else { 1.0 };
        let (sin, cos) = view.turn.to_radians().sin_cos();
        Frame { view, middle, k: view.zoom.exp2() * scale, sin, cos, half: (f64::from(w) / 2.0, f64::from(h) / 2.0) }
    }

    /// How far a feature whose first vertex is at world x `reference` is moved: to the copy of
    /// the world nearest the view's middle, as [`MapView::nearest_copy`] says.
    fn shift(&self, reference: f64) -> f64 {
        self.view.nearest_copy(reference)
    }

    /// Where `vertex`, moved `shift` east, lies in the box, in pixels: kept in f64, as at zoom 20
    /// a far vertex is a billion pixels away, until it's clipped to the box.
    fn to_pixel(&self, (x, y): World, shift: f64) -> (f64, f64) {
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

fn paint(colour: Color, opacity: f32) -> Paint<'static> {
    let alpha = (f32::from(colour.a) * opacity.clamp(0.0, 1.0)).round() as u8;
    Paint { shader: Shader::SolidColor(tiny_skia::Color::from_rgba8(colour.r, colour.g, colour.b, alpha)), anti_alias: true, ..Paint::default() }
}

fn round_stroke(width: f32) -> Stroke {
    Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }
}

/// Builds a frame's paths in pixels: each part's vertices mapped, those nearer the last kept
/// than [`LEAST_STEP`] left out, and clipped to the box with room to spare.
struct Paths<'f> {
    frame: &'f Frame,
    /// The box and its room, in pixels: left, top, right, bottom.
    clip: [f64; 4],
    mapped: Vec<(f64, f64)>,
    clipped: Vec<(f64, f64)>,
}

impl Paths<'_> {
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
    }

    fn inside(&self, (x, y): (f64, f64)) -> bool {
        x >= self.clip[0] && x <= self.clip[2] && y >= self.clip[1] && y <= self.clip[3]
    }

    /// Adds the ring `part`, moved `shift` east, to `path`, clipped to the box.
    fn ring(&mut self, path: &mut PathBuilder, part: &[World], shift: f64) {
        self.map(part, shift, true);
        let ring: &[(f64, f64)] = if self.mapped.iter().all(|at| self.inside(*at)) {
            &self.mapped
        } else {
            clip_ring(&self.mapped, self.clip, &mut self.clipped);
            &self.clipped
        };
        if ring.len() < 3 {
            return;
        }
        path.move_to(ring[0].0 as f32, ring[0].1 as f32);
        for at in &ring[1..] {
            path.line_to(at.0 as f32, at.1 as f32);
        }
        path.close();
    }

    /// Adds the line `part`, moved `shift` east, to `path`, clipped to the box: in pieces where
    /// it leaves the box and comes back.
    fn line(&mut self, path: &mut PathBuilder, part: &[World], shift: f64) {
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

/// `ring` clipped to the box `clip`, into `out`: Sutherland and Hodgman, an edge at a time.
fn clip_ring(ring: &[(f64, f64)], clip: [f64; 4], out: &mut Vec<(f64, f64)>) {
    out.clear();
    out.extend_from_slice(ring);
    let mut from = Vec::with_capacity(ring.len() + 4);
    // Each edge as: which coordinate, the edge's value, and whether inside is above it.
    for (axis, edge, above) in [(0, clip[0], true), (0, clip[2], false), (1, clip[1], true), (1, clip[3], false)] {
        std::mem::swap(&mut from, out);
        out.clear();
        let Some(&last) = from.last() else { return };
        let get = |at: (f64, f64)| if axis == 0 { at.0 } else { at.1 };
        let keeps = |at: (f64, f64)| if above { get(at) >= edge } else { get(at) <= edge };
        let mut before = last;
        for &now in &from {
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
fn clip_segment(a: (f64, f64), b: (f64, f64), clip: [f64; 4]) -> Option<((f64, f64), (f64, f64))> {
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
/// `w` by `h` pixels: its ground, then each layer not hidden, earlier files first, its polygons
/// filled even-odd and outlined, then its lines, then its points; then the highlighted features
/// in the accent; then the labels.
pub fn draw_map(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, w: u32, h: u32) -> Pixmap {
    let Some(mut pixmap) = Pixmap::new(w.max(1), h.max(1)) else {
        return Pixmap::new(1, 1).expect("a pixel");
    };
    let ground = map_ground(theme);
    pixmap.fill(tiny_skia::Color::from_rgba8(ground.r, ground.g, ground.b, 255));
    let scale = if look.scale.is_finite() && look.scale > 0.0 { look.scale } else { 1.0 };
    let frame = Frame::new(look.view, scale, pixmap.width(), pixmap.height());
    let room = (24.0 + HIGHLIGHT_WIDER + 64.0) * scale;
    let room = f64::from(room);
    let clip = [-room, -room, f64::from(pixmap.width()) + room, f64::from(pixmap.height()) + room];
    let seen = frame.seen(room);
    let mut paths = Paths { frame: &frame, clip, mapped: Vec::new(), clipped: Vec::new() };
    let lit: HashSet<(usize, usize)> = look.highlight.iter().copied().collect();
    let identity = Transform::identity();

    for (at, (layer, style)) in projected.layers.iter().zip(styles).enumerate() {
        if look.hides(at) {
            continue;
        }
        let fill = paint(style.fill, FILL_OPACITY);
        let line = paint(style.line, 1.0);
        let outline = round_stroke(style.width * scale);
        let mut lines = PathBuilder::new();
        let mut dots = PathBuilder::new();
        let radius = style.point_size / 2.0 * scale;
        for (number, placed) in layer.iter().enumerate() {
            let shift = frame.shift(placed.reference);
            if lit.contains(&(at, number)) || !meets(&placed.bounds, shift, &seen) {
                continue;
            }
            match &placed.parts {
                Parts::Polygons(polygons) => {
                    for rings in polygons {
                        let mut path = PathBuilder::new();
                        for ring in rings {
                            paths.ring(&mut path, ring, shift);
                        }
                        if let Some(path) = path.finish() {
                            pixmap.fill_path(&path, &fill, FillRule::EvenOdd, identity, None);
                            pixmap.stroke_path(&path, &line, &outline, identity, None);
                        }
                    }
                }
                Parts::Lines(parts) => parts.iter().for_each(|part| paths.line(&mut lines, part, shift)),
                Parts::Points(points) => add_dots(&mut dots, &frame, points, shift, radius, clip),
            }
        }
        if let Some(path) = lines.finish() {
            pixmap.stroke_path(&path, &line, &outline, identity, None);
        }
        if let Some(path) = dots.finish() {
            pixmap.fill_path(&path, &paint(style.fill, 1.0), FillRule::Winding, identity, None);
            pixmap.stroke_path(&path, &paint(theme.background, 1.0), &round_stroke(POINT_RING * scale), identity, None);
        }
    }

    // The highlighted features, over the rest, in the order given.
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
                    let mut path = PathBuilder::new();
                    for ring in rings {
                        paths.ring(&mut path, ring, shift);
                    }
                    if let Some(path) = path.finish() {
                        pixmap.fill_path(&path, &paint(accent, HIGHLIGHT_FILL_OPACITY), FillRule::EvenOdd, identity, None);
                        pixmap.stroke_path(&path, &line, &outline, identity, None);
                    }
                }
            }
            Parts::Lines(parts) => {
                parts.iter().for_each(|part| paths.line(&mut path, part, shift));
                if let Some(path) = path.finish() {
                    pixmap.stroke_path(&path, &line, &outline, identity, None);
                }
            }
            Parts::Points(points) => {
                add_dots(&mut path, &frame, points, shift, style.point_size / 2.0 * scale, clip);
                if let Some(path) = path.finish() {
                    pixmap.fill_path(&path, &line, FillRule::Winding, identity, None);
                    pixmap.stroke_path(&path, &paint(theme.background, 1.0), &round_stroke((POINT_RING + HIGHLIGHT_WIDER) * scale), identity, None);
                }
            }
        }
    }

    let labels = placed_labels(projected, styles, look, theme, fonts, &frame, (pixmap.width(), pixmap.height()));
    let mut target = pixmap.as_mut();
    for (shaped, (x, y, _, _)) in &labels {
        let transform = Transform::from_translate(*x, *y).pre_scale(scale, scale);
        draw_text_halo(&mut target, shaped, fonts, transform, theme.background, 2.0 * LABEL_HALO);
        draw_text(&mut target, shaped, fonts, transform);
    }
    pixmap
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
fn placed_labels(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, frame: &Frame, (w, h): (u32, u32)) -> Vec<(ShapedText, (f32, f32, f32, f32))> {
    let scale = if look.scale.is_finite() && look.scale > 0.0 { look.scale } else { 1.0 };
    let halo = LABEL_HALO * scale;
    let mut placed: Vec<(ShapedText, (f32, f32, f32, f32))> = Vec::new();
    let mut tried = 0;
    let mut kept = projected.labels.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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
            let key: LabelKey = (text.to_string(), MAP_LABEL_SIZE.to_bits(), theme.font.clone(), [theme.text.r, theme.text.g, theme.text.b, theme.text.a]);
            if kept.len() >= MOST_LABELS_KEPT && !kept.contains_key(&key) {
                kept.clear();
            }
            let shaped = kept
                .entry(key)
                .or_insert_with(|| {
                    let run = TextRun { text: text.to_string(), size: MAP_LABEL_SIZE, bold: false, italic: false, underline: false, color: theme.text, family: theme.font.clone() };
                    shape_text(fonts, &[run], None, Align::Left)
                })
                .clone();
            let (lw, lh) = (shaped.width * scale, shaped.height * scale);
            let (x, y) = match feature.parts {
                Parts::Points(_) => (ax + (style.point_size / 2.0 + LABEL_GAP) * scale, ay - lh / 2.0),
                _ => (ax - lw / 2.0, ay - lh / 2.0),
            };
            if x + lw < 0.0 || y + lh < 0.0 || x > w as f32 || y > h as f32 {
                continue;
            }
            let clear = placed.iter().all(|(_, (bx, by, bw, bh))| x - halo >= bx + bw + halo || bx - halo >= x + lw + halo || y - halo >= by + bh + halo || by - halo >= y + lh + halo);
            if clear {
                placed.push((shaped, (x, y, lw, lh)));
            }
        }
    }
    placed
}

/// The boxes of the labels [`draw_map`] draws for the same, in pixels: `x`, `y`, width and height.
pub fn label_boxes(projected: &Projected, styles: &[MapStyle], look: &MapLook, theme: &Theme, fonts: &mut Fonts, w: u32, h: u32) -> Vec<(f32, f32, f32, f32)> {
    let frame = Frame::new(look.view, look.scale, w, h);
    placed_labels(projected, styles, look, theme, fonts, &frame, (w, h)).into_iter().map(|(_, at)| at).collect()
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
/// in file order, each value cut to 80 characters, the last of them `…`.
pub fn panel_lines(feature: &Feature) -> Vec<String> {
    feature
        .fields
        .iter()
        .take(PANEL_MOST_FIELDS)
        .map(|(name, value)| {
            let value = value.trim();
            if value.chars().count() > PANEL_MOST_CHARS {
                let cut: String = value.chars().take(PANEL_MOST_CHARS - 1).collect();
                format!("{name}: {cut}…")
            } else {
                format!("{name}: {value}")
            }
        })
        .collect()
}

/// The panel's sizes, in slide units: its padding, its corners' radius, its title's and its
/// lines' text, the room between them, its widest text, and its outline.
const PANEL_PAD: f32 = 16.0;
const PANEL_RADIUS: f32 = 10.0;
const PANEL_TITLE_SIZE: f32 = 22.0;
const PANEL_LINE_SIZE: f32 = 17.0;
const PANEL_GAP: f32 = 8.0;
const PANEL_MOST_WIDTH: f32 = 560.0;
const PANEL_OUTLINE: f32 = 1.0;

/// A feature's panel, drawn `scale` pixels a slide unit: a rounded box in the background colour,
/// with `title` above the fields [`panel_lines`] lists.
pub fn feature_panel(feature: &Feature, title: &str, theme: &Theme, fonts: &mut Fonts, scale: f32) -> Pixmap {
    let scale = if scale.is_finite() && scale > 0.0 { scale.min(8.0) } else { 1.0 };
    let run = |text: String, size: f32, bold: bool, color: Color| TextRun { text, size, bold, italic: false, underline: false, color, family: theme.font.clone() };
    let title = shape_text(fonts, &[run(title.to_string(), PANEL_TITLE_SIZE, true, theme.text)], Some(PANEL_MOST_WIDTH), Align::Left);
    let lines = panel_lines(feature);
    let soft = mixed(theme.text, theme.background, 0.2);
    let body = (!lines.is_empty()).then(|| shape_text(fonts, &[run(lines.join("\n"), PANEL_LINE_SIZE, false, soft)], Some(PANEL_MOST_WIDTH), Align::Left));
    let text_w = title.width.max(body.as_ref().map_or(0.0, |body| body.width));
    let body_h = body.as_ref().map_or(0.0, |body| PANEL_GAP + body.height);
    let (w, h) = (text_w + 2.0 * PANEL_PAD, PANEL_PAD + title.height + body_h + PANEL_PAD);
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
