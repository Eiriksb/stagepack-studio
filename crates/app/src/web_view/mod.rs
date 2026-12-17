//! A live web page in a box of the show's window: the system's own browser engine (WebKitGTK 4.1 on
//! Linux, WebView2 on Windows) as a native child of the window, placed over the box.
//!
//! The rest of the app drives a page only through [`WebSurface`], and its tests through
//! [`FakeSurface`]. The engine is a library of its own (crates/web-view), loaded by `engine.rs`
//! the first time a page opens: the app never links it, so it starts on a computer without
//! WebKitGTK, and a talk without `<Web>` never loads it.
//!
//! The view floats above everything GPUI draws, so whoever owns it hides it whenever something
//! should cover it. On Linux, GTK runs inside the app: [`pump`] must be called often (every frame,
//! or on a short timer) while [`surfaces_open`] says a view exists, or the page neither draws nor
//! takes clicks and keys.

use std::path::Path;

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

mod engine;

pub use engine::{ENGINE_ENV, ENGINE_NAME, check_engine_at, find_engine};

/// A box in the window, in logical window pixels (GPUI's pixels, before the screen's scale).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One live page in the window. The page is closed, and its native view destroyed, by dropping it.
pub trait WebSurface {
    /// Places the view over `b`, with the page laid out at `zoom` (see [`zoom_for`]).
    fn set_box(&mut self, b: PaneBox, zoom: f64);
    /// Shows or hides the view. A hidden page keeps its state.
    fn set_visible(&mut self, on: bool);
    /// Gives the page the keyboard.
    fn focus(&mut self);
    /// Gives the keyboard back to the window the page is in, if the page has it.
    fn release_focus(&mut self);
    /// Whether the page has the keyboard, by a click in it or by [`WebSurface::focus`].
    fn has_focus(&self) -> bool;
    /// Opens `url` in the page.
    fn load(&mut self, url: &str);
    /// Starts taking a picture of what the page shows, which has to be showing; [`WebSurface::picture`]
    /// says when it's there. Says whether it was started.
    fn ask_picture(&mut self) -> bool;
    /// How the picture asked for is getting on. One that's there is handed over once.
    fn picture(&mut self) -> PagePicture;
}

/// Whether a picture of a page can be taken on this system: the engine library takes one with
/// WebKitGTK, and not yet with WebView2.
pub const TAKES_PICTURES: bool = cfg!(target_os = "linux");

/// A picture asked for of a page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PagePicture {
    /// None was asked for, or it couldn't be taken.
    #[default]
    None,
    /// It's being taken.
    Waiting,
    /// Its size in pixels, and red, green, blue and alpha for each, row by row from the top.
    Ready { w: u32, h: u32, rgba: Vec<u8> },
}

/// Why no page could be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebViewError {
    /// This computer has no browser engine to embed.
    NoEngine,
    /// The window has no native handle to put a view in (every test window).
    NoWindowHandle,
    /// The engine is there but the view couldn't be made; the engine's own words.
    Failed(String),
}

/// Makes a page's view in `window`, over `b`, keeping the page's session data (cookies, local
/// storage) in `data_dir`. The page is blank until [`WebSurface::load`]. The engine is loaded the
/// first time this is called.
///
/// A window with no native handle, as under tests, gives [`WebViewError::NoWindowHandle`], and
/// loads nothing. No engine library, or one that can't load (WebKitGTK missing), gives
/// [`WebViewError::NoEngine`].
pub fn open_surface(
    window: &Window,
    data_dir: &Path,
    b: PaneBox,
    zoom: f64,
) -> Result<Box<dyn WebSurface>, WebViewError> {
    // A test window has no handle (`HandleError::NotSupported`).
    let raw = match HasWindowHandle::window_handle(window) {
        Ok(handle) => handle.as_raw(),
        Err(_) => return Err(WebViewError::NoWindowHandle),
    };
    let parent = match raw {
        RawWindowHandle::Xcb(h) => u64::from(h.window.get()),
        // An Xlib window is a `c_ulong`: 64 bits here, 32 on some systems.
        #[allow(clippy::useless_conversion)]
        RawWindowHandle::Xlib(h) => u64::from(h.window),
        RawWindowHandle::Win32(h) => h.hwnd.get() as u64,
        _ => {
            return Err(WebViewError::Failed(
                "a web page can only be shown in an X11 window (X11 or XWayland) or on Windows, and this window isn't one"
                    .into(),
            ));
        }
    };
    engine::open(parent, data_dir, b, f64::from(window.scale_factor()), zoom)
}

