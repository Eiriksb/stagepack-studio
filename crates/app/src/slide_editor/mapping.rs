//! A map selected in the editor: moved by hand, a drag panning it, or turning and tilting a
//! tilted one, and the wheel zooming it as in the show, drawn by the same
//! [`crate::map_view::MapRunner`], in 3D where it's tilted, its view written into the talk; and
//! what's wrong with it said, found off the window's thread.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use super::selecting::{PlayingHere, talk_hash};
use crate::map_tiles::{MAP_TILES_FROM_INTERNET, MAP_TILES_NOT_LOADED, MAP_TILES_NOT_ONLINE, MAP_TILES_UNREACHABLE, TilesAnswer};
use crate::map_view::{LoadedMap, MAP_DRAWN_FLAT, MapShowState, MapShown, PAN_AFTER_PIXELS, WHEEL_LINES_PER_ZOOM, in_box, in_frame};
use crate::model_view::inside_turned;
use slides_engine::{MapOn, MapView};

/// The map selected that's being moved by hand: the slide it's on, where its tag is written and
/// the talk's text then, its layer, its map, and, once it's been read off the window's thread,
/// the map read and where it's seen from.
pub(super) struct MovingMap {
    here: PlayingHere,
    layer: usize,
    on: MapOn,
    map: Option<Arc<LoadedMap>>,
    state: Option<MapShowState>,
}

/// A press on the map being moved: where it began and where the pointer last was, in the window,
/// and whether it's moved far enough to pan the map, as in the show.
pub(super) struct MapPan {
    from: Point<Pixels>,
    last: Point<Pixels>,
    panning: bool,
}

/// Which map selected what's said of it is for: where its tag is written, the talk's text then,
/// by its hash, and its files then, by their generation.
pub(super) type MapSaidKey = (Range<usize>, u64, u64);

/// What's found of the map selected, off the window's thread: what's wrong with it, if anything,
/// of its background, if it has one, whether it loads it online and whether its starting view's
/// tiles are all packed, and whether its starting view or any of its views is tilted.
#[derive(Clone, Default)]
pub(crate) struct MapSaid {
    problem: Option<String>,
    background: Option<(bool, bool)>,
    tilted: bool,
}

/// The editor's note on a map with a background, `online` or not, `packed` or not, in a talk
/// whose window has been told `answer`, while the source of tiles is `unreachable` or not: none
/// for one whose starting view is all packed.
fn tiles_note(online: bool, packed: bool, answer: TilesAnswer, unreachable: bool) -> Option<&'static str> {
    if packed {
        return None;
    }
    Some(match (online, answer) {
        (false, _) => MAP_TILES_NOT_ONLINE,
        (true, TilesAnswer::Allowed) if unreachable => MAP_TILES_UNREACHABLE,
        (true, TilesAnswer::Allowed) => MAP_TILES_FROM_INTERNET,
        (true, TilesAnswer::Unasked | TilesAnswer::NotNow) => MAP_TILES_NOT_LOADED,
    })
}

