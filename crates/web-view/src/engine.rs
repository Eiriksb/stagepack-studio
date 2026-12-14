//! A WebKitGTK (Linux, X11) or WebView2 (Windows) view built by `wry` as a native child of the
//! app's window.
//!
//! Linux: the app passes its window's X11 id. `wry` builds a child only under an Xlib handle, which
//! names the same server-side window as the XCB handle gpui-fast has. `wry` makes its own X window
//! inside the app's, over the box, and GTK (started here, once, on the X11 backend) draws the page
//! into it. GTK's events are run by [`pump`].
//!
//! Boxes: on Linux they go to `wry` in physical pixels (logical times the app's scale, passed on
//! every call), so the view lands where GPUI draws the box whatever scale GDK thinks the screen
//! has. On Windows they go in logical pixels, and `wry` converts them with the window's DPI at
//! each call, so the view follows the window to a screen of another scale.

use std::cell::Cell;
use std::path::Path;

use wry::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder};

use crate::{SWV_FAILED, SwvBox};

thread_local! {
    /// How many views are open: GTK is run by `pump` only while there are any.
    static OPEN: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn open_count() -> usize {
    OPEN.with(Cell::get)
}

/// The parent window's handle, for the length of `build_as_child`.
struct Parent(RawWindowHandle);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the app's live window, used only during `open`.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

type Failure = (i32, String);

fn failed(message: impl Into<String>) -> Failure {
    (SWV_FAILED, message.into())
}

pub(crate) fn open(
    parent: u64,
    b: SwvBox,
    scale: f64,
    zoom: f64,
    data_dir: &Path,
    url: Option<&str>,
) -> Result<Box<View>, Failure> {
    let handle = parent_handle(parent)?;
    #[cfg(target_os = "linux")]
    linux::start_gtk()?;

    let mut context = WebContext::new(Some(data_dir.to_path_buf()));
    let mut builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_bounds(rect(b, scale))
        .with_focused(false)
        // A link that opens a window, and a download, do nothing.
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false);
    if let Some(url) = url {
        builder = builder.with_url(url);
    }
    let view = builder.build_as_child(&Parent(handle)).map_err(engine_error)?;

    let mut view = Box::new(View {
        #[cfg(target_os = "linux")]
        x11: linux::X11Focus::new(&view, parent),
        view: Some(view),
        _context: context,
        visible: true,
    });
    view.set_zoom(scale, zoom);
    OPEN.with(|n| n.set(n.get() + 1));
    Ok(view)
}

#[cfg(target_os = "linux")]
fn parent_handle(parent: u64) -> Result<RawWindowHandle, Failure> {
    let window = std::ffi::c_ulong::try_from(parent).map_err(|_| failed("not an X11 window id"))?;
    if window == 0 {
        return Err(failed("not an X11 window id"));
    }
    Ok(wry::raw_window_handle::XlibWindowHandle::new(window).into())
}

#[cfg(windows)]
fn parent_handle(parent: u64) -> Result<RawWindowHandle, Failure> {
    let hwnd = std::num::NonZeroIsize::new(parent as isize).ok_or_else(|| failed("not a window"))?;
    Ok(wry::raw_window_handle::Win32WindowHandle::new(hwnd).into())
}

fn engine_error(e: wry::Error) -> Failure {
    #[cfg(windows)]
    if let wry::Error::WebView2Error(_) = e {
        // Most often: the WebView2 runtime isn't installed.
        return (crate::SWV_NO_ENGINE, e.to_string());
    }
    failed(e.to_string())
}

#[cfg(target_os = "linux")]
fn rect(b: SwvBox, scale: f64) -> Rect {
    use wry::dpi::{PhysicalPosition, PhysicalSize};
    let px = |v: f64| (v * scale).round();
    Rect {
        position: PhysicalPosition::new(px(b.x) as i32, px(b.y) as i32).into(),
        // A zero size makes X fail; a box is at least one pixel.
        size: PhysicalSize::new(px(b.w).max(1.0) as u32, px(b.h).max(1.0) as u32).into(),
    }
}

