//! A live web page in the show: its view shows over its box only while its slide is still and its
//! page answers, follows the box, takes the keys on a press and gives them back on a press beside
//! it, says what it's doing otherwise, and closes with the show, which ends what served it. What
//! serves the pages is asked about once, as the show starts.
//!
//! The views are the tests' fakes, which say what they were asked to do; the pages are served on
//! 127.0.0.1 by the tests themselves.
#![cfg(unix)]

#[path = "support/server.rs"]
mod server;
#[path = "support/typing.rs"]
mod typing;

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px, size,
};
use server::{Reply, Server, ok};
use slides_engine::Fonts;
use stagepack_studio::document::Document;
use stagepack_studio::live_terminal::{RUN_ASK_ID, RUN_LINE_ID, RUN_NO_ID, RUN_YES_ID, RunPermissions};
use stagepack_studio::present_view::{
    COUNTER_ID, FakeSurfaces, Presentation, wait_pages_ended, WEB_HINT_ID, WEB_KEYS_FRAME_ID, WEB_KEYS_HINT, WEB_LIVE_ELSEWHERE, WEB_PICTURE_FAILED, WEB_PICTURE_ID, WEB_PICTURE_KEEP, WEB_PICTURE_KEPT, WEB_PICTURE_TAKING, WEB_SAYS_ID, WEB_STARTING, start_show,
};
use stagepack_studio::slide_canvas::SlideCanvas;
use stagepack_studio::web_view::{PagePicture, PaneBox, SurfaceCall};
use stagepack_studio::workspace_view;

/// Where the page's box is on its slide, in slide units.
const X: f32 = 200.;
const Y: f32 = 150.;
const W: f32 = 1000.;
const H: f32 = 560.;

/// The middle of the box, and a place on the slide beside it.
const ON_IT: (f32, f32) = (X + W / 2., Y + H / 2.);
const BESIDE_IT: (f32, f32) = (1700., 950.);

/// A `<Web>` tag on lines of its own, in the box, with `attrs` written as they are.
fn web(attrs: &str) -> String {
    format!("<Web {attrs} x=\"{X}\" y=\"{Y}\" w=\"{W}\" h=\"{H}\" />")
}

/// An address on this computer where nothing listens.
fn nowhere() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{port}/")
}

/// A show of a talk, rehearsed, in both its windows, with fakes for its pages' views.
struct Show {
    _folder: Option<tempfile::TempDir>,
    show: Entity<Presentation>,
    audience: AnyWindowHandle,
    presenter: AnyWindowHandle,
    fakes: FakeSurfaces,
}

fn render(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx)).ok();
    cx.run_until_parked();
}

impl Show {
    fn windows(&self) -> [AnyWindowHandle; 2] {
        [self.audience, self.presenter]
    }

    fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..2 {
            for window in self.windows() {
                render(cx, window);
            }
        }
    }

    /// Lets real time and the test clock pass, drawing both windows, until `done` or `seconds`
    /// run out.
    fn until(&self, cx: &mut TestAppContext, seconds: u64, mut done: impl FnMut(&Show, &mut TestAppContext) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            self.settle(cx);
            if done(self, cx) {
                return true;
            }
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(25));
            cx.executor().advance_clock(Duration::from_millis(250));
        }
    }

    /// Waits for the first page's view to show its page.
    fn until_shown(&self, cx: &mut TestAppContext) {
        let shown = self.until(cx, 10, |show, _| show.first_calls().last() == Some(&SurfaceCall::SetVisible(true)));
        assert!(shown, "the page shows: {:?}", self.first_calls());
    }

    /// Waits for the file at `path` to be written, with the show ended.
    #[cfg(target_os = "linux")]
    fn until_saved(&self, cx: &mut TestAppContext, path: &Path) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while !path.is_file() && Instant::now() < end {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(25));
            cx.executor().advance_clock(Duration::from_millis(250));
        }
        path.is_file()
    }

    /// What the first page's view made was asked to do.
    fn first_calls(&self) -> Vec<SurfaceCall> {
        self.fakes.pages().first().map(|page| page.calls.borrow().clone()).unwrap_or_default()
    }

    fn canvas(&self, cx: &TestAppContext) -> Entity<SlideCanvas> {
        let view = cx.read(|cx| self.show.read(cx).audience()).expect("the audience's window").1;
        cx.read(|cx| view.read(cx).current().clone())
    }

    /// The page's box in the audience's window as the slide is drawn now, and its zoom.
    fn expected_box(&self, cx: &TestAppContext) -> (PaneBox, f64) {
        let canvas = self.canvas(cx);
        let slide = cx.read(|cx| canvas.read(cx).slide_bounds()).expect("the slide is drawn");
        let unit = f32::from(slide.size.width) / 1920.;
        let b = PaneBox { x: f32::from(slide.origin.x) + X * unit, y: f32::from(slide.origin.y) + Y * unit, w: W * unit, h: H * unit };
        (b, f64::from(b.w) / f64::from(W))
    }

    /// Where the slide's point `(x, y)` is in the audience's window.
    fn at(&self, cx: &TestAppContext, (x, y): (f32, f32)) -> Point<Pixels> {
        let canvas = self.canvas(cx);
        let slide = cx.read(|cx| canvas.read(cx).slide_bounds()).expect("the slide is drawn");
        let unit = f32::from(slide.size.width) / 1920.;
        slide.origin + point(px(x * unit), px(y * unit))
    }

    fn click_slide(&self, cx: &mut TestAppContext, slide_at: (f32, f32)) {
        let at = self.at(cx, slide_at);
        cx.update_window(self.audience, |_, window, cx| {
            window.render_frame(cx);
            let modifiers = Modifiers::default();
            window.dispatch_event(MouseMoveEvent { position: at, pressed_button: None, modifiers }.to_platform_input(), cx);
            window.dispatch_event(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false }.to_platform_input(), cx);
            window.dispatch_event(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }.to_platform_input(), cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.settle(cx);
    }

    fn key(&self, cx: &mut TestAppContext, keys: &str) {
        cx.simulate_keystrokes(self.audience, keys);
        cx.run_until_parked();
        self.settle(cx);
    }

    fn counter(&self, cx: &mut TestAppContext) -> String {
        cx.update_window(self.presenter, |_, window, cx| {
            window.render_frame(cx);
            window.find(COUNTER_ID).label().map(str::to_string).expect("a counter")
        })
        .unwrap()
    }

    /// What the boxes say in `window`.
    fn says(&self, cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<String> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            (0..8usize).filter_map(|n| window.try_find((WEB_SAYS_ID, n)).and_then(|says| says.label().map(str::to_string))).collect()
        })
        .unwrap()
    }

    fn has(&self, cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find((id, 0usize)).is_some()
        })
        .unwrap()
    }

    fn end(&self, cx: &mut TestAppContext) {
        self.show.update(cx, |show, cx| show.end(cx));
        cx.run_until_parked();
    }
}

fn set_up(cx: &mut TestAppContext) {
    // What the show starts is guarded by the app's own program, as in the app.
    stagepack_studio::live_web::use_guard_program(env!("CARGO_BIN_EXE_stagepack-studio").into());
    cx.update(|cx: &mut App| {
        gpui_kit::init(cx);
        workspace_view::bind_keys(cx);
    });
}

/// Starts a rehearsal of `source`, a talk in a folder of its own with no window: it runs nothing.
fn rehearse(cx: &mut TestAppContext, source: &str) -> Show {
    set_up(cx);
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("slides.md"), source).unwrap();
    let document = cx.new(|_| Document::open(folder.path(), Fonts::bundled_only()).unwrap());
    let fakes = Presentation::use_fake_surfaces();
    let show = cx.update(|cx| start_show(document, true, cx));
    show_of(cx, Some(folder), show, fakes)
}

