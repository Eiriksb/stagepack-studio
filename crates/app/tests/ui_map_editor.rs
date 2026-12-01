//! A map in the editor: moved by hand with *Move*, a drag panning it and the wheel zooming it as
//! in the show, its view written with *Set view* and added with *Add this view*, its views
//! cleared, put on a slide from a file with *Insert → Map* or a drop, and what's wrong with a
//! layer said as it's selected.

#[path = "support/typing.rs"]
mod typing;

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use typing::*;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, InputEvent as _, ScrollDelta, ScrollEvent, TestAppContext, point, px};
use slides_engine::{MapView, MemoryFiles, map_bounds, read_map_data};
use stagepack_studio::inspector::{INSPECTOR_ADD_VIEW_ID, INSPECTOR_CLEAR_VIEWS_ID, INSPECTOR_MODEL_VIEWS_ID};
use stagepack_studio::insert::{MAP_SIZE, written_map_view};
use stagepack_studio::map_tiles::ask::{MAP_TILES_ASK_ID, MAP_TILES_NOT_NOW_ID};
use stagepack_studio::slide_canvas::SlideCanvas;
use stagepack_studio::slide_editor::{MAP_ADD_VIEW_ID, MAP_DONE_ID, MAP_MOVE_ID, MAP_SET_VIEW_ID};

/// Taken by each test, one at a time, as they draw maps on the one pool.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A FeatureCollection of squares, each named, at `(lon, lat)` with half a side of `half` degrees.
fn squares(places: &[(&str, f64, f64, f64)]) -> String {
    let features: Vec<String> = places
        .iter()
        .map(|(name, lon, lat, half)| {
            let ring = [(lon - half, lat - half), (lon + half, lat - half), (lon + half, lat + half), (lon - half, lat + half), (lon - half, lat - half)];
            let ring: Vec<String> = ring.iter().map(|(x, y)| format!("[{x},{y}]")).collect();
            format!(r#"{{"type":"Feature","properties":{{"name":"{name}"}},"geometry":{{"type":"Polygon","coordinates":[[{}]]}}}}"#, ring.join(","))
        })
        .collect();
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, features.join(","))
}

/// The map's data: two made-up squares.
fn places() -> String {
    squares(&[("Lantern Square", 0.0, 0.0, 5.0), ("Mill Pond", -25.0, 10.0, 3.0)])
}

/// A made-up walk, as GPX: one track.
const ROUTE_GPX: &str = r#"<?xml version="1.0"?>
<gpx version="1.1" creator="test"><trk><name>Ridge Walk</name><trkseg>
<trkpt lat="61.10" lon="8.20"></trkpt><trkpt lat="61.15" lon="8.31"></trkpt><trkpt lat="61.21" lon="8.27"></trkpt>
</trkseg></trk></gpx>"#;

/// Made-up places, as a CSV with lat and lon columns.
const HUTS_CSV: &str = "name,lat,lon\nUpper Hut,61.30,8.10\nLower Hut,61.05,8.45\n";

const MAP_TAG: &str = "<Map src=\"assets/places.geojson\" center=\"0 0\" zoom=\"3\" x=\"480\" y=\"270\" w=\"960\" h=\"540\"";

/// A talk whose first slide is the map, with `more` in its tag, and whose second is plain.
fn map_talk(more: &str) -> String {
    format!("# Map\n\n{MAP_TAG}{more} />\n\n---\n\n# Two\n")
}

const PLAIN_TALK: &str = "# One\n\nSome words\n\n---\n\n# Two\n";

/// A folder holding a talk of `source`, and the squares as its `assets/places.geojson`.
fn talk_folder(source: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), source).unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/places.geojson"), places()).unwrap();
    folder
}

