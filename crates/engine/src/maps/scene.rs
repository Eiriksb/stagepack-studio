//! A tilted map's 3D scene: its ground picture laid flat as one textured square with a plain
//! skirt round it, each polygon with a height raised into walls and a top, the camera that sees
//! it, and finding what a click meets with a ray.
//!
//! The scene is a [`slides_model::Model`], drawn as models are by the drawer the app gives. Its
//! units are world units at the ground's zoom *g*: a world point `(wx, wy)` is at
//! `((wx − gx)·2^g, 0, (wy − gy)·2^g)`, with y up, so x is east and z is south.

use std::panic::{AssertUnwindSafe, catch_unwind};

use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers};
use slides_model::{Mesh, Model, ModelFacts, ModelKind, Picture, Texture, View};
use tiny_skia::Pixmap;
use toolkit::{Color, Theme};

use super::draw::{MapLook, Parts, Projected, World, contains, feature_at, map_ground};
use super::{LonLat, MAP_TOO_MANY_RAISED, MAP_WORLD, MapData, MapStyle, MapView, Shape, to_world};

/// How many of the box's longer side the ground picture's square is.
pub const MAP_GROUND_SPAN: f64 = 3.0;
/// The most pixels a side of the ground picture has.
pub const MAP_GROUND_MOST_SIDE: u32 = 4096;
/// The tallest a raised shape is, in metres: any taller lies flat.
pub const MAP_MOST_HEIGHT_M: f64 = 1000.0;
/// The most corners a scene holds, ground, skirt and raised shapes together.
pub const MAP_SCENE_MOST_VERTICES: usize = 3_000_000;

/// How many of the ground's sides the skirt round it reaches across.
const SKIRT_SPAN: f64 = 64.0;
/// How far round the world the equator is, in metres, as Web Mercator takes it.
const EARTH_ROUND: f64 = 40_075_016.686;
/// Past this many raised shapes, a click tests each shape's box before its triangles.
const BOXES_FIRST_PAST: usize = 100_000;
/// The furthest up or down the drawer raises the eye, in degrees, as it holds a view.
const EYE_MOST_PITCH: f64 = 89.9;
/// How much more work than its edges, times this, finding whether a shape crosses itself may
/// take before it's taken as crossing and laid flat: a shape of many long edges side by side
/// would otherwise take as long as its edges squared.
const CROSSING_WORK_EACH: usize = 64;

/// The ground picture of a tilted map: `view` is the flat, north-up view it's drawn at, `side`
/// its side in slide units at that view's zoom, and `pixels` its side in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundView {
    pub view: MapView,
    pub side: f64,
    pub pixels: u32,
}

/// `v` if it's a number above 0, else `instead`.
fn positive(v: f64, instead: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { instead }
}

/// The middle of `view` in world units at zoom 0.
fn middle(view: MapView) -> World {
    to_world(LonLat { lon: view.lon, lat: view.lat })
}

/// `dx`, world units at zoom 0 east, taken the short way round the world.
fn short_way(dx: f64) -> f64 {
    let half = MAP_WORLD / 2.0;
    if dx.is_finite() { (dx + half).rem_euclid(MAP_WORLD) - half } else { 0.0 }
}

/// The ground a tilted `view` of a box `room` slide units large, drawn at `scale` pixels a slide
/// unit, is laid on: a square [`MAP_GROUND_SPAN`] times the box's longer side round the view's
/// middle, north-up and flat at its zoom, at the frame's pixels a slide unit, made smaller so its
/// side is at most [`MAP_GROUND_MOST_SIDE`] pixels.
pub fn ground_view(view: MapView, room: (f64, f64), scale: f32) -> GroundView {
    let view = view.cleaned();
    let longer = positive(room.0, 1.0).max(positive(room.1, 1.0)).min(1e12);
    let side = MAP_GROUND_SPAN * longer;
    let scale = positive(f64::from(scale), 1.0);
    let pixels = (side * scale).round().clamp(1.0, f64::from(MAP_GROUND_MOST_SIDE)) as u32;
    GroundView { view: MapView { turn: 0.0, tilt: 0.0, ..view }, side, pixels }
}

/// Whether `ground` may still be used for `view` of a box `room` drawn at `scale`: unless the
/// view's middle has moved more than a quarter of the square's side from the ground's, its zoom
/// more than 1 from the ground's, or the frame's size, in slide units or in pixels, by more than a
/// quarter. Whether the hidden layers, the highlights or the tiles have changed is the caller's.
pub fn ground_still_fits(ground: &GroundView, view: MapView, room: (f64, f64), scale: f32) -> bool {
    let view = view.cleaned();
    // A zoom or a distance that isn't a number never fits.
    let zoomed = (view.zoom - ground.view.zoom).abs();
    if zoomed.is_nan() || zoomed > 1.0 {
        return false;
    }
    let (from, to) = (middle(ground.view), middle(view));
    let apart = short_way(to.0 - from.0).hypot(to.1 - from.1) * ground.view.zoom.exp2();
    if apart.is_nan() || apart > ground.side / 4.0 {
        return false;
    }
    let fresh = ground_view(view, room, scale);
    let near = |now: f64, then: f64| (now - then).abs() <= then / 4.0;
    near(fresh.side, ground.side) && near(f64::from(fresh.pixels), f64::from(ground.pixels))
}

