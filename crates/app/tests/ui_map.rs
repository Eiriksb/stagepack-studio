//! A map in the show: a press on it is its own and never the show's, a drag pans it, the wheel
//! zooms it about the pointer, a click on a feature highlights it and opens its panel, click steps
//! fly it through its views, both windows show one state, and leaving its slide forgets it. Its
//! frames are drawn off the window's thread, the images the window holds stay flat, and nothing
//! goes online.

#[path = "support/typing.rs"]
mod typing;
#[path = "support/show.rs"]
mod show;

use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, TestAppContext, point, px,
};
use gpui_kit::test::TestWindowExt as _;
use slides_engine::{FolderFiles, MapView, Moment, Rect};
use stagepack_studio::addons::fetch::requests_for_test;
use stagepack_studio::export::{ExportInput, ExportKind, run_export};
use stagepack_studio::map_view::{self, MapShowState};
use stagepack_studio::slide_canvas::SlideCanvas;

use show::{Rehearsal, rehearse, render, until_in};
use typing::{Typing, open_folder};

/// Where the map sits on its slide, in slide units.
const MAP_X: f32 = 480.0;
const MAP_Y: f32 = 270.0;
const MAP_W: f32 = 960.0;
const MAP_H: f32 = 540.0;

/// The middle of the map, on the slide: on the square at 0, 0.
const ON_THE_SQUARE: (f32, f32) = (960.0, 540.0);

/// On the map, on nothing: 30 degrees east of its middle at zoom 3.
const ON_NOTHING: (f32, f32) = (1300.0, 540.0);

/// Just right of the map, on the slide.
const BESIDE_THE_MAP: (f32, f32) = (1470.0, 540.0);

/// Where the map starts.
const START: MapView = MapView { lat: 0.0, lon: 0.0, zoom: 3.0, turn: 0.0, tilt: 0.0 };

/// A FeatureCollection of squares, each named, at `(lon, lat)` with half a side of `half` degrees.
fn squares(places: &[(&str, f64, f64, f64)]) -> String {
    let features: Vec<String> = places
        .iter()
        .map(|(name, lon, lat, half)| {
            let ring = [(lon - half, lat - half), (lon + half, lat - half), (lon + half, lat + half), (lon - half, lat + half), (lon - half, lat - half)];
            let ring: Vec<String> = ring.iter().map(|(x, y)| format!("[{x},{y}]")).collect();
            format!(r#"{{"type":"Feature","properties":{{"name":"{name}","kind":"square"}},"geometry":{{"type":"Polygon","coordinates":[[{}]]}}}}"#, ring.join(","))
        })
        .collect();
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(","))
}

/// The map's data: a square at 0, 0 and another west of it, both made up.
fn places() -> String {
    squares(&[("Lantern Square", 0.0, 0.0, 5.0), ("Mill Pond", -25.0, 10.0, 3.0)])
}

/// A talk whose first slide is the map, with `attrs` as well, and whose second is plain.
fn map_talk(attrs: &str) -> String {
    format!(
        "<Map src=\"assets/places.geojson\" center=\"0 0\" zoom=\"3\" {attrs} x=\"{MAP_X}\" y=\"{MAP_Y}\" w=\"{MAP_W}\" h=\"{MAP_H}\" />\n\n---\n\n# Two\n"
    )
}

/// Taken by each test, one at a time: some hold back or fail every runner's frames.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The talk `source`, with `data` as `assets/places.geojson`, opened in a window and rehearsed,
/// this test alone among this file's while it's held.
fn rehearse_map(cx: &mut TestAppContext, source: &str, data: &[u8]) -> (Typing, Rehearsal, MutexGuard<'static, ()>) {
    let alone = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    map_view::hold_frames_for_tests(false);
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), source).unwrap();
    std::fs::create_dir_all(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/places.geojson"), data).unwrap();
    let typing = open_folder(cx, folder, None);
    let show = rehearse(&typing, cx);
    (typing, show, alone)
}

/// Where the map's tag is written in the talk.
fn map_source(typing: &Typing, cx: &TestAppContext) -> Range<usize> {
    let text = typing.source(cx);
    let at = text.find("<Map").unwrap();
    at..at + text[at..].find("/>").unwrap() + 2
}

/// The place of the map's layer among its slide's.
fn map_layer(typing: &Typing, cx: &mut TestAppContext) -> usize {
    let document = typing.document(cx);
    document.update(cx, |document, _| document.maps_at(0, Moment::START))[0].layer
}

fn presenter_canvas(show: &Rehearsal, cx: &TestAppContext) -> Entity<SlideCanvas> {
    let view = cx.read(|cx| show.show.read(cx).presenter()).expect("the presenter's window").1;
    cx.read(|cx| view.read(cx).current().clone())
}

fn state(show: &Rehearsal, source: &Range<usize>, cx: &TestAppContext) -> Option<MapShowState> {
    cx.read(|cx| show.show.read(cx).map_state(source).cloned())
}

fn look(canvas: &Entity<SlideCanvas>, layer: usize, cx: &TestAppContext) -> Option<MapView> {
    cx.read(|cx| canvas.read(cx).map_look(layer))
}