/// The page's zoom that lays it out as if the box, `box_px_w` window pixels wide, were
/// `box_units_w` wide: a 1000-unit box shown 500 pixels wide is drawn at half size.
pub fn zoom_for(box_px_w: f32, box_units_w: f32) -> f64 {
    f64::from(box_px_w) / f64::from(box_units_w)
}

/// Runs the engine's waiting events: on Linux, GTK's. Does nothing until a page has been opened,
/// and is cheap when none is open. Call it from the frame loop, or a short timer, while
/// [`surfaces_open`].
pub fn pump() {
    if let Some(engine) = engine::loaded() {
        engine.pump();
    }
}

/// Whether any page's view is open in this program.
pub fn surfaces_open() -> bool {
    engine::loaded().is_some_and(|engine| engine.open_count() > 0)
}

/// What a [`FakeSurface`] was asked to do, in order.
#[cfg(feature = "test-hooks")]
#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceCall {
    SetBox(PaneBox, f64),
    SetVisible(bool),
    Focus,
    ReleaseFocus,
    Load(String),
    AskPicture,
    /// It was dropped.
    Closed,
}

/// A page with no engine behind it, for tests: it records every call, and has the keyboard when
/// its test says so (or after [`WebSurface::focus`]). A test keeps clones of `calls` and `focused`
/// to watch and steer it after handing the surface over.
#[cfg(feature = "test-hooks")]
#[derive(Default)]
pub struct FakeSurface {
    pub calls: std::rc::Rc<std::cell::RefCell<Vec<SurfaceCall>>>,
    pub focused: std::rc::Rc<std::cell::Cell<bool>>,
    /// What it answers of a picture asked for; its test sets it.
    pub picture: std::rc::Rc<std::cell::RefCell<PagePicture>>,
}

#[cfg(feature = "test-hooks")]
impl FakeSurface {
    pub fn new() -> Self {
        Self::default()
    }

    /// The calls so far.
    pub fn calls(&self) -> Vec<SurfaceCall> {
        self.calls.borrow().clone()
    }
}

#[cfg(feature = "test-hooks")]
impl WebSurface for FakeSurface {
    fn set_box(&mut self, b: PaneBox, zoom: f64) {
        self.calls.borrow_mut().push(SurfaceCall::SetBox(b, zoom));
    }

    fn set_visible(&mut self, on: bool) {
        self.calls.borrow_mut().push(SurfaceCall::SetVisible(on));
    }

    fn focus(&mut self) {
        self.focused.set(true);
        self.calls.borrow_mut().push(SurfaceCall::Focus);
    }

    fn release_focus(&mut self) {
        self.focused.set(false);
        self.calls.borrow_mut().push(SurfaceCall::ReleaseFocus);
    }

    fn has_focus(&self) -> bool {
        self.focused.get()
    }

    fn load(&mut self, url: &str) {
        self.calls.borrow_mut().push(SurfaceCall::Load(url.to_string()));
    }

    fn ask_picture(&mut self) -> bool {
        *self.picture.borrow_mut() = PagePicture::Waiting;
        self.calls.borrow_mut().push(SurfaceCall::AskPicture);
        true
    }

    fn picture(&mut self) -> PagePicture {
        let now = self.picture.borrow().clone();
        if now != PagePicture::Waiting {
            *self.picture.borrow_mut() = PagePicture::None;
        }
        now
    }
}

#[cfg(feature = "test-hooks")]
impl Drop for FakeSurface {
    fn drop(&mut self) {
        self.calls.borrow_mut().push(SurfaceCall::Closed);
    }
}
