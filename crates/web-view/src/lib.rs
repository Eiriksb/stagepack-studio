//! The live web page's engine, as a library the app loads when a show opens its first page.
//!
//! The app never links this library or the engine under it (WebKitGTK 4.1, GTK 3, libsoup 3 and
//! JavaScriptCore on Linux; WebView2 on Windows). It loads it with `dlopen`/`LoadLibraryW` and
//! calls only the C functions below, so a computer without WebKitGTK still runs the app, and a
//! talk without `<Web>` never loads the engine.
//!
//! Every function runs on the app's main thread. A view is a number from [`swv_open`] (never 0).
//! A number that was closed, or never given out, finds nothing: every call with it does nothing
//! (and [`swv_has_focus`] answers 0). Boxes are in the window's logical pixels; `scale` is the window's scale (logical
//! to physical). Text is UTF-8, passed as a pointer and a length.

#[cfg_attr(not(any(target_os = "linux", windows, test)), allow(dead_code))]
mod address;
#[cfg(any(target_os = "linux", windows))]
mod engine;
#[cfg_attr(not(any(target_os = "linux", windows, test)), allow(dead_code))]
mod registry;

/// The version of the functions below. The app refuses a library with another.
pub const SWV_ABI_VERSION: u32 = 4;

/// [`swv_open`] made a view.
pub const SWV_OK: i32 = 0;
/// There's no engine to embed on this computer.
pub const SWV_NO_ENGINE: i32 = 1;
/// The engine is there but the view couldn't be made; the reason is in the error buffer.
pub const SWV_FAILED: i32 = 2;

/// [`swv_picture`]: no picture was asked for, or this system's engine can't take one.
pub const SWV_PICTURE_NONE: i32 = 0;
/// [`swv_picture`]: it's still being taken.
pub const SWV_PICTURE_WAITING: i32 = 1;
/// [`swv_picture`]: it's there, of the size given.
pub const SWV_PICTURE_READY: i32 = 2;
/// [`swv_picture`]: it couldn't be taken.
pub const SWV_PICTURE_FAILED: i32 = 3;

/// A box in the window, in logical pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SwvBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The text `ptr`/`len` names, or `None` for no text or text that isn't UTF-8.
///
/// # Safety
/// `ptr` is null or points at `len` readable bytes.
unsafe fn text<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    if ptr.is_null() || len == 0 {
        return None;
    }
    // SAFETY: the caller's promise.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).ok()
}

/// Writes `message` into `buf` (of `cap` bytes) as far as it fits, ending it with a zero byte.
///
/// # Safety
/// `buf` is null or points at `cap` writable bytes.
unsafe fn write_error(buf: *mut u8, cap: usize, message: &str) {
    if buf.is_null() || cap == 0 {
        return;
    }
    let mut n = message.len().min(cap - 1);
    while !message.is_char_boundary(n) {
        n -= 1;
    }
    // SAFETY: the caller's promise; `n + 1 <= cap`.
    unsafe {
        std::ptr::copy_nonoverlapping(message.as_ptr(), buf, n);
        *buf.add(n) = 0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn swv_abi_version() -> u32 {
    SWV_ABI_VERSION
}

/// Makes a view as a child of the window `parent` (an X11 window id on Linux, an `HWND` on
/// Windows), over `b`, at `zoom`, keeping its session data in the folder `data_dir`, and opens
/// `url` in it if there is one. On [`SWV_OK`], `*out` is the view's number. The page can't go off
/// this computer: every top-level navigation (a link, a redirect, a script) to an address a
/// `<Web>` tag's `src` couldn't name is refused (since version 3).
///
/// # Safety
/// `parent` is a live window of this program; `data_dir`/`url` name readable bytes (or are null);
/// `out` is writable; `err` is null or `err_cap` writable bytes.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn swv_open(
    parent: u64,
    b: SwvBox,
    scale: f64,
    zoom: f64,
    data_dir: *const u8,
    data_dir_len: usize,
    url: *const u8,
    url_len: usize,
    out: *mut u64,
    err: *mut u8,
    err_cap: usize,
) -> i32 {
    // SAFETY: the caller's promises.
    let (data_dir, url) = unsafe { (text(data_dir, data_dir_len), text(url, url_len)) };
    let Some(data_dir) = data_dir else {
        // SAFETY: the caller's promise.
        unsafe { write_error(err, err_cap, "no folder for the page's data") };
        return SWV_FAILED;
    };
    #[cfg(any(target_os = "linux", windows))]
    {
        let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            engine::open(parent, b, scale, zoom, std::path::Path::new(data_dir), url)
        }))
            .unwrap_or_else(|_| Err((SWV_FAILED, "the web view engine stopped with an error".into())));
        match opened {
            Ok(id) => {
                // SAFETY: the caller's promise.
                unsafe { *out = id };
                SWV_OK
            }
            Err((code, message)) => {
                // SAFETY: the caller's promise.
                unsafe { write_error(err, err_cap, &message) };
                code
            }
        }
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (parent, b, scale, zoom, url, out, data_dir);
        // SAFETY: the caller's promise.
        unsafe { write_error(err, err_cap, "no web view engine on this system") };
        SWV_NO_ENGINE
    }
}

