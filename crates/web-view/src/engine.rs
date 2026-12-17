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

use std::cell::RefCell;
use std::path::Path;

use wry::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder};

use crate::registry::Registry;
use crate::{SWV_FAILED, SwvBox};

thread_local! {
    /// The open views. GTK is run by `pump` only while there are any.
    static VIEWS: RefCell<Registry<View>> = RefCell::new(Registry::default());
}

pub(crate) fn open_count() -> usize {
    VIEWS.with(|views| views.borrow().len())
}

/// Runs `f` on the open view `id`; a view that was closed, or never opened, does nothing.
///
/// The view is taken out of the open views while `f` calls into `wry` and GTK, and put back after,
/// so a GTK handler that calls back into this library finds the views free (and that view not
/// there) rather than ending the program on a second borrow. A close of that view made meanwhile
/// is carried out when `f` is done.
pub(crate) fn with_view<R>(id: u64, f: impl FnOnce(&mut View) -> R) -> Option<R> {
    let mut view = VIEWS.with(|views| views.borrow_mut().take(id))?;
    let answer = f(&mut view);
    // Closed by a call made meanwhile: closed properly now.
    if let Some(closed) = VIEWS.with(|views| views.borrow_mut().put_back(view)) {
        close(closed);
    }
    Some(answer)
}

/// Closes the view `id`; a view that was closed, or never opened, does nothing.
pub(crate) fn close_view(id: u64) {
    // Taken out first, so nothing in the teardown runs with the views borrowed.
    let view = VIEWS.with(|views| views.borrow_mut().remove(id));
    if let Some(view) = view {
        close(view);
    }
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
) -> Result<u64, Failure> {
    let handle = parent_handle(parent)?;
    #[cfg(target_os = "linux")]
    linux::start_gtk()?;

    let mut context = WebContext::new(Some(data_dir.to_path_buf()));
    let mut builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_bounds(rect(b, scale))
        .with_focused(false)
        // A link that opens a window, and a download, do nothing.
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        // The page goes nowhere off this computer: not by a link, a redirect or a script.
        .with_navigation_handler(crate::address::navigation_handler())
        .with_download_started_handler(|_, _| false);
    if let Some(url) = url {
        builder = builder.with_url(url);
    }
    let view = builder.build_as_child(&Parent(handle)).map_err(engine_error)?;

    let mut view = View {
        #[cfg(target_os = "linux")]
        x11: linux::X11Focus::new(&view, parent),
        view: Some(view),
        _context: context,
        visible: true,
        #[cfg(target_os = "linux")]
        picture: None,
    };
    view.set_zoom(scale, zoom);
    Ok(VIEWS.with(|views| views.borrow_mut().insert(view)))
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
        // Only a runtime that can't be found is a missing engine; any other failure says why.
        return (webview2_code(true, wry::webview_version().is_ok()), e.to_string());
    }
    failed(e.to_string())
}

/// What a view that couldn't be built is: the engine missing only for a WebView2 failure
/// (`webview2`) on a computer where no WebView2 Runtime can be found (`runtime_found`), and
/// otherwise a failure, with its own words.
#[cfg_attr(not(windows), allow(dead_code))]
fn webview2_code(webview2: bool, runtime_found: bool) -> i32 {
    if webview2 && !runtime_found { crate::SWV_NO_ENGINE } else { SWV_FAILED }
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
    /// Taken in `close`, so it is destroyed before GTK is run one last time. Every call on a view
    /// without it does nothing.
    view: Option<WebView>,
    // Dropped after the view it was made for.
    _context: WebContext,
    #[cfg(target_os = "linux")]
    x11: Option<linux::X11Focus>,
    visible: bool,
    /// The picture asked for, filled in by the engine while `pump` runs.
    #[cfg(target_os = "linux")]
    picture: Option<linux::Asked>,
}