fn show_of(cx: &mut TestAppContext, folder: Option<tempfile::TempDir>, show: Entity<Presentation>, fakes: FakeSurfaces) -> Show {
    let (audience, presenter) = cx.read(|cx| {
        let show = show.read(cx);
        (show.audience().expect("its window").0, show.presenter().expect("its window").0)
    });
    let show = Show { _folder: folder, show, audience, presenter, fakes };
    show.settle(cx);
    show
}

/// A rehearsal started from the window of a talk in `typing`, which has the say over what runs.
fn rehearse_from(typing: &typing::Typing, cx: &mut TestAppContext, permissions: RunPermissions) -> Show {
    typing.view.update(cx, |view, _| view.set_run_permissions_for_test(permissions));
    let fakes = Presentation::use_fake_surfaces();
    typing.press(cx, "shift-f5");
    cx.run_until_parked();
    let show = typing.view.read_with(cx, |view, _| view.current_show()).expect("a show was started");
    show_of(cx, None, show, fakes)
}

fn loads(calls: &[SurfaceCall]) -> usize {
    calls.iter().filter(|call| matches!(call, SurfaceCall::Load(_))).count()
}

fn last_box(calls: &[SurfaceCall]) -> Option<(PaneBox, f64)> {
    calls.iter().rev().find_map(|call| match call {
        SurfaceCall::SetBox(b, zoom) => Some((*b, *zoom)),
        _ => None,
    })
}