/// Waits, in real time, for `done`, drawing the window meanwhile.
fn until(cx: &mut TestAppContext, window: AnyWindowHandle, what: &str, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    let began = Instant::now();
    loop {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(30), "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The editor on a talk of `source`, its stills made.
fn editor(cx: &mut TestAppContext, source: &str) -> Typing {
    let typing = open_folder(cx, talk_folder(source), None);
    let document = typing.document(cx);
    until(cx, typing.handle, "the stills", |cx| document.read_with(cx, |document, _| !document.stills_coming()));
    typing.settle(cx);
    typing
}

fn editor_canvas(typing: &Typing, cx: &TestAppContext) -> Entity<SlideCanvas> {
    cx.read(|cx| typing.view.read(cx).slide_canvas().clone())
}

/// Selects the map, by a click a little way in from its corner, away from its buttons.
fn select_map(typing: &Typing, cx: &mut TestAppContext) {
    let map = thing(typing, cx, "<Map");
    let at = typing.at(cx, map.rect.x + map.rect.w / 5., map.rect.y + map.rect.h / 5.);
    typing.click(cx, at);
    assert_eq!(selected(typing, cx).map(|(_, source)| source), Some(map.source));
}

/// The place of the map's layer on the slide shown.
fn map_layer(typing: &Typing, cx: &mut TestAppContext) -> usize {
    typing.document(cx).update(cx, |document, _| document.maps_here())[0].layer
}

/// Selects the map, has it moved by hand, and waits for its first live frame.
fn move_selected(typing: &Typing, cx: &mut TestAppContext) -> Entity<SlideCanvas> {
    select_map(typing, cx);
    click_on(typing, cx, MAP_MOVE_ID);
    let canvas = editor_canvas(typing, cx);
    until(cx, typing.handle, "the first live frame", |cx| cx.read(|cx| canvas.read(cx).map_pictures()).first().is_some_and(|(frame, _)| frame.is_some()));
    canvas
}

/// Where the map of `layer` is seen from, as the editor last drew it.
fn look(cx: &TestAppContext, canvas: &Entity<SlideCanvas>, layer: usize) -> MapView {
    cx.read(|cx| canvas.read(cx).map_look(layer)).expect("the map is drawn live")
}

/// A turn of the wheel by `lines` at `at` in `window`.
fn wheel(cx: &mut TestAppContext, window: AnyWindowHandle, at: gpui_kit::Point<gpui_kit::Pixels>, lines: f32) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let event = ScrollEvent { position: at, delta: ScrollDelta::Lines(point(0., lines)), ..ScrollEvent::default() };
        window.dispatch_event(event.to_platform_input(), cx);
    })
    .unwrap();
    cx.run_until_parked();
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

/// Whether `number` is written with at most `places` decimals.
fn at_most_places(number: &str, places: usize) -> bool {
    number.split_once('.').is_none_or(|(_, decimals)| decimals.len() <= places)
}

/// The words of the element `id`, if it's there.
fn label_of(typing: &Typing, cx: &mut TestAppContext, id: &str) -> Option<String> {
    let id = gpui_kit::SharedString::from(id.to_string());
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).and_then(|found| found.label().map(str::to_string))
    })
}

/// Whether the element `id` is there and can be clicked.
fn enabled(typing: &Typing, cx: &mut TestAppContext, id: &str) -> bool {
    let id = gpui_kit::SharedString::from(id.to_string());
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some_and(|found| found.disabled() != Some(true))
    })
}

/// A place on the map away from its buttons, in the window.
fn on_the_map(typing: &Typing, cx: &mut TestAppContext) -> gpui_kit::Point<gpui_kit::Pixels> {
    let map = thing(typing, cx, "<Map");
    middle(typing, cx, &map) + point(px(-60.), px(60.))
}

// Moving it by hand.