#[cfg(windows)]
fn rect(b: SwvBox, _scale: f64) -> Rect {
    use wry::dpi::{LogicalPosition, LogicalSize};
    Rect {
        position: LogicalPosition::new(b.x, b.y).into(),
        size: LogicalSize::new(b.w.max(1.0), b.h.max(1.0)).into(),
    }
}

pub(crate) struct View {
    /// Taken in `close`, so it is destroyed before GTK is run one last time.
    view: Option<WebView>,
    // Dropped after the view it was made for.
    _context: WebContext,
    #[cfg(target_os = "linux")]
    x11: Option<linux::X11Focus>,
    visible: bool,
}

impl View {
    fn view(&self) -> &WebView {
        self.view.as_ref().expect("a view is open until it is closed")
    }

    fn set_zoom(&mut self, scale: f64, zoom: f64) {
        // WebKitGTK zooms in GDK's pixels; when GDK's scale isn't GPUI's (a fractional scale GDK
        // rounds down), the zoom makes up the difference so the page fills its box as it should.
        #[cfg(target_os = "linux")]
        let zoom = zoom * scale / linux::gdk_scale(self.view());
        // WebView2 zooms relative to the screen's own scale.
        #[cfg(windows)]
        let _ = scale;
        let _ = self.view().zoom(zoom);
    }

    pub(crate) fn set_box(&mut self, b: SwvBox, scale: f64, zoom: f64) {
        let _ = self.view().set_bounds(rect(b, scale));
        self.set_zoom(scale, zoom);
    }

    pub(crate) fn set_visible(&mut self, on: bool) {
        if on != self.visible {
            self.visible = on;
            let _ = self.view().set_visible(on);
        }
    }

    pub(crate) fn focus(&mut self) {
        let _ = self.view().focus();
        #[cfg(target_os = "linux")]
        if self.visible
            && let Some(x11) = &self.x11
        {
            x11.take_keys();
        }
    }

    pub(crate) fn release_focus(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(x11) = &self.x11 {
            x11.give_keys_back();
        }
        #[cfg(windows)]
        let _ = self.view().focus_parent();
    }

    pub(crate) fn has_focus(&self) -> bool {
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
            let container = self.view().hwnd().0 as HWND;
            // SAFETY: plain queries of window handles; a stale handle only answers no.
            unsafe {
                let focused = GetFocus();
                !focused.is_null() && (focused == container || IsChild(container, focused) != 0)
            }
        }
    }

    pub(crate) fn load(&mut self, url: &str) {
        let _ = self.view().load_url(url);
    }
}

/// Destroys a view. On Linux, GTK's destroy and unmap are only queued on its X connection, so the
/// connection is flushed and GTK run before the view stops counting as open (`pump` stops with
/// the last view): otherwise the last page could stay on screen, holding the keys.
pub(crate) fn close(mut view: Box<View>) {
    #[cfg(target_os = "linux")]
    if let Some(x11) = &view.x11 {
        x11.give_keys_back();
    }
    drop(view.view.take());
    drop(view);
    #[cfg(target_os = "linux")]
    {
        if let Some(display) = gtk::gdk::Display::default() {
            display.flush();
        }
        run_gtk();
    }
    OPEN.with(|n| n.set(n.get().saturating_sub(1)));
}

/// At most this many GTK events are run per `pump`, so a flood of them can't hold up a frame.
#[cfg(target_os = "linux")]
const PUMP_MAX: usize = 64;

#[cfg(target_os = "linux")]
pub(crate) fn pump() {
    if open_count() > 0 {
        run_gtk();
    }
}