/// How tall each feature of each layer is raised, in metres: `None` for one that lies flat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heights {
    pub layers: Vec<Vec<Option<f32>>>,
}

impl Heights {
    /// The height of the feature `(layer, feature)`, if it's one a shape may be raised to.
    pub fn of(&self, (layer, feature): (usize, usize)) -> Option<f32> {
        self.layers.get(layer)?.get(feature).copied().flatten().filter(|&metres| height_within(f64::from(metres)))
    }
}

/// Whether `metres` is a height a shape is raised to: above 0 and at most [`MAP_MOST_HEIGHT_M`].
fn height_within(metres: f64) -> bool {
    metres.is_finite() && metres > 0.0 && metres <= MAP_MOST_HEIGHT_M
}

/// How tall each of `data`'s features is, from the field its layer's style in `styles` names for
/// heights: a number, or text that reads as one, of metres. Only polygons are raised; a height
/// that isn't above 0 and at most [`MAP_MOST_HEIGHT_M`] is none.
pub fn feature_heights(data: &MapData, styles: &[MapStyle]) -> Heights {
    let layers = data
        .layers
        .iter()
        .enumerate()
        .map(|(at, layer)| {
            let field = styles.get(at).and_then(|style| style.height.as_deref());
            layer
                .features
                .iter()
                .map(|feature| {
                    let field = field?;
                    if !matches!(feature.shape, Shape::Polygons(_)) {
                        return None;
                    }
                    let (_, value) = feature.fields.iter().find(|(name, _)| &**name == field)?;
                    let metres = value.trim().parse::<f64>().ok().filter(|&metres| height_within(metres))?;
                    Some(metres as f32)
                })
                .collect()
        })
        .collect();
    Heights { layers }
}

/// A tilted map's scene: its model, whose mesh 0 is the ground and mesh 1 the skirt, then one
/// mesh for each raised shape; the (layer, feature) of each raised shape, in mesh order; and what
/// it says of what it couldn't raise.
#[derive(Clone, Debug)]
pub struct MapScene {
    pub model: Model,
    pub raised: Vec<(usize, usize)>,
    pub notices: Vec<String>,
}

/// `colour` as the model takes it: linear, opaque.
fn linear(colour: Color) -> [f32; 4] {
    let channel = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    [channel(colour.r), channel(colour.g), channel(colour.b), 1.0]
}

/// Adds the triangle `a`, `b`, `c` of `mesh` turned to face up, anticlockwise seen from above.
fn push_facing_up(mesh: &mut Mesh, [a, b, c]: [u32; 3]) {
    let [p, q, r] = [a, b, c].map(|i| mesh.positions[i as usize]);
    let up = (q[2] - p[2]) * (r[0] - p[0]) - (q[0] - p[0]) * (r[2] - p[2]);
    mesh.indices.extend(if up >= 0.0 { [a, b, c] } else { [a, c, b] });
}

/// The ground square, `half` scene units each way from the middle, textured with the ground
/// picture, its top to the north, and unlit.
fn ground_mesh(half: f32) -> Mesh {
    let mut mesh = Mesh {
        positions: vec![[-half, 0.0, -half], [-half, 0.0, half], [half, 0.0, half], [half, 0.0, -half]],
        normals: vec![[0.0; 3]; 4],
        texture_coords: vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]],
        colours: vec![[1.0; 4]; 4],
        textured: true,
        ..Mesh::default()
    };
    push_facing_up(&mut mesh, [0, 1, 2]);
    push_facing_up(&mut mesh, [0, 2, 3]);
    mesh
}

/// The skirt round a ground square `half` scene units each way: a frame out to `reach` each way,
/// in `colour`, unlit.
fn skirt_mesh(half: f32, reach: f32, colour: [f32; 4]) -> Mesh {
    let corners = |d: f32| [[-d, 0.0, -d], [-d, 0.0, d], [d, 0.0, d], [d, 0.0, -d]];
    let mut mesh = Mesh { positions: [corners(half), corners(reach)].concat(), normals: vec![[0.0; 3]; 8], colours: vec![colour; 8], ..Mesh::default() };
    for i in 0..4u32 {
        let j = (i + 1) % 4;
        push_facing_up(&mut mesh, [4 + i, 4 + j, j]);
        push_facing_up(&mut mesh, [4 + i, j, i]);
    }
    mesh
}

