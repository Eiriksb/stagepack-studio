//! The hand check for a live web page in a gpui-kit window: one window with a page over its middle,
//! moved every 2 seconds and hidden or shown every 5. Click in the page and type to check it takes
//! the keys; the line at the top says whether the app thinks it has them.
//!
//!   scripts/cargo-safe.sh run -p stagepack-studio --example web_spike -- http://127.0.0.1:8000/
//!
//! With no address it opens http://127.0.0.1:8765/.

use std::time::{Duration, Instant};

use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Render, Styled as _, Window,
    WindowBounds, WindowOptions, div, px, rgb, size,
};
use stagepack_studio::web_view::{self, PaneBox, WebSurface, open_surface, zoom_for};

/// How often GTK's events are run.
const TICK: Duration = Duration::from_millis(8);
const MOVE_EVERY: Duration = Duration::from_secs(2);
const TOGGLE_EVERY: Duration = Duration::from_secs(5);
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
    status: String,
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
            let started = Instant::now();
            let (mut moved, mut toggled) = (Duration::ZERO, Duration::ZERO);
            loop {
                cx.background_executor().timer(TICK).await;
                web_view::pump();
                let now = started.elapsed();
                let alive = this.update_in(cx, |this, window, cx| {
                    if this.surface.is_none() && this.status.is_empty() {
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
            status: String::new(),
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
                surface.load(&self.url);
                self.surface = Some(surface);
                self.status = "open".into();
            }
            Err(e) => {
                eprintln!("web_spike: no web view: {e:?}");
                self.status = format!("no web view: {e:?}");
            }
        }
    }
}

impl Render for Spike {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let line = match &self.surface {
            Some(_) => format!(
                "{}  ·  box {} of 3  ·  {}  ·  page has the keys: {}",
                self.url,
                self.place + 1,
                if self.shown { "shown" } else { "hidden" },
                if self.keys { "yes" } else { "no" },
            ),
            None => self.status.clone(),
        };
        let b = BOXES[self.place];
        div()
            .size_full()
            .bg(rgb(0x1e2a38))
            .text_color(rgb(0xffffff))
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