fn same_box((a, za): (PaneBox, f64), (b, zb): (PaneBox, f64)) -> bool {
    (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01 && (a.w - b.w).abs() < 0.01 && (a.h - b.h).abs() < 0.01 && (za - zb).abs() < 1e-6
}

fn last_visible(calls: &[SurfaceCall]) -> Option<bool> {
    calls.iter().rev().find_map(|call| match call {
        SurfaceCall::SetVisible(on) => Some(*on),
        _ => None,
    })
}

#[gpui_kit::test]
fn a_page_shows_in_its_box_once_it_answers(cx: &mut TestAppContext) {
    let page = Server::start(|_| ok("a page"));
    let src = page.url("/");
    let show = rehearse(cx, &format!("{}\n\n---\n\n# Two\n", web(&format!("src=\"{src}\""))));
    show.until_shown(cx);
    let calls = show.first_calls();
    assert!(calls.contains(&SurfaceCall::Load(src.clone())), "{calls:?}");
    assert_eq!(loads(&calls), 1);
    let placed = last_box(&calls).expect("it was placed");
    assert!(same_box(placed, show.expected_box(cx)), "{placed:?} is not {:?}", show.expected_box(cx));
    assert_eq!(show.fakes.pages().len(), 1);
    show.end(cx);
}

#[gpui_kit::test]
fn the_page_hides_during_a_transition_and_comes_back(cx: &mut TestAppContext) {
    let page = Server::start(|_| ok("a page"));
    let tag = web(&format!("src=\"{}\"", page.url("/")));
    let source = format!("{tag}\n\n---\ntransition: fade\n---\n\n# Two\n\n---\ntransition: fade\n---\n\n{tag}\n");
    let show = rehearse(cx, &source);
    show.until_shown(cx);

    // On to the second slide: while it comes in, the page is hidden.
    show.key(cx, "right");
    assert_eq!(show.counter(cx), "2 / 3");
    assert_eq!(show.first_calls().last(), Some(&SurfaceCall::SetVisible(false)), "{:?}", show.first_calls());

    // Back, at once: the page shows again, as it was, never loaded again.
    show.key(cx, "left");
    assert_eq!(show.counter(cx), "1 / 3");
    let calls = show.first_calls();
    assert_eq!(last_visible(&calls), Some(true), "{calls:?}");
    assert_eq!(loads(&calls), 1, "{calls:?}");

    // On to a slide with the page that comes in by a transition: it shows only once that's over.
    show.key(cx, "right");
    cx.executor().advance_clock(Duration::from_millis(600));
    show.settle(cx);
    show.key(cx, "right");
    assert_eq!(show.counter(cx), "3 / 3");
    let third = show.fakes.pages().get(1).map(|page| page.calls.borrow().clone()).unwrap_or_default();
    assert_ne!(last_visible(&third), Some(true), "not while the slide comes in: {third:?}");
    cx.executor().advance_clock(Duration::from_millis(600));
    show.settle(cx);
    let third = show.fakes.pages().get(1).map(|page| page.calls.borrow().clone()).expect("a view for the third slide's page");
    assert_eq!(last_visible(&third), Some(true), "{third:?}");
    assert_eq!(last_visible(&show.first_calls()), Some(false));
    show.end(cx);
}

#[gpui_kit::test]
fn the_page_follows_the_box_when_the_window_changes(cx: &mut TestAppContext) {
    let page = Server::start(|_| ok("a page"));
    let show = rehearse(cx, &format!("{}\n", web(&format!("src=\"{}\"", page.url("/")))));
    show.until_shown(cx);
    let before = show.expected_box(cx);
    // One frame after the change: the page is where the slide is drawn in that frame.
    VisualTestContext::from_window(show.audience, cx).simulate_resize(size(px(700.), px(500.)));
    let after = show.expected_box(cx);
    assert!(!same_box(before, after), "the window changed the slide's size");
    let placed = last_box(&show.first_calls()).expect("it was placed");
    assert!(same_box(placed, after), "{placed:?} is not {after:?}");

    // A window as wide, but shorter, has the slide at the same size, higher up: still one frame.
    VisualTestContext::from_window(show.audience, cx).simulate_resize(size(px(700.), px(450.)));
    let moved = show.expected_box(cx);
    assert!((moved.0.w - after.0.w).abs() < 0.01 && (moved.0.y - after.0.y).abs() > 1., "the slide moved without changing size: {after:?} {moved:?}");
    let placed = last_box(&show.first_calls()).expect("it was placed");
    assert!(same_box(placed, moved), "{placed:?} is not {moved:?}");
    show.end(cx);
}

#[gpui_kit::test]
fn starting_shows_the_still_with_starting(cx: &mut TestAppContext) {
    let show = rehearse(cx, &format!("{}\n", web(&format!("src=\"{}\"", nowhere()))));
    show.until(cx, 2, |_, _| false);
    assert!(show.fakes.pages().is_empty(), "no view is made for a page that doesn't answer");
    assert_eq!(show.says(cx, show.audience), vec![WEB_STARTING.to_string()]);
    assert_eq!(show.says(cx, show.presenter), vec![WEB_STARTING.to_string()]);
    show.end(cx);
}

#[gpui_kit::test]
fn a_press_in_the_box_gives_it_the_keys_and_outside_takes_them_back(cx: &mut TestAppContext) {
    let page = Server::start(|_| ok("a page"));
    let show = rehearse(cx, &format!("{}\n\n---\n\n# Two\n", web(&format!("src=\"{}\"", page.url("/")))));
    show.until_shown(cx);
    show.click_slide(cx, ON_IT);
    assert!(show.first_calls().contains(&SurfaceCall::Focus), "{:?}", show.first_calls());
    assert_eq!(show.counter(cx), "1 / 2", "a press on the page is no click of the show's");
    assert!(show.has(cx, show.audience, WEB_KEYS_FRAME_ID), "framed while it has the keys");
    assert!(show.has(cx, show.audience, WEB_HINT_ID));
    show.key(cx, "right");
    assert_eq!(show.counter(cx), "1 / 2", "the page has the keys");

    show.click_slide(cx, BESIDE_IT);
    assert_eq!(show.first_calls().last(), Some(&SurfaceCall::ReleaseFocus), "{:?}", show.first_calls());
    assert_eq!(show.counter(cx), "1 / 2", "the press that took the keys back is no click either");
    assert!(!show.has(cx, show.audience, WEB_KEYS_FRAME_ID));
    show.key(cx, "right");
    assert_eq!(show.counter(cx), "2 / 2");

    // The hint is for the first time only.
    show.key(cx, "left");
    show.click_slide(cx, ON_IT);
    assert!(show.has(cx, show.audience, WEB_KEYS_FRAME_ID));
    assert!(!show.has(cx, show.audience, WEB_HINT_ID), "{WEB_KEYS_HINT:?} shows once a show");
    show.end(cx);
}

#[gpui_kit::test]
fn the_presenter_window_says_live_on_the_audience_screen(cx: &mut TestAppContext) {
    let page = Server::start(|_| ok("a page"));
    let show = rehearse(cx, &format!("{}\n", web(&format!("src=\"{}\"", page.url("/")))));
    show.until_shown(cx);
    assert_eq!(show.says(cx, show.presenter), vec![WEB_LIVE_ELSEWHERE.to_string()]);
    assert!(show.says(cx, show.audience).is_empty(), "the live page says nothing over itself");
    assert_eq!(show.fakes.pages().len(), 1, "the presenter's window has no view of its own");
    show.end(cx);
}

/// What the button that keeps a picture says, if it's there.
fn picture_button(show: &Show, cx: &mut TestAppContext) -> Option<String> {
    cx.update_window(show.presenter, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(WEB_PICTURE_ID).and_then(|button| button.label().map(str::to_string))
    })
    .unwrap()
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn a_picture_of_the_page_is_kept_in_the_talk_as_one_step(cx: &mut TestAppContext) {
    let page = Server::start(|_| ok("a page"));
    set_up(cx);
    let scratch = tempfile::tempdir().unwrap();
    let source = format!("# One\n\n---\n\n{}\n\n---\n\n# Three\n", web(&format!("src=\"{}\"", page.url("/"))));
    let typing = typing::open(cx, &source);
    let show = rehearse_from(&typing, cx, RunPermissions::load(scratch.path().join("terminal-permissions.json")));
    assert_eq!(picture_button(&show, cx), None, "there's no page on this slide");
    show.key(cx, "right");
    show.until_shown(cx);
    assert_eq!(picture_button(&show, cx).as_deref(), Some(WEB_PICTURE_KEEP));

    click(cx, show.presenter, WEB_PICTURE_ID);
    assert!(show.first_calls().contains(&SurfaceCall::AskPicture), "{:?}", show.first_calls());
    assert_eq!(picture_button(&show, cx).as_deref(), Some(WEB_PICTURE_TAKING));
    assert_eq!(typing.source(cx), source, "nothing changes until it's there");

    // The picture comes with the show on another slide already: it's still that page's.
    show.key(cx, "right");
    *show.fakes.pages()[0].picture.borrow_mut() = PagePicture::Ready { w: 2, h: 1, rgba: vec![255, 0, 0, 255, 0, 0, 255, 255] };
    assert!(show.until(cx, 5, |_, cx| typing.source(cx) != source), "the picture is put in the talk");
    let kept = typing.source(cx);
    assert!(kept.contains("poster=\"assets/web-page.png\""), "{kept}");
    show.key(cx, "left");
    assert_eq!(picture_button(&show, cx).as_deref(), Some(WEB_PICTURE_KEPT));
    assert_eq!(loads(&show.first_calls()), 1, "the page went on as it was: {:?}", show.first_calls());
    show.end(cx);

    // It's the picture taken, and saved with the talk.
    typing.press(cx, "ctrl-s");
    let png = typing.file.parent().unwrap().join("assets/web-page.png");
    assert!(show.until_saved(cx, &png), "saved as {}", png.display());
    let picture = image::open(&png).unwrap().to_rgb8();
    assert_eq!(picture.dimensions(), (2, 1));
    assert_eq!(picture.into_raw(), [255, 0, 0, 0, 0, 255]);

    typing.press(cx, "ctrl-z");
    assert_eq!(typing.source(cx), source, "one step takes it back");
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn a_picture_that_does_not_come_says_so_and_can_be_tried_again(cx: &mut TestAppContext) {
    let page = Server::start(|_| ok("a page"));
    let show = rehearse(cx, &format!("{}\n", web(&format!("src=\"{}\"", page.url("/")))));
    show.until_shown(cx);
    click(cx, show.presenter, WEB_PICTURE_ID);
    // The engine never answers.
    assert!(show.until(cx, 10, |show, cx| picture_button(show, cx).as_deref() == Some(WEB_PICTURE_FAILED)), "it's given up");
    click(cx, show.presenter, WEB_PICTURE_ID);
    assert_eq!(picture_button(&show, cx).as_deref(), Some(WEB_PICTURE_TAKING));
    assert_eq!(show.counter(cx), "1 / 1");
    show.end(cx);
}

/// How many times the talk's `stop` wrote its line.
fn marker_lines(folder: &Path) -> usize {
    std::fs::read_to_string(folder.join("stopped.txt")).map_or(0, |text| text.lines().count())
}

/// The processes whose command line starts with `needle`, which aren't gone.
fn processes_with(needle: &str) -> Vec<u32> {
    let Ok(listing) = std::fs::read_dir("/proc") else { return Vec::new() };
    listing
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let line = std::fs::read(entry.path().join("cmdline")).ok()?;
            if !String::from_utf8_lossy(&line).replace('\0', " ").starts_with(needle) {
                return None;
            }
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            let state = stat.rsplit(')').next()?.trim_start().chars().next()?;
            (state != 'Z').then_some(pid)
        })
        .collect()
}