/// The ground picture, premultiplied, as straight-alpha sRGB RGBA.
fn texture_of(picture: &Pixmap) -> Texture {
    let mut rgba = picture.data().to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        match alpha {
            255 => {}
            0 => *pixel = [0; 4],
            _ => {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
    }
    Texture { width: picture.width(), height: picture.height(), rgba }
}

/// The scene of the map `projected` styled `styles`, as `look` looks at it, laid on `ground`,
/// whose picture is `picture`. Each polygon of a layer `look` doesn't hide that `heights` gives
/// a height is raised to it, in its layer's fill colour made opaque, or the theme's accent if
/// it's highlighted, in layer and file order until the next would take the scene past
/// [`MAP_SCENE_MOST_VERTICES`] corners; the rest lie flat, and the scene says so. A shape that
/// can't be raised (too few points, all on a line, crossing itself, a hole outside its ring, not
/// numbers) lies flat too, saying nothing. So does one that lies wholly past the skirt: it can't
/// be seen from any view the ground is used for, and would spend the corners and the precision
/// of the shapes that can.
pub fn build_map_scene(projected: &Projected, styles: &[MapStyle], heights: &Heights, look: &MapLook, ground: &GroundView, picture: &Pixmap, theme: &Theme) -> MapScene {
    let view = ground.view.cleaned();
    let k = view.zoom.exp2();
    let from = middle(view);
    let half = positive(ground.side, 1.0) / 2.0;
    let reach = half * SKIRT_SPAN;
    let mut meshes = vec![ground_mesh(half as f32), skirt_mesh(half as f32, reach as f32, linear(map_ground(theme)))];
    let mut held: usize = meshes.iter().map(|mesh| mesh.positions.len()).sum();
    let metres_per_unit = EARTH_ROUND * view.lat.to_radians().cos() / (MAP_WORLD * k);
    let (mut raised, mut notices) = (Vec::new(), Vec::new());
    let mut tessellator = FillTessellator::new();
    let mut highest = 0.0f32;
    'layers: for (layer_at, layer) in projected.layers.iter().enumerate() {
        if look.hides(layer_at) {
            continue;
        }
        let fill = styles.get(layer_at).map_or(theme.accent, |style| style.fill);
        for (feature_at, placed) in layer.iter().enumerate() {
            let Some(metres) = heights.of((layer_at, feature_at)) else { continue };
            let Parts::Polygons(polygons) = &placed.parts else { continue };
            let top = (f64::from(metres) / metres_per_unit) as f32;
            if !(top.is_finite() && top > 0.0) {
                continue;
            }
            let shift = view.nearest_copy(placed.reference);
            let place = |(x, y): World| ((x + shift - from.0) * k, (y - from.1) * k);
            if beyond(polygons, place, reach) {
                continue;
            }
            let colour = linear(if look.highlight.contains(&(layer_at, feature_at)) { theme.accent } else { fill });
            let Some(mesh) = raise(polygons, place, top, colour, &mut tessellator) else { continue };
            if held + mesh.positions.len() > MAP_SCENE_MOST_VERTICES {
                notices.push(MAP_TOO_MANY_RAISED.to_string());
                break 'layers;
            }
            held += mesh.positions.len();
            highest = highest.max(top);
            meshes.push(mesh);
            raised.push((layer_at, feature_at));
        }
    }
    let triangles = meshes.iter().map(|mesh| mesh.indices.len() as u64 / 3).sum();
    let reach = reach as f32;
    let facts = ModelFacts { kind: ModelKind::Mesh, triangles, points: 0, bounds: ([-reach, 0.0, -reach], [reach, highest, reach]) };
    MapScene { model: Model { meshes, points: None, texture: Some(texture_of(picture)), facts }, raised, notices }
}

/// A point in the scene's ground plane, x east and z south.
type Flat = (f64, f64);

/// Whether all of `polygons`, each point placed in the scene by `place`, lies past `reach` on one
/// side: wholly beyond the skirt. One with no point that's a number is beyond it too.
fn beyond(polygons: &[Vec<Vec<World>>], place: impl Fn(World) -> Flat, reach: f64) -> bool {
    let (mut low, mut high) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
    for &point in polygons.iter().flatten().flatten() {
        let (x, z) = place(point);
        low = (low.0.min(x), low.1.min(z));
        high = (high.0.max(x), high.1.max(z));
    }
    high.0 < -reach || low.0 > reach || high.1 < -reach || low.1 > reach
}

/// The polygons `polygons` raised `top` scene units in `colour`, each of their points placed in
/// the scene by `place`: walls round every ring, facing away from the solid, and a top. `None` if
/// any of them can't be raised.
fn raise(polygons: &[Vec<Vec<World>>], place: impl Fn(World) -> Flat, top: f32, colour: [f32; 4], tessellator: &mut FillTessellator) -> Option<Mesh> {
    let mut mesh = Mesh::default();
    for rings in polygons {
        let rings = cleaned_rings(rings, &place)?;
        for ring in &rings {
            walls(&mut mesh, ring, top, colour);
        }
        roof(&mut mesh, &rings, top, colour, tessellator)?;
    }
    (!mesh.indices.is_empty()).then_some(mesh)
}

/// Twice the area `ring` encloses, positive where it turns from x towards z.
fn twice_area(ring: &[Flat]) -> f64 {
    let (x0, z0) = ring[0];
    let mut sum = 0.0;
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        sum += (a.0 - x0) * (b.1 - z0) - (b.0 - x0) * (a.1 - z0);
    }
    sum
}

