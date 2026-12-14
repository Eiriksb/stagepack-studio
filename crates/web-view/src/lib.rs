//! The live web page's engine, as a library the app loads when a show opens its first page.
//!
//! The app never links this library or the engine under it (WebKitGTK 4.1, GTK 3, libsoup 3 and
//! JavaScriptCore on Linux; WebView2 on Windows). It loads it with `dlopen`/`LoadLibraryW` and
//! calls only the C functions below, so a computer without WebKitGTK still runs the app, and a
//! talk without `<Web>` never loads the engine.
//!
//! Every function runs on the app's main thread. A view is a pointer from [`swv_open`], used until
//! [`swv_close`]. Boxes are in the window's logical pixels; `scale` is the window's scale (logical
//! to physical). Text is UTF-8, passed as a pointer and a length.

use std::ffi::c_void;

#[cfg(any(target_os = "linux", windows))]
mod engine;

/// The version of the functions below. The app refuses a library with another.
pub const SWV_ABI_VERSION: u32 = 1;

/// [`swv_open`] made a view.
pub const SWV_OK: i32 = 0;
/// There's no engine to embed on this computer.
pub const SWV_NO_ENGINE: i32 = 1;
/// The engine is there but the view couldn't be made; the reason is in the error buffer.
pub const SWV_FAILED: i32 = 2;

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
/// `url` in it if there is one. On [`SWV_OK`], `*out` is the view.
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
    out: *mut *mut c_void,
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
            Ok(view) => {
                // SAFETY: the caller's promise.
                unsafe { *out = Box::into_raw(view).cast() };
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

#[cfg(any(target_os = "linux", windows))]
/// # Safety
/// `view` came from [`swv_open`] and wasn't closed.
unsafe fn view<'a>(view: *mut c_void) -> &'a mut engine::View {
    // SAFETY: the caller's promise.
    unsafe { &mut *view.cast::<engine::View>() }
}

/// Places the view over `b` at `zoom`, with the window's scale as it is now.
///
/// # Safety
/// `v` came from [`swv_open`] and wasn't closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_set_box(v: *mut c_void, b: SwvBox, scale: f64, zoom: f64) {
    #[cfg(any(target_os = "linux", windows))]
    // SAFETY: the caller's promise.
    unsafe { view(v) }.set_box(b, scale, zoom);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (v, b, scale, zoom);
}

/// Shows (`on` not 0) or hides the view.
///
/// # Safety
/// `v` came from [`swv_open`] and wasn't closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_set_visible(v: *mut c_void, on: u8) {
    #[cfg(any(target_os = "linux", windows))]
    // SAFETY: the caller's promise.
    unsafe { view(v) }.set_visible(on != 0);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (v, on);
}

/// Gives the page the keyboard.
///
/// # Safety
/// `v` came from [`swv_open`] and wasn't closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_focus(v: *mut c_void) {
    #[cfg(any(target_os = "linux", windows))]
    // SAFETY: the caller's promise.
    unsafe { view(v) }.focus();
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = v;
}

/// Gives the keyboard back to the window the page is in.
///
/// # Safety
/// `v` came from [`swv_open`] and wasn't closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_release_focus(v: *mut c_void) {
    #[cfg(any(target_os = "linux", windows))]
    // SAFETY: the caller's promise.
    unsafe { view(v) }.release_focus();
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = v;
}

/// 1 if the page has the keyboard, else 0.
///
/// # Safety
/// `v` came from [`swv_open`] and wasn't closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_has_focus(v: *mut c_void) -> u8 {
    #[cfg(any(target_os = "linux", windows))]
    // SAFETY: the caller's promise.
    return u8::from(unsafe { view(v) }.has_focus());
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = v;
        0
    }
}

/// Opens `url` in the page.
///
/// # Safety
/// `v` came from [`swv_open`] and wasn't closed; `url` names `url_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_load(v: *mut c_void, url: *const u8, url_len: usize) {
    // SAFETY: the caller's promise.
    let Some(url) = (unsafe { text(url, url_len) }) else { return };
    #[cfg(any(target_os = "linux", windows))]
    // SAFETY: the caller's promise.
    unsafe { view(v) }.load(url);
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (v, url);
}

/// Destroys the view, and makes sure its window is gone from the screen before returning.
///
/// # Safety
/// `v` came from [`swv_open`] and wasn't closed; it isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn swv_close(v: *mut c_void) {
    #[cfg(any(target_os = "linux", windows))]
    if !v.is_null() {
        // SAFETY: the caller's promise: this is the box `swv_open` gave out.
        engine::close(unsafe { Box::from_raw(v.cast::<engine::View>()) });
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = v;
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
