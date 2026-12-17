//! Loading the live web page's engine library (crates/web-view) and calling it.
//!
//! The app doesn't link the library or the browser engine under it: it's loaded the first time a
//! page is opened, and never let go of (GTK can't be unloaded). A library that's missing, or that
//! can't load because WebKitGTK is missing, means no engine.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::num::NonZeroU64;
use std::sync::OnceLock;

use super::{PagePicture, PaneBox, WebSurface, WebViewError};

/// The environment variable that names the engine library, for tests and for those who keep it
/// elsewhere. A shipped build ignores it.
pub const ENGINE_ENV: &str = "STUDIO_WEB_VIEW";

/// What the engine library's file is called.
pub const ENGINE_NAME: &str = if cfg!(windows) {
    "stagepack_web_view.dll"
} else if cfg!(target_os = "macos") {
    "libstagepack_web_view.dylib"
} else {
    "libstagepack_web_view.so"
};

/// The version of the library's functions this app calls; crates/web-view's `SWV_ABI_VERSION`.
const ABI_VERSION: u32 = 4;
/// The library's answers from `swv_open` (crates/web-view's `SWV_*`).
const SWV_OK: i32 = 0;
const SWV_NO_ENGINE: i32 = 1;
/// And from `swv_picture`.
const SWV_PICTURE_WAITING: i32 = 1;
const SWV_PICTURE_READY: i32 = 2;

/// A box in the window, in logical pixels: crates/web-view's `SwvBox`.
#[repr(C)]
#[derive(Clone, Copy)]
struct SwvBox {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl From<PaneBox> for SwvBox {
    fn from(b: PaneBox) -> Self {
        SwvBox { x: f64::from(b.x), y: f64::from(b.y), w: f64::from(b.w), h: f64::from(b.h) }
    }
}

type VersionFn = unsafe extern "C" fn() -> u32;
type OpenFn = unsafe extern "C" fn(
    u64,
    SwvBox,
    f64,
    f64,
    *const u8,
    usize,
    *const u8,
    usize,
    *mut u64,
    *mut u8,
    usize,
) -> i32;
// A view is the number `swv_open` gave out; once closed, the library ignores it.
type SetBoxFn = unsafe extern "C" fn(u64, SwvBox, f64, f64);
type SetVisibleFn = unsafe extern "C" fn(u64, u8);
type ViewFn = unsafe extern "C" fn(u64);
type HasFocusFn = unsafe extern "C" fn(u64) -> u8;
type LoadFn = unsafe extern "C" fn(u64, *const u8, usize);
type AskPictureFn = unsafe extern "C" fn(u64) -> u8;
type PictureFn = unsafe extern "C" fn(u64, *mut u8, usize, *mut u32, *mut u32) -> i32;
type PumpFn = unsafe extern "C" fn();
type CountFn = unsafe extern "C" fn() -> usize;

/// The library's functions.
#[derive(Clone, Copy)]
pub(super) struct Engine {
    open: OpenFn,
    set_box: SetBoxFn,
    set_visible: SetVisibleFn,
    focus: ViewFn,
    release_focus: ViewFn,
    has_focus: HasFocusFn,
    load: LoadFn,
    ask_picture: AskPictureFn,
    picture: PictureFn,
    close: ViewFn,
    pump: PumpFn,
    open_count: CountFn,
}

static ENGINE: OnceLock<Result<Engine, WebViewError>> = OnceLock::new();

/// The engine, loaded the first time it's asked for.
fn engine() -> Result<Engine, WebViewError> {
    ENGINE
        .get_or_init(|| match find_engine() {
            Some(path) => load_at(&path),
            None => Err(WebViewError::NoEngine),
        })
        .clone()
}

/// The engine if it has been loaded; never loads it.
pub(super) fn loaded() -> Option<Engine> {
    ENGINE.get().and_then(|e| e.as_ref().ok().copied())
}

/// Where the engine library is: beside the app's program; for a build that isn't shipped, the
/// file `STUDIO_WEB_VIEW` names if it's set (and nowhere else), and the folder above the program
/// too (a test or an example runs from a folder below the one the library is built in).
pub fn find_engine() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let here = exe.parent()?;
    if cfg!(feature = "shipped") {
        let beside = here.join(ENGINE_NAME);
        return beside.is_file().then_some(beside);
    }
    if let Some(named) = std::env::var_os(ENGINE_ENV).filter(|named| !named.is_empty()) {
        let named = PathBuf::from(named);
        return named.is_file().then_some(named);
    }
    [Some(here), here.parent()]
        .into_iter()
        .flatten()
        .map(|dir| dir.join(ENGINE_NAME))
        .find(|path| path.is_file())
}