/// The rings of one polygon, placed in the scene, each point once, the outer turning from x
/// towards z and the holes the other way, so that the solid is always to the left of an edge; or
/// `None` if it can't be raised: a ring of fewer than three points, all on a line, or not numbers;
/// rings that cross themselves or each other; or a hole outside the outer ring.
fn cleaned_rings(rings: &[Vec<World>], place: &impl Fn(World) -> Flat) -> Option<Vec<Vec<Flat>>> {
    if rings.is_empty() {
        return None;
    }
    let mut cleaned = Vec::with_capacity(rings.len());
    for (at, ring) in rings.iter().enumerate() {
        let mut points: Vec<Flat> = Vec::with_capacity(ring.len());
        for &vertex in ring {
            let point = place(vertex);
            if !(point.0.is_finite() && point.1.is_finite()) {
                return None;
            }
            if points.last() != Some(&point) {
                points.push(point);
            }
        }
        while points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if points.len() < 3 {
            return None;
        }
        let (mut low, mut high) = (points[0], points[0]);
        for &(x, z) in &points {
            low = (low.0.min(x), low.1.min(z));
            high = (high.0.max(x), high.1.max(z));
        }
        let extent = (high.0 - low.0).max(high.1 - low.1);
        let area = twice_area(&points);
        // All on a line, to the precision of its numbers.
        if area.is_nan() || area.abs() <= extent * extent * 1e-10 {
            return None;
        }
        if (area > 0.0) != (at == 0) {
            points.reverse();
        }
        cleaned.push(points);
    }
    if crossing(&cleaned) {
        return None;
    }
    if cleaned[1..].iter().any(|hole| !contains(&cleaned[..1], hole[0])) {
        return None;
    }
    Some(cleaned)
}

/// Which way round `c` is from the line `a` to `b`: above 0 to its left.
fn orient(a: Flat, b: Flat, c: Flat) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// Whether the edges `a`–`b` and `c`–`d` cross, or lie along each other for more than a point.
/// Touching at a point is not crossing.
fn edges_cross(a: Flat, b: Flat, c: Flat, d: Flat) -> bool {
    let (o1, o2, o3, o4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
    if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
        return true;
    }
    if o1 == 0.0 && o2 == 0.0 {
        // On one line: along whichever axis it runs further.
        let along = |p: Flat| if (b.0 - a.0).abs() >= (b.1 - a.1).abs() { p.0 } else { p.1 };
        let (lo1, hi1) = (along(a).min(along(b)), along(a).max(along(b)));
        let (lo2, hi2) = (along(c).min(along(d)), along(c).max(along(d)));
        return lo1.max(lo2) < hi1.min(hi2);
    }
    false
}

/// Whether any two edges of `rings`, not one after the other in a ring, cross: swept from west to
/// east, each edge tried against those whose spans east meet its own. Past a budget of work, as
/// a shape of many long edges side by side would take, it's taken as crossing.
fn crossing(rings: &[Vec<Flat>]) -> bool {
    struct Edge {
        a: Flat,
        b: Flat,
        ring: usize,
        at: usize,
    }
    let mut edges: Vec<Edge> = rings.iter().enumerate().flat_map(|(ring, points)| (0..points.len()).map(move |at| Edge { a: points[at], b: points[(at + 1) % points.len()], ring, at })).collect();
    let west = |edge: &Edge| edge.a.0.min(edge.b.0);
    let east = |edge: &Edge| edge.a.0.max(edge.b.0);
    edges.sort_by(|p, q| west(p).total_cmp(&west(q)));
    let mut budget = edges.len().saturating_mul(CROSSING_WORK_EACH).saturating_add(100_000);
    let mut open: Vec<usize> = Vec::new();
    for (now, edge) in edges.iter().enumerate() {
        let from = west(edge);
        open.retain(|&before| east(&edges[before]) >= from);
        let (north, south) = (edge.a.1.min(edge.b.1), edge.a.1.max(edge.b.1));
        for &before in &open {
            if budget == 0 {
                return true;
            }
            budget -= 1;
            let other = &edges[before];
            if other.a.1.max(other.b.1) < north || other.a.1.min(other.b.1) > south {
                continue;
            }
            if other.ring == edge.ring {
                let n = rings[edge.ring].len();
                if (other.at + 1) % n == edge.at || (edge.at + 1) % n == other.at {
                    continue;
                }
            }
            if edges_cross(edge.a, edge.b, other.a, other.b) {
                return true;
            }
        }
        open.push(now);
    }
    false
}

/// Adds the walls round `ring`, from the ground to `top`: two triangles for each edge, with its
/// own four corners, its normal level and to the right of the edge, away from the solid.
fn walls(mesh: &mut Mesh, ring: &[Flat], top: f32, colour: [f32; 4]) {
    for (at, &a) in ring.iter().enumerate() {
        let b = ring[(at + 1) % ring.len()];
        let (dx, dz) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dz);
        if !(length > 0.0 && length.is_finite()) {
            continue;
        }
        let normal = [(dz / length) as f32, 0.0, (-dx / length) as f32];
        let first = mesh.positions.len() as u32;
        let (a, b) = ([a.0 as f32, a.1 as f32], [b.0 as f32, b.1 as f32]);
        mesh.positions.extend([[a[0], 0.0, a[1]], [b[0], 0.0, b[1]], [b[0], top, b[1]], [a[0], top, a[1]]]);
        mesh.normals.extend([normal; 4]);
        mesh.colours.extend([colour; 4]);
        // Anticlockwise seen from outside: the bottom of `a`, the top of `a`, the bottom of `b`;
        // then the bottom of `b`, the top of `a`, the top of `b`.
        mesh.indices.extend([first, first + 3, first + 1, first + 1, first + 3, first + 2]);
    }
}