/// Waits until both windows draw the map live, its first frames come.
fn until_live(show: &Rehearsal, typing: &Typing, cx: &mut TestAppContext, seconds: u64) {
    let source = map_source(typing, cx);
    let layer = map_layer(typing, cx);
    let (audience, presenter) = (show.canvas(cx), presenter_canvas(show, cx));
    let live = until_in(cx, &show.windows(), seconds, |cx| {
        state(show, &source, cx).is_some()
            && cx.read(|cx| audience.read(cx).map_pictures().first().is_some_and(|(map, _)| map.is_some()))
            && cx.read(|cx| presenter.read(cx).map_pictures().first().is_some_and(|(map, _)| map.is_some()))
            && look(&audience, layer, cx).is_some()
    });
    assert!(live, "the map is drawn live in both windows");
}

/// Where the slide's point `(x, y)` is in the window `canvas` is drawn in.
fn at(canvas: &Entity<SlideCanvas>, (x, y): (f32, f32), cx: &TestAppContext) -> Point<Pixels> {
    let slide = cx.read(|cx| canvas.read(cx).slide_bounds()).expect("the slide is drawn");
    let unit = f32::from(slide.size.width) / 1920.;
    slide.origin + point(px(x * unit), px(y * unit))
}

/// How many window pixels a slide unit is in the window `canvas` is drawn in.
fn unit(canvas: &Entity<SlideCanvas>, cx: &TestAppContext) -> f32 {
    let slide = cx.read(|cx| canvas.read(cx).slide_bounds()).expect("the slide is drawn");
    f32::from(slide.size.width) / 1920.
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

fn down(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    mouse(cx, window, MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() });
    mouse(cx, window, MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
}

fn held_to(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    mouse(cx, window, MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() });
}

fn up(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    mouse(cx, window, MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 });
}

/// A click at the slide's point `slide_at` in the audience's window.
fn click(show: &Rehearsal, cx: &mut TestAppContext, slide_at: (f32, f32)) {
    show.click_slide(cx, slide_at.0, slide_at.1);
    for window in show.windows() {
        render(cx, window);
    }
}

/// A drag from the slide's point `from` to `to` in `window`, whose canvas is `canvas`, in `steps`.
fn drag(cx: &mut TestAppContext, window: AnyWindowHandle, canvas: &Entity<SlideCanvas>, from: (f32, f32), to: (f32, f32), steps: usize) {
    let start = at(canvas, from, cx);
    down(cx, window, start);
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        held_to(cx, window, at(canvas, (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t), cx));
    }
    let end = at(canvas, to, cx);
    up(cx, window, end);
}

fn wheel(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>, lines: f32) {
    let event = ScrollEvent { position: at, delta: ScrollDelta::Lines(point(0., lines)), ..ScrollEvent::default() };
    mouse(cx, window, event);
}

/// The place in the map's box, in slide units from its corner, of the slide's point `at`.
fn in_box((x, y): (f32, f32)) -> (f64, f64) {
    (f64::from(x - MAP_X), f64::from(y - MAP_Y))
}

fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by
}

fn same_view(a: MapView, b: MapView) -> bool {
    near(a.lat, b.lat, 1e-6) && near(a.lon, b.lon, 1e-6) && near(a.zoom, b.zoom, 1e-6) && near(a.turn, b.turn, 1e-6)
}

#[gpui_kit::test]
fn a_click_on_the_map_does_not_advance_and_just_outside_does(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    click(&show, cx, ON_NOTHING);
    assert_eq!(show.counter(cx), "1 / 2", "a click on the map is the map's");
    click(&show, cx, BESIDE_THE_MAP);
    assert_eq!(show.counter(cx), "2 / 2", "a click beside it is the show's");
}

#[gpui_kit::test]
fn a_drag_pans_and_its_release_neither_advances_nor_opens_the_panel(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    // Begun on the square, which a click would open.
    let (from, to) = (ON_THE_SQUARE, (ON_THE_SQUARE.0 + 200.0, ON_THE_SQUARE.1 + 50.0));
    drag(cx, show.audience, &canvas, from, to, 10);
    let panned = state(&show, &source, cx).unwrap();
    assert_eq!(show.counter(cx), "1 / 2");
    assert!(panned.panel.is_none() && panned.highlight.is_empty(), "{panned:?}");
    // The place under the pointer as the drag began is under it as it ends, within a window pixel.
    let slack = 1.5 / f64::from(unit(&canvas, cx)) / START.zoom.exp2();
    let (was, is) = (START.from_box(in_box(from), f64::from(MAP_W), f64::from(MAP_H)), panned.view.from_box(in_box(to), f64::from(MAP_W), f64::from(MAP_H)));
    assert!(near(was.0, is.0, slack) && near(was.1, is.1, slack), "{was:?} and {is:?}");
    assert!(panned.view.lon < -5.0, "dragged east, the map shows what's west: {:?}", panned.view);
}

#[gpui_kit::test]
fn a_small_move_is_no_drag_and_the_release_opens_the_panel(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    let start = at(&canvas, ON_THE_SQUARE, cx);
    down(cx, show.audience, start);
    held_to(cx, show.audience, start + point(px(2.0), px(2.0)));
    up(cx, show.audience, start + point(px(2.0), px(2.0)));
    let clicked = state(&show, &source, cx).unwrap();
    assert!(same_view(clicked.view, START), "{:?}", clicked.view);
    assert_eq!(clicked.highlight, vec![(0, 0)]);
}

