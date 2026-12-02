//! A map in the show: what's kept of it while its slide is shown, the same for both windows, and
//! drawing its frames on a thread of its own.
//!
//! The window's thread never draws a map: each window's canvas has a [`MapRunner`] for each map on
//! its slide, asks it for a frame whenever the map's look changes, and takes the newest that has
//! come each time it draws. Until the first comes, the slide's still of the map shows.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
#[cfg(feature = "test-hooks")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::RenderImage;
use slides_engine::{
    Basemap, Feature, FontsSeed, Got, Ground, MapTiles, TileId, TileSet, tiles_changed, tiles_seen, MAP_BUTTON_NO_LAYER, MAP_BUTTON_NO_VIEW, MAP_NOTHING_MATCHES, MapAction, MapAim, MapData, MapLook, MapOn, MapStyle, MapView, Pixmap, Projected, Rect, TalkFiles, draw_map, feature_at, feature_panel, from_world,
    layer_styles, map_bounds, picture_layer, read_map_data, to_bgra_frame,
};
use toolkit::Theme;

use crate::model_view::picture_size;
use crate::video_player::{Placed, Shown};

/// How long a map takes to fly from one view to the next, in the show.
pub const MAP_FLIGHT: Duration = Duration::from_secs(1);
/// How many lines of the wheel zoom a map in by one level.
pub const WHEEL_LINES_PER_ZOOM: f32 = 4.0;
/// How far, in the window's pixels, a press on a map moves before it's a drag that pans it.
pub const PAN_AFTER_PIXELS: f32 = 4.0;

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
    /// if `keep_panel`, for one the same action has just opened.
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

    /// Highlights what's at `at`, in slide units from the corner of its box `on`, and opens its
    /// panel there; or, over nothing, closes its panel and clears its highlight.
    pub(crate) fn click(&mut self, map: &LoadedMap, at: (f64, f64), now: Instant) {
        let (w, h) = box_size(&map.on);
        let look = MapLook { view: self.view_at(now), hidden: &self.hidden, highlight: &self.highlight, scale: 1.0, ground: None, attribution: true };
        let hit = feature_at(&map.projected, &map.styles, &look, w.round() as u32, h.round() as u32, (at.0 as f32, at.1 as f32));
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

/// `view` with its middle at `world`, a place in world units at zoom 0.
fn centred(view: MapView, world: (f64, f64)) -> MapView {
    let place = from_world(world);
    MapView { lat: place.lat, lon: place.lon, ..view }.cleaned()
}

/// How large the box `on` is, in slide units.
fn box_size(on: &MapOn) -> (f64, f64) {
    (f64::from(on.rect.w.max(1.0)), f64::from(on.rect.h.max(1.0)))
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

/// A map read for the show: its tag's map, its features' fields for their panels, its data
/// projected, its layers' styles, the view it starts at, the theme and fonts it's drawn with,
/// and for a map with a background, the talk's tiles.
pub struct LoadedMap {
    pub on: MapOn,
    /// Each layer's name, and its features, their shapes left out.
    fields: Vec<(String, Vec<Feature>)>,
    pub projected: Projected,
    pub styles: Vec<MapStyle>,
    pub start: MapView,
    pub theme: Theme,
    pub fonts: FontsSeed,
    /// The talk's tiles, shared with its stills, for a map with a background.
    pub tiles: Option<Arc<TileSet>>,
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
        let (w, h) = box_size(&on);
        let fitted = || map_bounds(&data).map(|bounds| MapView::fitting(bounds, w, h));
        let start = on.start.or_else(fitted).unwrap_or(MapView { lat: 0.0, lon: 0.0, zoom: 0.0, turn: 0.0, tilt: 0.0 });
        let tiles = tiles.filter(|_| on.basemap != Basemap::None).map(|tiles| tiles.get_or_init(|| TileSet::for_talk(files).0).clone());
        LoadedMap { fields: fields_of(data), on, projected, styles, start, theme, fonts, tiles }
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

/// A frame asked of a runner: how the map is looked at, the size of its box in pixels, and
/// whether the tiles of its background it lacks are fetched.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FrameAsk {
    pub view: MapView,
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
}

impl MapRunner {
    /// A runner of `map`, its thread started.
    pub fn new(map: Arc<LoadedMap>) -> MapRunner {
        let (asks, asked) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("map drawer".into())
            .spawn(move || run(&map, &asked, &answer))
            .ok();
        MapRunner { asks, answers, asked: 0, answered: 0, panel: None, dead: false, missing: None }
    }

    /// Asks for a frame of the map as `look` has it, `w` by `h` pixels, turned with its box: its
    /// background drawn from the tiles at hand, and those it lacks fetched if `fetch`.
    pub fn ask(&mut self, look: &MapLook, w: u32, h: u32, fetch: bool) {
        self.asked += 1;
        let ask = FrameAsk { view: look.view, hidden: look.hidden.to_vec(), highlight: look.highlight.to_vec(), scale: look.scale, w, h, fetch };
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
fn run(map: &LoadedMap, asked: &Receiver<Ask>, answer: &Sender<Answer>) {
    let mut fonts = map.fonts.clone().fonts();
    let mut turned_from = None;
    // The last frame drawn, as asked.
    let mut last: Option<FrameAsk> = None;
    while let Ok(first) = asked.recv() {
        let (mut frame, mut panel, mut want_again) = (None, None, false);
        let mut take = |ask: Ask| match ask {
            Ask::Frame(number, ask) => frame = Some((number, ask)),
            Ask::Panel(ask) => panel = Some(ask),
            Ask::WantAgain => want_again = true,
        };
        take(first);
        while let Ok(more) = asked.try_recv() {
            take(more);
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
            && let Some(ask) = last.as_ref().filter(|ask| ask.fetch)
        {
            crate::map_tiles::want(&lacking(map, ask));
        }
        if let Some((number, ask)) = frame {
            let before = tiles_changed();
            let ground = map.ground();
            let look = MapLook { view: ask.view, hidden: &ask.hidden, highlight: &ask.highlight, scale: ask.scale, ground, attribution: true };
            let drawn = catch_unwind(AssertUnwindSafe(|| {
                #[cfg(feature = "test-hooks")]
                if FAIL_NEXT_FRAME.swap(false, Ordering::SeqCst) {
                    panic!("a test has this map's drawing fail");
                }
                draw_map(&map.projected, &map.styles, &look, &map.theme, &mut fonts, ask.w, ask.h)
            }));
            let Ok(pixmap) = drawn else { return };
            FRAMES_DRAWN.fetch_add(1, Ordering::SeqCst);
            // The tiles it lacks, found here rather than on the window's thread: those it drew are
            // in memory now.
            let lacking = lacking(map, &ask);
            if ask.fetch {
                crate::map_tiles::want(&lacking);
            }
            let missing = (!lacking.is_empty()).then_some(before);
            let shown = shown(&pixmap, &map.on, ask.scale, &mut turned_from);
            #[cfg(feature = "test-hooks")]
            while HOLD_FRAMES.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            let view = ask.view;
            last = Some(ask);
            if answer.send(Answer::Frame(number, view, shown, missing)).is_err() {
                return;
            }
        }
    }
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
/// the map has turned since.
pub(crate) fn moved_frame(rect: Rect, drawn: MapView, now: MapView) -> Option<Rect> {
    let (drawn, now) = (drawn.cleaned(), now.cleaned());
    if drawn == now {
        return Some(rect);
    }
    if drawn.turn != now.turn {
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
