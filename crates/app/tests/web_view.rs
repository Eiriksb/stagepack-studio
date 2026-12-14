//! The live web page's view: how its zoom is worked out, and that a window with no native handle
//! (every test window) gets no view.

use gpui_kit::{
    App, AppContext as _, Bounds, Context, IntoElement, Point, Render, TestAppContext, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use stagepack_studio::web_view::{PaneBox, WebViewError, open_surface, zoom_for};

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
