//! A tilted map drawn live in 3D, in the show and in the editor's moving mode: its block raised,
//! a drag turning and tilting it, Shift-drag panning and the wheel zooming about the ground under
//! the pointer, a click picking the block or the ground, a flight turning 3D as it leaves tilt 0,
//! the ground built again off the window's thread with one scene held, tiles asked for only with
//! the yes, and the flat map, said so in the editor, where 3D can't be drawn.
//!
//! Each test makes its own talk. Those that need 3D draw on the software adapter where there is
//! one, and skip, saying so, where this computer has no adapter at all. They run one at a time,
//! as they share the app's one drawer and its counters.

#[path = "support/typing.rs"]
mod typing;
#[path = "support/show.rs"]
#[allow(dead_code)]
mod show;
#[path = "support/server.rs"]
mod server;

use std::ops::Range;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, point, px};
use slides_engine::{MapView, Moment, TileId, ground_point, ground_view};
use slides_model::{AdapterKind, Drawer, DrawerOptions};
use stagepack_studio::map_tiles::cache::DiskCache;
use stagepack_studio::map_tiles::permission::TilePermissions;
use stagepack_studio::map_tiles::source::set_tile_source_for_test;
use stagepack_studio::map_tiles::{use_tiles_for_test, wait_tiles_idle_for_test};
use stagepack_studio::map_view::{self, MAP_DRAG_LEAST_TILT, MAP_DRAWN_FLAT, MapShowState};
use stagepack_studio::model_view;
use stagepack_studio::slide_canvas::SlideCanvas;
use stagepack_studio::slide_editor::{MAP_ADD_VIEW_ID, MAP_MOVE_ID, MAP_SET_VIEW_ID};
use toolkit::Theme;

use show::{Rehearsal, rehearse, render, until_in};
use typing::*;