/// Loads the engine library at `path` and checks it, without keeping it as the app's engine.
/// A file that's missing or won't load (WebKitGTK missing, say) gives [`WebViewError::NoEngine`].
pub fn check_engine_at(path: &Path) -> Result<(), WebViewError> {
    load_at(path).map(|_| ())
}

fn load_at(path: &Path) -> Result<Engine, WebViewError> {
    let library = match native::open(path) {
        Ok(library) => library,
        Err(why) => {
            eprintln!("stagepack-studio: no web page engine at {}: {why}", path.display());
            return Err(WebViewError::NoEngine);
        }
    };
    let other_build = || WebViewError::Failed(format!("{} is from another build of Stagepack Studio", path.display()));
    macro_rules! symbol {
        ($name:literal, $ty:ty) => {{
            let found = native::symbol(library, $name).ok_or_else(other_build)?;
            // SAFETY: crates/web-view exports this name with this signature (checked by the
            // version below).
            unsafe { std::mem::transmute::<*mut c_void, $ty>(found) }
        }};
    }
    let version = symbol!(c"swv_abi_version", VersionFn);
    // SAFETY: takes nothing, returns a number.
    if unsafe { version() } != ABI_VERSION {
        return Err(other_build());
    }
    Ok(Engine {
        open: symbol!(c"swv_open", OpenFn),
        set_box: symbol!(c"swv_set_box", SetBoxFn),
        set_visible: symbol!(c"swv_set_visible", SetVisibleFn),
        focus: symbol!(c"swv_focus", ViewFn),
        release_focus: symbol!(c"swv_release_focus", ViewFn),
        has_focus: symbol!(c"swv_has_focus", HasFocusFn),
        load: symbol!(c"swv_load", LoadFn),
        ask_picture: symbol!(c"swv_ask_picture", AskPictureFn),
        picture: symbol!(c"swv_picture", PictureFn),
        close: symbol!(c"swv_close", ViewFn),
        pump: symbol!(c"swv_pump", PumpFn),
        open_count: symbol!(c"swv_open_count", CountFn),
    })
}

impl Engine {
    pub(super) fn pump(self) {
        // SAFETY: takes nothing; called on the main thread, as every call is.
        unsafe { (self.pump)() }
    }

    pub(super) fn open_count(self) -> usize {
        // SAFETY: takes nothing.
        unsafe { (self.open_count)() }
    }
}