fn dialog_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(RUN_ASK_ID).is_some()
    })
    .unwrap_or(false)
}

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn ending_the_show_drops_every_surface_and_ends_runs(cx: &mut TestAppContext) {
    set_up(cx);
    let scratch = tempfile::tempdir().unwrap();
    // The page answers once its run has started: before, the server closes every connection.
    let folder: Arc<Mutex<Option<PathBuf>>> = Arc::default();
    let looked = folder.clone();
    let page = Server::start(move |_| {
        let up = looked.lock().unwrap().as_ref().is_some_and(|folder: &PathBuf| folder.join("up.txt").exists());
        if up { ok("a page") } else { Reply::Close }
    });
    let source = format!(
        "{}\n",
        web(&format!("src=\"{}\" run='sh -c \"touch up.txt; exec sleep 31611\"' stop='sh -c \"echo stopped >> stopped.txt\"'", page.url("/")))
    );
    let typing = typing::open(cx, &source);
    let talk = typing.file.parent().unwrap().to_path_buf();
    *folder.lock().unwrap() = Some(talk.clone());
    let show = rehearse_from(&typing, cx, RunPermissions::load(scratch.path().join("terminal-permissions.json")));
    assert!(show.until(cx, 5, |show, cx| dialog_open(cx, show.presenter)), "the show asks");
    click(cx, show.presenter, RUN_YES_ID);
    show.until_shown(cx);
    assert_eq!(processes_with("sleep 31611").len(), 1);

    show.end(cx);
    assert_eq!(show.first_calls().last(), Some(&SurfaceCall::Closed), "{:?}", show.first_calls());
    assert!(show.fakes.pages().iter().all(|page| page.calls.borrow().last() == Some(&SurfaceCall::Closed)));
    // What served it is ended off the window's thread: the run, and then its stop.
    let end = Instant::now() + Duration::from_secs(20);
    while (marker_lines(&talk) == 0 || !processes_with("sleep 31611").is_empty()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(marker_lines(&talk), 1, "the stop ran once");
    assert!(processes_with("sleep 31611").is_empty(), "the run was ended");
}

#[gpui_kit::test]
fn asked_once_at_show_start(cx: &mut TestAppContext) {
    set_up(cx);
    let scratch = tempfile::tempdir().unwrap();
    let source = format!(
        "{}\n\n---\n\n{}\n",
        web(&format!("src=\"{}\" run='sh -c \"sleep 31621\"'", nowhere())),
        web(&format!("src=\"{}\" run='sh -c \"sleep 31622\"'", nowhere())),
    );
    let typing = typing::open(cx, &source);
    let show = rehearse_from(&typing, cx, RunPermissions::load(scratch.path().join("terminal-permissions.json")));
    assert!(show.until(cx, 5, |show, cx| dialog_open(cx, show.presenter)), "the show asks in the presenter's window");
    assert!(!dialog_open(cx, show.audience), "and only there");
    let lines: Vec<String> = cx
        .update_window(show.presenter, |_, window, cx| {
            window.render_frame(cx);
            (0..20usize).filter_map(|n| window.try_find((RUN_LINE_ID, n)).and_then(|line| line.label().map(str::to_string))).collect()
        })
        .unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().all(|line| line.starts_with("Runs ")), "{lines:?}");
    assert_eq!(show.counter(cx), "1 / 2", "before the first slide is left");
    // The show goes on meanwhile: the boxes say they're starting.
    assert_eq!(show.says(cx, show.audience), vec![WEB_STARTING.to_string()]);
    click(cx, show.presenter, RUN_NO_ID);
    show.settle(cx);
    assert!(!dialog_open(cx, show.presenter));
    show.end(cx);
    assert!(processes_with("sh -c sleep 3162").is_empty() && processes_with("sleep 3162").is_empty(), "nothing was started");
}