impl SlideEditor {
    /// Has the map selected drawn live, to be panned and zoomed by hand, or goes back to its still
    /// while it's moved, as its buttons do. With no map selected, nothing happens.
    pub(super) fn move_or_done(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(map) = document.update(cx, |document, _| document.selected_map()) else {
            return;
        };
        if self.moving.is_some() {
            self.stop_moving(cx);
            return;
        }
        let Some(source) = map.source.clone() else { return };
        self.stop_video(cx);
        self.stop_recording(cx);
        self.stop_turning(cx);
        self.stop_trying(cx);
        let (slide, talk, files, theme, fonts, tiles) = document.update(cx, |document, _| {
            (document.current(), talk_hash(document.source()), document.files_for_export(), document.theme(), document.fonts_seed(), document.map_tiles())
        });
        let on = map.on.clone();
        self.moving = Some(MovingMap { here: PlayingHere { slide, source, talk }, layer: map.layer, on: on.clone(), map: None, state: None });
        // Read as the show reads it: off the window's thread.
        cx.spawn(async move |this, cx| {
            let reading = on.clone();
            let read = cx.background_spawn(async move { catch_unwind(AssertUnwindSafe(|| LoadedMap::read(reading, &*files, theme, fonts, Some(tiles)))).ok() }).await;
            this.update(cx, |this, cx| {
                let Some(moving) = this.moving.as_mut().filter(|moving| moving.on == on && moving.map.is_none()) else { return };
                // One that couldn't be read goes on showing its still.
                let Some(read) = read else { return };
                let read = Arc::new(read);
                moving.state = Some(MapShowState::at(read.start, read.layers()));
                moving.map = Some(read);
                this.show_moving(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Whether the map selected is being moved.
    pub(super) fn map_moving(&self) -> bool {
        self.moving.is_some()
    }

    /// The map being moved, by where its tag is written, if one is.
    pub fn map_moved(&self) -> Option<Range<usize>> {
        self.moving.as_ref().map(|moving| moving.here.source.clone())
    }

    /// Goes back to the still of the map moved, if one was.
    pub fn stop_moving(&mut self, cx: &mut Context<Self>) {
        self.map_pan = None;
        if self.moving.take().is_some() {
            self.canvas.update(cx, |canvas, cx| canvas.stop_maps(cx));
            cx.notify();
        }
    }

    /// Has the canvas draw the map moved as it's seen from now, once it's read.
    fn show_moving(&mut self, cx: &mut Context<Self>) {
        let Some(moving) = &self.moving else { return };
        let (Some(map), Some(state)) = (&moving.map, &moving.state) else { return };
        let answer = self.document.as_ref().map_or(crate::map_tiles::TilesAnswer::Unasked, |document| document.read(cx).tiles_answer());
        let fetch = crate::map_view::fetches(&moving.on, answer);
        let shown = MapShown { source: moving.here.source.clone(), layer: moving.layer, map: map.clone(), state: state.clone(), fetch };
        self.canvas.update(cx, |canvas, cx| canvas.show_maps(vec![shown], cx));
        cx.notify();
    }

    /// Where the map moved is seen from: as the canvas last asked for it to be drawn, or, before
    /// that, as it's kept.
    fn moved_view(&self, cx: &App) -> Option<MapView> {
        let moving = self.moving.as_ref()?;
        self.canvas.read(cx).map_look(moving.layer).or_else(|| moving.state.as_ref().map(|state| state.view))
    }

    /// Writes the view the map moved is seen from into the talk, as its starting view, as one step.
    /// It goes on being moved.
    pub(super) fn set_map_view(&mut self, cx: &mut Context<Self>) {
        self.write_moved(|document, source, view| document.set_map_view(source, view), cx);
    }

    /// Adds the view the map moved is seen from to its views, after those it has, as one step: one
    /// more click in the show. It goes on being moved. One with as many views as it can have says so.
    pub(super) fn add_map_view(&mut self, cx: &mut Context<Self>) {
        self.write_moved(|document, source, view| document.add_map_view(source, view), cx);
    }

    /// Makes the change `write` makes to the map moved, at where it is in the talk and with the
    /// view it's seen from, as one step. Written by this, the change is no reason to stop moving it.
    fn write_moved(&mut self, write: impl FnOnce(&mut Document, Range<usize>, MapView) -> Result<Vec<usize>, EditRefused>, cx: &mut Context<Self>) {
        let (Some(moving), Some(document)) = (self.moving.as_ref(), self.document.clone()) else {
            return;
        };
        let Some(view) = self.moved_view(cx) else { return };
        let source = moving.here.source.clone();
        let written = document.update(cx, |document, cx| {
            let written = write(document, source, view);
            cx.notify();
            written.map(|_| (document.selected_map(), talk_hash(document.source())))
        });
        match written {
            Ok((Some(map), talk)) => {
                let (Some(source), Some(moving)) = (map.source, self.moving.as_mut()) else { return };
                moving.here = PlayingHere { slide: moving.here.slide, source, talk };
                moving.layer = map.layer;
                self.show_moving(cx);
            }
            Ok((None, _)) => self.stop_moving(cx),
            Err(refused) => cx.emit(EditorEvent::Said(refused.to_string().into())),
        }
        cx.notify();
    }

    /// Starts a press on the map, if one is being moved and the press at `position` is on it: true
    /// if it did. It pans the map once it's dragged far enough.
    pub(super) fn press_moving(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(moving) = &self.moving else { return false };
        let on = self.slide_units(position, cx).is_some_and(|at| inside_turned(moving.on.rect, moving.on.rotate, at));
        if on {
            self.map_pan = Some(MapPan { from: position, last: position, panning: false });
        }
        on
    }

    /// Pans the map as far as the pointer has moved, while a press on it is held, once it's moved
    /// [`PAN_AFTER_PIXELS`] from where it began: true while one is held. A press whose button was
    /// let go of unheard ends.
    pub(super) fn drag_moving(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        if self.map_pan.is_none() {
            return false;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            return self.release_moving();
        }
        let position = event.position;
        let Some(pan) = self.map_pan.as_mut() else { return false };
        if !pan.panning {
            let (dx, dy) = (f32::from(position.x - pan.from.x), f32::from(position.y - pan.from.y));
            if dx.hypot(dy) < PAN_AFTER_PIXELS {
                return true;
            }
            pan.panning = true;
        }
        let last = std::mem::replace(&mut pan.last, position);
        let moved = (f32::from(position.x - last.x), f32::from(position.y - last.y));
        let (Some(from), Some(to)) = (self.slide_units(last, cx), self.slide_units(position, cx)) else { return true };
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let now = cx.background_executor().now();
        if let Some(moving) = self.moving.as_mut()
            && let Some(state) = moving.state.as_mut()
            && (dx != 0.0 || dy != 0.0)
        {
            // As in the show: a tilted map turns and tilts, or with Shift held pans, the ground
            // under the pointer staying under it; a flat one pans.
            match moving.map.as_ref().filter(|_| state.is_tilted(now)) {
                Some(map) if event.modifiers.shift => {
                    let (from, size) = in_frame(&moving.on, in_box(&moving.on, from));
                    let (to, _) = in_frame(&moving.on, in_box(&moving.on, to));
                    state.pan_tilted(map, from, to, size, now);
                }
                Some(_) => state.turn_tilt(moved.0, moved.1, now),
                None => state.pan(&moving.on, dx, dy, now),
            }
            self.show_moving(cx);
        }
        true
    }

    /// Ends a press on the map moved: true if one was held.
    pub(super) fn release_moving(&mut self) -> bool {
        self.map_pan.take().is_some()
    }

    /// Zooms the map moved by the wheel's `lines` about the pointer at `position`, if it's on it,
    /// as in the show: a level for every [`WHEEL_LINES_PER_ZOOM`] lines.
    pub(super) fn wheel_moving(&mut self, position: Point<Pixels>, lines: f32, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.slide_units(position, cx) else { return false };
        let now = cx.background_executor().now();
        let Some(moving) = self.moving.as_mut() else { return false };
        if !inside_turned(moving.on.rect, moving.on.rotate, at) {
            return false;
        }
        if let Some(state) = moving.state.as_mut() {
            let levels = f64::from(lines / WHEEL_LINES_PER_ZOOM);
            match moving.map.as_ref().filter(|_| state.is_tilted(now)) {
                Some(map) => {
                    let (at, size) = in_frame(&moving.on, in_box(&moving.on, at));
                    state.zoom_about_tilted(map, at, levels, size, now);
                }
                None => state.zoom_about(&moving.on, in_box(&moving.on, at), levels, now),
            }
            self.show_moving(cx);
        }
        true
    }

    /// Stops the map moved unless it's still the one thing selected, on the slide it was moved
    /// on, with the talk's text as it was.
    pub(super) fn keep_moving_only_what_holds(&mut self, cx: &mut Context<Self>) {
        let (Some(moving), Some(document)) = (self.moving.as_ref(), self.document.clone()) else {
            return;
        };
        let here = moving.here.clone();
        let holds = document.update(cx, |document, _| {
            document.current() == here.slide
                && talk_hash(document.source()) == here.talk
                && document.selected_map().is_some_and(|map| map.source.as_ref() == Some(&here.source))
        });
        if !holds {
            self.stop_moving(cx);
        }
    }

    /// What's found of the map that's the one thing in `selection`, once that's been found.
    fn map_found(&self, selection: &selection::Selection, cx: &App) -> Option<&MapSaid> {
        let (key, said) = self.map_said.as_ref()?;
        let [Thing::Block(source)] = selection.things.as_slice() else { return None };
        let document = self.document.as_ref()?.read(cx);
        (key.0 == *source && key.1 == talk_hash(document.source()) && key.2 == document.files_generation()).then_some(said)
    }

    /// What's wrong with the map that's the one thing in `selection`, once that's been found; that
    /// it's drawn flat, if it's tilted and the app's drawer has said it can't draw 3D; and the note
    /// on its background, if it has one that isn't all packed.
    pub(super) fn map_said_known(&self, selection: &selection::Selection, cx: &App) -> Option<String> {
        let said = self.map_found(selection, cx)?;
        let answer = self.document.as_ref()?.read(cx).tiles_answer();
        let flat = (said.tilted && crate::model_view::cant_draw_3d()).then_some(MAP_DRAWN_FLAT);
        let note = said.background.and_then(|(online, packed)| tiles_note(online, packed, answer, crate::map_tiles::unreachable()));
        let parts: Vec<&str> = said.problem.as_deref().into_iter().chain(flat).chain(note).collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    /// Whether the map selected offers *Load background maps*: its background loads online, isn't
    /// all packed, and the talk hasn't the yes in this window.
    pub(super) fn offers_load_tiles(&self, cx: &App) -> bool {
        let Some(selection) = self.selection_here(cx) else { return false };
        let Some(said) = self.map_found(&selection, cx) else { return false };
        let answer = self.document.as_ref().map_or(TilesAnswer::Unasked, |document| document.read(cx).tiles_answer());
        said.background.is_some_and(|(online, packed)| online && !packed) && answer != TilesAnswer::Allowed
    }

    /// Takes in what the window has been told about fetching tiles, or that the source of them can
    /// or can't be reached: the map moved fetches what it lacks or not, and the note says so.
    pub fn tiles_answered(&mut self, cx: &mut Context<Self>) {
        self.show_moving(cx);
        self.forget_map_said(cx);
        cx.notify();
    }

    /// Forgets what's been found of the map selected, as what it was found from has changed, as
    /// when its background has been packed, and finds it again: what the status line says of it
    /// is replaced, if it still says it.
    pub fn forget_map_said(&mut self, cx: &mut Context<Self>) {
        self.map_said = None;
        self.map_said_asked = None;
        self.map_said_round += 1;
        self.retelling = true;
        self.tell_selection(cx);
        // Told already, as nothing's being found.
        if self.map_said_asked.is_none() {
            self.retelling = false;
        }
    }

    /// Finds what's wrong with the map selected, if one is and that isn't known or being found
    /// yet, off the window's thread, as it reads the map's files; and then tells the status line.
    pub(super) fn ask_map_said(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
        let asked = document.update(cx, |document, _| {
            let map = document.selected_map()?;
            let key = (map.source?, talk_hash(document.source()), document.files_generation());
            Some((key, document.selected_map_asked(), document.files_for_export()))
        });
        let Some((key, asked, files)) = asked else { return };
        if self.map_said.as_ref().is_some_and(|(known, _)| *known == key) || self.map_said_asked.as_ref() == Some(&key) {
            return;
        }
        let Some(asked) = asked else {
            self.map_said = Some((key, MapSaid::default()));
            return;
        };
        self.map_said_asked = Some(key.clone());
        let round = self.map_said_round;
        cx.spawn(async move |this, cx| {
            let said = cx
                .background_spawn(async move {
                    let on = asked.on.clone();
                    let tilted = on.start.into_iter().chain(on.views.iter().copied()).any(|view| view.cleaned().tilt > 0.0);
                    let problem = catch_unwind(AssertUnwindSafe(|| asked.find(&*files))).ok().flatten();
                    let background = (on.basemap != slides_engine::Basemap::None).then(|| {
                        let packed = catch_unwind(AssertUnwindSafe(|| slides_engine::map_background_packed(&on, &*files))).unwrap_or(false);
                        (on.online, packed)
                    });
                    MapSaid { problem, background, tilted }
                })
                .await;
            this.update(cx, |this, cx| {
                // Found from what's since been forgotten: it's found again.
                if this.map_said_round != round {
                    return;
                }
                if this.map_said_asked.as_ref() == Some(&key) {
                    this.map_said_asked = None;
                }
                this.map_said = Some((key, said));
                this.tell_selection(cx);
                this.retelling = false;
            })
            .ok();
        })
        .detach();
    }
}