#[gpui_kit::test]
fn move_then_set_view_writes_center_zoom_and_turn_as_one_undo_step(cx: &mut TestAppContext) {
    let _alone = alone();
    let typing = editor(cx, &map_talk(""));
    select_map(&typing, cx);
    assert!(bounds_of(&typing, cx, MAP_SET_VIEW_ID).is_none(), "Set view only while it's moved");
    let canvas = move_selected(&typing, cx);
    let layer = map_layer(&typing, cx);
    for id in [MAP_SET_VIEW_ID, MAP_ADD_VIEW_ID, MAP_DONE_ID] {
        assert!(bounds_of(&typing, cx, id).is_some(), "{id} while it's moved");
    }
    assert!(bounds_of(&typing, cx, MAP_MOVE_ID).is_none());
    let start = look(cx, &canvas, layer);
    assert_eq!((start.lat, start.lon, start.zoom), (0.0, 0.0, 3.0));

    // A drag pans it, as in the show, and moves nothing on the slide.
    let before = typing.source(cx);
    let from = on_the_map(&typing, cx);
    typing.drag(cx, from, from + point(px(100.), px(0.)));
    until(cx, typing.handle, "the panned frame", |cx| look(cx, &canvas, layer).lon < 0.0);
    assert_eq!(typing.source(cx), before, "a drag writes nothing");
    assert_eq!(selected(&typing, cx).map(|(_, source)| before[source].starts_with("<Map")), Some(true));
    // The wheel zooms it, four lines a level.
    wheel(cx, typing.handle, from, 4.);
    until(cx, typing.handle, "the zoomed frame", |cx| (look(cx, &canvas, layer).zoom - 4.0).abs() < 1e-9);
    assert_eq!(typing.source(cx), before);

    let seen = look(cx, &canvas, layer);
    click_on(&typing, cx, MAP_SET_VIEW_ID);
    let written = typing.source(cx);
    let tag = the_tag(&typing, cx);
    let center = attr(&tag, "center").expect("its center written");
    let (lat, lon) = center.split_once(' ').unwrap();
    assert!(at_most_places(lat, 5) && at_most_places(lon, 5), "{tag}");
    assert!((lat.parse::<f64>().unwrap() - seen.lat).abs() <= 0.000_005 && (lon.parse::<f64>().unwrap() - seen.lon).abs() <= 0.000_005, "{tag} {seen:?}");
    let zoom = attr(&tag, "zoom").unwrap();
    assert!(at_most_places(&zoom, 2) && (zoom.parse::<f64>().unwrap() - 4.0).abs() < 1e-9, "{tag}");
    assert_eq!(attr(&tag, "turn").as_deref(), Some("0"), "{tag}");
    assert_eq!(attr(&tag, "tilt"), None, "no tilt written: {tag}");
    assert_eq!(written.replace(&tag, ""), before.replace(&the_tag_in(&before), ""), "only its tag changed");

    // One step, and it goes on being moved.
    assert!(bounds_of(&typing, cx, MAP_DONE_ID).is_some(), "it goes on being moved");
    typing.press(cx, "ctrl-z");
    assert_eq!(typing.source(cx), before);
    typing.press(cx, "ctrl-shift-z");
    assert_eq!(typing.source(cx), written);

    // A tilt written is kept as it was.
    let typing = editor(cx, &map_talk(" tilt=\"30\""));
    move_selected(&typing, cx);
    let from = on_the_map(&typing, cx);
    typing.drag(cx, from, from + point(px(-80.), px(30.)));
    click_on(&typing, cx, MAP_SET_VIEW_ID);
    assert_eq!(attr(&the_tag(&typing, cx), "tilt").as_deref(), Some("30"), "{}", the_tag(&typing, cx));
    // Done goes back to the still.
    click_on(&typing, cx, MAP_DONE_ID);
    assert!(bounds_of(&typing, cx, MAP_MOVE_ID).is_some());
    let canvas = editor_canvas(&typing, cx);
    assert!(cx.read(|cx| canvas.read(cx).map_pictures()).is_empty(), "nothing drawn live once it's done");
}

fn the_tag_in(source: &str) -> String {
    let at = source.find("<Map").unwrap();
    let end = at + source[at..].find("/>").unwrap() + 2;
    source[at..end].to_string()
}

#[gpui_kit::test]
fn add_this_view_appends_and_refuses_the_257th(cx: &mut TestAppContext) {
    let _alone = alone();
    let typing = editor(cx, &map_talk(""));
    select_map(&typing, cx);
    assert_eq!(label_of(&typing, cx, INSPECTOR_MODEL_VIEWS_ID).as_deref(), Some("No views"));
    assert!(!enabled(&typing, cx, INSPECTOR_ADD_VIEW_ID), "only while it's moved");
    let canvas = move_selected(&typing, cx);
    let layer = map_layer(&typing, cx);
    let from = on_the_map(&typing, cx);
    typing.drag(cx, from, from + point(px(100.), px(0.)));
    until(cx, typing.handle, "the panned frame", |cx| look(cx, &canvas, layer).lon < 0.0);
    let first = written_map_view(look(cx, &canvas, layer));
    let before = typing.source(cx);
    click_on(&typing, cx, MAP_ADD_VIEW_ID);
    let one = typing.source(cx);
    assert_eq!(attr(&the_tag(&typing, cx), "views"), Some(first.to_string()), "{}", the_tag(&typing, cx));
    assert_eq!(label_of(&typing, cx, INSPECTOR_MODEL_VIEWS_ID).as_deref(), Some("1 view"));
    assert!(bounds_of(&typing, cx, MAP_DONE_ID).is_some(), "it goes on being moved");
    // Another, after the first; and the inspector's button adds one too.
    wheel(cx, typing.handle, from, 4.);
    until(cx, typing.handle, "the zoomed frame", |cx| look(cx, &canvas, layer).zoom > 3.5);
    let second = written_map_view(look(cx, &canvas, layer));
    assert!(enabled(&typing, cx, INSPECTOR_ADD_VIEW_ID));
    click_on(&typing, cx, INSPECTOR_ADD_VIEW_ID);
    assert_eq!(attr(&the_tag(&typing, cx), "views"), Some(format!("{first}; {second}")), "{}", the_tag(&typing, cx));
    assert_eq!(label_of(&typing, cx, INSPECTOR_MODEL_VIEWS_ID).as_deref(), Some("2 views"));
    // Each one step.
    typing.press(cx, "ctrl-z");
    assert_eq!(typing.source(cx), one);
    typing.press(cx, "ctrl-z");
    assert_eq!(typing.source(cx), before);

    // A map with as many views as it can hold takes no more, and says so.
    let full = vec!["0 0 4"; 256].join("; ");
    let typing = editor(cx, &map_talk(&format!(" views=\"{full}\"")));
    select_map(&typing, cx);
    assert_eq!(label_of(&typing, cx, INSPECTOR_MODEL_VIEWS_ID).as_deref(), Some("256 views"));
    move_selected(&typing, cx);
    let before = typing.source(cx);
    click_on(&typing, cx, MAP_ADD_VIEW_ID);
    assert_eq!(typing.source(cx), before, "the 257th is refused");
    assert_eq!(typing.status(cx).as_deref(), Some("This map has as many views as it can have."));
}

