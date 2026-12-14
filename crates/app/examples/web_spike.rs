//! The hand check for a live web page in a gpui-kit window: one window with a page over its middle,
//! moved every 2 seconds and hidden or shown every 5. Every 14 seconds the page is closed at 12 s
//! and opened again, blank and fresh, at 14 s. Closes take turns: the first with the page settled,
//! the next just after it was told to load again (so the close lands while a load is under way),
//! and so on; each is said on stderr. Click in the page and type to check it takes the keys; click
//! outside it to give them back. The line at the top says what the app thinks.
//!
//! The engine is a library of its own, built first:
//!
//!   scripts/cargo-safe.sh build -p stagepack-web-view
//!   scripts/cargo-safe.sh run -p stagepack-studio --example web_spike -- http://127.0.0.1:8000/
//!
//! With no address it opens http://127.0.0.1:8765/.

use std::time::{Duration, Instant};

use gpui_kit::{
    AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Render, Styled as _, Window,
    WindowBounds, WindowOptions, div, px, rgb, size,
};
use stagepack_studio::web_view::{self, PaneBox, WebSurface, open_surface, zoom_for};

/// How often GTK's events are run.
const TICK: Duration = Duration::from_millis(8);
const MOVE_EVERY: Duration = Duration::from_secs(2);
const TOGGLE_EVERY: Duration = Duration::from_secs(5);
/// The page is closed for the last 2 seconds of every 14.
const CYCLE: Duration = Duration::from_secs(14);
const CLOSE_AT: Duration = Duration::from_secs(12);
/// On every other cycle the page is told to load again this long before it is closed.
const RELOAD_BEFORE_CLOSE: Duration = Duration::from_millis(30);
/// The page lays out as if it were this wide, and is zoomed to its box.
const PAGE_UNITS_W: f32 = 800.0;

const BOXES: [PaneBox; 3] = [
    PaneBox { x: 200.0, y: 150.0, w: 600.0, h: 400.0 },
    PaneBox { x: 280.0, y: 200.0, w: 600.0, h: 400.0 },
    PaneBox { x: 120.0, y: 100.0, w: 600.0, h: 400.0 },
];

struct Spike {
    url: String,
    surface: Option<Box<dyn WebSurface>>,
    /// Why there's no page, when it couldn't be opened; it isn't tried again.
    failed: Option<String>,
    /// How many times the page has been opened.
    opened: usize,
    /// Whether the page was told to load again just before this cycle's close.
    reloaded: bool,
    place: usize,
    shown: bool,
    /// Whether the page had the keys at the last look.
    keys: bool,
    /// The page's session data, removed when the spike ends.
    data: tempfile::TempDir,
}

impl Spike {
    fn new(url: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            // `pump` runs before anything is opened too: it does nothing until the engine loads.
            let started = Instant::now();
            let (mut moved, mut toggled) = (Duration::ZERO, Duration::ZERO);
            loop {
                cx.background_executor().timer(TICK).await;
                web_view::pump();
                let now = started.elapsed();
                let alive = this.update_in(cx, |this, window, cx| {
                    let in_cycle = now.as_millis() % CYCLE.as_millis();
                    let mid_load = (now.as_millis() / CYCLE.as_millis()) % 2 == 1;
                    let closed_now = in_cycle >= CLOSE_AT.as_millis();
                    let reload_now = in_cycle >= (CLOSE_AT - RELOAD_BEFORE_CLOSE).as_millis();
                    if mid_load && reload_now && !closed_now && !this.reloaded {
                        this.reloaded = true;
                        if let Some(surface) = &mut this.surface {
                            surface.load(&this.url);
                        }
                    }
                    if closed_now && this.surface.is_some() {
                        let how = if this.reloaded { "while a load is under way" } else { "with the page settled" };
                        eprintln!("web_spike: {:.1} s: closing the page {how}", now.as_secs_f64());
                        // Dropping it closes it: its window must leave the screen, keys and all.
                        this.surface = None;
                        this.reloaded = false;
                        cx.notify();
                    } else if !closed_now && this.surface.is_none() && this.failed.is_none() {
                        this.open(window);
                        cx.notify();
                    }
                    if now - moved >= MOVE_EVERY {
                        moved = now;
                        this.place = (this.place + 1) % BOXES.len();
                        let b = BOXES[this.place];
                        if let Some(surface) = &mut this.surface {
                            surface.set_box(b, zoom_for(b.w, PAGE_UNITS_W));
                        }
                    }
                    if now - toggled >= TOGGLE_EVERY {
                        toggled = now;
                        this.shown = !this.shown;
                        let shown = this.shown;
                        if let Some(surface) = &mut this.surface {
                            surface.set_visible(shown);
                        }
                    }
                    let keys = this.surface.as_ref().is_some_and(|s| s.has_focus());
                    if keys != this.keys || now == moved || now == toggled {
                        this.keys = keys;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        Spike {
            url,
            surface: None,
            failed: None,
            opened: 0,
            reloaded: false,
            place: 0,
            shown: true,
            keys: false,
            data: tempfile::tempdir().expect("a folder for the page's data"),
        }
    }

    fn open(&mut self, window: &Window) {
        let b = BOXES[self.place];
        match open_surface(window, self.data.path(), b, zoom_for(b.w, PAGE_UNITS_W)) {
            Ok(mut surface) => {
                surface.set_visible(self.shown);
                surface.load(&self.url);
                self.surface = Some(surface);
                self.opened += 1;
            }
            Err(e) => {
                eprintln!("web_spike: no web view: {e:?}");
                self.failed = Some(format!("no web view: {e:?}"));
            }
        }
    }
}

impl Render for Spike {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = match (&self.surface, &self.failed) {
            (_, Some(failed)) => failed.clone(),
            (None, None) => format!("{}  ·  closed (opened {} times)", self.url, self.opened),
            (Some(_), None) => format!(
                "{}  ·  opened {} times  ·  box {} of 3  ·  {}  ·  page has the keys: {}",
                self.url,
                self.opened,
                self.place + 1,
                if self.shown { "shown" } else { "hidden" },
                if self.keys { "yes" } else { "no" },
            ),
        };
        let b = BOXES[self.place];
        div()
            .size_full()
            .bg(rgb(0x1e2a38))
            .text_color(rgb(0xffffff))
            // A click outside the page (GPUI never sees clicks in it) gives the keys back.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    if let Some(surface) = &mut this.surface {
                        surface.release_focus();
                    }
                }),
            )
            .child(div().p_3().child(line))
            // Where the page should be: its outline shows when the page is hidden.
            .child(
                div()
                    .absolute()
                    .left(px(b.x))
                    .top(px(b.y))
                    .w(px(b.w))
                    .h(px(b.h))
                    .border_2()
                    .border_color(rgb(0xf0a030)),
            )
    }
}

fn main() {
    let url = std::env::args().nth(1).unwrap_or_else(|| "http://127.0.0.1:8765/".into());
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1000.), px(700.)), cx))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Spike::new(url, window, cx)))
            .expect("open the window");
    });
}