// Running alone, with a drawer.

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A test running alone. The app's drawer is closed as it ends, as a program that ends while a
/// driver lets go of a device can crash in the driver, and nothing a test held back is held.
struct Alone(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Drop for Alone {
    fn drop(&mut self) {
        map_view::hold_builds_for_tests(false);
        model_view::after_upload(None);
        let closed = model_view::close_drawer(Duration::from_secs(30));
        if !std::thread::panicking() {
            assert!(closed, "the drawer's thread never ended");
        }
    }
}

/// Waits for `drawer` to say whether it can draw.
fn ready(drawer: &Drawer) -> bool {
    let began = Instant::now();
    loop {
        if let Some(ready) = drawer.ready() {
            return ready.is_ok();
        }
        assert!(began.elapsed() < Duration::from_secs(60), "the drawer never said whether it can draw");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Has the app draw with `drawer` from now on, waiting for the one before to let go of its device.
fn use_drawer(drawer: Drawer) {
    if let Some(old) = model_view::use_drawer(drawer) {
        assert!(old.join().unwrap(), "the drawer before let go of its device");
    }
}

fn take_turn() -> Alone {
    let alone = Alone(ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    map_view::hold_builds_for_tests(false);
    map_view::hold_frames_for_tests(false);
    model_view::after_upload(None);
    alone
}

/// Runs alone, the app drawing on the software adapter where there is one, else on any; and
/// whether it can draw at all.
fn alone_drawing() -> (Alone, bool) {
    let alone = take_turn();
    for options in [DrawerOptions { only: Some(AdapterKind::Software), ..DrawerOptions::default() }, DrawerOptions::default()] {
        let drawer = Drawer::start_with(options);
        let can = ready(&drawer);
        use_drawer(drawer);
        if can {
            return (alone, true);
        }
    }
    (alone, false)
}

/// Runs alone with 3D drawn, or `None` after saying why `test` is skipped.
fn alone(test: &str) -> Option<Alone> {
    match alone_drawing() {
        (alone, true) => Some(alone),
        (_, false) => {
            eprintln!("{test} skipped: no graphics adapter, not even a software one, can be had here.");
            None
        }
    }
}

/// Runs alone, the app's drawer one that finds no adapter, as a computer with no graphics.
fn alone_with_no_adapter() -> Alone {
    let alone = take_turn();
    let none = Drawer::start_with(DrawerOptions { no_adapter: true, ..DrawerOptions::default() });
    assert!(!ready(&none));
    use_drawer(none);
    alone
}

// The talk.

/// Where the map sits on its slide, in slide units.
const MAP_X: f32 = 480.0;
const MAP_Y: f32 = 270.0;
const MAP_W: f32 = 960.0;
const MAP_H: f32 = 540.0;
const ROOM: (f64, f64) = (MAP_W as f64, MAP_H as f64);

/// A made-up block by the harbour, 200 m high, about 110 m each way round 59.93, 10.74; and a
/// made-up green south of it, flat, with no height.
const BLOCK: &str = r#"{"type":"FeatureCollection","features":[
{"type":"Feature","properties":{"name":"Tall Block","height":200},"geometry":{"type":"Polygon","coordinates":[[[10.739,59.9295],[10.741,59.9295],[10.741,59.9305],[10.739,59.9305],[10.739,59.9295]]]}},
{"type":"Feature","properties":{"name":"Harbour Green"},"geometry":{"type":"Polygon","coordinates":[[[10.736,59.9262],[10.744,59.9262],[10.744,59.9280],[10.736,59.9280],[10.736,59.9262]]]}}]}"#;

/// The green's bounds: west, south, east, north.
const GREEN: (f64, f64, f64, f64) = (10.736, 59.9262, 10.744, 59.9280);

/// The block's colour.
const RED: [u8; 3] = [0xd0, 0x20, 0x20];

/// The map's tag, `attrs` added, on its slide.
fn block_tag(attrs: &str) -> String {
    format!("<Map src=\"assets/block.geojson\" center=\"59.93 10.74\" zoom=\"15\" fill=\"#d02020\" height=\"height\" label=\"name\" {attrs} x=\"{MAP_X}\" y=\"{MAP_Y}\" w=\"{MAP_W}\" h=\"{MAP_H}\" />")
}

/// A talk whose first slide is the map, `attrs` added, and whose second is plain.
fn block_talk(attrs: &str) -> String {
    format!("{}\n\n---\n\n# Two\n", block_tag(attrs))
}

/// Where the map starts, tilted 45 degrees.
const TILTED: MapView = MapView { lat: 59.93, lon: 10.74, zoom: 15.0, turn: 0.0, tilt: 45.0 };

/// A folder holding a talk of `source`, and the block as its `assets/block.geojson`.
fn block_folder(source: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), source).unwrap();
    std::fs::create_dir_all(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/block.geojson"), BLOCK).unwrap();
    folder
}

/// The talk `source`, the block its data, opened and rehearsed.
fn rehearse_block(cx: &mut TestAppContext, source: &str) -> (Typing, Rehearsal) {
    let typing = open_folder(cx, block_folder(source), None);
    let show = rehearse(&typing, cx);
    (typing, show)
}

fn map_source(typing: &Typing, cx: &TestAppContext) -> Range<usize> {
    let text = typing.source(cx);
    let at = text.find("<Map").unwrap();
    at..at + text[at..].find("/>").unwrap() + 2
}

fn map_layer(typing: &Typing, cx: &mut TestAppContext) -> usize {
    let document = typing.document(cx);
    document.update(cx, |document, _| document.maps_at(0, Moment::START))[0].layer
}

fn state(show: &Rehearsal, source: &Range<usize>, cx: &TestAppContext) -> MapShowState {
    cx.read(|cx| show.show.read(cx).map_state(source).cloned()).expect("the map is read")
}

fn look(canvas: &Entity<SlideCanvas>, layer: usize, cx: &TestAppContext) -> Option<MapView> {
    cx.read(|cx| canvas.read(cx).map_look(layer))
}

/// Waits until the audience's window draws the map live, its first frame come.
fn until_live(show: &Rehearsal, typing: &Typing, cx: &mut TestAppContext) {
    let source = map_source(typing, cx);
    let canvas = show.canvas(cx);
    let live = until_in(cx, &show.windows(), 60, |cx| {
        cx.read(|cx| show.show.read(cx).map_state(&source).is_some()) && cx.read(|cx| canvas.read(cx).map_pictures().first().is_some_and(|(map, _)| map.is_some()))
    });
    assert!(live, "the map is drawn live");
}

/// Draws `windows` in real time, the test's clock held still, until `done` or `seconds` run out.
fn until_still_clock(cx: &mut TestAppContext, windows: &[AnyWindowHandle], seconds: u64, mut done: impl FnMut(&mut TestAppContext) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        for window in windows {
            render(cx, *window);
        }
        if done(cx) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

// The frame shown.

/// The live frame the audience's window shows of the map: its width, height and BGRA pixels.
struct Frame {
    w: usize,
    h: usize,
    bgra: Vec<u8>,
}

impl Frame {
    fn rgb(&self, x: usize, y: usize) -> [u8; 3] {
        let at = (y * self.w + x) * 4;
        [self.bgra[at + 2], self.bgra[at + 1], self.bgra[at]]
    }

    /// The frame's pixel at the place `(x, y)` in the map's box, in slide units from its corner.
    fn at_box(&self, (x, y): (f64, f64)) -> [u8; 3] {
        let fx = ((x / ROOM.0 * self.w as f64) as usize).min(self.w - 1);
        let fy = ((y / ROOM.1 * self.h as f64) as usize).min(self.h - 1);
        self.rgb(fx, fy)
    }

    /// How many rows of the middle column, from a twentieth of the way down to `to` of it, are
    /// the block's red.
    fn red_rows(&self, to: f64) -> usize {
        let x = self.w / 2;
        (self.h / 20..(self.h as f64 * to) as usize).filter(|&y| reddish(self.rgb(x, y))).count()
    }
}

fn frame(canvas: &Entity<SlideCanvas>, cx: &TestAppContext) -> Option<Frame> {
    let (Some(image), _) = cx.read(|cx| canvas.read(cx).map_pictures()).into_iter().next()? else { return None };
    let size = image.size(0);
    let (w, h) = (size.width.0 as usize, size.height.0 as usize);
    Some(Frame { w, h, bgra: image.as_bytes(0)?.to_vec() })
}

/// Whether `pixel` is the block's red, however lit: red well above green and blue.
fn reddish(pixel: [u8; 3]) -> bool {
    let [r, g, b] = pixel.map(i32::from);
    r > 60 && r > 2 * g && r > 2 * b
}

/// `pixel`'s colour, its brightness taken away.
fn hue(pixel: [u8; 3]) -> [f32; 3] {
    let sum = pixel.iter().map(|&c| f32::from(c)).sum::<f32>().max(1.0);
    pixel.map(|c| f32::from(c) / sum)
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(&b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt()
}

/// The block's flat place reaches about 47 slide units each way from the box's middle at zoom 15:
/// how far down the box, as a share of its height, the rows above it reach.
const ABOVE_THE_BLOCK: f64 = 0.37;

/// How many rows above the block's flat place must be its red for the block to stand there.
fn raised_enough(frame: &Frame) -> bool {
    frame.red_rows(ABOVE_THE_BLOCK) as f64 >= frame.h as f64 * 0.06
}

// The pointer.

/// Where the slide's point `(x, y)` is in the window `canvas` is drawn in.
fn at(canvas: &Entity<SlideCanvas>, (x, y): (f32, f32), cx: &TestAppContext) -> Point<Pixels> {
    let slide = cx.read(|cx| canvas.read(cx).slide_bounds()).expect("the slide is drawn");
    let unit = f32::from(slide.size.width) / 1920.;
    slide.origin + point(px(x * unit), px(y * unit))
}

/// Where the window's point `p` is in the map's box, in slide units from its corner.
fn box_of(canvas: &Entity<SlideCanvas>, p: Point<Pixels>, cx: &TestAppContext) -> (f64, f64) {
    let slide = cx.read(|cx| canvas.read(cx).slide_bounds()).expect("the slide is drawn");
    let unit = f32::from(slide.size.width) / 1920.;
    (f64::from(f32::from(p.x - slide.origin.x) / unit - MAP_X), f64::from(f32::from(p.y - slide.origin.y) / unit - MAP_Y))
}

fn mouse(cx: &mut TestAppContext, window: AnyWindowHandle, event: impl gpui_kit::InputEvent) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.dispatch_event(event.to_platform_input(), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn shift(held: bool) -> Modifiers {
    Modifiers { shift: held, ..Modifiers::default() }
}

/// A drag in `window` from `from` by each of `steps` in turn, in window pixels, Shift held if
/// `shifted`.
fn drag_by(cx: &mut TestAppContext, window: AnyWindowHandle, from: Point<Pixels>, steps: &[(f32, f32)], shifted: bool) -> Point<Pixels> {
    let modifiers = shift(shifted);
    mouse(cx, window, MouseMoveEvent { position: from, pressed_button: None, modifiers });
    mouse(cx, window, MouseDownEvent { button: MouseButton::Left, position: from, modifiers, click_count: 1, first_mouse: false });
    let mut now = from;
    for &(dx, dy) in steps {
        now += point(px(dx), px(dy));
        mouse(cx, window, MouseMoveEvent { position: now, pressed_button: Some(MouseButton::Left), modifiers });
    }
    mouse(cx, window, MouseUpEvent { button: MouseButton::Left, position: now, modifiers, click_count: 1 });
    now
}

fn wheel(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>, lines: f32) {
    mouse(cx, window, ScrollEvent { position: at, delta: ScrollDelta::Lines(point(0., lines)), ..ScrollEvent::default() });
}

/// The world point, at zoom 0, the ground shows at `at` in the map's box seen from `view`.
fn ground_at(view: MapView, at: (f64, f64)) -> Option<(f64, f64)> {
    let ground = ground_view(view, ROOM, 1.0);
    ground_point(view, ROOM, &ground, MAP_W as u32, MAP_H as u32, (at.0 as f32, at.1 as f32))
}

/// A world point at zoom 0 as (longitude, latitude).
fn lon_lat(world: (f64, f64)) -> (f64, f64) {
    let place = slides_engine::from_world(world);
    (place.lon, place.lat)
}

/// A turn from `a` to `b`, the short way round.
fn turned(a: f64, b: f64) -> f64 {
    (b - a + 180.0).rem_euclid(360.0) - 180.0
}

// Drawn raised.

#[gpui_kit::test]
fn a_tilted_map_in_the_show_draws_its_block_raised(cx: &mut TestAppContext) {
    let Some(_alone) = alone("a_tilted_map_in_the_show_draws_its_block_raised") else { return };
    let put = model_view::models_put_on_card();
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\""));
    until_live(&show, &typing, cx);
    let canvas = show.canvas(cx);
    let raised = until_in(cx, &show.windows(), 30, |cx| frame(&canvas, cx).is_some_and(|frame| raised_enough(&frame)));
    let frame = frame(&canvas, cx).unwrap();
    assert!(raised, "only {} of {} rows above the block's flat place are its red", frame.red_rows(ABOVE_THE_BLOCK), frame.h);
    assert!(model_view::models_put_on_card() > put, "its scene was put on the card");
    // Nothing is clear: past what the scene covers is the map's ground colour.
    assert!(frame.bgra.chunks(4).all(|pixel| pixel[3] == 255), "no pixel of the frame is clear");
}

// Turning, tilting, panning and zooming.

#[gpui_kit::test]
fn dragging_a_tilted_map_turns_and_tilts_it_within_5_and_60(cx: &mut TestAppContext) {
    let Some(_alone) = alone("dragging_a_tilted_map_turns_and_tilts_it_within_5_and_60") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\""));
    until_live(&show, &typing, cx);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    let from = at(&canvas, (MAP_X + 700.0, MAP_Y + 400.0), cx);
    // Across, it turns 0.3 degrees a pixel as a model does, the view going round the other way
    // to its camera's; down, it looks from higher, as a model does, so it tilts less.
    drag_by(cx, show.audience, from, &[(50.0, 0.0), (50.0, 0.0), (0.0, 25.0), (0.0, 25.0)], false);
    let view = state(&show, &source, cx).view;
    assert!((turned(0.0, view.turn) - 30.0).abs() < 1e-4, "{view:?}");
    assert!((view.tilt - 30.0).abs() < 1e-4, "{view:?}");
    assert!((view.lat - TILTED.lat).abs() < 1e-12 && (view.lon - TILTED.lon).abs() < 1e-12 && view.zoom == TILTED.zoom, "a drag doesn't pan: {view:?}");
    assert_eq!(show.counter(cx), "1 / 2", "a drag is the map's");
    // Held within 5 and 60: a drag never flattens it, and never tips it past 60.
    drag_by(cx, show.audience, from, &[(0.0, -200.0), (0.0, -200.0)], false);
    assert_eq!(state(&show, &source, cx).view.tilt, 60.0);
    drag_by(cx, show.audience, from, &[(0.0, 300.0), (0.0, 300.0)], false);
    assert_eq!(state(&show, &source, cx).view.tilt, MAP_DRAG_LEAST_TILT);
    assert_eq!(MAP_DRAG_LEAST_TILT, 5.0);
    // Round past 180 and on, in drags that stay in the window.
    for _ in 0..6 {
        drag_by(cx, show.audience, from, &[(50.0, 0.0), (50.0, 0.0)], false);
    }
    let view = state(&show, &source, cx).view;
    assert!((-180.0..=180.0).contains(&view.turn) && (turned(0.0, view.turn) - (30.0 + 180.0 - 360.0)).abs() < 1e-3, "{view:?}");
    // The window draws it as it's left.
    let layer = map_layer(&typing, cx);
    let drawn = until_in(cx, &show.windows(), 30, |cx| look(&canvas, layer, cx).is_some_and(|look| look == view));
    assert!(drawn, "the last frame is of the view the drag left");
}