#[gpui_kit::test]
fn a_drag_that_ends_outside_the_map_does_not_advance(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    drag(cx, show.audience, &canvas, ON_NOTHING, (1700.0, 900.0), 8);
    assert_eq!(show.counter(cx), "1 / 2");
    assert!(!same_view(state(&show, &source, cx).unwrap().view, START), "it panned");
}

#[gpui_kit::test]
fn the_wheel_zooms_about_the_pointer_within_0_and_20(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    let pointer = (1200.0, 400.0);
    let (w, h) = (f64::from(MAP_W), f64::from(MAP_H));
    let under = START.from_box(in_box(pointer), w, h);
    // Four lines are a zoom level.
    wheel(cx, show.audience, at(&canvas, pointer, cx), 4.0);
    let zoomed = state(&show, &source, cx).unwrap().view;
    assert!(near(zoomed.zoom, 4.0, 1e-9), "{zoomed:?}");
    let (x, y) = zoomed.to_box(under, w, h);
    let (px_, py) = in_box(pointer);
    assert!(near(x, px_, 0.01) && near(y, py, 0.01), "the place under the pointer stays: ({x}, {y})");
    assert_eq!(show.counter(cx), "1 / 2");
    // Held within 0 and 20.
    wheel(cx, show.audience, at(&canvas, pointer, cx), -400.0);
    assert_eq!(state(&show, &source, cx).unwrap().view.zoom, 0.0);
    for _ in 0..3 {
        wheel(cx, show.audience, at(&canvas, pointer, cx), 40.0);
    }
    assert_eq!(state(&show, &source, cx).unwrap().view.zoom, 20.0);
}

#[gpui_kit::test]
fn a_click_on_a_feature_highlights_it_and_opens_its_panel(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    click(&show, cx, ON_THE_SQUARE);
    let clicked = state(&show, &source, cx).unwrap();
    assert_eq!(clicked.highlight, vec![(0, 0)]);
    let ((layer, feature), at) = clicked.panel.expect("its panel is open");
    assert_eq!((layer, feature), (0, 0));
    assert!(near(f64::from(at.0), 480.0, 0.5) && near(f64::from(at.1), 270.0, 0.5), "by the click, in the box: {at:?}");
    assert_eq!(show.counter(cx), "1 / 2");
    // Both windows show its panel, over the map and apart from it.
    let (audience, presenter) = (show.canvas(cx), presenter_canvas(&show, cx));
    let panels = until_in(cx, &show.windows(), 30, |cx| {
        [&audience, &presenter].iter().all(|canvas| cx.read(|cx| canvas.read(cx).map_pictures()[0].1.is_some()))
    });
    assert!(panels, "the panel shows in both windows");
}

