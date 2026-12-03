//! A map in the show: what's kept of it while its slide is shown, the same for both windows, and
//! drawing its frames on a thread of its own.
//!
//! The window's thread never draws a map: each window's canvas has a [`MapRunner`] for each map on
//! its slide, asks it for a frame whenever the map's look changes, and takes the newest that has
//! come each time it draws. Until the first comes, the slide's still of the map shows.
//!
//! A tilted map is drawn in 3D: its runner keeps its scene on the app's drawer's card, built on a
//! thread of its own whenever its ground no longer does for the view, and draws each frame from
//! the scene it has until the new one is on the card. Where 3D can't be drawn, it's drawn flat.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::RenderImage;
use slides_engine::{
    Basemap, Feature, Fonts, FontsSeed, Got, Ground, GroundView, Heights, LonLat, MAP_MOST_TILT, MapScene, MapTiles, Picked, RaisedBox, TileId, TileSet, feature_at_tilted, feature_heights, finish_tilted_frame, ground_point, ground_still_fits, ground_view, scene_view, tilted_scene_keeping, KeptGround, tiles_box, tiles_changed,
    tiles_seen, to_world, MAP_BUTTON_NO_LAYER, MAP_BUTTON_NO_VIEW, MAP_NOTHING_MATCHES, MapAction, MapAim, MapData, MapLook, MapOn, MapStyle, MapView, Pixmap, Projected, Rect, TalkFiles, draw_map, feature_at, feature_panel, from_world, layer_styles, map_bounds, picture_layer,
    read_map_data, to_bgra_frame,
};
use slides_model::NotDrawn;
use toolkit::Theme;

use crate::model_view::{DEGREES_PER_PIXEL, Uploaded, picture_size};
use crate::video_player::{Placed, Shown};

/// How long a map takes to fly from one view to the next, in the show.
pub const MAP_FLIGHT: Duration = Duration::from_secs(1);
/// How many lines of the wheel zoom a map in by one level.
pub const WHEEL_LINES_PER_ZOOM: f32 = 4.0;
/// How far, in the window's pixels, a press on a map moves before it's a drag that pans it.
pub const PAN_AFTER_PIXELS: f32 = 4.0;
/// The least a drag tilts a tilted map, in degrees, so that a drag never lays it flat.
pub const MAP_DRAG_LEAST_TILT: f64 = 5.0;
/// What the editor says of a tilted map selected on a computer that can't draw 3D.
pub const MAP_DRAWN_FLAT: &str = "This computer can't draw 3D maps, so this map is drawn flat.";
/// The longer side, in pixels, of the frame a tilted map's pointer is placed in to cast its ray:
/// large enough that rounding the box's shorter side to whole pixels moves nothing.
const POINTER_FRAME: f64 = 4096.0;
/// How often a runner whose scene is being built looks to see whether it's done.
const BUILT_LOOK: Duration = Duration::from_millis(5);

/// What a map in the show keeps while its slide is shown, the same in both windows: where it's
/// seen from, or flying to, the flight it's on, from where to where and since when, which of its
/// layers are hidden, which features are highlighted, as (layer, feature), and the feature whose
/// panel is open with where it was clicked, in slide units from the corner of the map's box.
#[derive(Clone, Debug, PartialEq)]
pub struct MapShowState {
    pub view: MapView,
    pub flight: Option<(MapView, MapView, Instant)>,
    pub hidden: Vec<bool>,
    pub highlight: Vec<(usize, usize)>,
    pub panel: Option<((usize, usize), (f32, f32))>,
}

impl MapShowState {
    /// A map with `layers` layers seen from `view`, nothing hidden, highlighted or open.
    pub fn at(view: MapView, layers: usize) -> MapShowState {
        MapShowState { view, flight: None, hidden: vec![false; layers], highlight: Vec::new(), panel: None }
    }

    /// Where it's seen from at `now`: on its way, while it flies.
    pub fn view_at(&self, now: Instant) -> MapView {
        match self.flight {
            Some((from, to, began)) => {
                let t = now.saturating_duration_since(began).as_secs_f64() / MAP_FLIGHT.as_secs_f64();
                if t < 1.0 { MapView::between(from, to, t) } else { to }
            }
            None => self.view,
        }
    }

    /// Whether it's flying at `now`.
    pub fn is_moving(&self, now: Instant) -> bool {
        self.flight.is_some_and(|(_, _, began)| now.saturating_duration_since(began) < MAP_FLIGHT)
    }

    /// Stops a flight where it is at `now`.
    fn settle(&mut self, now: Instant) {
        self.view = self.view_at(now);
        self.flight = None;
    }

    /// Flies to `to` from where it is at `now`: its panel closing, as for a click step, or kept
    /// if `keep_panel`, for one the same action has just opened. The next frame each window asks
    /// for says where it's going, so that a tilted map's scene there is built first.
    pub(crate) fn fly_to(&mut self, to: MapView, now: Instant, keep_panel: bool) {
        let from = self.view_at(now);
        self.flight = Some((from, to, now));
        self.view = to;
        if !keep_panel {
            self.panel = None;
        }
    }

    /// Moves it as a drag of `dx` by `dy` slide units across its box, `on`, does: the place under
    /// the pointer stays under it. Its panel closes, and its highlight stays.
    pub(crate) fn pan(&mut self, on: &MapOn, dx: f32, dy: f32, now: Instant) {
        self.settle(now);
        let (dx, dy) = unturned(on.rotate, dx, dy);
        let (w, h) = box_size(on);
        let middle = self.view.from_box((w / 2.0 - f64::from(dx), h / 2.0 - f64::from(dy)), w, h);
        self.view = centred(self.view, middle);
        self.panel = None;
    }

    /// Zooms it in by `levels`, out with fewer than none, about `at`, a place in its box `on` in
    /// slide units from the box's corner, which stays where it is: held within 0 and 20. Its panel
    /// closes.
    pub(crate) fn zoom_about(&mut self, on: &MapOn, at: (f64, f64), levels: f64, now: Instant) {
        self.settle(now);
        let view = self.view.cleaned();
        let zoom = (view.zoom + levels).clamp(0.0, slides_engine::MAP_MOST_ZOOM);
        if !zoom.is_finite() || zoom == view.zoom {
            return;
        }
        let (w, h) = box_size(on);
        let under = view.from_box(at, w, h);
        let zoomed = MapView { zoom, ..view };
        let now_at = zoomed.to_box(under, w, h);
        let middle = zoomed.from_box((w / 2.0 + now_at.0 - at.0, h / 2.0 + now_at.1 - at.1), w, h);
        self.view = centred(zoomed, middle);
        self.panel = None;
    }

    /// Whether it's tilted at `now`, so that it's drawn in 3D, a drag turns and tilts it, and
    /// Shift-drag and the wheel move it about the ground under the pointer.
    pub fn is_tilted(&self, now: Instant) -> bool {
        self.view_at(now).cleaned().tilt > 0.0
    }

