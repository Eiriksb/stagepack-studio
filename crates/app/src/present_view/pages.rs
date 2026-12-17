//! A show's live web pages (`<Web>`). What serves them is started once, at the start of the show,
//! after the owner's yes, asked in one question that doesn't hold the show up. Each page gets a
//! native view the first time its slide shows it, kept with its state until the show ends.
//!
//! A view floats over everything the window draws. So it shows only while its slide is still and
//! on screen, its click has come, nothing is over it (a transition, a question) and its page
//! answers; the rest of the time it's hidden, and the box shows its still with what the page is
//! doing written over it.
//!
//! Ending what the pages ran can take seconds (a `stop` is given ten), so it's done on a thread of
//! its own, never in a frame.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::*;
use gpui_kit::component::WindowExt as _;
use slides_engine::{Rect, WebLayer};

use super::{Presentation, dialog_in};
use crate::interactive::{InteractiveKind, InteractiveThing};
use crate::live_terminal::{RunAnswer, RunPermissions, SessionYes, ask_web_to_run};
use crate::live_web::{PageState, WebRuns};
use crate::slide_canvas::{KEYS_FRAME_WIDTH, SLIDE_WIDTH, SlideCanvas};
use crate::web_view::{self, PagePicture, PaneBox, WebSurface, WebViewError, zoom_for};

/// What a page's box says while it waits for its page to answer.
pub const WEB_STARTING: &str = "Starting…";
/// What a page's box says on a Linux computer that can't show web pages.
pub const WEB_NO_ENGINE: &str = "This computer can't show web pages: WebKitGTK 4.1 is missing. Install it with: sudo apt install libwebkit2gtk-4.1-0";
/// What a page's box says on a Windows computer that can't show web pages.
pub const WEB_NO_ENGINE_WINDOWS: &str = "This computer can't show web pages: the Microsoft Edge WebView2 Runtime is missing. Install it from Microsoft's WebView2 download page.";
/// What the presenter's copy of a live page's box says.
pub const WEB_LIVE_ELSEWHERE: &str = "Live on the audience screen";
/// The hint under a page the first time it takes the keys in a show.
pub const WEB_KEYS_HINT: &str = "Click outside the page to get the show's keys back.";

/// The words over a page's box, with what they say as their label: one per box that says anything.
pub const WEB_SAYS_ID: &str = "web-says";
/// The frame around a page that has the keys, in the talk's accent.
pub const WEB_KEYS_FRAME_ID: &str = "web-keys-frame";
/// [`WEB_KEYS_HINT`], under the page.
pub const WEB_HINT_ID: &str = "web-keys-hint";

/// The presenter's button, while rehearsing, that keeps a picture of the page on the slide.
pub const WEB_PICTURE_ID: &str = "web-picture";
/// What the button says: before, while the picture is taken, and once it's in the talk.
pub const WEB_PICTURE_KEEP: &str = "Keep a still picture";
pub const WEB_PICTURE_TAKING: &str = "Taking the picture…";
pub const WEB_PICTURE_KEPT: &str = "Still picture kept";
/// What the button says when the engine gave no picture; pressed again, it tries again.
pub const WEB_PICTURE_FAILED: &str = "No picture came: try again";

/// How long the engine is given to take a picture of a page.
const PICTURE_WAIT: Duration = Duration::from_secs(10);

/// How often what serves the pages is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How often the engine's events are run while a view is open: about a frame.
const PUMP_EVERY: Duration = Duration::from_millis(16);

/// What a page's box says when its page didn't answer within `secs`.
pub fn web_timed_out(src: &str, secs: u32) -> String {
    format!("The page at {src} didn't answer within {secs} seconds.")
}

/// What a page's box says when its view couldn't be made for `error`, on Windows if `windows`
/// and on Linux otherwise: a missing engine names what to install, and any other failure says why.
/// A window with no native handle (every test window) says nothing.
pub fn web_view_problem(error: &WebViewError, windows: bool) -> Option<String> {
    match error {
        WebViewError::NoEngine if windows => Some(WEB_NO_ENGINE_WINDOWS.to_string()),
        WebViewError::NoEngine => Some(WEB_NO_ENGINE.to_string()),
        WebViewError::Failed(why) => Some(format!("This computer couldn't open the web page: {why}")),
        WebViewError::NoWindowHandle => None,
    }
}

/// What a page's box says when its `run`, `command` as written, stopped with an error, with the
/// last line it printed on a line of its own.
pub fn web_failed(command: &str, last_line: Option<&str>) -> String {
    match last_line {
        Some(line) => format!("{command} stopped with an error.\n{line}"),
        None => format!("{command} stopped with an error."),
    }
}