impl View {
    fn set_zoom(&mut self, scale: f64, zoom: f64) {
        let Some(view) = &self.view else { return };
        // WebKitGTK zooms in GDK's pixels; when GDK's scale isn't GPUI's (a fractional scale GDK
        // rounds down), the zoom makes up the difference so the page fills its box as it should.
        #[cfg(target_os = "linux")]
        let zoom = zoom * scale / linux::gdk_scale(view);
        // WebView2 zooms relative to the screen's own scale.
        #[cfg(windows)]
        let _ = scale;
        let _ = view.zoom(zoom);
    }

    pub(crate) fn set_box(&mut self, b: SwvBox, scale: f64, zoom: f64) {
        let Some(view) = &self.view else { return };
        x_errors_caught(|| {
            let _ = view.set_bounds(rect(b, scale));
        });
        self.set_zoom(scale, zoom);
    }

    pub(crate) fn set_visible(&mut self, on: bool) {
        let Some(view) = &self.view else { return };
        if on != self.visible {
            self.visible = on;
            x_errors_caught(|| {
                let _ = view.set_visible(on);
            });
        }
    }

    pub(crate) fn focus(&mut self) {
        let Some(view) = &self.view else { return };
        let _ = view.focus();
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
        if let Some(view) = &self.view {
            let _ = view.focus_parent();
        }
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
            let Some(view) = &self.view else { return false };
            let container = view.hwnd().0 as HWND;
            // SAFETY: plain queries of window handles; a stale handle only answers no.
            unsafe {
                let focused = GetFocus();
                !focused.is_null() && (focused == container || IsChild(container, focused) != 0)
            }
        }
    }

    /// Starts taking a picture of what the page shows. Says whether it was started.
    #[cfg(target_os = "linux")]
    pub(crate) fn ask_picture(&mut self) -> bool {
        let Some(view) = self.view.as_ref().filter(|_| self.visible) else { return false };
        self.picture = Some(linux::ask_picture(view));
        true
    }

    /// The picture asked for, if one was: `Some(None)` while it's being taken.
    #[cfg(target_os = "linux")]
    pub(crate) fn picture(&self) -> Option<Option<Result<linux::Picture, String>>> {
        self.picture.as_ref().map(|asked| asked.borrow().clone())
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn forget_picture(&mut self) {
        self.picture = None;
    }

    pub(crate) fn load(&mut self, url: &str) {
        if let Some(view) = &self.view {
            let _ = view.load_url(url);
        }
    }
}

/// Destroys a view, already out of the open views. `wry` owns every GTK widget and X window it
/// made, and tears them down itself when its `WebView` is dropped; nothing here destroys any of
/// them.
///
/// What `wry` 0.58.2 does for a child view on X11 (`webkitgtk/mod.rs`): `InnerWebView::drop`
/// destroys the WebKit widget; then `X11Data::drop` destroys the X window it made inside ours
/// (`XDestroyWindow`) and calls `close()` on the GTK window around it. That GTK window was built on
/// the X window as a foreign `GdkWindow` that was never registered to it, so the close's delete
/// event finds no widget and the GTK window lives on, still realized, over an X window that's gone.
/// (Destroying it ourselves, as the round before did, makes GTK unregister that `GdkWindow` and
/// fail its `user_data == widget` assertion, which aborts.)
///
/// What it leaves undone, done here:
/// - Before the drop, the view is hidden with `wry`'s own `set_visible(false)`. That unmaps its X
///   window and hides the GTK window, and GTK never lays out a hidden window again: the resize the
///   WebKit widget's leaving queues can't configure the X window once it's gone (`BadWindow`).
/// - The page's keys are given back and its X window id dropped (`X11Focus`) first.
/// - After the drop, GTK's requests are only queued on its X connection, so the connection is
///   flushed and GTK run before returning (`pump` stops with the last view): otherwise the last
///   page could stay on screen, holding the keys.
///
/// Every X error on the way is caught (see `linux::start_gtk`). The hidden GTK window and its box
/// stay behind, empty, as `wry` leaves them.
fn close(mut view: View) {
    #[cfg(target_os = "linux")]
    if let Some(x11) = view.x11.take() {
        x11.give_keys_back();
    }
    x_errors_caught(|| {
        if let Some(webview) = view.view.take() {
            let _ = webview.set_visible(false);
            drop(webview);
        }
        drop(view);
    });
    #[cfg(target_os = "linux")]
    {
        if let Some(display) = gtk::gdk::Display::default() {
            display.flush();
        }
        run_gtk();
        linux::log_x_errors();
    }
}