    /// Turns and tilts it, a tilted map, as a drag of `dx` by `dy` window pixels does, the same
    /// way a drag turns a model. Across, its camera goes round [`DEGREES_PER_PIXEL`] a pixel the
    /// way a model's camera does; a map's camera turns against its turn, so the turn grows by
    /// `dx` times that. Down, it's seen from higher, so it tilts less. Its tilt is held within
    /// [`MAP_DRAG_LEAST_TILT`] and [`MAP_MOST_TILT`], so that a drag never lays it flat. Its
    /// panel closes, and its highlight stays.
    pub fn turn_tilt(&mut self, dx: f32, dy: f32, now: Instant) {
        self.settle(now);
        let view = self.view.cleaned();
        let step = f64::from(DEGREES_PER_PIXEL);
        let turn = view.turn + f64::from(dx) * step;
        let tilt = (view.tilt - f64::from(dy) * step).clamp(MAP_DRAG_LEAST_TILT, MAP_MOST_TILT);
        if !(turn.is_finite() && tilt.is_finite()) {
            return;
        }
        self.view = MapView { turn, tilt, ..view }.cleaned();
        self.panel = None;
    }

    /// Pans it, a tilted map, as a drag from `from` to `to`, places in a frame `size` pixels large
    /// showing its box, does: the ground under the pointer at `from` is under it at `to`. A drag
    /// to or from past the ground square, out by the horizon, does nothing. Its panel closes, and
    /// its highlight stays.
    pub fn pan_tilted(&mut self, map: &LoadedMap, from: (f32, f32), to: (f32, f32), size: (u32, u32), now: Instant) {
        self.settle(now);
        let view = self.view.cleaned();
        let room = box_size(&map.on);
        let (Some(was), Some(is)) = (on_ground(view, room, size, from), on_ground(view, room, size, to)) else { return };
        // Moving the camera along the ground moves what it shows the same way: by as much as
        // keeps the place under `from` under `to`.
        let middle = to_world(LonLat { lon: view.lon, lat: view.lat });
        self.view = centred(view, (middle.0 + was.0 - is.0, middle.1 + was.1 - is.1));
        self.panel = None;
    }

    /// Zooms it, a tilted map, in by `levels`, out with fewer than none, about `at`, a place in a
    /// frame `size` pixels large showing its box: the ground under it stays under it, or, with
    /// the pointer past the ground square, out by the horizon or above it, it zooms about its
    /// middle. Held within 0 and 20. Its panel closes.
    pub fn zoom_about_tilted(&mut self, map: &LoadedMap, at: (f32, f32), levels: f64, size: (u32, u32), now: Instant) {
        self.settle(now);
        let view = self.view.cleaned();
        let zoom = (view.zoom + levels).clamp(0.0, slides_engine::MAP_MOST_ZOOM);
        if !zoom.is_finite() || zoom == view.zoom {
            return;
        }
        let room = box_size(&map.on);
        let zoomed = MapView { zoom, ..view };
        let under = |view: MapView| ground_point(view, room, &ground_view(view, room, 1.0), size.0, size.1, at);
        self.view = match (on_ground(view, room, size, at), under(zoomed)) {
            (Some(was), Some(is)) => {
                let middle = to_world(LonLat { lon: view.lon, lat: view.lat });
                centred(zoomed, (middle.0 + was.0 - is.0, middle.1 + was.1 - is.1))
            }
            _ => zoomed,
        };
        self.panel = None;
    }

    /// Highlights what's at `at`, in slide units from the corner of its box `on`, and opens its
    /// panel there; or, over nothing, closes its panel and clears its highlight. A tilted map
    /// drawn in 3D finds what's there with a ray, through the scene last put on the card for it:
    /// a raised shape, or else what lies flat where the ray meets the ground; a ray above the
    /// horizon meets nothing.
    pub(crate) fn click(&mut self, map: &LoadedMap, at: (f64, f64), now: Instant) {
        let (w, h) = box_size(&map.on);
        let view = self.view_at(now);
        let look = MapLook { view, hidden: &self.hidden, highlight: &self.highlight, scale: 1.0, ground: None, attribution: true };
        let hit = match map.picking().filter(|_| view.cleaned().tilt > 0.0) {
            Some(picking) => {
                let (at, (fw, fh)) = in_frame(&map.on, at);
                match feature_at_tilted(&map.projected, &map.styles, &picking.scene, &picking.boxes, &look, (w, h), &picking.ground, fw, fh, at) {
                    Picked::Feature(layer, feature) => Some((layer, feature)),
                    Picked::Nothing | Picked::Sky => None,
                }
            }
            None => feature_at(&map.projected, &map.styles, &look, w.round() as u32, h.round() as u32, (at.0 as f32, at.1 as f32)),
        };
        match hit {
            Some(hit) => {
                self.highlight = vec![hit];
                self.panel = Some((hit, (at.0 as f32, at.1 as f32)));
            }
            None => {
                self.highlight.clear();
                self.panel = None;
            }
        }
    }

    /// Does what a button's `action` asks of it, `map`, at `now`, both windows seeing the same; or
    /// leaves it as it is and says why not.
    /// - A highlight lights every feature of a shown layer whose field has the value, opens the
    ///   first's panel, by it, and flies so they fit, unless they fit already.
    /// - A flight to a view goes there; one to features fits those of shown layers. Either closes the panel, as a
    ///   click step does, and keeps the highlight.
    /// - Showing, hiding or toggling acts on the layer as it's shown at the press. Hiding the layer
    ///   whose panel is open closes it.
    pub fn apply(&mut self, map: &LoadedMap, action: &MapAction, now: Instant) -> Result<(), &'static str> {
        let (w, h) = box_size(&map.on);
        match action {
            MapAction::Highlight { field, value } => {
                let matches = map.matching(field, value, &self.hidden);
                let first = *matches.first().ok_or(MAP_NOTHING_MATCHES)?;
                let here = self.view_at(now);
                if !map.projected.within(&matches, here, w, h)
                    && let Some(fits) = map.projected.fitting(&matches, w, h, here.zoom)
                {
                    self.fly_to(fits, now, true);
                }
                let at = map.projected.anchor_in_box(first, self.view, w, h).unwrap_or((w / 2.0, h / 2.0));
                let at = (at.0.clamp(0.0, w) as f32, at.1.clamp(0.0, h) as f32);
                self.highlight = matches;
                self.panel = Some((first, at));
            }
            MapAction::FlyToView(number) => {
                let view = number.checked_sub(1).and_then(|at| map.on.views.get(at)).ok_or(MAP_BUTTON_NO_VIEW)?;
                self.fly_to(*view, now, false);
            }
            MapAction::FlyToFeatures { field, value } => {
                let matches = map.matching(field, value, &self.hidden);
                let fits = map.projected.fitting(&matches, w, h, self.view_at(now).zoom).ok_or(MAP_NOTHING_MATCHES)?;
                self.fly_to(fits, now, false);
            }
            MapAction::Show(name) | MapAction::Hide(name) | MapAction::Toggle(name) => {
                let layer = map.layer_named(name).filter(|layer| *layer < self.hidden.len()).ok_or(MAP_BUTTON_NO_LAYER)?;
                let hidden = match action {
                    MapAction::Show(_) => false,
                    MapAction::Hide(_) => true,
                    _ => !self.hidden[layer],
                };
                self.hidden[layer] = hidden;
                if hidden && self.panel.is_some_and(|((open, _), _)| open == layer) {
                    self.panel = None;
                }
            }
        }
        Ok(())
    }
}