#[gpui_kit::test]
fn clear_views_removes_them(cx: &mut TestAppContext) {
    let _alone = alone();
    let typing = editor(cx, &map_talk(" views=\"0 0 4; 10 10 5 45\""));
    select_map(&typing, cx);
    assert_eq!(label_of(&typing, cx, INSPECTOR_MODEL_VIEWS_ID).as_deref(), Some("2 views"));
    assert!(enabled(&typing, cx, INSPECTOR_CLEAR_VIEWS_ID));
    let before = typing.source(cx);
    click_on(&typing, cx, INSPECTOR_CLEAR_VIEWS_ID);
    assert_eq!(typing.source(cx), map_talk(""));
    assert_eq!(label_of(&typing, cx, INSPECTOR_MODEL_VIEWS_ID).as_deref(), Some("No views"));
    assert!(!enabled(&typing, cx, INSPECTOR_CLEAR_VIEWS_ID), "none left to clear");
    typing.press(cx, "ctrl-z");
    assert_eq!(typing.source(cx), before, "one step");
}

// Putting one on a slide.

/// A folder talk of `source`, plain, for a map to be put in.
fn plain_editor(cx: &mut TestAppContext) -> Typing {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), PLAIN_TALK).unwrap();
    open_folder(cx, folder, None)
}

/// A file named `name` holding `bytes` in `dir`, outside any talk.
fn outside(dir: &std::path::Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Hands `paths` to the window as the Map tool's dialog would, and waits for a map to be put on.
/// It loads its background online, so the talk is asked whether to load background maps, the
/// first time: this answers *Not now*.
fn choose_maps(typing: &Typing, cx: &mut TestAppContext, paths: Vec<std::path::PathBuf>) {
    let (view, before) = (typing.view.clone(), typing.source(cx));
    cx.update(|cx| view.update(cx, |view, cx| view.chosen_maps(paths, cx)));
    until(cx, typing.handle, "the map put on", |cx| typing.source(cx) != before);
    typing.settle(cx);
    not_now(typing, cx);
}

/// Answers *Not now* to whether to load background maps, if that's asked.
fn not_now(typing: &Typing, cx: &mut TestAppContext) {
    let asked = typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        window.try_find(MAP_TILES_ASK_ID).is_some()
    });
    if asked {
        click_on(typing, cx, MAP_TILES_NOT_NOW_ID);
    }
}

/// Hands `paths` to the window as the Map tool's dialog would, and waits for the status line to
/// say `said`, the talk left as it was. The file is read on the test's background executor, so
/// it's done once the window is parked.
fn choose_refused(typing: &Typing, cx: &mut TestAppContext, paths: Vec<std::path::PathBuf>, said: &str) {
    let (view, before) = (typing.view.clone(), typing.source(cx));
    cx.update(|cx| view.update(cx, |view, cx| view.chosen_maps(paths, cx)));
    until(cx, typing.handle, "why it was refused", |cx| typing.status(cx).as_deref() == Some(said));
    typing.settle(cx);
    assert_eq!(typing.source(cx), before, "nothing put on");
}