/// Runs `f` on the open view `id`, if there is one.
#[cfg(any(target_os = "linux", windows))]
fn with_view<R>(id: u64, f: impl FnOnce(&mut engine::View) -> R) -> Option<R> {
    engine::with_view(id, f)
}

/// Places the view over `b` at `zoom`, with the window's scale as it is now.
#[unsafe(no_mangle)]
pub extern "C" fn swv_set_box(id: u64, b: SwvBox, scale: f64, zoom: f64) {
    #[cfg(any(target_os = "linux", windows))]
    with_view(id, |v| v.set_box(b, scale, zoom));
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (id, b, scale, zoom);
}

/// Shows (`on` not 0) or hides the view.
#[unsafe(no_mangle)]
pub extern "C" fn swv_set_visible(id: u64, on: u8) {
    #[cfg(any(target_os = "linux", windows))]
    with_view(id, |v| v.set_visible(on != 0));
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (id, on);
}

/// Gives the page the keyboard.
#[unsafe(no_mangle)]
pub extern "C" fn swv_focus(id: u64) {
    #[cfg(any(target_os = "linux", windows))]
    with_view(id, engine::View::focus);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = id;
}

/// Gives the keyboard back to the window the page is in.
#[unsafe(no_mangle)]
pub extern "C" fn swv_release_focus(id: u64) {
    #[cfg(any(target_os = "linux", windows))]
    with_view(id, engine::View::release_focus);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = id;
}

/// 1 if the page has the keyboard, else 0.
#[unsafe(no_mangle)]
pub extern "C" fn swv_has_focus(id: u64) -> u8 {
    #[cfg(any(target_os = "linux", windows))]
    return u8::from(with_view(id, |v| v.has_focus()).unwrap_or(false));
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = id;
        0
    }
}

/// Opens `url` in the page.
///
/// # Safety
/// `url` names `url_len` readable bytes (or is null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_load(id: u64, url: *const u8, url_len: usize) {
    // SAFETY: the caller's promise.
    let Some(url) = (unsafe { text(url, url_len) }) else { return };
    #[cfg(any(target_os = "linux", windows))]
    with_view(id, |v| v.load(url));
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (id, url);
}

/// Starts taking a picture of what the page shows, in place of one asked for before; [`swv_picture`]
/// says when it's there, once [`swv_pump`] has run the engine's events. The view has to be showing.
/// Answers 1 if it was started, and 0 where this can't be done: for a view that isn't open, and on
/// Windows (since version 4).
#[unsafe(no_mangle)]
pub extern "C" fn swv_ask_picture(id: u64) -> u8 {
    #[cfg(target_os = "linux")]
    return u8::from(with_view(id, engine::View::ask_picture).unwrap_or(false));
    #[cfg(not(target_os = "linux"))]
    {
        let _ = id;
        0
    }
}

