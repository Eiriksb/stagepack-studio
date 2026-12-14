//! The live web page's view: how its zoom is worked out, that a window with no native handle
//! (every test window) gets no view, that a missing engine is said as one, and the fake page.

use gpui_kit::{
    App, AppContext as _, Bounds, Context, IntoElement, Point, Render, TestAppContext, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use stagepack_studio::web_view::{
    ENGINE_NAME, FakeSurface, PaneBox, SurfaceCall, WebSurface, WebViewError, check_engine_at, open_surface, zoom_for,
};

#[test]
fn zoom_maps_box_pixels_to_slide_units() {
    assert_eq!(zoom_for(500.0, 1000.0), 0.5);
    assert_eq!(zoom_for(2000.0, 1000.0), 2.0);
}

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui_kit::test]
fn a_test_window_has_no_handle_so_no_surface(cx: &mut TestAppContext) {
    let data = tempfile::tempdir().unwrap();
    let (handle, _) = cx.update(|cx: &mut App| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(800.), px(600.)),
            })),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Empty)).expect("open test window")
    });
    let opened = cx
        .update_window(handle, |_, window, _| {
            let b = PaneBox { x: 100.0, y: 100.0, w: 400.0, h: 300.0 };
            open_surface(window, data.path(), b, 1.0).map(|_| ())
        })
        .unwrap();
    assert_eq!(opened, Err(WebViewError::NoWindowHandle));
}

#[test]
fn a_missing_engine_library_is_no_engine() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join(ENGINE_NAME);
    assert_eq!(check_engine_at(&missing), Err(WebViewError::NoEngine));
    // A file that isn't a library, as when the engine under it can't be loaded either.
    std::fs::write(&missing, b"not a library").unwrap();
    assert_eq!(check_engine_at(&missing), Err(WebViewError::NoEngine));
}

#[test]
fn a_fake_surface_records_its_calls_and_its_close() {
    let fake = FakeSurface::new();
    let (calls, focused) = (fake.calls.clone(), fake.focused.clone());
    let mut surface: Box<dyn WebSurface> = Box::new(fake);
    let b = PaneBox { x: 1.0, y: 2.0, w: 3.0, h: 4.0 };
    surface.set_box(b, 0.5);
    surface.set_visible(false);
    surface.load("http://127.0.0.1:8765/");
    assert!(!surface.has_focus());
    surface.focus();
    assert!(surface.has_focus() && focused.get());
    surface.release_focus();
    assert!(!surface.has_focus());
    // The page takes the keys by a click, which the test stands in for.
    focused.set(true);
    assert!(surface.has_focus());
    drop(surface);
    assert_eq!(
        *calls.borrow(),
        vec![
            SurfaceCall::SetBox(b, 0.5),
            SurfaceCall::SetVisible(false),
            SurfaceCall::Load("http://127.0.0.1:8765/".into()),
            SurfaceCall::Focus,
            SurfaceCall::ReleaseFocus,
            SurfaceCall::Closed,
        ]
    );
}