#[gpui_kit::test]
fn shift_dragging_pans_keeping_the_ground_under_the_pointer(cx: &mut TestAppContext) {
    let Some(_alone) = alone("shift_dragging_pans_keeping_the_ground_under_the_pointer") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\" turn=\"20\""));
    until_live(&show, &typing, cx);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    let from = at(&canvas, (MAP_X + 300.0, MAP_Y + 380.0), cx);
    let before = state(&show, &source, cx).view;
    let under = ground_at(before, box_of(&canvas, from, cx)).expect("ground under the pointer");
    let to = drag_by(cx, show.audience, from, &[(40.0, -10.0), (60.0, -30.0), (25.0, -20.0)], true);
    let after = state(&show, &source, cx).view;
    assert!((after.turn - before.turn).abs() < 1e-9 && (after.tilt - before.tilt).abs() < 1e-9 && after.zoom == before.zoom, "Shift-drag only pans: {after:?}");
    assert!((after.lon - before.lon).abs() > 1e-5, "it panned: {after:?}");
    let now_under = ground_at(after, box_of(&canvas, to, cx)).expect("ground under the pointer");
    let apart = (now_under.0 - under.0).hypot(now_under.1 - under.1);
    // A ten-thousandth of a slide unit at zoom 15.
    assert!(apart < 1e-4 / 15f64.exp2(), "the ground under the pointer stays under it: {under:?} and {now_under:?}");
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn shift_dragging_by_the_horizon_moves_the_map_at_most_one_ground_side(cx: &mut TestAppContext) {
    let Some(_alone) = alone("shift_dragging_by_the_horizon_moves_the_map_at_most_one_ground_side") else { return };
    // A tall, narrow box: at tilt 60 its frame reaches up past the horizon.
    let (x, y, w, h) = (900.0f32, 0.0f32, 120.0f32, 1080.0f32);
    let tag = format!("<Map src=\"assets/block.geojson\" center=\"59.93 10.74\" zoom=\"15\" fill=\"#d02020\" height=\"height\" tilt=\"60\" x=\"{x}\" y=\"{y}\" w=\"{w}\" h=\"{h}\" />");
    let (typing, show) = rehearse_block(cx, &format!("{tag}\n\n---\n\n# Two\n"));
    until_live(&show, &typing, cx);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    let before = state(&show, &source, cx).view;
    let room = (f64::from(w), f64::from(h));
    let ground = ground_view(before, room, 1.0);
    let side = ground.side / before.zoom.exp2();
    let middle = slides_engine::to_world(slides_engine::LonLat { lon: before.lon, lat: before.lat });
    let from_middle = |p: (f64, f64)| (p.0 - middle.0).hypot(p.1 - middle.1);
    // Down the box's middle, in quarters of a slide unit, the first place whose ground lies
    // three sides of the ground square away, out on the skirt, just below the horizon.
    let far = (4..4 * h as u32)
        .map(|quarters| quarters as f32 / 4.0)
        .find(|&down| ground_point(before, room, &ground, w as u32, h as u32, (w / 2.0, down)).is_some_and(|p| from_middle(p) > 3.0 * side))
        .expect("ground far past the square by the horizon");
    let from = at(&canvas, (x + w / 2.0, y + far + 0.25), cx);
    drag_by(cx, show.audience, from, &[(0.0, 10.0)], true);
    let after = state(&show, &source, cx).view;
    let moved = from_middle(slides_engine::to_world(slides_engine::LonLat { lon: after.lon, lat: after.lat }));
    assert!(moved <= side, "a drag by the horizon moved the map {} ground sides", moved / side);
    // The wheel there zooms about the middle, not about ground so far off.
    let before = state(&show, &source, cx).view;
    let middle = slides_engine::to_world(slides_engine::LonLat { lon: before.lon, lat: before.lat });
    wheel(cx, show.audience, from, 4.0);
    let after = state(&show, &source, cx).view;
    assert!((after.zoom - before.zoom - 1.0).abs() < 1e-9, "{after:?}");
    let moved = slides_engine::to_world(slides_engine::LonLat { lon: after.lon, lat: after.lat });
    let moved = (moved.0 - middle.0).hypot(moved.1 - middle.1);
    assert!(moved <= side, "the wheel by the horizon moved the map {} ground sides", moved / side);
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn the_wheel_zooms_about_the_ground_under_the_pointer(cx: &mut TestAppContext) {
    let Some(_alone) = alone("the_wheel_zooms_about_the_ground_under_the_pointer") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\" turn=\"-30\""));
    until_live(&show, &typing, cx);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    let pointer = at(&canvas, (MAP_X + 250.0, MAP_Y + 420.0), cx);
    let before = state(&show, &source, cx).view;
    let under = ground_at(before, box_of(&canvas, pointer, cx)).unwrap();
    wheel(cx, show.audience, pointer, 4.0);
    let after = state(&show, &source, cx).view;
    assert!((after.zoom - 16.0).abs() < 1e-9, "four lines are a zoom level: {after:?}");
    assert_eq!((after.turn, after.tilt), (before.turn, before.tilt));
    let now_under = ground_at(after, box_of(&canvas, pointer, cx)).unwrap();
    assert!((now_under.0 - under.0).hypot(now_under.1 - under.1) < 1e-4 / 16f64.exp2(), "{under:?} and {now_under:?}");
    // Held within 0 and 20.
    for _ in 0..3 {
        wheel(cx, show.audience, pointer, 40.0);
    }
    assert_eq!(state(&show, &source, cx).view.zoom, 20.0);
    assert_eq!(show.counter(cx), "1 / 2");
}