/// One page's view, by its slide and layer: made the first time its slide shows it, and kept until
/// the show ends.
#[derive(Default)]
pub(crate) struct PageSlot {
    surface: Option<Box<dyn WebSurface>>,
    /// Whether its address has been opened in it: once, on the first frame it shows.
    loaded: bool,
    /// Why no view could be made, once one was tried; it isn't tried again.
    error: Option<WebViewError>,
    /// The address it's for: a talk changed under the show may put another page in its place.
    src: String,
    shown: bool,
    placed: Option<(PaneBox, f64)>,
}

impl PageSlot {
    fn has_keys(&self) -> bool {
        self.shown && self.surface.as_ref().is_some_and(|surface| surface.has_focus())
    }
}

/// Where the hint about the keys is, in a show: it's shown the first time a page takes them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hint {
    NotYet,
    Showing,
    Done,
}

/// How the pictures last asked for, of the pages of one slide, are getting on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keeping {
    Taking,
    Kept,
    Failed,
}

/// The pictures asked for of the pages of the talk's slide `slide`.
struct Pictures {
    slide: usize,
    since: Instant,
    /// The layers, with their addresses, whose pictures the engine is still taking.
    waiting: Vec<(usize, String)>,
    /// How many are there and being written as files.
    writing: usize,
    failed: bool,
}

impl Pictures {
    fn now(&self) -> Keeping {
        if !self.waiting.is_empty() || self.writing > 0 {
            Keeping::Taking
        } else if self.failed {
            Keeping::Failed
        } else {
            Keeping::Kept
        }
    }
}

/// A page's picture as the engine gave it.
struct Taken {
    slide: usize,
    layer: usize,
    src: String,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

/// A show's web pages: what serves them, and their views.
pub(crate) struct ShowPages {
    web: Option<WebRuns>,
    pages: HashMap<(usize, usize), PageSlot>,
    /// The talk's slide the audience's window last placed pages for.
    here: Option<usize>,
    /// What the boxes showed, and whether a page had the keys, at the last look.
    seen: Vec<PageState>,
    held: bool,
    hint: Hint,
    /// The folder the pages keep their session data in, made with the first view.
    data: Option<PathBuf>,
    /// Whether there's a question about what serves the pages still to be put: one that couldn't
    /// be, as another was open, is put again.
    question_due: bool,
    /// Whether the pages are answered for, and wait to begin until the pages of the shows ended
    /// before have ended: a service the last show is still stopping isn't this show's "already up".
    begin_due: bool,
    pictures: Option<Pictures>,
    looking: Option<Task<()>>,
    #[cfg(feature = "test-hooks")]
    fakes: Option<FakeSurfaces>,
}

impl ShowPages {
    pub(crate) fn new() -> Self {
        ShowPages {
            web: None,
            pages: HashMap::new(),
            here: None,
            seen: Vec::new(),
            held: false,
            hint: Hint::NotYet,
            data: None,
            question_due: false,
            begin_due: false,
            pictures: None,
            looking: None,
            #[cfg(feature = "test-hooks")]
            fakes: NEXT_FAKES.with(|next| next.borrow_mut().take()),
        }
    }

    /// Whether the talk has any web page.
    fn any(&self) -> bool {
        self.web.is_some()
    }

    fn state_of(&self, src: &str) -> PageState {
        self.web.as_ref().map_or(PageState::Card, |web| web.state_of(src))
    }

    /// Runs the engine's events, and looks at what serves the pages at `now`. Says whether what
    /// the windows show of them changed.
    fn look(&mut self, now: Instant) -> bool {
        web_view::pump();
        let Some(web) = &mut self.web else { return false };
        web.step(now);
        let states = web.states();
        let held = self.keys_held();
        let changed = states != self.seen || held != self.held;
        self.seen = states;
        self.note_keys(held);
        changed
    }

    fn note_keys(&mut self, held: bool) {
        self.held = held;
        self.hint = match (self.hint, held) {
            (Hint::NotYet, true) => Hint::Showing,
            (Hint::Showing, false) => Hint::Done,
            (hint, _) => hint,
        };
    }

    /// Whether a page has the keys: then none of the show's keys apply.
    pub(crate) fn keys_held(&self) -> bool {
        self.pages.values().any(PageSlot::has_keys)
    }

    /// Whether the page of layer `layer`, on the slide placed last, shows: only then does a press
    /// on it give it the keys.
    pub(crate) fn shows(&self, layer: usize) -> bool {
        self.here.and_then(|slide| self.pages.get(&(slide, layer))).is_some_and(|slot| slot.shown && slot.surface.is_some())
    }

    /// Asks for a picture of every page that shows on the slide placed last.
    fn ask_pictures(&mut self, now: Instant) {
        let Some(slide) = self.here else { return };
        let (mut waiting, mut failed) = (Vec::new(), false);
        for (key, slot) in &mut self.pages {
            let Some(surface) = slot.surface.as_mut().filter(|_| key.0 == slide && slot.shown) else { continue };
            if surface.ask_picture() {
                waiting.push((key.1, slot.src.clone()));
            } else {
                failed = true;
            }
        }
        if failed || !waiting.is_empty() {
            self.pictures = Some(Pictures { slide, since: now, waiting, writing: 0, failed });
        }
    }