/// Adds the top of the polygon `rings` at `top`, triangulated even-odd about its first point so
/// that its own size, not its distance from the middle, sets its precision. `None` if it can't
/// be triangulated.
fn roof(mesh: &mut Mesh, rings: &[Vec<Flat>], top: f32, colour: [f32; 4], tessellator: &mut FillTessellator) -> Option<()> {
    let origin = rings[0][0];
    let mut builder = Path::builder();
    for ring in rings {
        let local = |(x, z): Flat| point((x - origin.0) as f32, (z - origin.1) as f32);
        builder.begin(local(ring[0]));
        for &p in &ring[1..] {
            builder.line_to(local(p));
        }
        builder.end(true);
    }
    let path = builder.build();
    let mut buffers: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
    let made = catch_unwind(AssertUnwindSafe(|| {
        let mut output = BuffersBuilder::new(&mut buffers, |vertex: FillVertex| vertex.position().to_array());
        tessellator.tessellate_path(&path, &FillOptions::even_odd(), &mut output).is_ok()
    }));
    if !made.unwrap_or(false) || buffers.indices.is_empty() || !buffers.indices.len().is_multiple_of(3) || buffers.indices.iter().any(|&i| i as usize >= buffers.vertices.len()) {
        return None;
    }
    if !buffers.vertices.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let first = mesh.positions.len() as u32;
    for [x, z] in &buffers.vertices {
        mesh.positions.push([(f64::from(*x) + origin.0) as f32, top, (f64::from(*z) + origin.1) as f32]);
    }
    mesh.normals.extend(std::iter::repeat_n([0.0, 1.0, 0.0], buffers.vertices.len()));
    mesh.colours.extend(std::iter::repeat_n(colour, buffers.vertices.len()));
    for triangle in buffers.indices.as_chunks::<3>().0 {
        push_facing_up(mesh, triangle.map(|i| first + i));
    }
    Some(())
}

/// The camera a tilted `view` of a box `room` slide units large is seen from, in the scene laid
/// on `ground`: turned as the view is turned, raised `90 − tilt` degrees, looking at the view's
/// middle on the ground, from as far as keeps the 2D map's scale at the middle.
pub fn scene_view(view: MapView, room: (f64, f64), ground: &GroundView) -> View {
    let view = view.cleaned();
    let g = ground.view.cleaned().zoom;
    let k = g.exp2();
    let (from, to) = (middle(ground.view.cleaned()), middle(view));
    let target = [(short_way(to.0 - from.0) * k) as f32, 0.0, ((to.1 - from.1) * k) as f32];
    let short = positive(room.0, 1.0).min(positive(room.1, 1.0));
    let distance = short / (2.0 * (f64::from(View::FIELD_OF_VIEW) / 2.0).to_radians().tan()) * (g - view.zoom).exp2();
    // A view turned clockwise shows what's clockwise of north at its top: the eye goes round the
    // other way, as a model's yaw turns it towards x, the east.
    View { yaw: (-view.turn) as f32, pitch: (90.0 - view.tilt) as f32, distance: distance as f32, target }.cleaned()
}

type Vector = [f64; 3];

fn minus(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Vector, b: Vector) -> Vector {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: Vector) -> Option<Vector> {
    let length = dot(v, v).sqrt();
    (length.is_finite() && length > 1e-300).then(|| v.map(|x| x / length))
}

/// The eye of `camera` and the way through the pixel `at` of a frame `w` by `h`, as the drawer
/// projects it: [`View::FIELD_OF_VIEW`] across the frame's shorter side.
fn ray(camera: View, w: u32, h: u32, at: (f32, f32)) -> Option<(Vector, Vector)> {
    let (yaw, pitch) = (f64::from(camera.yaw).to_radians(), f64::from(camera.pitch).clamp(-EYE_MOST_PITCH, EYE_MOST_PITCH).to_radians());
    let target = camera.target.map(f64::from);
    let d = f64::from(camera.distance);
    let eye = [target[0] + d * pitch.cos() * yaw.sin(), target[1] + d * pitch.sin(), target[2] + d * pitch.cos() * yaw.cos()];
    let forward = unit(minus(target, eye))?;
    let side = unit(cross(forward, [0.0, 1.0, 0.0]))?;
    let up = cross(side, forward);
    let (w, h) = (f64::from(w.max(1)), f64::from(h.max(1)));
    let focal = 1.0 / (f64::from(View::FIELD_OF_VIEW) / 2.0).to_radians().tan();
    let shorter = w.min(h);
    let (across, upward) = ((2.0 * f64::from(at.0) / w - 1.0) * w / (focal * shorter), (1.0 - 2.0 * f64::from(at.1) / h) * h / (focal * shorter));
    let way = [0, 1, 2].map(|i| side[i] * across + up[i] * upward + forward[i]);
    (eye.iter().chain(&way).all(|v| v.is_finite())).then_some((eye, way))
}