#[gpui_kit::test]
fn a_click_on_empty_map_closes_the_panel(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    click(&show, cx, ON_THE_SQUARE);
    assert!(state(&show, &source, cx).unwrap().panel.is_some());
    click(&show, cx, ON_NOTHING);
    let closed = state(&show, &source, cx).unwrap();
    assert!(closed.panel.is_none() && closed.highlight.is_empty(), "{closed:?}");
    let canvas = show.canvas(cx);
    let gone = until_in(cx, &show.windows(), 10, |cx| cx.read(|cx| canvas.read(cx).map_pictures()[0].1.is_none()));
    assert!(gone, "its panel is gone from the window");
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn a_pan_closes_the_panel_but_keeps_the_highlight(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    click(&show, cx, ON_THE_SQUARE);
    let canvas = show.canvas(cx);
    drag(cx, show.audience, &canvas, ON_NOTHING, (ON_NOTHING.0 - 100.0, ON_NOTHING.1), 5);
    let panned = state(&show, &source, cx).unwrap();
    assert!(panned.panel.is_none());
    assert_eq!(panned.highlight, vec![(0, 0)]);
}

/// A talk of the map with two views, each a click.
const VIEWS: &str = "views=\"10 20 4; -10 -20 5 30\"";

#[gpui_kit::test]
fn a_click_step_flies_to_the_next_view_in_one_second(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(VIEWS), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    let canvas = show.canvas(cx);
    let first = MapView { lat: 10.0, lon: 20.0, zoom: 4.0, turn: 0.0, tilt: 0.0 };
    show.press(cx, "right");
    let flying = state(&show, &source, cx).unwrap();
    let (from, to, _) = flying.flight.expect("it flies");
    assert!(same_view(from, START) && same_view(to, first), "{from:?} to {to:?}");
    cx.executor().advance_clock(Duration::from_millis(500));
    render(cx, show.audience);
    let halfway = look(&canvas, layer, cx).unwrap();
    assert!(same_view(halfway, MapView::between(START, first, 0.5)), "{halfway:?}");
    cx.executor().advance_clock(Duration::from_millis(500));
    render(cx, show.audience);
    assert!(same_view(look(&canvas, layer, cx).unwrap(), first), "there in a second");
    assert_eq!(show.counter(cx), "1 / 2", "the step was the slide's");
}

#[gpui_kit::test]
fn going_back_before_the_first_view_flies_to_the_start(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(VIEWS), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    let canvas = show.canvas(cx);
    show.press(cx, "right");
    cx.executor().advance_clock(Duration::from_millis(1100));
    render(cx, show.audience);
    show.press(cx, "left");
    let (_, to, _) = state(&show, &source, cx).unwrap().flight.expect("it flies back");
    assert!(same_view(to, START), "{to:?}");
    cx.executor().advance_clock(Duration::from_millis(1100));
    render(cx, show.audience);
    assert!(same_view(look(&canvas, layer, cx).unwrap(), START));
}

#[gpui_kit::test]
fn a_pan_in_the_presenter_window_shows_in_the_audience_window(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    let presenter = presenter_canvas(&show, cx);
    drag(cx, show.presenter, &presenter, ON_NOTHING, (ON_NOTHING.0 - 150.0, ON_NOTHING.1 + 80.0), 6);
    let panned = state(&show, &source, cx).unwrap().view;
    assert!(!same_view(panned, START), "it panned");
    let audience = show.canvas(cx);
    let follows = until_in(cx, &show.windows(), 10, |cx| look(&audience, layer, cx).is_some_and(|look| same_view(look, panned)));
    assert!(follows, "the audience sees it panned");
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn leaving_the_slide_and_coming_back_starts_the_map_afresh(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    let canvas = show.canvas(cx);
    click(&show, cx, ON_THE_SQUARE);
    drag(cx, show.audience, &canvas, ON_NOTHING, (ON_NOTHING.0 - 150.0, ON_NOTHING.1), 6);
    assert!(!state(&show, &source, cx).unwrap().highlight.is_empty());
    show.press(cx, "right");
    assert_eq!(show.counter(cx), "2 / 2");
    assert!(state(&show, &source, cx).is_none(), "its state is forgotten");
    show.press(cx, "left");
    until_live(&show, &typing, cx, 30);
    let again = state(&show, &source, cx).unwrap();
    assert!(same_view(again.view, START), "{:?}", again.view);
    assert!(again.highlight.is_empty() && again.panel.is_none() && again.flight.is_none(), "{again:?}");
}

#[gpui_kit::test]
fn images_held_stay_flat_after_600_pan_frames(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let canvas = show.canvas(cx);
    let drawn_before = cx.read(|cx| show.show.read(cx).map_frames_drawn_for_tests());
    let start = at(&canvas, ON_NOTHING, cx);
    down(cx, show.audience, start);
    let mut held = Vec::new();
    for frame in 0..600 {
        // Back and forth, so the map stays in its box.
        let x = (frame % 100) as f32 - 50.0;
        held_to(cx, show.audience, start + point(px(x * 2.0), px(0.0)));
        // A little time for the map's thread to draw.
        if frame % 20 == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        held.push(cx.read(|cx| canvas.read(cx).images_held_for_tests()));
    }
    up(cx, show.audience, start);
    let drawn = cx.read(|cx| show.show.read(cx).map_frames_drawn_for_tests()) - drawn_before;
    assert!(drawn >= 10, "frames were drawn as it panned: {drawn}");
    let early = *held[..100].iter().max().unwrap();
    let late = *held[500..].iter().max().unwrap();
    assert!(late <= early, "the images held stay flat: {early} early, {late} late");
}

/// Seconds of the window's own thread, not of the clock on the wall, so a busy computer doesn't
/// count against it.
fn thread_time() -> Duration {
    #[cfg(unix)]
    {
        let mut spec = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `spec` is a valid timespec to write into.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut spec) };
        Duration::new(spec.tv_sec as u64, spec.tv_nsec as u32)
    }
    #[cfg(not(unix))]
    {
        static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        BEGAN.get_or_init(std::time::Instant::now).elapsed()
    }
}