/// The ground under `at`, a place in a frame `size` pixels large showing the tilted `view` of a
/// box `room`, in world units at zoom 0: only where it lies on the view's ground square. Past it,
/// out on the skirt by the horizon, a pixel spans so much ground that moving about it would
/// fling the map.
fn on_ground(view: MapView, room: (f64, f64), size: (u32, u32), at: (f32, f32)) -> Option<(f64, f64)> {
    let ground = ground_view(view, room, 1.0);
    let point = ground_point(view, room, &ground, size.0, size.1, at)?;
    let middle = to_world(LonLat { lon: ground.view.lon, lat: ground.view.lat });
    let half = ground.side / 2.0 / ground.view.zoom.exp2();
    ((point.0 - middle.0).abs() <= half && (point.1 - middle.1).abs() <= half).then_some(point)
}

/// `view` with its middle at `world`, a place in world units at zoom 0.
fn centred(view: MapView, world: (f64, f64)) -> MapView {
    let place = from_world(world);
    MapView { lat: place.lat, lon: place.lon, ..view }.cleaned()
}

/// How large the box `on` is, in slide units.
fn box_size(on: &MapOn) -> (f64, f64) {
    (f64::from(on.rect.w.max(1.0)), f64::from(on.rect.h.max(1.0)))
}

/// The place `at`, in slide units from the corner of the box `on`, in a frame of the box's shape
/// [`POINTER_FRAME`] pixels on its longer side, and that frame's size: where a tilted map's ray
/// through the pointer is cast.
pub(crate) fn in_frame(on: &MapOn, at: (f64, f64)) -> ((f32, f32), (u32, u32)) {
    let (w, h) = box_size(on);
    let k = POINTER_FRAME / w.max(h);
    let side = |length: f64| ((length * k).round() as u32).max(1);
    (((at.0 * k) as f32, (at.1 * k) as f32), (side(w), side(h)))
}

/// `(dx, dy)`, on a slide, as it is across a box turned by `rotate` degrees.
fn unturned(rotate: f32, dx: f32, dy: f32) -> (f32, f32) {
    let (sin, cos) = (-rotate).to_radians().sin_cos();
    (dx * cos - dy * sin, dx * sin + dy * cos)
}

/// Where `(x, y)`, a place on the slide in slide units, is in the box `on`, from its corner, the
/// box's turn taken out.
pub(crate) fn in_box(on: &MapOn, (x, y): (f32, f32)) -> (f64, f64) {
    let rect = on.rect;
    let (dx, dy) = unturned(on.rotate, x - (rect.x + rect.w / 2.0), y - (rect.y + rect.h / 2.0));
    (f64::from(dx + rect.w / 2.0), f64::from(dy + rect.h / 2.0))
}

/// What a click on a tilted map is found with: the newest scene put on the card for it, only the
/// corners and triangles of its shapes kept, and the ground it's laid on.
pub(crate) struct Picking {
    scene: MapScene,
    /// Each raised shape's box, worked out once, so that a click tests it before its triangles.
    boxes: Vec<RaisedBox>,
    ground: GroundView,
}

impl Picking {
    /// What's kept of `scene`, laid on `ground`, to find clicks with.
    fn of(scene: &MapScene, ground: GroundView) -> Picking {
        let meshes = scene.model.meshes.iter().map(|mesh| slides_model::Mesh { positions: mesh.positions.clone(), indices: mesh.indices.clone(), ..slides_model::Mesh::default() }).collect();
        let model = slides_model::Model { meshes, points: None, texture: None, facts: scene.model.facts };
        Picking { scene: MapScene { model, raised: scene.raised.clone(), notices: Vec::new() }, boxes: slides_engine::raised_boxes(scene), ground }
    }
}

/// A map read for the show: its tag's map, its features' fields for their panels, its data
/// projected, its layers' styles, how tall its raised shapes are, the view it starts at, the
/// theme and fonts it's drawn with, and for a map with a background, the talk's tiles.
pub struct LoadedMap {
    pub on: MapOn,
    /// Each layer's name, and its features, their shapes left out.
    fields: Vec<(String, Vec<Feature>)>,
    pub projected: Projected,
    pub styles: Vec<MapStyle>,
    /// How tall each feature is raised when the map is tilted, read once with its data.
    pub heights: Heights,
    pub start: MapView,
    pub theme: Theme,
    pub fonts: FontsSeed,
    /// The talk's tiles, shared with its stills, for a map with a background.
    pub tiles: Option<Arc<TileSet>>,
    /// What clicks are found with while it's drawn in 3D.
    picking: Mutex<Option<Arc<Picking>>>,
}

impl LoadedMap {
    /// The map `on`'s files read from `files` and projected, styled by `theme`: for a thread that
    /// can wait for them. A map with a background draws it from `tiles`, the talk's, opened here
    /// if they aren't yet.
    pub fn read(on: MapOn, files: &dyn TalkFiles, theme: Theme, fonts: FontsSeed, tiles: Option<MapTiles>) -> LoadedMap {
        crate::map_tiles::install_cache();
        let data = read_map_data(files, &on.srcs);
        let (styles, _) = layer_styles(&on, &data, files, &theme);
        let projected = Projected::new(&data, &styles);
        let heights = feature_heights(&data, &styles);
        let (w, h) = box_size(&on);
        let fitted = || map_bounds(&data).map(|bounds| MapView::fitting(bounds, w, h));
        let start = on.start.or_else(fitted).unwrap_or(MapView { lat: 0.0, lon: 0.0, zoom: 0.0, turn: 0.0, tilt: 0.0 });
        let tiles = tiles.filter(|_| on.basemap != Basemap::None).map(|tiles| tiles.get_or_init(|| TileSet::for_talk(files).0).clone());
        LoadedMap { fields: fields_of(data), on, projected, styles, heights, start, theme, fonts, tiles, picking: Mutex::new(None) }
    }

    /// What clicks are found with, while it's drawn in 3D.
    fn picking(&self) -> Option<Arc<Picking>> {
        self.picking.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    fn set_picking(&self, picking: Option<Arc<Picking>>) {
        *self.picking.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = picking;
    }

    /// The background it draws, if it has one.
    fn ground(&self) -> Option<Ground<'_>> {
        let tiles = self.tiles.as_deref().filter(|_| self.on.basemap != Basemap::None)?;
        Some(Ground { basemap: self.on.basemap, tiles })
    }

    /// How many layers it has.
    pub fn layers(&self) -> usize {
        self.fields.len()
    }