// Picking.

#[gpui_kit::test]
fn clicking_a_block_highlights_it_in_the_accent_and_opens_its_panel(cx: &mut TestAppContext) {
    let Some(_alone) = alone("clicking_a_block_highlights_it_in_the_accent_and_opens_its_panel") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\""));
    until_live(&show, &typing, cx);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    until_in(cx, &show.windows(), 30, |cx| frame(&canvas, cx).is_some_and(|frame| raised_enough(&frame)));
    // A pixel of its walls or top, above where it lies flat: the ground there is not the block.
    let shown = frame(&canvas, cx).unwrap();
    let x = shown.w / 2;
    let y = (shown.h / 20..(shown.h as f64 * ABOVE_THE_BLOCK) as usize).rev().find(|&y| reddish(shown.rgb(x, y)) && reddish(shown.rgb(x, y.saturating_sub(3)))).expect("the block stands above its place");
    let in_box = (x as f64 / shown.w as f64 * ROOM.0, y as f64 / shown.h as f64 * ROOM.1);
    let ground = ground_at(TILTED, in_box).map(lon_lat).unwrap();
    assert!(!(10.739..=10.741).contains(&ground.0) || !(59.9295..=59.9305).contains(&ground.1), "the ground behind the pixel isn't the block's place: {ground:?}");
    show.click_slide(cx, MAP_X + in_box.0 as f32, MAP_Y + in_box.1 as f32);
    let clicked = state(&show, &source, cx);
    assert_eq!(clicked.highlight, vec![(0, 0)]);
    let (feature, _) = clicked.panel.expect("its panel is open");
    assert_eq!(feature, (0, 0));
    assert_eq!(show.counter(cx), "1 / 2");
    // Drawn again in the accent, and its panel shown.
    let accent = Theme::default().accent;
    let accent = hue([accent.r, accent.g, accent.b]);
    let lit = until_in(cx, &show.windows(), 30, |cx| {
        let Some(frame) = frame(&canvas, cx) else { return false };
        let pixel = hue(frame.at_box(in_box));
        apart(pixel, accent) < apart(pixel, hue(RED)) && cx.read(|cx| canvas.read(cx).map_pictures()[0].1.is_some())
    });
    assert!(lit, "the block is lit in the accent, its panel shown: {:?}", frame(&canvas, cx).map(|frame| frame.at_box(in_box)));
}