    /// The pictures that have come since the last look. Any that didn't, or not in time, are given
    /// up. Says whether what the button says may have changed.
    fn pictures_taken(&mut self, now: Instant) -> (Vec<Taken>, bool) {
        let Some(pictures) = self.pictures.as_mut().filter(|pictures| !pictures.waiting.is_empty()) else { return (Vec::new(), false) };
        let before = pictures.waiting.len();
        let late = now.saturating_duration_since(pictures.since) >= PICTURE_WAIT;
        let mut taken = Vec::new();
        for (layer, src) in std::mem::take(&mut pictures.waiting) {
            let slot = self.pages.get_mut(&(pictures.slide, layer)).filter(|slot| slot.src == src);
            match slot.and_then(|slot| slot.surface.as_mut()).map_or(PagePicture::None, |surface| surface.picture()) {
                PagePicture::Waiting if !late => pictures.waiting.push((layer, src)),
                PagePicture::Waiting | PagePicture::None => pictures.failed = true,
                PagePicture::Ready { w, h, rgba } => {
                    pictures.writing += 1;
                    taken.push(Taken { slide: pictures.slide, layer, src, w, h, rgba });
                }
            }
        }
        let changed = pictures.waiting.len() != before;
        (taken, changed)
    }

    /// What the button that keeps a picture says now, and whether it can be pressed: `None` when no
    /// page shows on the slide, or none can be taken on this computer.
    fn picture_button(&self) -> Option<(&'static str, bool)> {
        let here = self.here?;
        let showing = self.pages.iter().any(|(key, slot)| key.0 == here && slot.shown && slot.surface.is_some());
        if !web_view::TAKES_PICTURES || !showing {
            return None;
        }
        Some(match self.pictures.as_ref().map(|pictures| (pictures.slide == here, pictures.now())) {
            // One at a time, wherever it's of.
            Some((_, Keeping::Taking)) => (WEB_PICTURE_TAKING, false),
            Some((true, Keeping::Kept)) => (WEB_PICTURE_KEPT, true),
            Some((true, Keeping::Failed)) => (WEB_PICTURE_FAILED, true),
            _ => (WEB_PICTURE_KEEP, true),
        })
    }

    /// Gives the page of layer `layer`, on the slide placed last, the keys, if it shows.
    fn take_keys(&mut self, layer: usize) -> bool {
        let Some(slot) = self.here.and_then(|slide| self.pages.get_mut(&(slide, layer))) else { return false };
        let Some(surface) = slot.surface.as_mut().filter(|_| slot.shown) else { return false };
        surface.focus();
        self.note_keys(true);
        true
    }

    /// Gives the show back the keys a page has. Says whether one had them.
    fn give_keys_back(&mut self) -> bool {
        let mut gave = false;
        for slot in self.pages.values_mut() {
            if let Some(surface) = slot.surface.as_mut().filter(|surface| surface.has_focus()) {
                surface.release_focus();
                gave = true;
            }
        }
        if gave {
            self.note_keys(false);
        }
        gave
    }

    /// Places the pages of the talk's slide `slide`, at click step `step`: `webs`, drawn with the
    /// slide at `bounds` in `window`. Each shows if `still` (nothing moves or covers the slide),
    /// its click has come and its page answers; every other page is hidden.
    fn place(&mut self, slide: usize, step: u32, webs: &[WebLayer], bounds: Option<Bounds<Pixels>>, still: bool, window: &Window) {
        self.here = Some(slide);
        for web in webs {
            let key = (slide, web.layer);
            let src = &web.on.src;
            if self.pages.get(&key).is_some_and(|slot| slot.src != *src) {
                self.pages.remove(&key);
            }
            let pane = bounds.map(|bounds| pane_box(bounds, web.on.rect));
            let show = still && !src.is_empty() && web.click.is_none_or(|click| click <= step) && self.state_of(src) == PageState::Up;
            let untried = self.pages.get(&key).is_none_or(|slot| slot.surface.is_none() && slot.error.is_none());
            let opened = match pane {
                Some((b, zoom)) if show && untried => Some(self.open(key, window, b, zoom)),
                _ => None,
            };
            let slot = self.pages.entry(key).or_insert_with(|| PageSlot { src: src.clone(), ..PageSlot::default() });
            match opened {
                Some(Ok(surface)) => slot.surface = Some(surface),
                Some(Err(error)) => {
                    // The box shows its still; what went wrong is for whoever looks.
                    if let WebViewError::Failed(why) = &error {
                        eprintln!("stagepack-studio: the web page at {src} can't be shown: {why}");
                    }
                    slot.error = Some(error);
                }
                None => {}
            }
            let Some(surface) = slot.surface.as_mut() else { continue };
            if let Some(placed) = pane
                && slot.placed != Some(placed)
            {
                surface.set_box(placed.0, placed.1);
                slot.placed = Some(placed);
            }
            if show && !slot.loaded {
                surface.load(src);
                slot.loaded = true;
            }
            if show != slot.shown {
                hide_or_show(surface.as_mut(), show);
                slot.shown = show;
            }
        }
        for (key, slot) in &mut self.pages {
            if slot.shown && !webs.iter().any(|web| (slide, web.layer) == *key) {
                if let Some(surface) = slot.surface.as_mut() {
                    hide_or_show(surface.as_mut(), false);
                }
                slot.shown = false;
            }
        }
        let held = self.keys_held();
        if held != self.held {
            self.note_keys(held);
        }
    }