/// A talk in its own window whose one page answers once its run has started, and whose stop writes
/// `stopped.txt`; started, said yes to, and shown. `tag` is the number its sleep is told by.
fn served_and_shown(cx: &mut TestAppContext, scratch: &Path, tag: u32) -> (typing::Typing, Show, PathBuf, Server) {
    set_up(cx);
    let folder: Arc<Mutex<Option<PathBuf>>> = Arc::default();
    let looked = folder.clone();
    let page = Server::start(move |_| {
        let up = looked.lock().unwrap().as_ref().is_some_and(|folder: &PathBuf| folder.join("up.txt").exists());
        if up { ok("a page") } else { Reply::Close }
    });
    let source = format!(
        "{}\n",
        web(&format!("src=\"{}\" run='sh -c \"touch up.txt; exec sleep {tag}\"' stop='sh -c \"sleep 1; echo stopped >> stopped.txt\"'", page.url("/")))
    );
    let typing = typing::open(cx, &source);
    let talk = typing.file.parent().unwrap().to_path_buf();
    *folder.lock().unwrap() = Some(talk.clone());
    let show = rehearse_from(&typing, cx, RunPermissions::load(scratch.join("terminal-permissions.json")));
    assert!(show.until(cx, 5, |show, cx| dialog_open(cx, show.presenter)), "the show asks");
    click(cx, show.presenter, RUN_YES_ID);
    show.until_shown(cx);
    (typing, show, talk, page)
}