#[gpui_kit::test]
fn a_scene_built_again_for_a_click_keeps_the_window_drawing_until_its_frame_comes(cx: &mut TestAppContext) {
    let Some(_alone) = alone("a_scene_built_again_for_a_click_keeps_the_window_drawing_until_its_frame_comes") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\""));
    let windows = show.windows();
    until_live(&show, &typing, cx);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    until_in(cx, &windows, 30, |cx| frame(&canvas, cx).is_some_and(|frame| raised_enough(&frame)));
    // The block's top, clicked while the scene lit in the accent is held back from being built.
    let shown = frame(&canvas, cx).unwrap();
    let x = shown.w / 2;
    let y = (shown.h / 20..(shown.h as f64 * ABOVE_THE_BLOCK) as usize).rev().find(|&y| reddish(shown.rgb(x, y)) && reddish(shown.rgb(x, y.saturating_sub(3)))).expect("the block stands above its place");
    let in_box = (x as f64 / shown.w as f64 * ROOM.0, y as f64 / shown.h as f64 * ROOM.1);
    map_view::hold_builds_for_tests(true);
    let asked = map_view::scenes_asked_for_tests().len();
    let put = model_view::models_put_on_card();
    show.click_slide(cx, MAP_X + in_box.0 as f32, MAP_Y + in_box.1 as f32);
    assert_eq!(state(&show, &source, cx).highlight, vec![(0, 0)]);
    // Each window's frame drawn meanwhile, from the scene unlit, and its panel, have come.
    let meanwhile = until_still_clock(cx, &windows, 30, |cx| {
        map_view::scenes_asked_for_tests().len() >= asked + windows.len()
            && !cx.read(|cx| canvas.read(cx).map_waiting_for_tests())
            && cx.read(|cx| canvas.read(cx).map_pictures()[0].1.is_some())
    });
    assert!(meanwhile, "the lit scene is asked for, and the frame meanwhile and the panel have come");
    // Built and put on the card, its frame is held back as a slow computer would draw it.
    map_view::hold_frames_for_tests(true);
    map_view::hold_builds_for_tests(false);
    let built = until_still_clock(cx, &windows, 30, |_| model_view::models_put_on_card() >= put + windows.len());
    assert!(built, "the lit scenes are put on the card");
    render(cx, windows[0]);
    let drawing = cx.read(|cx| canvas.read(cx).maps_want_frames());
    map_view::hold_frames_for_tests(false);
    assert!(drawing, "the window keeps drawing while the frame from the lit scene is on its way");
}

#[gpui_kit::test]
fn clicking_the_ground_finds_the_flat_feature_there(cx: &mut TestAppContext) {
    let Some(_alone) = alone("clicking_the_ground_finds_the_flat_feature_there") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\" turn=\"10\""));
    until_live(&show, &typing, cx);
    let source = map_source(&typing, cx);
    let view = state(&show, &source, cx).view;
    // A place in the box whose ground is well inside the green, and one whose ground is outside
    // the green and the block both.
    let inside = |(lon, lat): (f64, f64)| (GREEN.0 + 0.001..=GREEN.2 - 0.001).contains(&lon) && (GREEN.1 + 0.0003..=GREEN.3 - 0.0003).contains(&lat);
    let outside = |(lon, lat): (f64, f64)| !(10.735..=10.745).contains(&lon) || !(59.926..=59.931).contains(&lat);
    let places: Vec<(f64, f64)> = (1..24).flat_map(|i| (1..12).map(move |j| (f64::from(i) * 40.0, f64::from(j) * 45.0))).collect();
    let on_green = *places.iter().find(|&&at| ground_at(view, at).map(lon_lat).is_some_and(inside)).expect("the green is on screen");
    let on_nothing = *places.iter().find(|&&at| ground_at(view, at).map(lon_lat).is_some_and(outside)).expect("ground away from both");
    show.click_slide(cx, MAP_X + on_green.0 as f32, MAP_Y + on_green.1 as f32);
    let clicked = state(&show, &source, cx);
    assert_eq!(clicked.highlight, vec![(0, 1)], "the green, flat, is found where the ray meets the ground");
    assert_eq!(clicked.panel.map(|(feature, _)| feature), Some((0, 1)));
    // Ground with nothing on it closes the panel and clears the highlight.
    show.click_slide(cx, MAP_X + on_nothing.0 as f32, MAP_Y + on_nothing.1 as f32);
    let closed = state(&show, &source, cx);
    assert!(closed.panel.is_none() && closed.highlight.is_empty(), "{closed:?}");
    assert_eq!(show.counter(cx), "1 / 2");
}

// Flights.