/// Where the ray from `eye` along `way` meets the ground, within the skirt's `reach`, as (x, z).
fn meets_ground(eye: Vector, way: Vector, reach: f64) -> Option<Flat> {
    if way[1].is_nan() || way[1] >= 0.0 {
        return None;
    }
    let t = -eye[1] / way[1];
    let (x, z) = (eye[0] + way[0] * t, eye[2] + way[2] * t);
    (t > 0.0 && x.abs() <= reach && z.abs() <= reach).then_some((x, z))
}

/// The world point at `at`, in pixels of a frame `w` by `h` showing the tilted `view` of a box
/// `room` laid on `ground`: where the ray through it meets the ground, in world units at zoom 0;
/// or `None` if it meets no ground, above the horizon or past the skirt.
pub fn ground_point(view: MapView, room: (f64, f64), ground: &GroundView, w: u32, h: u32, at: (f32, f32)) -> Option<(f64, f64)> {
    let (eye, way) = ray(scene_view(view, room, ground), w, h, at)?;
    let (x, z) = meets_ground(eye, way, positive(ground.side, 1.0) / 2.0 * SKIRT_SPAN)?;
    Some(to_ground_world(ground, (x, z)))
}

/// The scene point `(x, z)` on `ground` in world units at zoom 0.
fn to_ground_world(ground: &GroundView, (x, z): Flat) -> World {
    let view = ground.view.cleaned();
    let (from, k) = (middle(view), view.zoom.exp2());
    (from.0 + x / k, from.1 + z / k)
}

/// What a click on a tilted map meets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    /// The feature, as (layer, feature).
    Feature(usize, usize),
    /// The ground, where no feature is.
    Nothing,
    /// No ground: above the horizon.
    Sky,
}

/// How far along the ray from `eye` along `way` it meets the triangle `a`, `b`, `c`, from either
/// side.
fn meets_triangle(eye: Vector, way: Vector, [a, b, c]: [Vector; 3]) -> Option<f64> {
    let (ab, ac) = (minus(b, a), minus(c, a));
    let p = cross(way, ac);
    let det = dot(ab, p);
    if det.abs() < 1e-300 {
        return None;
    }
    let s = minus(eye, a);
    let u = dot(s, p) / det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, ab);
    let v = dot(way, q) / det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(ac, q) / det;
    (t > 0.0 && t.is_finite()).then_some(t)
}

/// Whether the ray from `eye` along `way` meets the box from `low` to `high` before `before`.
fn meets_box(eye: Vector, way: Vector, (low, high): (Vector, Vector), before: f64) -> bool {
    let (mut near, mut far) = (0.0f64, before);
    for i in 0..3 {
        if way[i].abs() < 1e-300 {
            if eye[i] < low[i] || eye[i] > high[i] {
                return false;
            }
            continue;
        }
        let (t0, t1) = ((low[i] - eye[i]) / way[i], (high[i] - eye[i]) / way[i]);
        near = near.max(t0.min(t1));
        far = far.min(t0.max(t1));
        if near > far {
            return false;
        }
    }
    true
}

/// The box a raised shape of a scene lies in, in the scene's units: its least and its greatest x,
/// y and z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaisedBox {
    pub low: [f64; 3],
    pub high: [f64; 3],
}

/// The box of the mesh `mesh`'s corners.
fn box_of(mesh: &Mesh) -> RaisedBox {
    let mut bounds = RaisedBox { low: [f64::INFINITY; 3], high: [f64::NEG_INFINITY; 3] };
    for p in &mesh.positions {
        for (i, &v) in p.iter().enumerate() {
            bounds.low[i] = bounds.low[i].min(f64::from(v));
            bounds.high[i] = bounds.high[i].max(f64::from(v));
        }
    }
    bounds
}

/// The box of each of `scene`'s raised shapes, in the order of [`MapScene::raised`]: worked out
/// once for a scene that's clicked on, so that a click tests each box before its triangles.
pub fn raised_boxes(scene: &MapScene) -> Vec<RaisedBox> {
    scene.model.meshes.iter().skip(2).take(scene.raised.len()).map(box_of).collect()
}

