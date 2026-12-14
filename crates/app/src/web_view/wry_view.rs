//! The one file that names `wry`: a WebKitGTK (Linux, X11) or WebView2 (Windows) view built as a
//! native child of the show's window.
//!
//! Linux: gpui-fast hands out an XCB window handle, and `wry` builds a child only under an Xlib
//! one. Both name the same server-side X window, so the id is passed on as an Xlib handle. `wry`
//! makes its own X window inside ours, over the box, and GTK (started here, once, on the X11
//! backend) draws the page into it. GTK's events are run by [`pump`].
//!
//! Boxes are passed to `wry` in physical pixels (GPUI's logical pixels times the window's scale),
//! so the view lands where GPUI draws the box whatever scale GDK itself thinks the screen has.

use std::cell::Cell;
use std::path::Path;

use gpui_kit::Window;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder};

use super::{PaneBox, WebSurface, WebViewError};

thread_local! {
    /// How many views are open: GTK is run by `pump` only while there are any.
    static OPEN: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn open_count() -> usize {
    OPEN.with(Cell::get)
}

/// The parent window's handle, for the length of `build_as_child`.
struct Parent(RawWindowHandle);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: built from the live window's own handle, and used only while that window is
        // borrowed by `open`.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

pub(super) fn open(
    window: &Window,
    data_dir: &Path,
    b: PaneBox,
    zoom: f64,
) -> Result<Box<dyn WebSurface>, WebViewError> {
    // A test window has no handle (`HandleError::NotSupported`): nothing native is touched.
    let raw = match HasWindowHandle::window_handle(window) {
        Ok(handle) => handle.as_raw(),
        Err(_) => return Err(WebViewError::NoWindowHandle),
    };
    let scale = f64::from(window.scale_factor());
    let parent = Parent(parent_handle(raw)?);
    #[cfg(target_os = "linux")]
    linux::start_gtk()?;

    let mut context = WebContext::new(Some(data_dir.to_path_buf()));
    let built = WebViewBuilder::new_with_web_context(&mut context)
        .with_bounds(rect(b, scale))
        .with_focused(false)
        // A link that opens a window, and a download, do nothing.
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .build_as_child(&parent);
    let view = built.map_err(engine_error)?;

    let mut surface = WryView {
        #[cfg(target_os = "linux")]
        x11: linux::X11Focus::new(&view),
        view,
        _context: context,
        scale,
        visible: true,
    };
    surface.set_zoom(zoom);
    OPEN.with(|n| n.set(n.get() + 1));
    Ok(Box::new(surface))
}

#[cfg(target_os = "linux")]
fn parent_handle(raw: RawWindowHandle) -> Result<RawWindowHandle, WebViewError> {
    use wry::raw_window_handle::XlibWindowHandle;
    match raw {
        RawWindowHandle::Xcb(h) => Ok(XlibWindowHandle::new(std::ffi::c_ulong::from(h.window.get())).into()),
        RawWindowHandle::Xlib(_) => Ok(raw),
        _ => Err(WebViewError::Failed(
            "a web page can only be shown in an X11 window (X11 or XWayland), and this window isn't one".into(),
        )),
    }
}

#[cfg(windows)]
fn parent_handle(raw: RawWindowHandle) -> Result<RawWindowHandle, WebViewError> {
    match raw {
        RawWindowHandle::Win32(_) => Ok(raw),
        _ => Err(WebViewError::NoWindowHandle),
    }
}

fn engine_error(e: wry::Error) -> WebViewError {
    #[cfg(windows)]
    if let wry::Error::WebView2Error(_) = e {
        // Most often: the WebView2 runtime isn't installed.
        return WebViewError::NoEngine;
    }
    WebViewError::Failed(e.to_string())
}

fn rect(b: PaneBox, scale: f64) -> Rect {
    let px = |v: f32| (f64::from(v) * scale).round();
    Rect {
        position: PhysicalPosition::new(px(b.x) as i32, px(b.y) as i32).into(),
        // A zero size makes X fail; a box is at least one pixel.
        size: PhysicalSize::new(px(b.w).max(1.0) as u32, px(b.h).max(1.0) as u32).into(),
    }
}

struct WryView {
    // Dropped first: the view, then the context it was made in.
    view: WebView,
    _context: WebContext,
    #[cfg(target_os = "linux")]
    x11: Option<linux::X11Focus>,
    /// The window's scale when the view was made.
    scale: f64,
    visible: bool,
}

impl WryView {
    fn set_zoom(&mut self, zoom: f64) {
        // WebKitGTK zooms in GDK's pixels; when GDK's scale isn't GPUI's (a fractional scale GDK
        // rounds down), the zoom makes up the difference so the page fills its box as it should.
        #[cfg(target_os = "linux")]
        let zoom = zoom * self.scale / linux::gdk_scale(&self.view);
        let _ = self.view.zoom(zoom);
    }
}

impl WebSurface for WryView {
    fn set_box(&mut self, b: PaneBox, zoom: f64) {
        let _ = self.view.set_bounds(rect(b, self.scale));
        self.set_zoom(zoom);
    }

    fn set_visible(&mut self, on: bool) {
        if on != self.visible {
            self.visible = on;
            let _ = self.view.set_visible(on);
        }
    }

    fn focus(&mut self) {
        let _ = self.view.focus();
        #[cfg(target_os = "linux")]
        if self.visible
            && let Some(x11) = &self.x11
        {
            x11.take_keys();
        }
    }

    fn has_focus(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.visible && self.x11.as_ref().is_some_and(linux::X11Focus::has_keys)
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::HWND;
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
            use windows_sys::Win32::UI::WindowsAndMessaging::IsChild;
            use wry::WebViewExtWindows as _;
            let container = self.view.hwnd().0 as HWND;
            // SAFETY: plain queries of window handles; a stale handle only answers no.
            unsafe {
                let focused = GetFocus();
                !focused.is_null() && (focused == container || IsChild(container, focused) != 0)
            }
        }
    }

    fn load(&mut self, url: &str) {
        let _ = self.view.load_url(url);
    }
}