#[gpui_kit::test]
fn a_flight_from_flat_to_tilted_turns_3d_as_it_leaves_0(cx: &mut TestAppContext) {
    let Some(_alone) = alone("a_flight_from_flat_to_tilted_turns_3d_as_it_leaves_0") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("views=\"59.93 10.74 15 0 45\""));
    until_live(&show, &typing, cx);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    let canvas = show.canvas(cx);
    // Flat, nothing is put on the card.
    let put = model_view::models_put_on_card();
    until_still_clock(cx, &show.windows(), 1, |_| false);
    assert_eq!(model_view::models_put_on_card(), put, "a flat map is drawn in 2D");
    show.press(cx, "right");
    let (from, to, _) = state(&show, &source, cx).flight.expect("it flies");
    assert_eq!((from.tilt, to.tilt), (0.0, 45.0));
    // A fifth of the way, its tilt has just left 0.
    cx.executor().advance_clock(Duration::from_millis(200));
    let turned_3d = until_still_clock(cx, &show.windows(), 30, |cx| model_view::models_put_on_card() > put && look(&canvas, layer, cx).is_some_and(|look| look.tilt > 0.0));
    assert!(turned_3d, "its scene is put on the card as it leaves tilt 0");
    let seen = look(&canvas, layer, cx).unwrap();
    assert!(seen.tilt > 0.0 && seen.tilt < 45.0, "on its way: {seen:?}");
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn a_flight_between_far_tilted_views_builds_the_destination_first_and_lands_on_it(cx: &mut TestAppContext) {
    let Some(_alone) = alone("a_flight_between_far_tilted_views_builds_the_destination_first_and_lands_on_it") else { return };
    // From the block, tilted 45, to a made-up place well east and north, a zoom out, turned and
    // tilted more: far past what the first ground does for.
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\" views=\"59.945 10.78 14 30 55\""));
    let windows = show.windows();
    until_live(&show, &typing, cx);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    let canvas = show.canvas(cx);
    until_in(cx, &windows, 30, |cx| frame(&canvas, cx).is_some_and(|frame| raised_enough(&frame)));
    let held = model_view::scenes_held();
    assert_eq!(held, 2, "one scene a window");
    let put = model_view::models_put_on_card();
    // Building is held back, and the test's clock held still at the flight's start.
    map_view::hold_builds_for_tests(true);
    let asked = map_view::scenes_asked_for_tests().len();
    show.press(cx, "right");
    let (from, to, _) = state(&show, &source, cx).flight.expect("it flies");
    assert_eq!((from.tilt, to.tilt), (45.0, 55.0));
    // At once, each window's runner asks for the destination's scene, before any other.
    let destination_asked = until_still_clock(cx, &windows, 30, |_| map_view::scenes_asked_for_tests()[asked..].iter().filter(|view| **view == to).count() >= 2);
    let since: Vec<MapView> = map_view::scenes_asked_for_tests()[asked..].to_vec();
    assert!(destination_asked, "the destination's scene is asked for as the flight starts: {since:?}");
    assert!(since.iter().all(|view| *view == to), "nothing is built before the destination: {since:?}");
    // Let go, it's built and put on the card before the map lands: the clock hasn't moved.
    map_view::hold_builds_for_tests(false);
    let built = until_still_clock(cx, &windows, 30, |_| model_view::models_put_on_card() >= put + 2);
    assert!(built, "each window's destination scene is put on the card while it flies");
    assert!(state(&show, &source, cx).flight.is_some());
    let asked_in_flight = map_view::scenes_asked_for_tests().len();
    // It lands, drawn from the destination's scene: nothing more is built, and the first
    // scene is let go of.
    cx.executor().advance_clock(MAP_FLIGHT_PAST);
    let landed = until_still_clock(cx, &windows, 30, |cx| look(&canvas, layer, cx) == Some(to) && !cx.read(|cx| canvas.read(cx).map_waiting_for_tests()));
    assert!(landed, "drawn at the destination: {:?}", look(&canvas, layer, cx));
    let settled = until_still_clock(cx, &windows, 30, |_| model_view::scenes_held() == held);
    assert!(settled, "one scene a window once landed: {}", model_view::scenes_held());
    assert_eq!(map_view::scenes_asked_for_tests().len(), asked_in_flight, "no scene is built once it has landed: {:?}", &map_view::scenes_asked_for_tests()[asked_in_flight..]);
    assert_eq!(model_view::models_put_on_card(), put + 2);
    assert_eq!(show.counter(cx), "1 / 2");
}

/// A little past a flight's end.
const MAP_FLIGHT_PAST: Duration = Duration::from_millis(1100);

// Building the ground again.

#[gpui_kit::test]
fn panning_far_builds_the_ground_again_off_the_window_thread_and_holds_one_scene(cx: &mut TestAppContext) {
    let Some(_alone) = alone("panning_far_builds_the_ground_again_off_the_window_thread_and_holds_one_scene") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\""));
    let windows = show.windows();
    until_live(&show, &typing, cx);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    let canvas = show.canvas(cx);
    until_in(cx, &windows, 30, |cx| frame(&canvas, cx).is_some_and(|frame| raised_enough(&frame)));
    // One scene for each window that draws it: the audience's and the presenter's.
    let held = model_view::scenes_held();
    assert_eq!(held, 2, "one scene a window");
    let put = model_view::models_put_on_card();
    // Building is held back: the windows go on drawing from the scene they have.
    map_view::hold_builds_for_tests(true);
    let frames = map_view::frames_drawn();
    let from = at(&canvas, (MAP_X + 800.0, MAP_Y + 300.0), cx);
    drag_by(cx, show.audience, from, &[(-150.0, 0.0), (-150.0, 0.0), (-150.0, 0.0), (-150.0, 0.0)], true);
    let panned = state(&show, &source, cx).view;
    let quarter = 3.0 * ROOM.0 / 4.0 / TILTED.zoom.exp2();
    let (a, b) = (slides_engine::to_world(slides_engine::LonLat { lon: TILTED.lon, lat: TILTED.lat }), slides_engine::to_world(slides_engine::LonLat { lon: panned.lon, lat: panned.lat }));
    assert!((a.0 - b.0).hypot(a.1 - b.1) > quarter, "panned more than a quarter of the ground: {panned:?}");
    let drawn = until_still_clock(cx, &windows, 30, |cx| map_view::frames_drawn() > frames && look(&canvas, layer, cx) == Some(panned) && !cx.read(|cx| canvas.read(cx).map_waiting_for_tests()));
    assert!(drawn, "frames come from the old scene while the new is built");
    assert_eq!(model_view::models_put_on_card(), put, "nothing new is on the card yet");
    assert_eq!(model_view::scenes_held(), held);
    // Let go, the new ground is built and put on the card, and the old let go of.
    map_view::hold_builds_for_tests(false);
    let built = until_still_clock(cx, &windows, 30, |_| model_view::models_put_on_card() >= put + 2);
    assert!(built, "each window's ground is built again");
    let settled = until_still_clock(cx, &windows, 30, |_| model_view::scenes_held() == held);
    assert!(settled, "one scene a window still: {}", model_view::scenes_held());
    // And it's drawn: the block, west of the middle now, still stands.
    assert!(until_in(cx, &windows, 30, |cx| frame(&canvas, cx).is_some()));
}

// Tiles.

/// What the tiles test has of its own: a scratch folder for the app's data and cache, and the
/// source's server, which has no tiles and counts what it's asked.
struct Around {
    scratch: tempfile::TempDir,
    server: server::Server,
}

impl Around {
    fn hits(&self) -> usize {
        self.server.hits.load(Ordering::SeqCst)
    }

    /// Every tile the server was asked for.
    fn tiles_asked(&self) -> Vec<TileId> {
        let tile_of = |path: &str| {
            let rest = path.strip_prefix("/planet/v1/")?.strip_suffix(".pbf")?;
            let mut parts = rest.split('/').map(|part| part.parse::<u32>().ok());
            let (z, x, y) = (parts.next()??, parts.next()??, parts.next()??);
            Some(TileId { z: z as u8, x, y })
        };
        self.server.heads.lock().unwrap().iter().filter_map(|head| head.first().and_then(|line| line.split(' ').nth(1)).and_then(tile_of)).collect()
    }

    fn permissions(&self) -> std::path::PathBuf {
        self.scratch.path().join("data/stagepack-studio/map-permissions.json")
    }
}