/// The view a map put on a slide is written with, for the data `bytes` in `name`: fitted to it.
fn fitted(name: &str, bytes: &[u8]) -> MapView {
    let path = format!("assets/{name}");
    let files = MemoryFiles::new(vec![(path.clone(), std::sync::Arc::from(bytes))]);
    let data = read_map_data(&files, &[path]);
    assert!(data.notices.is_empty(), "{:?}", data.notices);
    written_map_view(MapView::fitting(map_bounds(&data).unwrap(), f64::from(MAP_SIZE.0), f64::from(MAP_SIZE.1)))
}

#[gpui_kit::test]
fn insert_map_from_a_geojson_fits_its_data(cx: &mut TestAppContext) {
    let _alone = alone();
    let typing = plain_editor(cx);
    click_on(&typing, cx, stagepack_studio::ribbon::TAB_INSERT_ID);
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        let map = window.find(stagepack_studio::insert_tools::INSERT_MAP_ID);
        assert_eq!(map.label(), Some("Map"));
        assert!(map.visible());
    });
    let work = tempfile::tempdir().unwrap();
    let from = outside(work.path(), "trail.geojson", places().as_bytes());
    choose_maps(&typing, cx, vec![from]);
    let view = fitted("trail.geojson", places().as_bytes());
    let tag = format!("<Map src=\"assets/trail.geojson\" basemap=\"light\" online=\"true\" x=\"480\" y=\"270\" w=\"960\" h=\"540\" center=\"{} {}\" zoom=\"{}\" />", view.lat, view.lon, view.zoom);
    assert_eq!(typing.source(cx), PLAIN_TALK.replacen("Some words", &format!("Some words\n\n{tag}"), 1));
    assert!(at_most_places(&view.zoom.to_string(), 2) && view.zoom > 0.0, "{view:?}");
    // Its background isn't loaded, as the talk was told Not now.
    let said = format!("Map selected. {}", stagepack_studio::map_tiles::MAP_TILES_NOT_LOADED);
    until(cx, typing.handle, "what's said of the map", |cx| typing.status(cx).as_deref() == Some(said.as_str()));
    assert!(typing.document(cx).read_with(cx, |document, _| document.has_file("assets/trail.geojson")));
    // One step.
    typing.press(cx, "ctrl-z");
    assert_eq!(typing.source(cx), PLAIN_TALK);
    assert!(!typing.document(cx).read_with(cx, |document, _| document.can_undo()));

    // What can't be read as map data says why, and nothing is put on the slide.
    let not_map = "This file isn't map data.";
    let words = outside(work.path(), "words.geojson", b"these are words, not a map");
    choose_refused(&typing, cx, vec![words], not_map);
    let notes = outside(work.path(), "notes.txt", b"words");
    choose_refused(&typing, cx, vec![notes], not_map);
    // A CSV with no lat and lon columns isn't one either.
    let table = outside(work.path(), "table.csv", b"name,count\nOne,1\n");
    choose_refused(&typing, cx, vec![table], not_map);
    assert_eq!(typing.source(cx), PLAIN_TALK);
}

#[gpui_kit::test]
fn inserting_a_map_over_a_limit_names_the_limit(cx: &mut TestAppContext) {
    let _alone = alone();
    let typing = plain_editor(cx);
    let work = tempfile::tempdir().unwrap();
    // Within the fields budget, as it has no fields but lat and lon, and a point over a million.
    let mut many = String::from("lat,lon\n");
    for _ in 0..=slides_engine::MAP_MOST_VERTICES {
        many.push_str("1,2\n");
    }
    let points = outside(work.path(), "points.csv", many.as_bytes());
    choose_refused(&typing, cx, vec![points.clone()], slides_engine::MAP_TOO_MANY_VERTICES);
    // Dropped, it says the same.
    let at = typing.at(cx, 960., 540.);
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        let paths = gpui_kit::ExternalPaths([points].into_iter().collect());
        window.dispatch_event(gpui_kit::FileDropEvent::Entered { position: at, paths }.to_platform_input(), cx);
        window.dispatch_event(gpui_kit::FileDropEvent::Pending { position: at }.to_platform_input(), cx);
        window.dispatch_event(gpui_kit::FileDropEvent::Submit { position: at }.to_platform_input(), cx);
        window.render_frame(cx);
    });
    until(cx, typing.handle, "why it was refused", |cx| typing.status(cx).as_deref() == Some(slides_engine::MAP_TOO_MANY_VERTICES));
    assert_eq!(typing.source(cx), PLAIN_TALK);
    // A file too large to add says how large a file can be, as adding one does.
    let large = outside(work.path(), "large.csv", &vec![b'1'; 32 * 1024 * 1024 + 1]);
    choose_refused(&typing, cx, vec![large], "That file is larger than 32 MB, so it wasn't added.");
    // What isn't map data still says so.
    let words = outside(work.path(), "words.gpx", b"these are words, not a map");
    choose_refused(&typing, cx, vec![words], "This file isn't map data.");
}