#[gpui_kit::test]
fn the_end_of_the_program_waits_for_the_pages_to_stop(cx: &mut TestAppContext) {
    let scratch = tempfile::tempdir().unwrap();
    let (_typing, show, talk, _page) = served_and_shown(cx, scratch.path(), 31641);
    assert_eq!(processes_with("sleep 31641").len(), 1);
    show.end(cx);
    // What the program does once its windows are gone: its stop, which takes a second, has run.
    wait_pages_ended();
    assert_eq!(marker_lines(&talk), 1, "the stop ran before the program ended");
    assert!(processes_with("sleep 31641").is_empty(), "the run was ended");
}

#[gpui_kit::test]
fn quitting_during_the_show_still_stops_its_pages(cx: &mut TestAppContext) {
    let scratch = tempfile::tempdir().unwrap();
    let (_typing, _show, talk, _page) = served_and_shown(cx, scratch.path(), 31642);
    cx.update(|cx| cx.shutdown());
    cx.run_until_parked();
    wait_pages_ended();
    assert_eq!(marker_lines(&talk), 1, "the stop ran before the program ended");
    assert!(processes_with("sleep 31642").is_empty(), "the run was ended");
}

#[gpui_kit::test]
fn the_page_question_is_asked_again_if_it_could_not_be_put(cx: &mut TestAppContext) {
    set_up(cx);
    let scratch = tempfile::tempdir().unwrap();
    let source = format!("{}\n", web(&format!("src=\"{}\" run='sh -c \"sleep 31651\"'", nowhere())));
    let typing = typing::open(cx, &source);
    // As when another question is open in the presenter's window as the show starts.
    Presentation::refuse_next_page_question();
    let show = rehearse_from(&typing, cx, RunPermissions::load(scratch.path().join("terminal-permissions.json")));
    assert!(!dialog_open(cx, show.presenter), "the first time, it couldn't be put");
    assert!(show.until(cx, 5, |show, cx| dialog_open(cx, show.presenter)), "it's put again");
    let lines: Vec<String> = cx
        .update_window(show.presenter, |_, window, cx| {
            window.render_frame(cx);
            (0..20usize).filter_map(|n| window.try_find((RUN_LINE_ID, n)).and_then(|line| line.label().map(str::to_string))).collect()
        })
        .unwrap();
    assert!(lines.len() == 1 && lines[0].contains("sleep 31651"), "{lines:?}");
    click(cx, show.presenter, RUN_YES_ID);
    assert!(show.until(cx, 5, |_, _| processes_with("sleep 31651").len() == 1), "the page began, and its run started");
    assert!(!dialog_open(cx, show.presenter), "and it's asked no more");
    show.end(cx);
    wait_pages_ended();
    assert!(processes_with("sleep 31651").is_empty());
}