    /// The place of the layer named `name` among its layers, the first of that name.
    pub fn layer_named(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|(layer, _)| layer == name)
    }

    /// Every feature whose field `field` has the value `value`, as (layer, feature), in order: only
    /// those of layers shown, `hidden` saying which aren't, as a click finds only what's shown.
    pub fn matching(&self, field: &str, value: &str, hidden: &[bool]) -> Vec<(usize, usize)> {
        let has = |feature: &Feature| feature.fields.iter().any(|(name, given)| &**name == field && given.trim() == value);
        self.fields
            .iter()
            .enumerate()
            .filter(|(layer, _)| !hidden.get(*layer).copied().unwrap_or(false))
            .flat_map(|(layer, (_, features))| features.iter().enumerate().filter(move |(_, feature)| has(feature)).map(move |(at, _)| (layer, at)))
            .collect()
    }

    /// Where `aim` has it seen from.
    pub fn aimed(&self, aim: MapAim) -> MapView {
        match aim {
            MapAim::Start => self.start,
            MapAim::View(view) => view,
        }
    }

    /// The feature `(layer, feature)` and its panel's title: its label field's value, or its
    /// layer's name. Only as much of the value is copied as a panel's title shows.
    fn panel_of(&self, (layer, feature): (usize, usize)) -> Option<(&Feature, String)> {
        let (name, features) = self.fields.get(layer)?;
        let feature = features.get(feature)?;
        let label = self.styles.get(layer).and_then(|style| style.label.as_deref());
        let title = label
            .and_then(|label| feature.fields.iter().find(|(field, _)| &**field == label))
            .map(|(_, value)| value.trim().chars().take(TITLE_MOST_CHARS).collect::<String>())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| name.clone());
        Some((feature, title))
    }
}

/// More characters of a title than a panel shows, which [`feature_panel`] cuts to 80.
const TITLE_MOST_CHARS: usize = 81;

/// `data`'s layers' names and features, with their shapes let go of: only their fields are kept.
fn fields_of(data: MapData) -> Vec<(String, Vec<Feature>)> {
    data.layers
        .into_iter()
        .map(|layer| {
            let features = layer.features.into_iter().map(|feature| Feature { shape: slides_engine::Shape::Points(Vec::new()), fields: feature.fields }).collect();
            (layer.name, features)
        })
        .collect()
}

/// Whether a test has the next frame drawn fail, as a draw that panics would.
#[cfg(feature = "test-hooks")]
static FAIL_NEXT_FRAME: AtomicBool = AtomicBool::new(false);
/// Whether a test holds back the frames drawn, as a slow computer would.
#[cfg(feature = "test-hooks")]
static HOLD_FRAMES: AtomicBool = AtomicBool::new(false);

/// Whether a test holds back the scenes of tilted maps being built, as a slow computer would.
#[cfg(feature = "test-hooks")]
static HOLD_BUILDS: AtomicBool = AtomicBool::new(false);

/// Holds back the building of every tilted map's scene, once asked for, until let go of.
#[cfg(feature = "test-hooks")]
pub fn hold_builds_for_tests(held: bool) {
    HOLD_BUILDS.store(held, Ordering::SeqCst);
}

/// The views of the scenes asked of every runner's builder, in the order asked.
#[cfg(feature = "test-hooks")]
static SCENES_ASKED: Mutex<Vec<MapView>> = Mutex::new(Vec::new());

/// The views of the scenes of tilted maps asked of every runner's builder so far, in the order
/// asked.
#[cfg(feature = "test-hooks")]
pub fn scenes_asked_for_tests() -> Vec<MapView> {
    SCENES_ASKED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// Has the next frame any runner draws fail, as a draw that panics would.
#[cfg(feature = "test-hooks")]
pub fn fail_next_frame_for_tests() {
    FAIL_NEXT_FRAME.store(true, Ordering::SeqCst);
}

/// Holds back every runner's frames, once drawn, until let go of.
#[cfg(feature = "test-hooks")]
pub fn hold_frames_for_tests(held: bool) {
    HOLD_FRAMES.store(held, Ordering::SeqCst);
}

/// How many frames of maps have been drawn, by every runner, in all.
static FRAMES_DRAWN: AtomicUsize = AtomicUsize::new(0);

/// How many frames of maps have been drawn in all.
pub fn frames_drawn() -> usize {
    FRAMES_DRAWN.load(Ordering::SeqCst)
}

/// A frame asked of a runner: how the map is looked at, the size of its box in pixels, whether
/// the tiles of its background it lacks are fetched, and where it's flying to, while it flies.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FrameAsk {
    pub view: MapView,
    pub toward: Option<MapView>,
    pub hidden: Vec<bool>,
    pub highlight: Vec<(usize, usize)>,
    pub scale: f32,
    pub w: u32,
    pub h: u32,
    pub fetch: bool,
}

/// A panel asked of a runner: the feature's, at a scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PanelAsk {
    pub feature: (usize, usize),
    pub scale: f32,
}

enum Ask {
    Frame(u64, FrameAsk),
    Panel(PanelAsk),
    /// The tiles the last frame lacked wanted again, with nothing drawn: as when they failed a
    /// while ago and may come now.
    WantAgain,
}

enum Answer {
    /// A frame, the view it's of, and what [`tiles_changed`] was before it was drawn if tiles of
    /// its background were missing.
    Frame(u64, MapView, Shown, Option<u64>),
    Panel(PanelAsk, Arc<RenderImage>, (u32, u32)),
}

/// Draws one map's frames, and its panels, on a thread of its own, which ends once this is let
/// go of and what it's drawing is done. Only the newest frame asked for is drawn: those asked for
/// meanwhile are passed over.
pub struct MapRunner {
    asks: Sender<Ask>,
    answers: Receiver<Answer>,
    /// The number of the last frame asked for, and of the last that came.
    asked: u64,
    answered: u64,
    /// The panel that came last, if one has since it was taken.
    panel: Option<(PanelAsk, Arc<RenderImage>, (u32, u32))>,
    /// Whether its thread has ended, or never began: it draws nothing more.
    dead: bool,
    /// For the newest frame that came, if tiles of its background were missing as it was drawn,
    /// what [`tiles_changed`] was then.
    missing: Option<u64>,
    /// Whether its thread is building a tilted map's scene.
    building: Arc<AtomicBool>,
}

impl MapRunner {
    /// A runner of `map`, its thread started.
    pub fn new(map: Arc<LoadedMap>) -> MapRunner {
        let (asks, asked) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        let building = Arc::new(AtomicBool::new(false));
        let three_d = ThreeD::new(building.clone());
        std::thread::Builder::new()
            .name("map drawer".into())
            .spawn(move || run(&map, &asked, &answer, three_d))
            .ok();
        MapRunner { asks, answers, asked: 0, answered: 0, panel: None, dead: false, missing: None, building }
    }

    /// Whether a tilted map's scene is being built, off the window's thread: the frame drawn from
    /// it is sent once it's on the card, unasked.
    pub(crate) fn building(&self) -> bool {
        !self.dead && self.building.load(Ordering::SeqCst)
    }

    /// Asks for a frame of the map as `look` has it, `w` by `h` pixels, turned with its box: its
    /// background drawn from the tiles at hand, and those it lacks fetched if `fetch`. While it
    /// flies, `toward` is where to: a tilted map's scene there is built first, so that it's on
    /// the card by the time it lands.
    pub fn ask(&mut self, look: &MapLook, w: u32, h: u32, fetch: bool, toward: Option<MapView>) {
        self.asked += 1;
        let ask = FrameAsk { view: look.view, toward, hidden: look.hidden.to_vec(), highlight: look.highlight.to_vec(), scale: look.scale, w, h, fetch };
        self.asks.send(Ask::Frame(self.asked, ask)).ok();
    }