/// Runs `f` with X errors caught by GDK and ignored, rather than ending the program.
fn x_errors_caught(f: impl FnOnce()) {
    #[cfg(target_os = "linux")]
    gtk::gdk::error_trap_push();
    f();
    #[cfg(target_os = "linux")]
    gtk::gdk::error_trap_pop_ignored();
}

/// At most this many GTK events are run per `pump`, so a flood of them can't hold up a frame.
#[cfg(target_os = "linux")]
const PUMP_MAX: usize = 64;

#[cfg(target_os = "linux")]
pub(crate) fn pump() {
    if open_count() > 0 {
        run_gtk();
        linux::log_x_errors_now_and_then();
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

    use std::cell::Cell;

    use gtk::glib::Propagation;
    use gtk::glib::object::{Cast as _, ObjectType as _};
    use gtk::prelude::WidgetExt as _;
    use wry::WebViewExtUnix as _;
    use x11_dl::xlib;

    use super::{Failure, failed};

    thread_local! {
        /// Whether GTK has started in this program (once, on the first page), or why it didn't.
        static GTK: std::cell::RefCell<Option<Result<(), String>>> = const { std::cell::RefCell::new(None) };
        /// Pumps since X errors were last looked at.
        static PUMPS: Cell<u32> = const { Cell::new(0) };
    }

    /// How many pumps (of about a frame each) between looks at the X errors caught.
    const PUMPS_PER_LOOK: u32 = 64;

    /// Starts GTK, on its X11 backend (the page goes into an X11 window), the first time a page is
    /// opened. GTK can't be started twice, so a failure is remembered.
    ///
    /// GDK ends the program on an X error that none of its traps catches. So once GTK is up, one
    /// trap is opened and kept open for the rest of the program, under every trap GDK and this
    /// library open themselves: an X error anywhere (a request on a window that's gone, say) is
    /// caught there, said on stderr by `log_x_errors`, and the show goes on.
    ///
    /// (An Xlib error handler of our own, `XSetErrorHandler`, would replace GDK's, and with it the
    /// way GDK's own traps learn of their errors; GDK and `wry` rely on those answers.)
    pub(super) fn start_gtk() -> Result<(), Failure> {
        GTK.with(|g| {
            let mut g = g.borrow_mut();
            let started = g.get_or_insert_with(|| {
                gtk::gdk::set_allowed_backends("x11");
                let started = gtk::init().map_err(|e| format!("GTK could not start: {e}"));
                if started.is_ok() {
                    gtk::gdk::error_trap_push();
                }
                started
            });
            started.clone().map_err(failed)
        })
    }

    /// Says on stderr whether the lasting trap caught an X error since the last look, and opens it
    /// again. Waits for the X server to answer what was sent (a round trip), so it isn't run every
    /// frame.
    pub(super) fn log_x_errors() {
        PUMPS.with(|n| n.set(0));
        let code = gtk::gdk::error_trap_pop();
        gtk::gdk::error_trap_push();
        if code != 0 {
            eprintln!("stagepack-web-view: an X error (code {code}) was caught and ignored");
        }
    }

    /// `log_x_errors`, every `PUMPS_PER_LOOK` pumps.
    pub(super) fn log_x_errors_now_and_then() {
        let pumps = PUMPS.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        if pumps >= PUMPS_PER_LOOK {
            log_x_errors();
        }
    }

    /// GDK's whole-number scale for the page's screen.
    pub(super) fn gdk_scale(view: &wry::WebView) -> f64 {
        f64::from(view.webview().scale_factor().max(1))
    }

    /// A picture of a page: its size in pixels, and red, green, blue and alpha for each, row by row.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Picture {
        pub(crate) w: u32,
        pub(crate) h: u32,
        pub(crate) rgba: Rc<[u8]>,
    }

    /// A picture asked for: nothing in it until the engine has answered.
    pub(crate) type Asked = Rc<std::cell::RefCell<Option<Result<Picture, String>>>>;

    /// Asks WebKit for a picture of what `view` shows.
    pub(super) fn ask_picture(view: &wry::WebView) -> Asked {
        use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt as _};
        let asked = Asked::default();
        let answer = asked.clone();
        view.webview().snapshot(SnapshotRegion::Visible, SnapshotOptions::empty(), gtk::gio::Cancellable::NONE, move |taken| {
            let picture = taken.map_err(|e| e.to_string()).and_then(|surface| picture_of(surface).map_err(|e| e.to_string()));
            if let Err(why) = &picture {
                eprintln!("stagepack-web-view: no picture of the page: {why}");
            }
            *answer.borrow_mut() = Some(picture);
        });
        asked
    }

    /// The pixels of `surface`, an image, over white where it's see-through.
    pub(super) fn picture_of(surface: gtk::cairo::Surface) -> Result<Picture, Box<dyn std::error::Error>> {
        use gtk::cairo::{Context, Format, ImageSurface};
        let image = ImageSurface::try_from(surface).map_err(|_| "the engine's picture isn't an image")?;
        let (w, h) = (image.width(), image.height());
        if w < 1 || h < 1 {
            return Err("the engine's picture is empty".into());
        }
        // Drawn onto one of our own, whatever the engine's is made of, pixel for pixel.
        image.set_device_scale(1., 1.);
        let mut flat = ImageSurface::create(Format::Rgb24, w, h)?;
        {
            let on = Context::new(&flat)?;
            on.set_source_rgb(1., 1., 1.);
            on.paint()?;
            on.set_source_surface(&image, 0., 0.)?;
            on.paint()?;
        }
        flat.flush();
        let stride = usize::try_from(flat.stride())?;
        let (w, h) = (u32::try_from(w)?, u32::try_from(h)?);
        let row = w as usize * 4;
        let data = flat.data()?;
        let mut rgba = Vec::with_capacity(row * h as usize);
        for line in data.chunks(stride).take(h as usize) {
            for pixel in line[..row].as_chunks::<4>().0 {
                let [_, r, g, b] = u32::from_ne_bytes(*pixel).to_be_bytes();
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        Ok(Picture { w, h, rgba: rgba.into() })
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

#[cfg(test)]
mod tests {
    use super::webview2_code;
    use crate::{SWV_FAILED, SWV_NO_ENGINE};

    /// Cairo's images need no display.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_picture_keeps_its_pixels_whatever_its_scale_and_is_white_where_see_through() {
        use gtk::cairo::{Context, Format, ImageSurface};
        // Odd, so that rows may be padded.
        let image = ImageSurface::create(Format::ARgb32, 3, 2).unwrap();
        {
            let on = Context::new(&image).unwrap();
            on.set_source_rgb(1., 0., 0.);
            on.rectangle(0., 0., 1., 1.);
            on.fill().unwrap();
            on.set_source_rgb(0., 0., 1.);
            on.rectangle(2., 1., 1., 1.);
            on.fill().unwrap();
        }
        // As on a screen of twice the pixels.
        image.set_device_scale(2., 2.);
        let picture = super::linux::picture_of((*image).clone()).unwrap();
        assert_eq!((picture.w, picture.h), (3, 2));
        let (red, blue, white) = ([255, 0, 0, 255], [0, 0, 255, 255], [255; 4]);
        assert_eq!(*picture.rgba, [red, white, white, white, white, blue].concat());
    }

    #[test]
    fn only_a_missing_webview2_runtime_is_a_missing_engine() {
        assert_eq!(webview2_code(true, false), SWV_NO_ENGINE);
        assert_eq!(webview2_code(true, true), SWV_FAILED, "a runtime that's there failed for another reason");
        assert_eq!(webview2_code(false, false), SWV_FAILED);
    }
}