#[gpui_kit::test]
fn a_show_started_while_the_last_one_ends_waits_for_its_stop(cx: &mut TestAppContext) {
    set_up(cx);
    let scratch = tempfile::tempdir().unwrap();
    let folder: Arc<Mutex<Option<PathBuf>>> = Arc::default();
    let looked = folder.clone();
    let page = Server::start(move |_| {
        let up = looked.lock().unwrap().as_ref().is_some_and(|folder: &PathBuf| folder.join("up.txt").exists());
        if up { ok("a page") } else { Reply::Close }
    });
    // The stop is slow, and only at its end is the page down, as `docker compose down` is.
    let source = format!(
        "{}\n",
        web(&format!(
            "src=\"{}\" run='sh -c \"touch up.txt; exec sleep 31661\"' stop='sh -c \"sleep 2; rm -f up.txt; echo stopped >> stopped.txt\"'",
            page.url("/")
        ))
    );
    let typing = typing::open(cx, &source);
    let talk = typing.file.parent().unwrap().to_path_buf();
    *folder.lock().unwrap() = Some(talk.clone());
    let first = rehearse_from(&typing, cx, RunPermissions::load(scratch.path().join("terminal-permissions.json")));
    assert!(first.until(cx, 5, |show, cx| dialog_open(cx, show.presenter)), "the show asks");
    click(cx, first.presenter, RUN_YES_ID);
    first.until_shown(cx);
    assert_eq!(processes_with("sleep 31661").len(), 1);

    // Ended, and started again at once: the first show's stop is still running.
    first.end(cx);
    let second = rehearse_from(&typing, cx, RunPermissions::load(scratch.path().join("terminal-permissions.json")));
    assert_eq!(marker_lines(&talk), 0, "the first show's stop hasn't finished yet");
    assert_eq!(second.says(cx, second.audience), vec![WEB_STARTING.to_string()]);
    // The second show starts its own run, once the first show's stop is done.
    assert!(second.until(cx, 15, |_, _| processes_with("sleep 31661").len() == 1), "the second show started its run");
    assert_eq!(marker_lines(&talk), 1, "after the first show's stop");
    second.until_shown(cx);
    // And it's the second show's to stop.
    second.end(cx);
    wait_pages_ended();
    assert_eq!(marker_lines(&talk), 2, "the second show ran its stop");
    assert!(processes_with("sleep 31661").is_empty(), "the run was ended");
}