fn around() -> Around {
    let scratch = tempfile::tempdir().unwrap();
    // SAFETY: the tests here take their turn on `ONE_AT_A_TIME`.
    unsafe {
        std::env::set_var("XDG_DATA_HOME", scratch.path().join("data"));
        std::env::set_var("XDG_CACHE_HOME", scratch.path().join("cache"));
    }
    let base: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
    let server = server::Server::start({
        let base = base.clone();
        move |path| {
            if path == "/planet" {
                let template = format!("{}/planet/v1/{{z}}/{{x}}/{{y}}.pbf", base.get().unwrap());
                return server::ok(serde_json::to_vec(&serde_json::json!({ "tilejson": "3.0.0", "tiles": [template], "minzoom": 0, "maxzoom": 14 })).unwrap());
            }
            server::Reply::Fixed(404, Vec::new(), b"not here".to_vec())
        }
    });
    base.set(server.base.clone()).unwrap();
    set_tile_source_for_test(&server.url("/planet"));
    use_tiles_for_test(Arc::new(DiskCache::in_folder(scratch.path().join("cache/stagepack-studio/map-tiles"), 64 << 20)));
    Around { scratch, server }
}

/// The talk `source`, in a folder said yes to if `allowed`, opened in a window that keeps its yes
/// in the test's data folder.
fn open_online(cx: &mut TestAppContext, around: &Around, source: &str, allowed: bool) -> Typing {
    let folder = block_folder(source);
    if allowed {
        TilePermissions::load(around.permissions()).allow(folder.path()).unwrap();
    }
    let typing = open_folder(cx, folder, None);
    let permissions = TilePermissions::load(around.permissions());
    typing.view.update(cx, |view, cx| view.set_tile_permissions_for_test(permissions, cx));
    typing
}

/// The stretch of the world, at zoom 0, as (west, north, east, south), that the tile `id` covers.
fn tile_world(id: TileId) -> (f64, f64, f64, f64) {
    let side = 512.0 / f64::from(1u32 << id.z);
    (f64::from(id.x) * side, f64::from(id.y) * side, f64::from(id.x + 1) * side, f64::from(id.y + 1) * side)
}