    /// Wants again the tiles of its background the last frame lacked, if it fetches, without
    /// drawing anything.
    pub(crate) fn want_again(&mut self) {
        self.asks.send(Ask::WantAgain).ok();
    }

    /// Asks for the panel of a feature.
    pub(crate) fn ask_panel(&mut self, ask: PanelAsk) {
        self.asks.send(Ask::Panel(ask)).ok();
    }

    /// The newest frame that has come since this was last asked, if one has, and the view it's of.
    pub(crate) fn newest(&mut self) -> Option<(Shown, MapView)> {
        let mut newest = None;
        loop {
            match self.answers.try_recv() {
                Ok(Answer::Frame(number, view, shown, missing)) => {
                    self.answered = number;
                    self.missing = missing;
                    newest = Some((shown, view));
                }
                Ok(Answer::Panel(ask, image, size)) => self.panel = Some((ask, image, size)),
                Err(TryRecvError::Empty) => return newest,
                Err(TryRecvError::Disconnected) => {
                    self.dead = true;
                    return newest;
                }
            }
        }
    }

    /// Whether its thread has ended, or never began, so that it draws nothing more.
    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// The panel that came last, once [`Self::newest`] has looked.
    pub(crate) fn take_panel(&mut self) -> Option<(PanelAsk, Arc<RenderImage>, (u32, u32))> {
        self.panel.take()
    }

    /// Whether tiles have arrived since the newest frame that came was drawn without some of its
    /// background's: it's worth drawing again.
    pub(crate) fn tiles_came(&self) -> bool {
        self.missing.is_some_and(|before| before != tiles_changed())
    }

    /// Whether the newest frame that came lacked tiles of its background.
    pub(crate) fn lacks_tiles(&self) -> bool {
        self.missing.is_some()
    }

    /// Whether a frame asked for is still to come: never once its thread has ended.
    pub fn waiting(&self) -> bool {
        !self.dead && self.answered < self.asked
    }
}

