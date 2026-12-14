//! A live web page in a box of the show's window: the system's own browser engine (WebKitGTK 4.1 on
//! Linux, WebView2 on Windows) as a native child of the window, placed over the box.
//!
//! The rest of the app drives a page only through [`WebSurface`], and its tests through
//! [`FakeSurface`]. Only `wry_view.rs` names the crate that embeds the engine.
//!
//! The view floats above everything GPUI draws, so whoever owns it hides it whenever something
//! should cover it. On Linux, GTK runs inside the app: [`pump`] must be called often (every frame,
//! or on a short timer) while [`surfaces_open`] says a view exists, or the page neither draws nor
//! takes clicks and keys.

use std::path::Path;

use gpui_kit::Window;

#[cfg(any(target_os = "linux", windows))]
mod wry_view;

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
    /// Whether the page has the keyboard, by a click in it or by [`WebSurface::focus`].
    fn has_focus(&self) -> bool;
    /// Opens `url` in the page.
    fn load(&mut self, url: &str);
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
/// storage) in `data_dir`. The page is blank until [`WebSurface::load`].
///
/// A window with no native handle, as under tests, gives [`WebViewError::NoWindowHandle`].
pub fn open_surface(
    window: &Window,
    data_dir: &Path,
    b: PaneBox,
    zoom: f64,
) -> Result<Box<dyn WebSurface>, WebViewError> {
    #[cfg(any(target_os = "linux", windows))]
    {
        wry_view::open(window, data_dir, b, zoom)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (window, data_dir, b, zoom);
        Err(WebViewError::NoEngine)
    }
}

/// The page's zoom that lays it out as if the box, `box_px_w` window pixels wide, were
/// `box_units_w` wide: a 1000-unit box shown 500 pixels wide is drawn at half size.
pub fn zoom_for(box_px_w: f32, box_units_w: f32) -> f64 {
    f64::from(box_px_w) / f64::from(box_units_w)
}

/// Runs the engine's waiting events: on Linux, GTK's. Cheap when no view is open. Call it from
/// the frame loop, or a short timer, while [`surfaces_open`].
pub fn pump() {
    #[cfg(target_os = "linux")]
    wry_view::pump();
}

/// Whether any page's view is open in this program.
pub fn surfaces_open() -> bool {
    #[cfg(any(target_os = "linux", windows))]
    {
        wry_view::open_count() > 0
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        false
    }
}

/// What a [`FakeSurface`] was asked to do, in order.
#[cfg(feature = "test-hooks")]
#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceCall {
    SetBox(PaneBox, f64),
    SetVisible(bool),
    Focus,
    Load(String),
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

    fn has_focus(&self) -> bool {
        self.focused.get()
    }

    fn load(&mut self, url: &str) {
        self.calls.borrow_mut().push(SurfaceCall::Load(url.to_string()));
    }
}

#[cfg(feature = "test-hooks")]
impl Drop for FakeSurface {
    fn drop(&mut self) {
        self.calls.borrow_mut().push(SurfaceCall::Closed);
    }
}