#[cfg(target_os = "linux")]
fn run_gtk() {
    for _ in 0..PUMP_MAX {
        if !gtk::events_pending() {
            break;
        }
        gtk::main_iteration_do(false);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::rc::Rc;

    use gtk::glib::Propagation;
    use gtk::glib::object::{Cast as _, ObjectType as _};
    use gtk::prelude::WidgetExt as _;
    use wry::WebViewExtUnix as _;
    use x11_dl::xlib;

    use super::{Failure, failed};

    thread_local! {
        /// Whether GTK has started in this program (once, on the first page), or why it didn't.
        static GTK: std::cell::RefCell<Option<Result<(), String>>> = const { std::cell::RefCell::new(None) };
    }

    /// Starts GTK, on its X11 backend (the page goes into an X11 window), the first time a page is
    /// opened. GTK can't be started twice, so a failure is remembered.
    pub(super) fn start_gtk() -> Result<(), Failure> {
        GTK.with(|g| {
            let mut g = g.borrow_mut();
            let started = g.get_or_insert_with(|| {
                gtk::gdk::set_allowed_backends("x11");
                gtk::init().map_err(|e| format!("GTK could not start: {e}"))
            });
            started.clone().map_err(failed)
        })
    }

    /// GDK's whole-number scale for the page's screen.
    pub(super) fn gdk_scale(view: &wry::WebView) -> f64 {
        f64::from(view.webview().scale_factor().max(1))
    }

    /// The X11 window `wry` made for the page, for handing it the keyboard, asking whether it has
    /// it, and handing it back to the app's window. X gives keys to the window with the input
    /// focus, and only a window manager or the program sets that, so a click in the page sets it
    /// to the page's window here.
    pub(super) struct X11Focus {
        xlib: Rc<xlib::Xlib>,
        display: *mut xlib::Display,
        window: xlib::Window,
        parent: xlib::Window,
    }

    impl X11Focus {
        pub(super) fn new(view: &wry::WebView, parent: u64) -> Option<Self> {
            let made = Self::make(view, parent);
            if made.is_none() {
                eprintln!("stagepack-web-view: the page's X11 window wasn't found, so it can't take the keys");
            }
            made
        }

        fn make(view: &wry::WebView, parent: u64) -> Option<Self> {
            let webkit = view.webview();
            let toplevel = webkit.toplevel()?.downcast::<gtk::Window>().ok()?;
            let gdk_window = toplevel.window()?.downcast::<gdkx11::X11Window>().ok()?;
            let gdk_display = gtk::gdk::Display::default()?.downcast::<gdkx11::X11Display>().ok()?;
            // SAFETY: GDK's own connection, alive for as long as GTK is (the rest of the program).
            let display = unsafe { gdkx11::ffi::gdk_x11_display_get_xdisplay(gdk_display.as_ptr()) };
            let focus = Self {
                xlib: Rc::new(xlib::Xlib::open().ok()?),
                display: display.cast(),
                window: gdk_window.xid(),
                parent: xlib::Window::try_from(parent).ok()?,
            };
            let clicked = focus.clone_handle();
            webkit.connect_button_press_event(move |_, _| {
                clicked.take_keys();
                Propagation::Proceed
            });
            Some(focus)
        }

        fn clone_handle(&self) -> Self {
            Self {
                xlib: self.xlib.clone(),
                display: self.display,
                window: self.window,
                parent: self.parent,
            }
        }

        fn set_focus(&self, window: xlib::Window) {
            // A window that isn't mapped can't take the focus; X's error is caught by GDK's trap
            // rather than ending the program.
            gtk::gdk::error_trap_push();
            // SAFETY: GDK's live display and a window of this program.
            unsafe {
                (self.xlib.XSetInputFocus)(self.display, window, xlib::RevertToParent, xlib::CurrentTime);
                (self.xlib.XFlush)(self.display);
            }
            gtk::gdk::error_trap_pop_ignored();
        }

        /// Gives the page's window the X input focus.
        pub(super) fn take_keys(&self) {
            self.set_focus(self.window);
        }

        /// Gives the X input focus back to the app's window, if the page has it (and only then:
        /// focus that has moved to another program stays there).
        pub(super) fn give_keys_back(&self) {
            if self.has_keys() {
                self.set_focus(self.parent);
            }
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