    /// Makes the view of the page `key` over `b`, at `zoom`.
    fn open(&mut self, key: (usize, usize), window: &Window, b: PaneBox, zoom: f64) -> Result<Box<dyn WebSurface>, WebViewError> {
        #[cfg(feature = "test-hooks")]
        if let Some(fakes) = &self.fakes {
            return Ok(fakes.make(key));
        }
        let _ = key;
        let data = match &self.data {
            Some(data) => data.clone(),
            None => {
                let data = data_folder().map_err(|error| WebViewError::Failed(error.to_string()))?;
                self.data = Some(data.clone());
                data
            }
        };
        web_view::open_surface(window, &data, b, zoom)
    }

    /// What the boxes of `webs`, on the talk's slide `slide` at click step `step`, have over them:
    /// in the presenter's window, a page that's live says it's live on the audience's screen.
    fn boxes(&self, slide: usize, step: u32, webs: &[WebLayer], presenter: bool) -> Vec<BoxSays> {
        webs.iter()
            .filter(|web| web.click.is_none_or(|click| click <= step))
            .map(|web| {
                let slot = self.pages.get(&(slide, web.layer));
                // A view that couldn't be made says why, in both windows.
                let unshown = slot.and_then(|slot| slot.error.as_ref()).and_then(|error| web_view_problem(error, cfg!(windows)));
                let said = match self.state_of(&web.on.src) {
                    PageState::Starting => Some(WEB_STARTING.to_string()),
                    PageState::TimedOut { secs } => Some(web_timed_out(&web.on.src, secs)),
                    PageState::Failed { command, last_line } => Some(web_failed(&command, last_line.as_deref())),
                    PageState::Card => None,
                    PageState::Up if unshown.is_some() => unshown,
                    PageState::Up if presenter => Some(WEB_LIVE_ELSEWHERE.to_string()),
                    PageState::Up => None,
                };
                let keys = !presenter && slot.is_some_and(PageSlot::has_keys);
                BoxSays { rect: web.on.rect, said, keys, hint: keys && self.hint == Hint::Showing }
            })
            .collect()
    }