/// How the picture asked for is getting on, as one of the `SWV_PICTURE_*`. One that's ready has its
/// size, in pixels, in `*w` and `*h`; if `buf` holds it whole (`w * h * 4` bytes), it's written
/// there, as red, green, blue and alpha, row by row from the top, and let go of. One that failed is
/// let go of too (since version 4).
///
/// # Safety
/// `w` and `h` are writable; `buf` is null or points at `cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_picture(id: u64, buf: *mut u8, cap: usize, w: *mut u32, h: *mut u32) -> i32 {
    #[cfg(target_os = "linux")]
    {
        with_view(id, |view| {
            let answer = match view.picture() {
                None => return SWV_PICTURE_NONE,
                Some(None) => return SWV_PICTURE_WAITING,
                Some(Some(Err(_))) => SWV_PICTURE_FAILED,
                Some(Some(Ok(picture))) => {
                    // SAFETY: the caller's promise.
                    unsafe { (*w, *h) = (picture.w, picture.h) };
                    if buf.is_null() || cap < picture.rgba.len() {
                        return SWV_PICTURE_READY;
                    }
                    // SAFETY: the caller's promise, and it fits.
                    unsafe { std::ptr::copy_nonoverlapping(picture.rgba.as_ptr(), buf, picture.rgba.len()) };
                    SWV_PICTURE_READY
                }
            };
            view.forget_picture();
            answer
        })
        .unwrap_or(SWV_PICTURE_NONE)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (id, buf, cap, w, h);
        SWV_PICTURE_NONE
    }
}

/// Destroys the view, and makes sure its window is gone from the screen before returning.
#[unsafe(no_mangle)]
pub extern "C" fn swv_close(id: u64) {
    #[cfg(any(target_os = "linux", windows))]
    engine::close_view(id);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = id;
}

/// Runs the engine's waiting events (GTK's, on Linux). Cheap when no view is open.
#[unsafe(no_mangle)]
pub extern "C" fn swv_pump() {
    #[cfg(target_os = "linux")]
    engine::pump();
}

/// How many views are open.
#[unsafe(no_mangle)]
pub extern "C" fn swv_open_count() -> usize {
    #[cfg(any(target_os = "linux", windows))]
    return engine::open_count();
    #[cfg(not(any(target_os = "linux", windows)))]
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No view is opened here (that needs a display): a number never given out, or given out and
    /// closed, finds nothing, and nothing touches GTK.
    #[test]
    fn calls_on_a_view_that_is_not_open_do_nothing() {
        let b = SwvBox { x: 0.0, y: 0.0, w: 10.0, h: 10.0 };
        for id in [0, 1, 42, u64::MAX] {
            swv_set_box(id, b, 1.0, 1.0);
            swv_set_visible(id, 0);
            swv_set_visible(id, 1);
            swv_focus(id);
            swv_release_focus(id);
            assert_eq!(swv_has_focus(id), 0);
            let url = "http://127.0.0.1:8765/";
            // SAFETY: a live string and its length.
            unsafe { swv_load(id, url.as_ptr(), url.len()) };
            assert_eq!(swv_ask_picture(id), 0);
            let (mut w, mut h) = (0, 0);
            // SAFETY: no buffer, and two locals.
            assert_eq!(unsafe { swv_picture(id, std::ptr::null_mut(), 0, &mut w, &mut h) }, SWV_PICTURE_NONE);
            swv_close(id);
            swv_close(id);
        }
        assert_eq!(swv_open_count(), 0);
        swv_pump();
    }

    #[test]
    fn an_error_is_cut_to_its_buffer_and_ended() {
        let mut buf = [0xffu8; 6];
        // SAFETY: a local buffer and its length.
        unsafe { write_error(buf.as_mut_ptr(), buf.len(), "näive text") };
        // "näive" is 6 bytes; 5 fit, and "nä" + "iv" ends on a character's edge.
        assert_eq!(&buf, b"n\xc3\xa4iv\0");
    }
}