#[gpui_kit::test]
fn dropping_a_gpx_on_a_slide_inserts_a_map(cx: &mut TestAppContext) {
    let _alone = alone();
    let typing = plain_editor(cx);
    let work = tempfile::tempdir().unwrap();
    let route = outside(work.path(), "route.gpx", ROUTE_GPX.as_bytes());
    let at = typing.at(cx, 960., 540.);
    typing.with_window(cx, |window, cx| {
        window.render_frame(cx);
        let paths = gpui_kit::ExternalPaths([route].into_iter().collect());
        window.dispatch_event(gpui_kit::FileDropEvent::Entered { position: at, paths }.to_platform_input(), cx);
        window.dispatch_event(gpui_kit::FileDropEvent::Pending { position: at }.to_platform_input(), cx);
        window.dispatch_event(gpui_kit::FileDropEvent::Submit { position: at }.to_platform_input(), cx);
        window.render_frame(cx);
    });
    until(cx, typing.handle, "the map put on", |cx| typing.source(cx).contains("<Map"));
    typing.settle(cx);
    let view = fitted("route.gpx", ROUTE_GPX.as_bytes());
    let tag = format!("<Map src=\"assets/route.gpx\" basemap=\"light\" online=\"true\" x=\"480\" y=\"270\" w=\"960\" h=\"540\" center=\"{} {}\" zoom=\"{}\" />", view.lat, view.lon, view.zoom);
    assert_eq!(the_tag(&typing, cx), tag);
    let source = typing.source(cx);
    assert_eq!(selected(&typing, cx).map(|(_, range)| source[range].to_string()), Some(tag));
    assert!(typing.document(cx).read_with(cx, |document, _| document.has_file("assets/route.gpx")));
}

#[gpui_kit::test]
fn insert_map_writes_a_light_background_loaded_online(cx: &mut TestAppContext) {
    let _alone = alone();
    let typing = plain_editor(cx);
    let work = tempfile::tempdir().unwrap();
    for (name, bytes) in [("huts.csv", HUTS_CSV.as_bytes()), ("ridge.gpx", ROUTE_GPX.as_bytes()), ("squares.geojson", places().as_bytes())] {
        choose_maps(&typing, cx, vec![outside(work.path(), name, bytes)]);
        let tag = the_tag(&typing, cx);
        assert!(tag.starts_with(&format!("<Map src=\"assets/{name}\"")), "{tag}");
        assert_eq!(attr(&tag, "basemap").as_deref(), Some("light"), "{tag}");
        assert_eq!(attr(&tag, "online").as_deref(), Some("true"), "{tag}");
        for never in ["turn", "tilt", "views"] {
            assert_eq!(attr(&tag, never), None, "{name}: no {never} in {tag}");
        }
        assert!(attr(&tag, "center").is_some() && attr(&tag, "zoom").is_some(), "{tag}");
        typing.press(cx, "ctrl-z");
        assert_eq!(typing.source(cx), PLAIN_TALK);
    }
}

#[gpui_kit::test]
fn a_map_layer_with_a_problem_says_it_in_the_editor_bar(cx: &mut TestAppContext) {
    let _alone = alone();
    let source = map_talk("").replace("src=\"assets/places.geojson\"", "src=\"assets/places.geojson; assets/old/gone.csv\"");
    let typing = editor(cx, &source);
    select_map(&typing, cx);
    let said = "Map selected. assets/old/gone.csv is outside the talk, so this map can't show it.";
    until(cx, typing.handle, "what's wrong with its layer", |cx| typing.status(cx).as_deref() == Some(said));
    // One with nothing wrong says only what it is.
    let typing = editor(cx, &map_talk(""));
    select_map(&typing, cx);
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(300) {
        typing.settle(cx);
        assert_eq!(typing.status(cx).as_deref(), Some("Map selected"));
        std::thread::sleep(Duration::from_millis(20));
    }
}