/// What the click at `at`, in pixels of a frame `w` by `h` showing the tilted view `look` of a box
/// `room`, meets in `scene`, laid on `ground`: the nearest raised shape the ray through it meets,
/// top or wall; else the feature at the ground point it meets, as the flat map at the ground's
/// view finds one there; else [`Picked::Nothing`]; or [`Picked::Sky`] if it meets no ground.
/// `boxes`, the scene's [`raised_boxes`] or none, are tested before each shape's triangles; with
/// none, past 100,000 shapes each box is worked out as it's tested.
#[allow(clippy::too_many_arguments)]
pub fn feature_at_tilted(projected: &Projected, styles: &[MapStyle], scene: &MapScene, boxes: &[RaisedBox], look: &MapLook, room: (f64, f64), ground: &GroundView, w: u32, h: u32, at: (f32, f32)) -> Picked {
    let Some((eye, way)) = ray(scene_view(look.view, room, ground), w, h, at) else { return Picked::Sky };
    let boxes = Some(boxes).filter(|boxes| boxes.len() == scene.raised.len());
    let boxes_first = boxes.is_some() || scene.raised.len() > BOXES_FIRST_PAST;
    let mut nearest: Option<(f64, (usize, usize))> = None;
    for (at, (mesh, &feature)) in scene.model.meshes.iter().skip(2).zip(&scene.raised).enumerate() {
        if look.hides(feature.0) {
            continue;
        }
        let corner = |i: u32| mesh.positions.get(i as usize).map(|p| p.map(f64::from));
        let before = nearest.map_or(f64::INFINITY, |(t, _)| t);
        if boxes_first {
            let bounds = boxes.map_or_else(|| box_of(mesh), |boxes| boxes[at]);
            if !meets_box(eye, way, (bounds.low, bounds.high), before) {
                continue;
            }
        }
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let (Some(a), Some(b), Some(c)) = (corner(triangle[0]), corner(triangle[1]), corner(triangle[2])) else { continue };
            if let Some(t) = meets_triangle(eye, way, [a, b, c])
                && nearest.is_none_or(|(best, _)| t < best)
            {
                nearest = Some((t, feature));
            }
        }
    }
    if let Some((_, (layer, feature))) = nearest {
        return Picked::Feature(layer, feature);
    }
    let Some(flat) = meets_ground(eye, way, positive(ground.side, 1.0) / 2.0 * SKIRT_SPAN) else { return Picked::Sky };
    let world = to_ground_world(ground, flat);
    let side = positive(ground.side, 1.0);
    let scale = f64::from(ground.pixels.max(1)) / side;
    let (x, y) = ground.view.to_box(world, side, side);
    let flat_look = MapLook { view: ground.view, scale: scale as f32, ..*look };
    match feature_at(projected, styles, &flat_look, ground.pixels.max(1), ground.pixels.max(1), ((x * scale) as f32, (y * scale) as f32)) {
        Some((layer, feature)) => Picked::Feature(layer, feature),
        None => Picked::Nothing,
    }
}

/// The drawn scene `picture` as a pixmap, every pixel it leaves clear or partly clear laid on the
/// map's ground colour, so that a tilted map is never see-through.
pub fn fill_clear_with_ground(picture: &Picture, theme: &Theme) -> Pixmap {
    let (w, h) = (picture.width.max(1), picture.height.max(1));
    let mut pixmap = Pixmap::new(w, h).or_else(|| Pixmap::new(1, 1)).expect("a pixel");
    let ground = map_ground(theme);
    pixmap.fill(tiny_skia::Color::from_rgba8(ground.r, ground.g, ground.b, 255));
    if picture.bgra.len() != pixmap.data().len() {
        return pixmap;
    }
    let under = [ground.r, ground.g, ground.b];
    for (out, drawn) in pixmap.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(picture.bgra.as_chunks::<4>().0) {
        let alpha = u32::from(drawn[3]);
        let over = [drawn[2], drawn[1], drawn[0]];
        for channel in 0..3 {
            out[channel] = ((u32::from(over[channel]) * alpha + u32::from(under[channel]) * (255 - alpha) + 127) / 255) as u8;
        }
        out[3] = 255;
    }
    pixmap
}

/// The scene a tilted view `look` of the map `projected` styled `styles`, in a box `room` slide
/// units large, is drawn from, and the ground it's laid on: built with the shapes `heights`
/// raises, on the 2D map of the ground square round the view's middle with those shapes left
/// out. It's drawn from any view the ground still fits, as [`ground_still_fits`] says, with
/// [`scene_view`], and the picture finished with [`finish_tilted_frame`]. It takes a while, so
/// it's for a thread other than the window's.
#[allow(clippy::too_many_arguments)]
pub fn tilted_scene(projected: &Projected, styles: &[MapStyle], heights: &Heights, look: &MapLook, room: (f64, f64), theme: &Theme, fonts: &mut crate::Fonts) -> (GroundView, MapScene) {
    tilted_scene_keeping(projected, styles, heights, look, room, theme, fonts, &mut KeptGround::default(), 0)
}

/// What a kept ground picture was drawn for: the ground, the layers hidden, the highlights of
/// shapes lying flat and the tiles' stamp.
type DrawnFor = (GroundView, Vec<bool>, Vec<(usize, usize)>, u64);

/// A tilted map's ground picture kept from the scene built last, and what it was drawn for: the
/// ground, the layers hidden, the highlights of shapes lying flat and the tiles' `stamp`. The
/// ground is drawn without the raised shapes, so a scene built again with only their highlights
/// changed, as a click on a building does, lays the same picture under them.
#[derive(Default)]
pub struct KeptGround {
    drawn_for: Option<DrawnFor>,
    texture: Option<Texture>,
    reused: bool,
}

impl KeptGround {
    /// Whether the scene built last laid the picture kept from the one before.
    pub fn reused(&self) -> bool {
        self.reused
    }
}