impl Drop for WryView {
    fn drop(&mut self) {
        OPEN.with(|n| n.set(n.get().saturating_sub(1)));
    }
}

/// At most this many GTK events are run per `pump`, so a flood of them can't hold up a frame.
#[cfg(target_os = "linux")]
const PUMP_MAX: usize = 64;

#[cfg(target_os = "linux")]
pub(super) fn pump() {
    if open_count() == 0 {
        return;
    }
    for _ in 0..PUMP_MAX {
        if !gtk::events_pending() {
            break;
        }
        gtk::main_iteration_do(false);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk::glib::Propagation;
    use gtk::glib::object::{Cast as _, ObjectType as _};
    use gtk::prelude::WidgetExt as _;
    use wry::WebViewExtUnix as _;
    use x11_dl::xlib;

    use super::WebViewError;

    thread_local! {
        /// Whether GTK has been started in this program: once, on the first page.
        static GTK: Cell<Option<bool>> = const { Cell::new(None) };
    }

    /// Starts GTK, on its X11 backend (the page goes into an X11 window), the first time a page is
    /// opened. GTK can't be started twice, so a failure is remembered.
    pub(super) fn start_gtk() -> Result<(), WebViewError> {
        let started = GTK.with(|g| match g.get() {
            Some(started) => started,
            None => {
                gtk::gdk::set_allowed_backends("x11");
                let started = gtk::init().is_ok();
                g.set(Some(started));
                started
            }
        });
        if started {
            Ok(())
        } else {
            Err(WebViewError::Failed("GTK could not start: no X11 display".into()))
        }
    }

    /// GDK's whole-number scale for the page's screen.
    pub(super) fn gdk_scale(view: &wry::WebView) -> f64 {
        f64::from(view.webview().scale_factor().max(1))
    }

    /// The X11 window `wry` made for the page, for handing it the keyboard and asking whether it
    /// has it. X gives keys to the window that has the input focus, and only a window manager or
    /// the program sets that, so a click in the page sets it to the page's window here.
    pub(super) struct X11Focus {
        xlib: Rc<xlib::Xlib>,
        display: *mut xlib::Display,
        window: xlib::Window,
    }

    impl X11Focus {
        pub(super) fn new(view: &wry::WebView) -> Option<Self> {
            let webkit = view.webview();
            let toplevel = webkit.toplevel()?.downcast::<gtk::Window>().ok()?;
            let gdk_window = toplevel.window()?.downcast::<gdkx11::X11Window>().ok()?;
            let gdk_display = gtk::gdk::Display::default()?.downcast::<gdkx11::X11Display>().ok()?;
            // SAFETY: GDK's own connection, alive for as long as GTK is (the rest of the program).
            let display = unsafe { gdkx11::ffi::gdk_x11_display_get_xdisplay(gdk_display.as_ptr()) };
            let xlib = Rc::new(xlib::Xlib::open().ok()?);
            let focus = Self { xlib, display: display.cast(), window: gdk_window.xid() };
            let clicked = Self { xlib: focus.xlib.clone(), display: focus.display, window: focus.window };
            webkit.connect_button_press_event(move |_, _| {
                clicked.take_keys();
                Propagation::Proceed
            });
            Some(focus)
        }

        /// Gives the page's window the X input focus.
        pub(super) fn take_keys(&self) {
            // A window that isn't mapped can't take the focus; X's error is caught by GDK's trap
            // rather than ending the program.
            gtk::gdk::error_trap_push();
            // SAFETY: GDK's live display and the page's window, which outlives this view.
            unsafe {
                (self.xlib.XSetInputFocus)(self.display, self.window, xlib::RevertToParent, xlib::CurrentTime);
                (self.xlib.XFlush)(self.display);
            }
            gtk::gdk::error_trap_pop_ignored();
        }

        /// Whether the page's window has the X input focus.
        pub(super) fn has_keys(&self) -> bool {
            let mut focused: xlib::Window = 0;
            let mut revert = 0;
            // SAFETY: GDK's live display; both out-pointers are locals.
            unsafe { (self.xlib.XGetInputFocus)(self.display, &mut focused, &mut revert) };
            focused == self.window
        }
    }
}