    /// Ends the show's pages, once: the views close now, here, and what served them is ended on a
    /// thread of its own, with the folder of their data.
    fn end(&mut self) {
        self.looking = None;
        self.pages.clear();
        let (web, data) = (self.web.take(), self.data.take());
        if web.is_none() && data.is_none() {
            return;
        }
        // Counted before it starts, so the program waits for it before it ends.
        *lock_ending() += 1;
        // Should the thread not start, the pages are ended here: waited for, but ended.
        let started = std::thread::Builder::new().name("web-pages-end".into()).spawn(move || {
            let _done = Ended;
            if let Some(mut web) = web {
                web.end();
            }
            if let Some(data) = data {
                let _ = std::fs::remove_dir_all(data);
            }
        });
        if started.is_err() {
            *lock_ending() -= 1;
        }
    }
}

impl Drop for ShowPages {
    /// A show that goes without being ended (the program quitting under it) still ends its pages.
    fn drop(&mut self) {
        self.end();
    }
}

/// How many shows' pages are still ending, and the signal that one has ended.
static ENDING: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
static ONE_ENDED: std::sync::Condvar = std::sync::Condvar::new();

fn lock_ending() -> std::sync::MutexGuard<'static, usize> {
    ENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Counts a show's pages as ended when dropped: when its thread is done, however it ends.
struct Ended;

impl Drop for Ended {
    fn drop(&mut self) {
        *lock_ending() -= 1;
        ONE_ENDED.notify_all();
    }
}

/// Whether what served the pages of a show ended before is still ending.
fn pages_ending() -> bool {
    *lock_ending() > 0
}

/// Waits for what served the pages of every show ended so far to end (each `run` ended, each
/// `stop` run): for once the windows are gone, before the program ends. It's bounded by how long
/// ending them may take.
pub fn wait_pages_ended() {
    let mut ending = lock_ending();
    while *ending > 0 {
        ending = ONE_ENDED.wait(ending).unwrap_or_else(|poisoned| poisoned.into_inner());
    }
}

/// Shows or hides a page's view; one hidden gives back the keys first.
fn hide_or_show(surface: &mut dyn WebSurface, show: bool) {
    if !show && surface.has_focus() {
        surface.release_focus();
    }
    surface.set_visible(show);
}

/// The box, in the window, of `rect` on the slide drawn at `slide`, and the zoom that lays its page
/// out at its size in slide units.
fn pane_box(slide: Bounds<Pixels>, rect: Rect) -> (PaneBox, f64) {
    let unit = f32::from(slide.size.width) / SLIDE_WIDTH;
    let b = PaneBox {
        x: f32::from(slide.origin.x) + rect.x * unit,
        y: f32::from(slide.origin.y) + rect.y * unit,
        w: rect.w * unit,
        h: rect.h * unit,
    };
    (b, zoom_for(b.w, rect.w))
}

/// A new empty folder of the app's own, for the pages of one show to keep their session data in.
fn data_folder() -> std::io::Result<PathBuf> {
    static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = MADE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let folder = std::env::temp_dir().join(format!("stagepack-pages-{}-{nanos}-{count}", std::process::id()));
    let mut builder = std::fs::DirBuilder::new();
    // What a page keeps (its cookies) is no one else's to read.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&folder)?;
    Ok(folder)
}

/// The picture of `w` by `h` pixels `rgba`, none of them see-through, as a PNG.
fn png_of(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut picture = slides_engine::Pixmap::new(w, h).filter(|picture| picture.data().len() == rgba.len()).ok_or("it came empty")?;
    picture.data_mut().copy_from_slice(rgba);
    picture.encode_png().map_err(|why| why.to_string())
}

/// What one page's box has over it.
struct BoxSays {
    rect: Rect,
    said: Option<String>,
    /// Whether the page has the keys, and the hint goes under it.
    keys: bool,
    hint: bool,
}

/// What the boxes say, a page that has the keys framed, and the hint, over the slide drawn on
/// `canvas`, in a show's window: the window's alone, and never in the slide's pictures.
fn draw_boxes(canvas: &SlideCanvas, boxes: Vec<BoxSays>, accent: Rgba) -> Vec<AnyElement> {
    let (Some(slide), Some(area)) = (canvas.slide_bounds(), canvas.area()) else { return Vec::new() };
    let unit = f32::from(slide.size.width) / SLIDE_WIDTH;
    let across = slide.origin - area.origin;
    let mut drawn = Vec::new();
    for (at, says) in boxes.into_iter().enumerate() {
        let rect = says.rect;
        let (left, top) = (across.x + px(rect.x * unit), across.y + px(rect.y * unit));
        let (w, h) = (px(rect.w * unit), px(rect.h * unit));
        if let Some(said) = says.said {
            let label = SharedString::from(said.clone());
            let lines = said.lines().map(|line| div().child(SharedString::from(line.to_string()))).collect::<Vec<_>>();
            drawn.push(
                div()
                    .id((WEB_SAYS_ID, at))
                    .test_support()
                    .aria_label(label)
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(w)
                    .h(h)
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(black().opacity(0.7))
                            .text_color(white())
                            .text_center()
                            .whitespace_normal()
                            .children(lines),
                    )
                    .into_any_element(),
            );
        }
        if says.keys {
            // Outside the box, as the page covers what's drawn in it.
            let frame = px(KEYS_FRAME_WIDTH);
            drawn.push(
                div()
                    .id((WEB_KEYS_FRAME_ID, at))
                    .test_support()
                    .absolute()
                    .left(left - frame)
                    .top(top - frame)
                    .w(w + frame * 2.)
                    .h(h + frame * 2.)
                    .border(frame)
                    .border_color(accent)
                    .into_any_element(),
            );
        }
        if says.hint {
            drawn.push(
                div()
                    .id((WEB_HINT_ID, at))
                    .test_support()
                    .aria_label(WEB_KEYS_HINT)
                    .absolute()
                    .left(left)
                    .top(top + h + px(KEYS_FRAME_WIDTH + 4.))
                    .px_1()
                    .bg(black().opacity(0.6))
                    .text_xs()
                    .text_color(white())
                    .child(WEB_KEYS_HINT)
                    .into_any_element(),
            );
        }
    }
    drawn
}