/// Opens a page's view as a child of the window `parent` (its X11 id or `HWND`).
pub(super) fn open(
    parent: u64,
    data_dir: &Path,
    b: PaneBox,
    scale: f64,
    zoom: f64,
) -> Result<Box<dyn WebSurface>, WebViewError> {
    let engine = engine()?;
    let data_dir = data_dir
        .to_str()
        .ok_or_else(|| WebViewError::Failed(format!("the folder {} has a name that isn't UTF-8", data_dir.display())))?;
    let mut view: u64 = 0;
    let mut error = [0u8; 512];
    // SAFETY: `parent` is the live window's; the text and out-pointers are locals that outlive
    // the call; `error`'s length is passed with it.
    let answer = unsafe {
        (engine.open)(
            parent,
            b.into(),
            scale,
            zoom,
            data_dir.as_ptr(),
            data_dir.len(),
            std::ptr::null(),
            0,
            &mut view,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    let words = || {
        let end = error.iter().position(|&c| c == 0).unwrap_or(error.len());
        String::from_utf8_lossy(&error[..end]).into_owned()
    };
    match (answer, NonZeroU64::new(view)) {
        (SWV_OK, Some(view)) => Ok(Box::new(EngineSurface { engine, view, scale })),
        (SWV_NO_ENGINE, _) => Err(WebViewError::NoEngine),
        _ => Err(WebViewError::Failed(words())),
    }
}

/// A page in the engine library.
struct EngineSurface {
    engine: Engine,
    view: NonZeroU64,
    /// The window's scale. gpui-fast reads it once for the whole program on X11 (and the library
    /// ignores it on Windows, where it reads the window's own DPI at every move), so it's the
    /// scale now on every `set_box`.
    scale: f64,
}

impl WebSurface for EngineSurface {
    fn set_box(&mut self, b: PaneBox, zoom: f64) {
        // SAFETY (this and below): the library's calls take a view's number, and ignore one that
        // isn't open; all run on the main thread.
        unsafe { (self.engine.set_box)(self.view.get(), b.into(), self.scale, zoom) }
    }

    fn set_visible(&mut self, on: bool) {
        unsafe { (self.engine.set_visible)(self.view.get(), u8::from(on)) }
    }

    fn focus(&mut self) {
        unsafe { (self.engine.focus)(self.view.get()) }
    }

    fn release_focus(&mut self) {
        unsafe { (self.engine.release_focus)(self.view.get()) }
    }

    fn has_focus(&self) -> bool {
        unsafe { (self.engine.has_focus)(self.view.get()) != 0 }
    }

    fn load(&mut self, url: &str) {
        unsafe { (self.engine.load)(self.view.get(), url.as_ptr(), url.len()) }
    }

    fn ask_picture(&mut self) -> bool {
        unsafe { (self.engine.ask_picture)(self.view.get()) != 0 }
    }

    fn picture(&mut self) -> PagePicture {
        let (mut w, mut h) = (0, 0);
        // Its size first; then the picture itself, which the library lets go of.
        match unsafe { (self.engine.picture)(self.view.get(), std::ptr::null_mut(), 0, &mut w, &mut h) } {
            SWV_PICTURE_WAITING => PagePicture::Waiting,
            SWV_PICTURE_READY => {
                let mut rgba = vec![0; w as usize * h as usize * 4];
                // SAFETY: `rgba`'s length is passed with it.
                match unsafe { (self.engine.picture)(self.view.get(), rgba.as_mut_ptr(), rgba.len(), &mut w, &mut h) } {
                    SWV_PICTURE_READY => PagePicture::Ready { w, h, rgba },
                    _ => PagePicture::None,
                }
            }
            _ => PagePicture::None,
        }
    }
}

impl Drop for EngineSurface {
    fn drop(&mut self) {
        // SAFETY: as above; the number isn't used again.
        unsafe { (self.engine.close)(self.view.get()) }
    }
}

#[cfg(unix)]
mod native {
    use std::ffi::{CStr, CString, c_void};
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;

    /// A loaded library; never closed.
    #[derive(Clone, Copy)]
    pub(super) struct Library(*mut c_void);

    pub(super) fn open(path: &Path) -> Result<Library, String> {
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: a zero-ended path. The library's own start-up code only sets up Rust's.
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if handle.is_null() {
            // SAFETY: dlerror's text is valid until the next dl call on this thread.
            let why = unsafe { libc::dlerror() };
            return Err(if why.is_null() {
                "it can't be loaded".into()
            } else {
                unsafe { CStr::from_ptr(why) }.to_string_lossy().into_owned()
            });
        }
        Ok(Library(handle))
    }

    pub(super) fn symbol(library: Library, name: &CStr) -> Option<*mut c_void> {
        // SAFETY: a live handle and a zero-ended name.
        let found = unsafe { libc::dlsym(library.0, name.as_ptr()) };
        (!found.is_null()).then_some(found)
    }
}

#[cfg(windows)]
mod native {
    use std::ffi::{CStr, c_void};
    use std::os::windows::ffi::OsStrExt as _;
    use std::path::Path;

    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    /// A loaded library; never freed.
    #[derive(Clone, Copy)]
    pub(super) struct Library(HMODULE);

    pub(super) fn open(path: &Path) -> Result<Library, String> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a zero-ended wide path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(Library(module))
    }

    pub(super) fn symbol(library: Library, name: &CStr) -> Option<*mut c_void> {
        // SAFETY: a live module and a zero-ended name.
        let found = unsafe { GetProcAddress(library.0, name.as_ptr().cast()) }?;
        Some(found as *mut c_void)
    }
}