fn overlaps(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

#[gpui_kit::test]
fn the_ground_asks_for_tiles_only_with_the_yes(cx: &mut TestAppContext) {
    let Some(_alone) = alone("the_ground_asks_for_tiles_only_with_the_yes") else { return };
    let around = around();
    let source = block_talk("basemap=\"light\" online=\"true\" tilt=\"45\"");
    // A stranger's talk: shown in 3D, nothing is asked.
    let typing = open_online(cx, &around, &source, false);
    let show = rehearse(&typing, cx);
    until_live(&show, &typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    let end = Instant::now() + Duration::from_millis(1500);
    until_in(cx, &windows, 30, |_| Instant::now() > end);
    wait_tiles_idle_for_test();
    assert_eq!(around.hits(), 0, "nothing is asked without the yes");
    drop(show);

    // Said yes to: the tiles asked for are the ground square's, wider than the box.
    let typing = open_online(cx, &around, &source, true);
    let show = rehearse(&typing, cx);
    until_live(&show, &typing, cx);
    let windows = [typing.handle, show.audience, show.presenter];
    assert!(until_in(cx, &windows, 30, |_| !around.tiles_asked().is_empty()), "tiles are asked for with the yes");
    let end = Instant::now() + Duration::from_millis(800);
    until_in(cx, &windows, 30, |_| Instant::now() > end);
    wait_tiles_idle_for_test();
    let middle = slides_engine::to_world(slides_engine::LonLat { lon: TILTED.lon, lat: TILTED.lat });
    let k = TILTED.zoom.exp2();
    let half = slides_engine::MAP_GROUND_SPAN * ROOM.0 / 2.0 / k;
    let square = (middle.0 - half, middle.1 - half, middle.0 + half, middle.1 + half);
    let (bw, bh) = (ROOM.0 / 2.0 / k, ROOM.1 / 2.0 / k);
    let flat_box = (middle.0 - bw, middle.1 - bh, middle.0 + bw, middle.1 + bh);
    let asked = around.tiles_asked();
    for id in &asked {
        assert!(overlaps(tile_world(*id), square), "{id:?} is outside the ground square");
    }
    assert!(asked.iter().any(|id| id.z >= 12 && !overlaps(tile_world(*id), flat_box)), "the ground's tiles reach past the box: {asked:?}");
}

// No 3D.

#[gpui_kit::test]
fn with_no_adapter_the_map_is_flat_and_the_editor_says_so(cx: &mut TestAppContext) {
    let _alone = alone_with_no_adapter();
    let typing = open_folder(cx, block_folder(&block_talk("tilt=\"45\"")), None);
    let document = typing.document(cx);
    show::until_in(cx, &[typing.handle], 60, |cx| document.read_with(cx, |document, _| !document.stills_coming()));
    typing.settle(cx);
    // Selected, the editor bar says it's drawn flat.
    let map = thing(&typing, cx, "<Map");
    let corner = typing.at(cx, map.rect.x + map.rect.w / 5., map.rect.y + map.rect.h / 5.);
    typing.click(cx, corner);
    let said = format!("Map selected. {MAP_DRAWN_FLAT}");
    assert!(show::until_in(cx, &[typing.handle], 30, |cx| typing.status(cx).as_deref() == Some(said.as_str())), "{:?}", typing.status(cx));
    assert_eq!(MAP_DRAWN_FLAT, "This computer can't draw 3D maps, so this map is drawn flat.");
    // A flat map says nothing of it.
    let flat = open_folder(cx, block_folder(&block_talk("")), None);
    let map = thing(&flat, cx, "<Map");
    let corner = flat.at(cx, map.rect.x + map.rect.w / 5., map.rect.y + map.rect.h / 5.);
    flat.click(cx, corner);
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(300) {
        flat.settle(cx);
        assert_eq!(flat.status(cx).as_deref(), Some("Map selected"));
    }
    drop(flat);
    // The show draws it flat, saying nothing, and turns it as a tilted map all the same.
    let show = rehearse(&typing, cx);
    until_live(&show, &typing, cx);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    let shown = frame(&canvas, cx).unwrap();
    assert_eq!(shown.red_rows(ABOVE_THE_BLOCK), 0, "drawn flat: nothing stands above the block's place");
    // Its stills tried the drawer, and were drawn flat; the live map puts nothing on a card.
    assert_eq!(model_view::scenes_held(), 0, "no scene is held");
    let put = model_view::models_put_on_card();
    let from = at(&canvas, (MAP_X + 700.0, MAP_Y + 400.0), cx);
    drag_by(cx, show.audience, from, &[(50.0, 0.0), (50.0, 0.0)], false);
    assert!((turned(0.0, state(&show, &source, cx).view.turn) - 30.0).abs() < 1e-4);
    let layer = map_layer(&typing, cx);
    let view = state(&show, &source, cx).view;
    assert!(until_in(cx, &show.windows(), 30, |cx| look(&canvas, layer, cx) == Some(view) && !cx.read(|cx| canvas.read(cx).map_waiting_for_tests())), "drawn flat as it turns, never stalling");
    assert_eq!(model_view::models_put_on_card(), put, "nothing was put on a card as it turned");
    assert_eq!(model_view::scenes_held(), 0);
}

#[gpui_kit::test]
fn a_device_lost_mid_show_draws_flat_and_never_stalls(cx: &mut TestAppContext) {
    let Some(_alone) = alone("a_device_lost_mid_show_draws_flat_and_never_stalls") else { return };
    let (typing, show) = rehearse_block(cx, &block_talk("tilt=\"45\""));
    let windows = show.windows();
    until_live(&show, &typing, cx);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    let canvas = show.canvas(cx);
    assert!(until_in(cx, &windows, 30, |cx| frame(&canvas, cx).is_some_and(|frame| raised_enough(&frame))), "drawn in 3D first");
    // The card is lost, and no device can be made again.
    let drawer = model_view::drawer().expect("the app's drawer");
    drawer.fail_making(u32::MAX);
    drawer.lose_device();
    let from = at(&canvas, (MAP_X + 700.0, MAP_Y + 400.0), cx);
    for _ in 0..3 {
        drag_by(cx, show.audience, from, &[(20.0, 0.0), (20.0, 0.0)], false);
        let view = state(&show, &source, cx).view;
        let drawn = until_still_clock(cx, &windows, 30, |cx| look(&canvas, layer, cx) == Some(view) && !cx.read(|cx| canvas.read(cx).map_waiting_for_tests()));
        assert!(drawn, "a frame comes for each drag: it never stalls");
    }
    // Drawn flat now, its scenes let go of.
    let flat = until_in(cx, &windows, 30, |cx| model_view::scenes_held() == 0 && frame(&canvas, cx).is_some_and(|frame| frame.red_rows(ABOVE_THE_BLOCK) == 0));
    assert!(flat, "drawn flat once the card is lost: {} scenes held", model_view::scenes_held());
    assert_eq!(show.counter(cx), "1 / 2", "the show says nothing and goes on");
}

// The editor.

#[gpui_kit::test]
fn set_view_writes_turn_and_tilt(cx: &mut TestAppContext) {
    let (_alone, _) = alone_drawing();
    let typing = open_folder(cx, block_folder(&block_talk("tilt=\"30\"")), None);
    let document = typing.document(cx);
    show::until_in(cx, &[typing.handle], 60, |cx| document.read_with(cx, |document, _| !document.stills_coming()));
    let map = thing(&typing, cx, "<Map");
    let corner = typing.at(cx, map.rect.x + map.rect.w / 5., map.rect.y + map.rect.h / 5.);
    typing.click(cx, corner);
    click_on(&typing, cx, MAP_MOVE_ID);
    let canvas = cx.read(|cx| typing.view.read(cx).slide_canvas().clone());
    let layer = typing.document(cx).update(cx, |document, _| document.maps_here())[0].layer;
    assert!(show::until_in(cx, &[typing.handle], 60, |cx| look(&canvas, layer, cx).is_some()), "drawn live");
    // A drag turns and tilts it: 100 pixels across, 20 down.
    let from = middle(&typing, cx, &map) + point(px(-60.), px(60.));
    drag_by(cx, typing.handle, from, &[(50.0, 10.0), (50.0, 10.0)], false);
    let wanted = |cx: &TestAppContext| look(&canvas, layer, cx).is_some_and(|look| (turned(0.0, look.turn) - 30.0).abs() < 1e-4 && (look.tilt - 24.0).abs() < 1e-4);
    assert!(show::until_in(cx, &[typing.handle], 30, |cx| wanted(cx)), "{:?}", look(&canvas, layer, cx));
    click_on(&typing, cx, MAP_SET_VIEW_ID);
    let tag = the_tag(&typing, cx);
    assert_eq!(attr(&tag, "turn").as_deref(), Some("30"), "{tag}");
    assert_eq!(attr(&tag, "tilt").as_deref(), Some("24"), "{tag}");
    click_on(&typing, cx, MAP_ADD_VIEW_ID);
    let views = attr(&the_tag(&typing, cx), "views").expect("a view added");
    assert!(views.ends_with(" 30 24"), "{views}");

    // A flat map turned writes its tilt of 0 with its turn.
    let typing = open_folder(cx, block_folder(&block_talk("turn=\"30\"")), None);
    let document = typing.document(cx);
    show::until_in(cx, &[typing.handle], 60, |cx| document.read_with(cx, |document, _| !document.stills_coming()));
    let map = thing(&typing, cx, "<Map");
    let corner = typing.at(cx, map.rect.x + map.rect.w / 5., map.rect.y + map.rect.h / 5.);
    typing.click(cx, corner);
    click_on(&typing, cx, MAP_MOVE_ID);
    let canvas = cx.read(|cx| typing.view.read(cx).slide_canvas().clone());
    assert!(show::until_in(cx, &[typing.handle], 60, |cx| look(&canvas, layer, cx).is_some()), "drawn live");
    click_on(&typing, cx, MAP_SET_VIEW_ID);
    let tag = the_tag(&typing, cx);
    assert_eq!((attr(&tag, "turn").as_deref(), attr(&tag, "tilt").as_deref()), (Some("30"), Some("0")), "{tag}");
    click_on(&typing, cx, MAP_ADD_VIEW_ID);
    let views = attr(&the_tag(&typing, cx), "views").expect("a view added");
    assert!(views.ends_with(" 30 0"), "{views}");
}

/// The map's tag, as the talk has it now.
fn the_tag(typing: &Typing, cx: &mut TestAppContext) -> String {
    let source = typing.source(cx);
    let at = source.find("<Map").expect("a map");
    let end = at + source[at..].find("/>").unwrap() + 2;
    source[at..end].to_string()
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(tag[at..at + tag[at..].find('"')?].to_string())
}