impl Presentation {
    /// Starts the talk's web pages, if it has any, once the show's windows are open: what serves
    /// them is asked about, in one question in the window the presenter looks at, and started
    /// after the answer. The show doesn't wait: meanwhile the pages say they're starting.
    pub(super) fn start_pages(&mut self, cx: &mut Context<Self>) {
        let Some(web) = self.document.update(cx, |document, _| document.web_runs()) else { return };
        self.pages.web = Some(web);
        self.pages.looking = Some(cx.spawn(async move |show, cx| {
            loop {
                let wait = if web_view::surfaces_open() { PUMP_EVERY } else { LOOK_EVERY };
                cx.background_executor().timer(wait).await;
                let going = show.update(cx, |show, cx| {
                    let now = cx.background_executor().now();
                    if show.pages.look(now) {
                        cx.notify();
                    }
                    show.take_in_pictures(now, cx);
                    // A question that couldn't be put is put once no other is open.
                    if show.pages.question_due && !show.ended && !show.ask_pending && !show.question_showing(cx) {
                        show.ask_pages(cx);
                    }
                    // Pages that wait for the last show's to end begin once they have.
                    if show.pages.begin_due && !show.ended && !pages_ending() {
                        show.begin_pages(cx);
                    }
                    !show.ended
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        }));
        self.ask_pages(cx);
    }

    /// Asks about what serves the pages, if anything is still to be asked, and otherwise starts
    /// them. A question that can't be put now, as another is open, stays due: the show's look
    /// puts it again once none is.
    fn ask_pages(&mut self, cx: &mut Context<Self>) {
        self.pages.question_due = false;
        let Some((workspace, _)) = self.owner.clone() else {
            // A show no window has the say over runs nothing; a page already up still shows.
            self.pages_answered(None, cx);
            return;
        };
        // Asked as it is now: a yes given meanwhile, to a terminal's same command, is kept.
        let question = workspace.update(cx, |workspace, _| workspace.with_run_yes(|yes, perms| self.pages.web.as_ref().and_then(|web| web.question(yes, perms))));
        let Ok(Some(question)) = question else {
            // Nothing to ask, or no window of the talk to ask for.
            self.pages_answered(None, cx);
            return;
        };
        self.pages.question_due = true;
        let show = cx.entity().downgrade();
        self.ask_in_window(cx, move |_, window, cx| {
            let answered = show.clone();
            let asked = !refused_for_test() && ask_web_to_run(window, cx, question, move |answer, _, cx| {
                answered.update(cx, |show, cx| show.pages_answered(Some(answer), cx)).ok();
            });
            if asked {
                show.update(cx, |show, _| show.pages.question_due = false).ok();
            }
        });
    }

    /// Whether a question is open in one of the show's windows.
    fn question_showing(&self, cx: &mut App) -> bool {
        self.windows().into_iter().flatten().any(|window| window.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false))
    }

    /// Ends the pages' views now, and what served them on a thread the program waits for, as the
    /// program quits under a show that's still on.
    pub(super) fn quitting(&mut self) {
        self.pages.end();
    }

    /// Takes in `answer` to the question about the pages, if there was one, and starts them: at
    /// once, or, while the pages of a show ended before are still ending, from the show's look once
    /// they have. Meanwhile the boxes say they're starting; no frame waits.
    fn pages_answered(&mut self, answer: Option<RunAnswer>, cx: &mut Context<Self>) {
        let Some(web) = self.pages.web.as_mut() else { return };
        let kept = match (answer, self.owner.clone()) {
            (Some(answer), Some((workspace, _))) => workspace.update(cx, |workspace, _| workspace.with_run_yes(|yes, perms| web.answered(answer, yes, perms))).unwrap_or(true),
            _ => true,
        };
        if !kept {
            self.tell("The permission couldn't be kept, so it's only for now.".to_string(), cx);
        }
        if pages_ending() {
            self.pages.begin_due = true;
        } else {
            self.begin_pages(cx);
        }
        cx.notify();
    }

    /// Begins the pages: each command's yes is looked at as it is now, and each page is checked.
    fn begin_pages(&mut self, cx: &mut Context<Self>) {
        self.pages.begin_due = false;
        let now = cx.background_executor().now();
        let Some(web) = self.pages.web.as_mut() else { return };
        match self.owner.clone() {
            Some((workspace, _)) => {
                let begun = workspace.update(cx, |workspace, _| workspace.with_run_yes(|yes, perms| web.begin(now, yes, perms)));
                if begun.is_err() {
                    // No window has the say any more: nothing runs; a page already up still shows.
                    web.begin(now, &SessionYes::new(), &RunPermissions::load(PathBuf::new()));
                }
            }
            None => web.begin(now, &SessionYes::new(), &RunPermissions::load(PathBuf::new())),
        }
        cx.notify();
    }

    /// The talk's slide the show is on, and its web pages as they are now.
    fn webs_here(&self, cx: &mut App) -> (usize, u32, Vec<WebLayer>) {
        let place = self.session.place();
        let moment = self.moment_at(place, self.time_at(cx.background_executor().now()));
        let (slide, webs) = self.document.update(cx, |document, _| {
            let slide = document.shown_slide(place.slide);
            (slide, document.web_layers_at(slide, moment))
        });
        (slide, place.step, webs)
    }

    /// Whether the talk has any web page.
    pub(super) fn has_pages(&self) -> bool {
        self.pages.any()
    }

    /// Places the pages of the slide the show is on, drawn at `bounds` in `window`, the audience's,
    /// in this frame: each shows while nothing moves on the slide or is over it (`covered`), and
    /// is hidden otherwise. The paint of every frame of that window calls this.
    pub(super) fn place_pages(&mut self, bounds: Option<Bounds<Pixels>>, covered: bool, window: &Window, cx: &mut Context<Self>) {
        if !self.pages.any() {
            return;
        }
        let now = cx.background_executor().now();
        let still = !self.ended && !covered && self.arrival_at(now).is_none() && self.reveal_at(now).is_none();
        let (slide, step, webs) = self.webs_here(cx);
        self.pages.place(slide, step, &webs, bounds, still, window);
    }

    /// What the boxes of the slide the show is on have over them, drawn over `canvas`: in the
    /// presenter's window, the boxes of pages live on the audience's screen say so.
    pub(super) fn page_boxes(&self, canvas: &Entity<SlideCanvas>, presenter: bool, cx: &mut App) -> Vec<AnyElement> {
        if !self.pages.any() {
            return Vec::new();
        }
        let (slide, step, webs) = self.webs_here(cx);
        let boxes = self.pages.boxes(slide, step, &webs, presenter);
        let accent = self.document.read(cx).theme().accent;
        let accent = Rgba { r: f32::from(accent.r) / 255., g: f32::from(accent.g) / 255., b: f32::from(accent.b) / 255., a: f32::from(accent.a) / 255. };
        draw_boxes(canvas.read(cx), boxes, accent)
    }

    /// What the button that keeps a picture of the page says, and whether it can be pressed, if
    /// it's to be there.
    pub(super) fn picture_button(&self) -> Option<(&'static str, bool)> {
        self.pages.picture_button().filter(|_| !self.ended)
    }

    /// The button pressed: a picture of each page that shows is asked for. The show's look takes it
    /// in once it's there.
    pub(super) fn keep_page_pictures(&mut self, cx: &mut Context<Self>) {
        if self.picture_button().is_some_and(|(_, ready)| ready) {
            self.pages.ask_pictures(cx.background_executor().now());
            cx.notify();
        }
    }

    /// Writes the pictures that have come as files, off the window's thread, and then puts each in
    /// the talk.
    fn take_in_pictures(&mut self, now: Instant, cx: &mut Context<Self>) {
        let (taken, changed) = self.pages.pictures_taken(now);
        for Taken { slide, layer, src, w, h, rgba } in taken {
            let written = cx.background_executor().spawn(async move { png_of(w, h, &rgba) });
            cx.spawn(async move |show, cx| {
                let written = written.await;
                show.update(cx, |show, cx| {
                    let kept = written.and_then(|png| show.keep_picture(slide, layer, &src, png, cx));
                    if let Some(pictures) = &mut show.pages.pictures {
                        pictures.writing = pictures.writing.saturating_sub(1);
                        pictures.failed |= kept.is_err();
                    }
                    show.tell(
                        match kept {
                            Ok(path) => format!("The picture of the page is in the talk as {path}."),
                            Err(why) => format!("The picture of the page couldn't be kept: {why}"),
                        },
                        cx,
                    );
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        if changed {
            cx.notify();
        }
    }

    /// Puts `png` in the talk as the still of the page at `src`, layer `layer` of the talk's slide
    /// `slide`, as one step Undo takes back. The talk may have changed since the picture was asked
    /// for: the page is looked for as it is now. Returns the picture's path.
    fn keep_picture(&mut self, slide: usize, layer: usize, src: &str, png: Vec<u8>, cx: &mut Context<Self>) -> Result<String, String> {
        let moment = self.moment_at(self.session.place(), 0.);
        let kept = self.document.update(cx, |document, cx| {
            let webs = document.web_layers_at(slide, moment);
            let source = webs.into_iter().find(|web| web.layer == layer && web.on.src == src).and_then(|web| web.source);
            let source = source.ok_or("the page isn't on its slide any more")?;
            let kept = document.keep_page_picture(slide, source, png).map_err(|why| why.to_string());
            cx.notify();
            kept
        });
        if kept.is_ok()
            && let Some((workspace, _)) = &self.owner
        {
            workspace.update(cx, |workspace, cx| workspace.edited_by_show(cx)).ok();
        }
        kept
    }

    /// Whether a page has the keys.
    pub(super) fn page_keys_held(&self) -> bool {
        self.pages.keys_held()
    }

    /// A press on the slide in the audience's window, on `hit`: on a page that shows, it gives the
    /// page the keys; anywhere else it takes back keys a page has. Says whether it did either.
    pub(super) fn press_for_page(&mut self, hit: Option<&InteractiveThing>, cx: &mut Context<Self>) -> bool {
        let done = match hit.map(|thing| &thing.kind) {
            Some(InteractiveKind::Web(layer)) => self.pages.take_keys(*layer),
            _ => self.pages.give_keys_back(),
        };
        if done {
            cx.notify();
        }
        done
    }

    /// Ends the show's pages: see [`ShowPages::end`].
    pub(super) fn end_pages(&mut self) {
        self.pages.end();
    }
}

/// Whether a question is open in a show's windows, as the audience's window looks.
pub(super) fn question_open(show: &Entity<Presentation>, window: &mut Window, cx: &mut App) -> bool {
    let windows = show.read(cx).windows();
    dialog_in(windows, window, cx)
}

/// The views a show makes for its pages in tests, in place of the engine's: each records what it
/// was asked to do, and has the keys when its test says so.
#[cfg(feature = "test-hooks")]
#[derive(Clone, Default)]
pub struct FakeSurfaces(std::rc::Rc<std::cell::RefCell<Vec<FakePage>>>);

/// One page's view in a test: the talk's slide and layer of its page, what it was asked, and
/// whether it has the keys.
#[cfg(feature = "test-hooks")]
#[derive(Clone)]
pub struct FakePage {
    pub slide: usize,
    pub layer: usize,
    pub calls: std::rc::Rc<std::cell::RefCell<Vec<web_view::SurfaceCall>>>,
    pub focused: std::rc::Rc<std::cell::Cell<bool>>,
    pub picture: std::rc::Rc<std::cell::RefCell<PagePicture>>,
}

#[cfg(feature = "test-hooks")]
impl FakeSurfaces {
    fn make(&self, (slide, layer): (usize, usize)) -> Box<dyn WebSurface> {
        let surface = web_view::FakeSurface::new();
        self.0.borrow_mut().push(FakePage { slide, layer, calls: surface.calls.clone(), focused: surface.focused.clone(), picture: surface.picture.clone() });
        Box::new(surface)
    }

    /// The views made so far, first to last.
    pub fn pages(&self) -> Vec<FakePage> {
        self.0.borrow().clone()
    }

    /// What the view of the page on the talk's slide `slide`, layer `layer`, was asked, if it was
    /// made.
    pub fn calls(&self, slide: usize, layer: usize) -> Vec<web_view::SurfaceCall> {
        self.0.borrow().iter().find(|page| page.slide == slide && page.layer == layer).map(|page| page.calls.borrow().clone()).unwrap_or_default()
    }
}

#[cfg(feature = "test-hooks")]
thread_local! {
    /// The fakes the next show on this thread makes its pages' views as.
    static NEXT_FAKES: std::cell::RefCell<Option<FakeSurfaces>> = const { std::cell::RefCell::new(None) };
}

#[cfg(feature = "test-hooks")]
thread_local! {
    /// Whether the next show's page question is to be refused once, as another question would.
    static REFUSE_NEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this page question is refused, for a test: once.
fn refused_for_test() -> bool {
    #[cfg(feature = "test-hooks")]
    return REFUSE_NEXT.with(|refuse| refuse.replace(false));
    #[cfg(not(feature = "test-hooks"))]
    false
}

#[cfg(feature = "test-hooks")]
impl Presentation {
    /// Has the next page question of a show on this thread be refused, once, as it is while
    /// another question is open.
    pub fn refuse_next_page_question() {
        REFUSE_NEXT.with(|refuse| refuse.set(true));
    }

    /// Has the next show started on this thread make its pages' views as [`FakeSurfaces`], which
    /// the test reads, in place of the engine's.
    pub fn use_fake_surfaces() -> FakeSurfaces {
        let fakes = FakeSurfaces::default();
        NEXT_FAKES.with(|next| *next.borrow_mut() = Some(fakes.clone()));
        fakes
    }
}

#[cfg(test)]
mod tests {
    use super::{WebViewError, web_view_problem};

    #[test]
    fn what_a_box_says_of_a_view_that_could_not_be_made_depends_on_the_computer() {
        let linux = web_view_problem(&WebViewError::NoEngine, false);
        assert_eq!(linux.as_deref(), Some("This computer can't show web pages: WebKitGTK 4.1 is missing. Install it with: sudo apt install libwebkit2gtk-4.1-0"));
        let windows = web_view_problem(&WebViewError::NoEngine, true);
        assert_eq!(
            windows.as_deref(),
            Some("This computer can't show web pages: the Microsoft Edge WebView2 Runtime is missing. Install it from Microsoft's WebView2 download page.")
        );
        for windows in [false, true] {
            let failed = web_view_problem(&WebViewError::Failed("the window isn't an X11 window".into()), windows);
            assert_eq!(failed.as_deref(), Some("This computer couldn't open the web page: the window isn't an X11 window"));
            assert_eq!(web_view_problem(&WebViewError::NoWindowHandle, windows), None);
        }
    }
}