/// A FeatureCollection of `lines` lines of `points` vertices each, across the world.
fn many_lines(lines: usize, points: usize) -> Vec<u8> {
    let mut json = String::from(r#"{"type":"FeatureCollection","features":["#);
    for line in 0..lines {
        if line > 0 {
            json.push(',');
        }
        json.push_str(&format!(r#"{{"type":"Feature","properties":{{"name":"Track {line}"}},"geometry":{{"type":"LineString","coordinates":["#));
        let lat = -60.0 + 120.0 * line as f64 / lines as f64;
        for point in 0..points {
            if point > 0 {
                json.push(',');
            }
            let lon = -170.0 + 340.0 * point as f64 / points as f64;
            let wiggle = ((point * 7 + line) % 13) as f64 * 0.01;
            json.push_str(&format!("[{lon:.4},{:.4}]", lat + wiggle));
        }
        json.push_str("]}}");
    }
    json.push_str("]}");
    json.into_bytes()
}

#[gpui_kit::test]
fn a_million_vertex_map_keeps_the_window_answering(cx: &mut TestAppContext) {
    let source = format!(
        "<Map src=\"assets/places.geojson\" center=\"0 0\" zoom=\"1\" x=\"{MAP_X}\" y=\"{MAP_Y}\" w=\"{MAP_W}\" h=\"{MAP_H}\" />\n\n---\n\n# Two\n"
    );
    let (typing, show, _alone) = rehearse_map(cx, &source, &many_lines(1000, 1000));
    until_live(&show, &typing, cx, 600);
    let canvas = show.canvas(cx);
    let drawn_before = cx.read(|cx| show.show.read(cx).map_frames_drawn_for_tests());
    let start = at(&canvas, ON_NOTHING, cx);
    down(cx, show.audience, start);
    // Each drag dispatched and its frame drawn without waiting for the map's thread.
    let (mut times, mut walls) = (Vec::new(), Vec::new());
    for frame in 1..=60 {
        let to = start + point(px(-(frame as f32) * 3.0), px(0.0));
        let (began, began_wall) = (thread_time(), Instant::now());
        cx.update_window(show.audience, |_, window, cx| {
            let event = MouseMoveEvent { position: to, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() };
            window.dispatch_event(event.to_platform_input(), cx);
            window.render_frame(cx);
        })
        .unwrap();
        times.push(thread_time() - began);
        walls.push(began_wall.elapsed());
    }
    up(cx, show.audience, start);
    let most = *times.iter().max().unwrap();
    eprintln!("the window's thread for a drag on a million-vertex map: most {most:?}, times {times:?}");
    assert!(most < Duration::from_millis(8), "{most:?}");
    // And on the clock on the wall, so that a window that waited for the map's thread would show.
    let most_wall = *walls.iter().max().unwrap();
    eprintln!("on the wall: most {most_wall:?}");
    assert!(most_wall <= Duration::from_millis(50), "{most_wall:?}");
    // And the map's thread drew it meanwhile, or does soon.
    let drew = until_in(cx, &show.windows(), 120, |cx| cx.read(|cx| show.show.read(cx).map_frames_drawn_for_tests()) > drawn_before);
    assert!(drew, "the map's frames are drawn on its own thread");
}

#[gpui_kit::test]
fn opening_presenting_panning_and_exporting_go_online_for_nothing(cx: &mut TestAppContext) {
    let before = requests_for_test();
    let source = map_talk("basemap=\"streets\" online=\"true\"");
    let (typing, show, _alone) = rehearse_map(cx, &source, places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let canvas = show.canvas(cx);
    drag(cx, show.audience, &canvas, ON_NOTHING, (ON_NOTHING.0 - 100.0, ON_NOTHING.1), 5);
    wheel(cx, show.audience, at(&canvas, ON_NOTHING, cx), 4.0);
    click(&show, cx, ON_THE_SQUARE);
    let out = tempfile::tempdir().unwrap();
    let files = Arc::new(FolderFiles::new(typing._folder.path().to_path_buf()));
    for (kind, name) in [(ExportKind::Pdf, "talk.pdf"), (ExportKind::PowerPoint, "talk.pptx")] {
        let input = ExportInput { source: source.clone(), files: files.clone(), talk_fonts: Vec::new() };
        run_export(input, kind, &out.path().join(name)).unwrap();
    }
    assert_eq!(requests_for_test(), before, "nothing went online");
    assert_eq!(requests_for_test(), 0);
}

fn frame_rect(canvas: &Entity<SlideCanvas>, layer: usize, cx: &TestAppContext) -> Option<Rect> {
    cx.read(|cx| canvas.read(cx).map_frame_rect(layer))
}

#[gpui_kit::test]
fn a_pan_moves_the_last_frame_before_the_new_one_arrives(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let layer = map_layer(&typing, cx);
    let canvas = show.canvas(cx);
    let map = Rect { x: MAP_X, y: MAP_Y, w: MAP_W, h: MAP_H };
    assert_eq!(frame_rect(&canvas, layer, cx), Some(map));
    let before = cx.read(|cx| canvas.read(cx).map_pictures()[0].0.clone()).unwrap();
    // The map's thread draws, but its frames are held back.
    map_view::hold_frames_for_tests(true);
    let (from, to) = (ON_NOTHING, (ON_NOTHING.0 - 120.0, ON_NOTHING.1 + 40.0));
    drag(cx, show.audience, &canvas, from, to, 6);
    render(cx, show.audience);
    let moved = frame_rect(&canvas, layer, cx).unwrap();
    let still = cx.read(|cx| canvas.read(cx).map_pictures()[0].0.clone()).unwrap();
    assert!(std::sync::Arc::ptr_eq(&before, &still), "no newer frame has come");
    let slack = 1.5 / unit(&canvas, cx);
    assert!((moved.x - (MAP_X - 120.0)).abs() <= slack && (moved.y - (MAP_Y + 40.0)).abs() <= slack, "the last frame moves with the map: {moved:?}");
    assert_eq!((moved.w, moved.h), (MAP_W, MAP_H));
    // The wheel scales it about the pointer.
    wheel(cx, show.audience, at(&canvas, ON_THE_SQUARE, cx), 4.0);
    render(cx, show.audience);
    let zoomed = frame_rect(&canvas, layer, cx).unwrap();
    assert!((zoomed.w - 2.0 * MAP_W).abs() < 0.01 && (zoomed.h - 2.0 * MAP_H).abs() < 0.01, "{zoomed:?}");
    // Once the new frame comes, it shows over the box again.
    map_view::hold_frames_for_tests(false);
    let back = until_in(cx, &show.windows(), 30, |cx| frame_rect(&canvas, layer, cx) == Some(map));
    assert!(back, "the new frame shows in place");
}

#[gpui_kit::test]
fn a_runner_that_dies_stops_asking_for_frames(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk(""), places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let canvas = show.canvas(cx);
    map_view::fail_next_frame_for_tests();
    drag(cx, show.audience, &canvas, ON_NOTHING, (ON_NOTHING.0 - 60.0, ON_NOTHING.1), 3);
    let settled = until_in(cx, &[show.audience], 30, |cx| {
        cx.read(|cx| {
            let canvas = canvas.read(cx);
            canvas.map_pictures()[0].0.is_none() && !canvas.maps_want_frames()
        })
    });
    assert!(settled, "its still shows, and the window asks for no more frames");
    // A while later it still asks for none.
    for _ in 0..5 {
        cx.executor().advance_clock(Duration::from_millis(100));
        render(cx, show.audience);
        assert!(!cx.read(|cx| canvas.read(cx).maps_want_frames()));
    }
    // The other window's runner is another, and its map still draws.
    let presenter = presenter_canvas(&show, cx);
    assert!(cx.read(|cx| presenter.read(cx).map_pictures()[0].0.is_some()));
}

#[gpui_kit::test]
fn a_map_with_enter_keeps_its_state_while_entering(cx: &mut TestAppContext) {
    let (typing, show, _alone) = rehearse_map(cx, &map_talk("click=\"1\" enter=\"fly-up\""), places().as_bytes());
    let source = map_source(&typing, cx);
    show.press(cx, "right");
    // Read without the clock moving, so that it's still entering.
    let began = Instant::now();
    while state(&show, &source, cx).is_none() {
        assert!(began.elapsed() < Duration::from_secs(30), "the map is read");
        for window in show.windows() {
            render(cx, window);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    click(&show, cx, ON_THE_SQUARE);
    assert_eq!(state(&show, &source, cx).unwrap().highlight, vec![(0, 0)]);
    for _ in 0..6 {
        cx.executor().advance_clock(Duration::from_millis(100));
        for window in show.windows() {
            render(cx, window);
        }
        let kept = state(&show, &source, cx).expect("it keeps its state");
        assert_eq!(kept.highlight, vec![(0, 0)], "{kept:?}");
    }
    assert_eq!(show.counter(cx), "1 / 2");
}

// Buttons that act on the map.

/// A FeatureCollection of squares, each with a name and a kind, at `(lon, lat)` with half a side
/// of `half` degrees.
fn kinds_of_squares(places: &[(&str, &str, f64, f64, f64)]) -> String {
    let features: Vec<String> = places
        .iter()
        .map(|(name, kind, lon, lat, half)| {
            let ring = [(lon - half, lat - half), (lon + half, lat - half), (lon + half, lat + half), (lon - half, lat + half), (lon - half, lat - half)];
            let ring: Vec<String> = ring.iter().map(|(x, y)| format!("[{x},{y}]")).collect();
            format!(r#"{{"type":"Feature","properties":{{"name":"{name}","kind":"{kind}"}},"geometry":{{"type":"Polygon","coordinates":[[{}]]}}}}"#, ring.join(","))
        })
        .collect();
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(","))
}

/// A talk whose first slide is the map, `id` m, with `attrs` as well, and a button for each of
/// `buttons`, its attributes, down the slide's left; and whose second is plain.
fn button_talk(attrs: &str, buttons: &[&str]) -> String {
    let buttons: Vec<String> = buttons
        .iter()
        .enumerate()
        .map(|(at, button)| format!("<Button label=\"B{at}\" on=\"m\" {button} x=\"20\" y=\"{}\" w=\"400\" h=\"100\" />", 40 + at * 120))
        .collect();
    format!(
        "<Map id=\"m\" src=\"assets/places.geojson\" center=\"0 0\" zoom=\"3\" {attrs} x=\"{MAP_X}\" y=\"{MAP_Y}\" w=\"{MAP_W}\" h=\"{MAP_H}\" />\n\n{}\n\n---\n\n# Two\n",
        buttons.join("\n\n")
    )
}

/// A press on the button `at` of [`button_talk`]'s.
fn press_button(show: &Rehearsal, cx: &mut TestAppContext, at: usize) {
    click(show, cx, (220.0, 90.0 + at as f32 * 120.0));
}

/// Whether views `a` and `b` are the same, their longitudes either way round the world.
fn same_place(a: MapView, b: MapView) -> bool {
    let lon = (a.lon - b.lon + 540.0).rem_euclid(360.0) - 180.0;
    near(a.lat, b.lat, 1e-6) && near(lon, 0.0, 1e-6) && near(a.zoom, b.zoom, 1e-6) && near(a.turn, b.turn, 1e-6)
}

#[gpui_kit::test]
fn a_highlight_button_lights_every_match_and_opens_the_first_panel(cx: &mut TestAppContext) {
    let data = kinds_of_squares(&[("Lantern Square", "square", 0.0, 0.0, 5.0), ("Mill Pond", "pond", -25.0, 10.0, 3.0), ("Far Quay", "square", 120.0, -30.0, 2.0)]);
    let talk = button_talk("", &["do=\"highlight\" value=\"kind=pond\"", "do=\"highlight\" value=\"kind=square\""]);
    let (typing, show, _alone) = rehearse_map(cx, &talk, data.as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    let (w, h) = (f64::from(MAP_W), f64::from(MAP_H));
    // One that's in view already: it lights, its panel opens, and the map stays.
    press_button(&show, cx, 0);
    let lit = state(&show, &source, cx).unwrap();
    assert_eq!(lit.highlight, vec![(0, 1)]);
    assert_eq!(lit.panel.map(|(feature, _)| feature), Some((0, 1)));
    assert!(lit.flight.is_none() && same_view(lit.view, START), "they fit already: {lit:?}");
    assert_eq!(show.counter(cx), "1 / 2");
    // Two, one out of view: both light, the first's panel opens, and the map flies to fit them.
    press_button(&show, cx, 1);
    let lit = state(&show, &source, cx).unwrap();
    assert_eq!(lit.highlight, vec![(0, 0), (0, 2)]);
    let (first, at) = lit.panel.expect("the first's panel is open");
    assert_eq!(first, (0, 0));
    let fits = MapView::fitting(slides_engine::Bounds { west: -5.0, south: -32.0, east: 122.0, north: 5.0 }, w, h);
    let (_, to, _) = lit.flight.expect("it flies");
    assert!(same_view(to, fits), "{to:?} fits {fits:?}");
    let middle = to.to_box(slides_engine::to_world(slides_engine::LonLat { lon: 0.0, lat: 0.0 }), w, h);
    assert!(near(f64::from(at.0), middle.0, 0.5) && near(f64::from(at.1), middle.1, 0.5), "by the feature where it flies to: {at:?} and {middle:?}");
    // Its panel stays open through the flight, in both windows.
    cx.executor().advance_clock(Duration::from_millis(1100));
    let (audience, presenter) = (show.canvas(cx), presenter_canvas(&show, cx));
    let panels = until_in(cx, &show.windows(), 30, |cx| {
        [&audience, &presenter].iter().all(|canvas| cx.read(|cx| canvas.read(cx).map_pictures()[0].1.is_some()))
    });
    assert!(panels, "the panel shows in both windows");
    assert_eq!(state(&show, &source, cx).unwrap().panel.map(|(feature, _)| feature), Some((0, 0)));
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn a_fly_to_button_flies_to_the_view(cx: &mut TestAppContext) {
    let talk = button_talk(VIEWS, &["do=\"fly-to\" value=\"2\""]);
    let (typing, show, _alone) = rehearse_map(cx, &talk, places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    click(&show, cx, ON_THE_SQUARE);
    assert!(state(&show, &source, cx).unwrap().panel.is_some());
    press_button(&show, cx, 0);
    let second = MapView { lat: -10.0, lon: -20.0, zoom: 5.0, turn: 30.0, tilt: 0.0 };
    let flying = state(&show, &source, cx).unwrap();
    let (from, to, _) = flying.flight.expect("it flies");
    assert!(same_view(from, START) && same_view(to, second), "{from:?} to {to:?}");
    assert!(flying.panel.is_none(), "its panel closes, as for a click step");
    assert_eq!(flying.highlight, vec![(0, 0)], "its highlight stays");
    cx.executor().advance_clock(Duration::from_millis(1100));
    let (audience, presenter) = (show.canvas(cx), presenter_canvas(&show, cx));
    let there = until_in(cx, &show.windows(), 10, |cx| {
        [&audience, &presenter].iter().all(|canvas| look(canvas, layer, cx).is_some_and(|look| same_view(look, second)))
    });
    assert!(there, "both windows fly there");
    assert_eq!(show.counter(cx), "1 / 2", "the button is no step");
}

#[gpui_kit::test]
fn fly_to_features_fits_them(cx: &mut TestAppContext) {
    // Two capes either side of 180, and a square far from both.
    let data = kinds_of_squares(&[("Lantern Square", "square", 0.0, 0.0, 5.0), ("East Cape", "cape", 178.0, 0.0, 1.0), ("West Cape", "cape", -178.0, 0.0, 1.0)]);
    let talk = button_talk("", &["do=\"fly-to\" value=\"kind=cape\"", "do=\"fly-to\" value=\"name=Lantern Square\""]);
    let (typing, show, _alone) = rehearse_map(cx, &talk, data.as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    let (w, h) = (f64::from(MAP_W), f64::from(MAP_H));
    press_button(&show, cx, 0);
    let flying = state(&show, &source, cx).unwrap();
    let (_, to, _) = flying.flight.expect("it flies");
    // Across 180 the narrow way: 177 to 183 degrees east, not most of the world.
    let fits = MapView::fitting(slides_engine::Bounds { west: 177.0, south: -1.0, east: 183.0, north: 1.0 }, w, h);
    assert!(same_place(to, fits), "{to:?} fits {fits:?}");
    assert!((-180.0..=180.0).contains(&to.lon), "its longitude is kept within ±180: {to:?}");
    assert!(flying.highlight.is_empty(), "flying to them lights nothing");
    cx.executor().advance_clock(Duration::from_millis(1100));
    render(cx, show.audience);
    press_button(&show, cx, 1);
    let (_, to, _) = state(&show, &source, cx).unwrap().flight.expect("it flies");
    let fits = MapView::fitting(slides_engine::Bounds { west: -5.0, south: -5.0, east: 5.0, north: 5.0 }, w, h);
    assert!(same_view(to, fits), "{to:?} fits {fits:?}");
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn toggle_hides_then_shows_a_layer_in_both_windows(cx: &mut TestAppContext) {
    let talk = button_talk("", &["do=\"toggle\" value=\"places\""]);
    let (typing, show, _alone) = rehearse_map(cx, &talk, places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let (source, layer) = (map_source(&typing, cx), map_layer(&typing, cx));
    let (audience, presenter) = (show.canvas(cx), presenter_canvas(&show, cx));
    for hidden in [true, false, true] {
        press_button(&show, cx, 0);
        assert_eq!(state(&show, &source, cx).unwrap().hidden, vec![hidden]);
        let both = until_in(cx, &show.windows(), 10, |cx| {
            [&audience, &presenter].iter().all(|canvas| cx.read(|cx| canvas.read(cx).map_hidden(layer)) == Some(vec![hidden]))
        });
        assert!(both, "both windows draw it {}", if hidden { "hidden" } else { "shown" });
    }
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn a_value_that_matches_nothing_says_so_on_the_status_line(cx: &mut TestAppContext) {
    assert_eq!(slides_engine::MAP_NOTHING_MATCHES, "Nothing on this map has that value.");
    let talk = button_talk("", &["do=\"highlight\" value=\"name=Nowhere Bay\"", "do=\"fly-to\" value=\"kind=lake\""]);
    let (typing, show, _alone) = rehearse_map(cx, &talk, places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    click(&show, cx, ON_THE_SQUARE);
    let before = state(&show, &source, cx).unwrap();
    for at in 0..2 {
        press_button(&show, cx, at);
        assert_eq!(typing.status(cx).as_deref(), Some(slides_engine::MAP_NOTHING_MATCHES));
        assert_eq!(state(&show, &source, cx).unwrap(), before, "the map is left as it was");
    }
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn hidden_layers_survive_a_click_step_but_not_leaving_the_slide(cx: &mut TestAppContext) {
    let talk = button_talk(VIEWS, &["do=\"hide\" value=\"places\""]);
    let (typing, show, _alone) = rehearse_map(cx, &talk, places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    press_button(&show, cx, 0);
    assert_eq!(state(&show, &source, cx).unwrap().hidden, vec![true]);
    show.press(cx, "right");
    let stepped = state(&show, &source, cx).unwrap();
    assert!(stepped.flight.is_some(), "the step flies");
    assert_eq!(stepped.hidden, vec![true], "it stays hidden through a click step");
    for _ in 0..4 {
        if show.counter(cx) != "2 / 2" {
            show.press(cx, "right");
        }
    }
    assert_eq!(show.counter(cx), "2 / 2");
    assert!(state(&show, &source, cx).is_none());
    show.press(cx, "left");
    until_live(&show, &typing, cx, 30);
    assert_eq!(state(&show, &source, cx).unwrap().hidden, vec![false], "leaving the slide shows it again");
}

#[gpui_kit::test]
fn a_highlight_skips_features_in_hidden_layers(cx: &mut TestAppContext) {
    let talk = button_talk("", &["do=\"hide\" value=\"places\"", "do=\"highlight\" value=\"name=Mill Pond\"", "do=\"fly-to\" value=\"name=Mill Pond\""]);
    let (typing, show, _alone) = rehearse_map(cx, &talk, places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    press_button(&show, cx, 0);
    let hidden = state(&show, &source, cx).unwrap();
    assert_eq!(hidden.hidden, vec![true]);
    // Its only match is hidden: nothing lights, opens or flies.
    for at in [1, 2] {
        press_button(&show, cx, at);
        assert_eq!(typing.status(cx).as_deref(), Some(slides_engine::MAP_NOTHING_MATCHES));
        let after = state(&show, &source, cx).unwrap();
        assert!(after.highlight.is_empty() && after.panel.is_none() && after.flight.is_none(), "{after:?}");
        assert_eq!(after, hidden, "the map is left as it was");
    }
    assert_eq!(show.counter(cx), "1 / 2");
}

#[gpui_kit::test]
fn hiding_the_layer_with_the_open_panel_closes_it(cx: &mut TestAppContext) {
    let talk = button_talk("", &["do=\"hide\" value=\"places\""]);
    let (typing, show, _alone) = rehearse_map(cx, &talk, places().as_bytes());
    until_live(&show, &typing, cx, 30);
    let source = map_source(&typing, cx);
    click(&show, cx, ON_THE_SQUARE);
    assert_eq!(state(&show, &source, cx).unwrap().panel.map(|(feature, _)| feature), Some((0, 0)));
    press_button(&show, cx, 0);
    let hidden = state(&show, &source, cx).unwrap();
    assert_eq!(hidden.hidden, vec![true]);
    assert!(hidden.panel.is_none(), "its panel closes: {hidden:?}");
    let (audience, presenter) = (show.canvas(cx), presenter_canvas(&show, cx));
    let gone = until_in(cx, &show.windows(), 10, |cx| {
        [&audience, &presenter].iter().all(|canvas| cx.read(|cx| canvas.read(cx).map_pictures()[0].1.is_none()))
    });
    assert!(gone, "its panel is gone from both windows");
    assert_eq!(show.counter(cx), "1 / 2");
}