/// What a runner's thread does: draws the newest frame and panel asked for, until no one asks.
/// A frame of a tilted map is drawn in 3D where it can be, and a scene built since the last frame
/// was drawn is shown at once, that frame drawn again from it.
fn run(map: &Arc<LoadedMap>, asked: &Receiver<Ask>, answer: &Sender<Answer>, mut three_d: ThreeD) {
    let mut fonts = map.fonts.clone().fonts();
    let mut turned_from = None;
    // The last frame drawn, its number and as asked.
    let mut last: Option<(u64, FrameAsk)> = None;
    loop {
        // While a scene is being built, it looks now and then whether it's done.
        let first = if three_d.in_flight {
            match asked.recv_timeout(BUILT_LOOK) {
                Ok(ask) => Some(ask),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match asked.recv() {
                Ok(ask) => Some(ask),
                Err(_) => return,
            }
        };
        let (mut frame, mut panel, mut want_again) = (None, None, false);
        let mut take = |ask: Ask| match ask {
            Ask::Frame(number, ask) => frame = Some((number, ask)),
            Ask::Panel(ask) => panel = Some(ask),
            Ask::WantAgain => want_again = true,
        };
        if let Some(first) = first {
            take(first);
        }
        while let Ok(more) = asked.try_recv() {
            take(more);
        }
        // A scene built for the tilted map drawn last is put on the card, and shown at once.
        let tilted_last = last.as_ref().is_some_and(|(_, ask)| ask.view.cleaned().tilt > 0.0);
        if three_d.in_flight && three_d.take_built(map, false, last.as_ref().map(|(_, ask)| ask)) && tilted_last && frame.is_none() {
            frame = last.clone();
        }
        // A draw that panics ends the thread: the window sees it's gone, and shows the still.
        if let Some(ask) = panel
            && let Some((feature, title)) = map.panel_of(ask.feature)
        {
            let Ok(pixmap) = catch_unwind(AssertUnwindSafe(|| feature_panel(feature, &title, &map.theme, &mut fonts, ask.scale))) else { return };
            let size = (pixmap.width(), pixmap.height());
            let image = Arc::new(RenderImage::new(vec![to_bgra_frame(&pixmap)]));
            if answer.send(Answer::Panel(ask, image, size)).is_err() {
                return;
            }
        }
        // A frame to draw wants what it lacks itself.
        if want_again
            && frame.is_none()
            && let Some((_, ask)) = last.as_ref().filter(|(_, ask)| ask.fetch)
        {
            let lacking = match three_d.ground().filter(|_| ask.view.cleaned().tilt > 0.0) {
                Some(ground) => ground_lacking(map, ground),
                None => lacking(map, ask),
            };
            crate::map_tiles::want(&lacking);
        }
        if let Some((number, ask)) = frame {
            let before = tiles_changed();
            let tilted = ask.view.cleaned().tilt > 0.0;
            if !tilted {
                three_d.flat(map, &ask);
            }
            let drawn = catch_unwind(AssertUnwindSafe(|| {
                #[cfg(feature = "test-hooks")]
                if FAIL_NEXT_FRAME.swap(false, Ordering::SeqCst) {
                    panic!("a test has this map's drawing fail");
                }
                if tilted && let Some(drawn) = three_d.frame(map, &mut fonts, &ask) {
                    return drawn;
                }
                let look = MapLook { view: ask.view, hidden: &ask.hidden, highlight: &ask.highlight, scale: ask.scale, ground: map.ground(), attribution: true };
                let pixmap = draw_map(&map.projected, &map.styles, &look, &map.theme, &mut fonts, ask.w, ask.h);
                // The tiles it lacks, found here rather than on the window's thread: those it drew
                // are in memory now.
                let lacking = lacking(map, &ask);
                if ask.fetch {
                    crate::map_tiles::want(&lacking);
                }
                (pixmap, (!lacking.is_empty()).then_some(before))
            }));
            let Ok((pixmap, missing)) = drawn else { return };
            FRAMES_DRAWN.fetch_add(1, Ordering::SeqCst);
            let shown = shown(&pixmap, &map.on, ask.scale, &mut turned_from);
            #[cfg(feature = "test-hooks")]
            while HOLD_FRAMES.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            let view = ask.view;
            last = Some((number, ask));
            if answer.send(Answer::Frame(number, view, shown, missing)).is_err() {
                return;
            }
        }
        // Lowered only now, once a frame from the scene taken in is on its way to the window.
        three_d.building.store(three_d.in_flight, Ordering::SeqCst);
    }
}

/// A scene built for a tilted map, not yet on the card: the ground it's laid on, the layers hidden
/// and the highlights it was built with, what [`tiles_changed`] was before its ground was drawn
/// if tiles of it were missing, the model, and what clicks are found with once it's shown.
struct Built {
    ground: GroundView,
    hidden: Vec<bool>,
    highlight: Vec<(usize, usize)>,
    lacked: Option<u64>,
    model: slides_model::Model,
    picking: Arc<Picking>,
}

/// What a runner's builder does, on a thread of its own: builds the scene of the newest frame
/// asked for, until no one asks. One that panics ends, and the map is drawn flat from then on.
fn build_scenes(map: &LoadedMap, asked: &Receiver<FrameAsk>, built: &Sender<Built>) {
    let mut fonts = map.fonts.clone().fonts();
    // The ground drawn last, laid again under a scene built only for raised shapes' highlights.
    let mut kept = KeptGround::default();
    while let Ok(mut ask) = asked.recv() {
        while let Ok(newer) = asked.try_recv() {
            ask = newer;
        }
        #[cfg(feature = "test-hooks")]
        while HOLD_BUILDS.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let Ok(made) = catch_unwind(AssertUnwindSafe(|| build_scene(map, &mut fonts, &mut kept, ask))) else { return };
        if built.send(made).is_err() {
            return;
        }
    }
}

/// The scene of the tilted map `map` as `ask` looks at it, its ground drawn from the tiles at hand
/// and those it lacks fetched if `ask` says so: the ground kept in `kept` if it does.
fn build_scene(map: &LoadedMap, fonts: &mut Fonts, kept: &mut KeptGround, ask: FrameAsk) -> Built {
    let before = tiles_changed();
    let look = MapLook { view: ask.view, hidden: &ask.hidden, highlight: &ask.highlight, scale: ask.scale, ground: map.ground(), attribution: false };
    let (ground, scene) = tilted_scene_keeping(&map.projected, &map.styles, &map.heights, &look, box_size(&map.on), &map.theme, fonts, kept, before);
    let lacking = ground_lacking(map, &ground);
    if ask.fetch {
        crate::map_tiles::want(&lacking);
    }
    let picking = Arc::new(Picking::of(&scene, ground));
    Built { ground, hidden: ask.hidden, highlight: ask.highlight, lacked: (!lacking.is_empty()).then_some(before), model: slides_engine::scene_for_card(scene.model), picking }
}

/// A scene a runner draws a tilted map from: the ground it's laid on, the layers hidden and the
/// highlights it was built with, what [`tiles_changed`] was before its ground was drawn if tiles
/// of it were missing, when it was put on the card, the scene there, or `None` once 3D was found
/// not to be drawable, and what clicks are found with while it's drawn from.
struct Live {
    ground: GroundView,
    hidden: Vec<bool>,
    highlight: Vec<(usize, usize)>,
    lacked: Option<u64>,
    since: Instant,
    uploaded: Option<Uploaded>,
    picking: Arc<Picking>,
}

impl Live {
    /// Whether it was built for what `ask` looks at: the same layers hidden and highlights, and a
    /// ground that still does for its view.
    fn fits(&self, map: &LoadedMap, ask: &FrameAsk) -> bool {
        self.hidden == ask.hidden && self.highlight == ask.highlight && ground_still_fits(&self.ground, ask.view, box_size(&map.on), ask.scale)
    }

    /// How far its ground is from doing for `view`: the zooms apart, and the middles apart in
    /// sides of the ground.
    fn apart(&self, view: MapView) -> f64 {
        let (ground, view) = (self.ground.view.cleaned(), view.cleaned());
        let (from, to) = (to_world(LonLat { lon: ground.lon, lat: ground.lat }), to_world(LonLat { lon: view.lon, lat: view.lat }));
        let side = self.ground.side.max(f64::MIN_POSITIVE) / ground.zoom.exp2();
        let apart = (view.zoom - ground.zoom).abs() + (to.0 - from.0).hypot(to.1 - from.1) / side;
        if apart.is_nan() { f64::INFINITY } else { apart }
    }
}

/// `ask` looking where its flight is going instead, if it's flying to a tilted view: what a scene
/// built ahead is built for.
fn ahead(ask: &FrameAsk) -> Option<FrameAsk> {
    let to = ask.toward.filter(|to| to.cleaned().tilt > 0.0)?;
    Some(FrameAsk { view: to, toward: None, ..ask.clone() })
}

/// What a runner keeps of a tilted map's 3D: its builder, started the first time a scene is
/// wanted, whether it's building, and the scene to ask for once that's in; the scenes it has,
/// the one it draws from first, and at most one more, built ahead for where a flight is going;
/// where that flight is going, once its scene has been asked for; and whether 3D was found not to
/// be drawable here, so that it's drawn flat.
struct ThreeD {
    builder: Option<(Sender<FrameAsk>, Receiver<Built>)>,
    in_flight: bool,
    building: Arc<AtomicBool>,
    queued: Option<FrameAsk>,
    scenes: Vec<Live>,
    toward: Option<MapView>,
    off: bool,
}

impl ThreeD {
    fn new(building: Arc<AtomicBool>) -> ThreeD {
        ThreeD { builder: None, in_flight: false, building, queued: None, scenes: Vec::new(), toward: None, off: false }
    }

    /// The ground of the scene on the card it draws from, if one is.
    fn ground(&self) -> Option<&GroundView> {
        self.scenes.first().filter(|live| live.uploaded.is_some()).map(|live| &live.ground)
    }

    /// Whether a scene is on the card.
    fn on_card(&self) -> bool {
        self.scenes.iter().any(|live| live.uploaded.is_some())
    }

    /// Whether the scene it draws from won't do for `ask`, so that it's built again: there's
    /// none on the card, or it's [`Self::outgrown`].
    fn stale(&self, map: &LoadedMap, ask: &FrameAsk) -> bool {
        self.scenes.first().is_none_or(|live| live.uploaded.is_none()) || self.outgrown(map, ask)
    }

    /// Whether the scene it draws from, on the card or not, was built for other than `ask`: none
    /// was; the layers hidden or the highlights have changed; the view's middle has moved a
    /// quarter of the ground's side, its zoom by 1, or the frame's size by a quarter; or tiles
    /// have come since its ground was drawn without some, a look after it was put on.
    fn outgrown(&self, map: &LoadedMap, ask: &FrameAsk) -> bool {
        let Some(live) = self.scenes.first() else { return true };
        !live.fits(map, ask) || (live.lacked.is_some_and(|before| before != tiles_changed()) && live.since.elapsed() >= crate::slide_canvas::MAP_TILES_LOOK)
    }

    /// Puts first, to draw `ask` from, the scene on the card that does best for it: of those that
    /// fit its view, the one built ahead for where it's flying, else the newest; of none, the
    /// nearest. The rest are let go of, but for one built ahead.
    fn pick(&mut self, map: &LoadedMap, ask: &FrameAsk) {
        let ahead = ahead(ask);
        let for_ahead = |live: &Live| ahead.as_ref().is_some_and(|ahead| live.fits(map, ahead));
        let better = |a: &Live, b: &Live| {
            let (fits_a, fits_b) = (a.fits(map, ask), b.fits(map, ask));
            fits_a
                .cmp(&fits_b)
                .then((fits_a && for_ahead(a)).cmp(&(fits_b && for_ahead(b))))
                .then(b.apart(ask.view).total_cmp(&a.apart(ask.view)))
                .then(a.since.cmp(&b.since))
        };
        let Some((best, _)) = self.scenes.iter().enumerate().filter(|(_, live)| live.uploaded.is_some()).max_by(|(_, a), (_, b)| better(a, b)) else { return };
        self.scenes.swap(0, best);
        let mut kept_ahead = false;
        let mut at = 0;
        self.scenes.retain(|live| {
            at += 1;
            if at == 1 {
                return true;
            }
            let keep = !kept_ahead && live.uploaded.is_some() && for_ahead(live);
            kept_ahead |= keep;
            keep
        });
        map.set_picking(Some(self.scenes[0].picking.clone()));
    }

    /// Asks the builder for the scene of `ask`, starting it the first time: false if none can be.
    /// While one is being built, a scene `ahead` for where a flight is going is asked for once
    /// that's in; any other is left, as the frames drawn meanwhile ask again.
    fn build(&mut self, map: &Arc<LoadedMap>, ask: &FrameAsk, ahead: bool) -> bool {
        if self.in_flight {
            if ahead {
                self.queued = Some(ask.clone());
            }
            return true;
        }
        if self.builder.is_none() {
            let (asks, asked) = mpsc::channel();
            let (sent, built) = mpsc::channel();
            let map = map.clone();
            let started = std::thread::Builder::new().name("map scene builder".into()).spawn(move || build_scenes(&map, &asked, &sent));
            if started.is_err() {
                return false;
            }
            self.builder = Some((asks, built));
        }
        self.send(ask)
    }

    /// Sends `ask` to the builder: false if it has ended.
    fn send(&mut self, ask: &FrameAsk) -> bool {
        let Some((asks, _)) = &self.builder else { return false };
        if asks.send(ask.clone()).is_err() {
            self.builder = None;
            return false;
        }
        #[cfg(feature = "test-hooks")]
        SCENES_ASKED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(ask.view);
        self.in_flight = true;
        self.building.store(true, Ordering::SeqCst);
        true
    }

    /// Asks for the scene of where `ask`'s flight is going, if it's going to a tilted view whose
    /// scene it has neither nor has asked for: ahead of any other, so that it's on the card by the
    /// time the map lands. False if none can be built.
    fn want_ahead(&mut self, map: &Arc<LoadedMap>, ask: &FrameAsk) -> bool {
        let Some(ahead) = ahead(ask) else {
            self.toward = None;
            return true;
        };
        if self.toward == Some(ahead.view) {
            return true;
        }
        self.toward = Some(ahead.view);
        if self.scenes.iter().any(|live| live.uploaded.is_some() && live.fits(map, &ahead)) {
            return true;
        }
        self.build(map, &ahead, true)
    }

    /// Takes in the scene being built, waiting for it if `wait`, asking for the one queued, and
    /// puts it on the card if the frame drawn last, `last`, is tilted or flying to where it was
    /// built for: true if it was. One built while 3D was found not to be drawable, or not
    /// wanted, is let go of.
    fn take_built(&mut self, map: &LoadedMap, wait: bool, last: Option<&FrameAsk>) -> bool {
        let Some((_, built)) = self.builder.as_ref().filter(|_| self.in_flight) else { return false };
        let came = if wait { built.recv().map_err(|_| TryRecvError::Disconnected) } else { built.try_recv() };
        let built = match came {
            Ok(built) => built,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                // Its builder has ended: no scene comes from it again.
                self.builder = None;
                self.in_flight = false;
                self.queued = None;
                self.building.store(false, Ordering::SeqCst);
                return false;
            }
        };
        // The flag the window looks at stays up until the frame drawn from it has been sent: the
        // runner's loop lowers it then, so that the window draws until that frame is in.
        self.in_flight = false;
        if let Some(next) = self.queued.take() {
            self.send(&next);
        }
        let Some(last) = last.filter(|_| !self.off) else { return false };
        let Some(drawer) = crate::model_view::drawer() else { return false };
        let live = Live { ground: built.ground, hidden: built.hidden, highlight: built.highlight, lacked: built.lacked, since: Instant::now(), uploaded: None, picking: built.picking };
        let wanted = last.view.cleaned().tilt > 0.0 || ahead(last).is_some_and(|ahead| live.fits(map, &ahead));
        if !wanted {
            return false;
        }
        self.scenes.push(Live { uploaded: Some(Uploaded::new(drawer, built.model)), ..live });
        self.pick(map, last);
        true
    }

    /// Waits, on the runner's thread, until a scene is on the card to draw `ask` from: false if
    /// none comes.
    fn wait_for_card(&mut self, map: &LoadedMap, ask: &FrameAsk) -> bool {
        loop {
            if self.on_card() {
                self.pick(map, ask);
                return true;
            }
            if !self.in_flight {
                return false;
            }
            self.take_built(map, true, Some(ask));
        }
    }

    /// Draws flat from now on: the scenes are let go of, what the one drawn from was built for
    /// kept, so that 3D is tried again once it would be built again and the drawer says it can
    /// draw.
    fn go_flat(&mut self, map: &LoadedMap) {
        self.off = true;
        self.scenes.truncate(1);
        if let Some(live) = self.scenes.first_mut() {
            live.uploaded = None;
        }
        self.queued = None;
        self.toward = None;
        map.set_picking(None);
    }

    /// The map is drawn flat for `ask`: its scenes are let go of, but one built ahead for where
    /// it's flying, if that's tilted, whose scene is asked for ahead of time.
    fn flat(&mut self, map: &Arc<LoadedMap>, ask: &FrameAsk) {
        let ahead = ahead(ask);
        let had = self.scenes.len();
        self.scenes.retain(|live| live.uploaded.is_some() && ahead.as_ref().is_some_and(|ahead| live.fits(map, ahead)));
        if self.scenes.is_empty() && had > 0 {
            map.set_picking(None);
        }
        if self.off || crate::model_view::cant_draw_3d() {
            self.toward = None;
        } else {
            self.want_ahead(map, ask);
        }
    }

    /// The frame of the tilted map `map` that `ask` asks for, drawn in 3D: and, if tiles of its
    /// ground were missing as that was drawn, what [`tiles_changed`] was then. `None` where it's
    /// to be drawn flat: no adapter, a device lost and not made again, the drawer closed, or a
    /// scene the card refuses. A scene lost from the card is built and put on again once. Until a
    /// scene built again is on the card, frames are drawn from the one there that does best; a
    /// flight's destination is built first, as the flight starts.
    fn frame(&mut self, map: &Arc<LoadedMap>, fonts: &mut Fonts, ask: &FrameAsk) -> Option<(Pixmap, Option<u64>)> {
        if self.off {
            // Tried again only as the scene would be built again anyway, once the drawer says it
            // can draw.
            let ready = || crate::model_view::drawer().is_some_and(|drawer| matches!(drawer.ready(), Some(Ok(_))));
            if !(self.outgrown(map, ask) && ready()) {
                return None;
            }
            self.off = false;
        }
        if crate::model_view::cant_draw_3d() {
            self.go_flat(map);
            return None;
        }
        self.take_built(map, false, Some(ask));
        if !self.want_ahead(map, ask) {
            self.go_flat(map);
            return None;
        }
        self.pick(map, ask);
        // With nothing on the card, a scene is waited for, on this thread.
        if (self.stale(map, ask) && !self.build(map, ask, false)) || !self.wait_for_card(map, ask) {
            self.go_flat(map);
            return None;
        }
        let room = box_size(&map.on);
        for again in [false, true] {
            let live = self.scenes.first()?;
            let uploaded = live.uploaded.as_ref()?;
            match uploaded.draw(scene_view(ask.view, room, &live.ground), (ask.w.max(1), ask.h.max(1))).recv() {
                Ok(picture) => {
                    let look = MapLook { view: ask.view, hidden: &ask.hidden, highlight: &ask.highlight, scale: ask.scale, ground: map.ground(), attribution: true };
                    let pixmap = finish_tilted_frame(&picture, &look, &map.theme, fonts);
                    if ask.fetch {
                        crate::map_tiles::want(&ground_lacking(map, &live.ground));
                    }
                    return Some((pixmap, live.lacked));
                }
                // Lost from the card, and every scene with it: built and put on again, once.
                Err(NotDrawn::UploadAgain) if !again => {
                    for live in &mut self.scenes {
                        live.uploaded = None;
                    }
                    self.toward = None;
                    if !(self.build(map, ask, false) && self.wait_for_card(map, ask)) {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        self.go_flat(map);
        None
    }
}

/// The tiles of its background the ground `ground` of `map` lacks: none at hand, its ancestors
/// aside.
fn ground_lacking(map: &LoadedMap, ground: &GroundView) -> Vec<TileId> {
    let Some(background) = map.ground() else { return Vec::new() };
    let per_unit = f64::from(ground.pixels) / ground.side.max(f64::MIN_POSITIVE);
    let pixels = f64::from(ground.pixels);
    tiles_box(ground.view, pixels, pixels, per_unit as f32).tiles().filter(|&id| matches!(background.tiles.get(id), Got::Missing)).collect()
}

/// The tiles of its background a frame of `map` asked as `ask` lacks: none at hand, its
/// ancestors aside.
fn lacking(map: &LoadedMap, ask: &FrameAsk) -> Vec<TileId> {
    let Some(ground) = map.ground() else { return Vec::new() };
    tiles_seen(ask.view, ask.w, ask.h, ask.scale).into_iter().filter(|&id| matches!(ground.tiles.get(id), Got::Missing)).collect()
}

/// A frame drawn of a map in its box `on`, at `scale`, as the window shows it: over the box, or
/// turned with it as a turned layer is.
fn shown(pixmap: &Pixmap, on: &MapOn, scale: f32, turned_from: &mut Option<Pixmap>) -> Shown {
    let frame = to_bgra_frame(pixmap);
    if on.rotate != 0.0
        && let Some(layer) = picture_layer(pixmap.width(), pixmap.height(), frame.buffer().as_raw(), on.rect, on.rotate, scale, turned_from)
    {
        let placed = Placed::Drawn { x: layer.x, y: layer.y, width: layer.pixmap.width(), height: layer.pixmap.height(), scale, for_rect: on.rect };
        return Shown { image: Arc::new(RenderImage::new(vec![to_bgra_frame(&layer.pixmap)])), at: 0.0, placed };
    }
    Shown { image: Arc::new(RenderImage::new(vec![frame])), at: 0.0, placed: Placed::Rect }
}

/// The size in pixels a map in the box `rect` is drawn at, at `scale`, and the scale that is.
pub(crate) fn frame_size(rect: Rect, scale: f32) -> (u32, u32, f32) {
    let (w, h) = picture_size(rect, scale);
    (w, h, w as f32 / rect.w.max(1.0))
}

/// A map shown on a slide in the show: where its tag is written, the place of its layer among
/// the slide's, the map read, what it keeps, and whether it fetches tiles.
#[derive(Clone)]
pub struct MapShown {
    pub source: Range<usize>,
    pub layer: usize,
    pub map: Arc<LoadedMap>,
    pub state: MapShowState,
    /// Whether the tiles of its background it lacks are fetched: only for a map that loads it
    /// online, in a talk with the yes.
    pub fetch: bool,
}

/// Whether the map `on`, in a talk whose window has been told `answer`, fetches the tiles of its
/// background it lacks.
pub fn fetches(on: &MapOn, answer: crate::map_tiles::TilesAnswer) -> bool {
    on.basemap != Basemap::None && on.online && answer == crate::map_tiles::TilesAnswer::Allowed
}

/// Where the panel `size` pixels large, of the map in `rect` drawn at `scale`, goes on the slide,
/// in slide units, for a click at `at` in its box: by the click, inside the box, and for a turned
/// box, by where the click is turned to, upright.
pub(crate) fn panel_rect(rect: Rect, rotate: f32, at: (f32, f32), size: (u32, u32), scale: f32) -> Rect {
    let (frame_w, frame_h, scale) = frame_size(rect, scale);
    let (x, y) = slides_engine::panel_place((at.0 * scale, at.1 * scale), size, frame_w, frame_h, scale);
    let (w, h) = (size.0 as f32 / scale, size.1 as f32 / scale);
    let (x, y) = (x as f32 / scale, y as f32 / scale);
    if rotate == 0.0 {
        return Rect { x: rect.x + x, y: rect.y + y, w, h };
    }
    // Its middle turned with the box, about the box's middle.
    let (dx, dy) = (x + w / 2.0 - rect.w / 2.0, y + h / 2.0 - rect.h / 2.0);
    let (sin, cos) = rotate.to_radians().sin_cos();
    let (mx, my) = (rect.x + rect.w / 2.0 + dx * cos - dy * sin, rect.y + rect.h / 2.0 + dx * sin + dy * cos);
    Rect { x: mx - w / 2.0, y: my - h / 2.0, w, h }
}

/// Where a frame drawn of the view `drawn`, in a box at `rect`, shows the view `now`, on the slide:
/// moved, and scaled about its middle, as the map has moved since. `None` where it can't be, as
/// the map has turned since, or either view is tilted.
pub(crate) fn moved_frame(rect: Rect, drawn: MapView, now: MapView) -> Option<Rect> {
    let (drawn, now) = (drawn.cleaned(), now.cleaned());
    if drawn == now {
        return Some(rect);
    }
    // A tilted frame is a picture in perspective: it can't be moved or scaled to show another.
    if drawn.turn != now.turn || drawn.tilt > 0.0 || now.tilt > 0.0 {
        return None;
    }
    let (w, h) = (f64::from(rect.w.max(1.0)), f64::from(rect.h.max(1.0)));
    let mut corner = drawn.from_box((0.0, 0.0), w, h);
    corner.0 += now.nearest_copy(corner.0);
    let (x, y) = now.to_box(corner, w, h);
    let scale = (now.zoom - drawn.zoom).exp2();
    let moved = Rect { x: rect.x + x as f32, y: rect.y + y as f32, w: (w * scale) as f32, h: (h * scale) as f32 };
    [moved.x, moved.y, moved.w, moved.h].iter().all(|n| n.is_finite()).then_some(moved)
}