/// [`tilted_scene`], its ground picture taken from `kept` if that was drawn for the same ground,
/// layers hidden, highlights of shapes lying flat and tiles, `stamp` saying which tiles were at
/// hand; else drawn and kept there.
#[allow(clippy::too_many_arguments)]
pub fn tilted_scene_keeping(projected: &Projected, styles: &[MapStyle], heights: &Heights, look: &MapLook, room: (f64, f64), theme: &Theme, fonts: &mut crate::Fonts, kept: &mut KeptGround, stamp: u64) -> (GroundView, MapScene) {
    let ground = ground_view(look.view, room, look.scale);
    // Which shapes stand up is known once the scene is built: the ground is drawn without them,
    // and then laid under them.
    let blank = Pixmap::new(1, 1).expect("a pixel");
    let mut scene = build_map_scene(projected, styles, heights, look, &ground, &blank, theme);
    let raised: std::collections::HashSet<(usize, usize)> = if look.highlight.is_empty() { Default::default() } else { scene.raised.iter().copied().collect() };
    let flat_highlight: Vec<(usize, usize)> = look.highlight.iter().copied().filter(|feature| !raised.contains(feature)).collect();
    let drawn_for = (ground, look.hidden.to_vec(), flat_highlight, stamp);
    kept.reused = kept.texture.is_some() && kept.drawn_for.as_ref() == Some(&drawn_for);
    if !kept.reused {
        let flat = projected.without(&scene.raised);
        let ground_look = MapLook { view: ground.view, hidden: look.hidden, highlight: &drawn_for.2, scale: (f64::from(ground.pixels) / positive(ground.side, 1.0)) as f32, ground: look.ground, attribution: false };
        let picture = super::draw_map(&flat, styles, &ground_look, theme, fonts, ground.pixels, ground.pixels);
        kept.texture = Some(texture_of(&picture));
        kept.drawn_for = Some(drawn_for);
    }
    scene.model.texture = kept.texture.clone();
    (ground, scene)
}

/// `model`, a tilted map's scene, as it's put on the card: its ground and skirt, and every raised
/// shape in one mesh after them, as the drawer draws each mesh with a call of its own and a
/// hundred thousand calls are far slower than one. The drawer splits a mesh too large for the
/// card's buffers itself. Finding what a click meets wants the shapes one a mesh, as
/// [`build_map_scene`] gives them, so that's kept apart from this.
pub fn scene_for_card(mut model: Model) -> Model {
    if model.meshes.len() <= 3 {
        return model;
    }
    let raised = model.meshes.split_off(2);
    let mut one = Mesh::default();
    let corners: usize = raised.iter().map(|mesh| mesh.positions.len()).sum();
    one.positions.reserve(corners);
    one.normals.reserve(corners);
    one.colours.reserve(corners);
    one.indices.reserve(raised.iter().map(|mesh| mesh.indices.len()).sum());
    for mesh in raised {
        let first = one.positions.len() as u32;
        one.indices.extend(mesh.indices.iter().map(|&i| first + i));
        one.positions.extend(mesh.positions);
        one.normals.extend(mesh.normals);
        one.colours.extend(mesh.colours);
    }
    model.meshes.push(one);
    model
}

/// The picture `drawn` of a tilted map's scene, as `look` looks at it, finished: every pixel the
/// scene leaves clear filled with the map's ground colour, and the background's attribution, if
/// it has one, upright in its corner as in 2D.
pub fn finish_tilted_frame(drawn: &Picture, look: &MapLook, theme: &Theme, fonts: &mut crate::Fonts) -> Pixmap {
    let mut pixmap = fill_clear_with_ground(drawn, theme);
    if let Some(background) = &look.ground {
        super::draw_map_attribution(&mut pixmap, background, theme, fonts, look.scale);
    }
    pixmap
}

/// The tilted view `look` of the map `projected` styled `styles`, in a box `room` slide units
/// large, drawn `w` by `h` pixels in 3D by `draw`, which the engine is given as it draws no 3D of
/// its own: its scene, as [`tilted_scene`] builds it, seen from the view, and finished as
/// [`finish_tilted_frame`] finishes it. Or why `draw` couldn't draw it. It waits for `draw`, so
/// it's for a thread other than the window's.
#[allow(clippy::too_many_arguments)]
pub fn draw_tilted_map(
    projected: &Projected,
    styles: &[MapStyle],
    heights: &Heights,
    look: &MapLook,
    room: (f64, f64),
    theme: &Theme,
    fonts: &mut crate::Fonts,
    (w, h): (u32, u32),
    draw: impl FnOnce(Model, View, u32, u32) -> Result<Picture, slides_model::CantDraw>,
) -> Result<Pixmap, slides_model::CantDraw> {
    let (ground, scene) = tilted_scene(projected, styles, heights, look, room, theme, fonts);
    let camera = scene_view(look.view, room, &ground);
    let drawn = draw(scene_for_card(scene.model), camera, w.max(1), h.max(1))?;
    Ok(finish_tilted_frame(&drawn, look, theme, fonts))
}
