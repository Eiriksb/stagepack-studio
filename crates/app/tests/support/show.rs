//! A rehearsal of a talk opened in a test's window: its two windows, waiting on them, and clicks
//! on the slide as the audience sees it.

use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Point, TestAppContext, px};
use gpui_kit::test::TestWindowExt as _;
use stagepack_studio::present_view::{COUNTER_ID, Presentation};
use stagepack_studio::slide_canvas::SlideCanvas;

use super::typing::Typing;

pub fn render(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let _ = cx.update_window(window, |_, window, cx| window.render_frame(cx));
    cx.run_until_parked();
}

/// Lets real time and the test clock pass, drawing `windows`, until `done` or `seconds` run out.
pub fn until_in(cx: &mut TestAppContext, windows: &[AnyWindowHandle], seconds: u64, mut done: impl FnMut(&mut TestAppContext) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        for window in windows {
            render(cx, *window);
        }
        if done(cx) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
}

/// A show of the talk, rehearsing: its audience's window and its presenter's.
pub struct Rehearsal {
    pub show: Entity<Presentation>,
    pub audience: AnyWindowHandle,
    pub presenter: AnyWindowHandle,
}

impl Rehearsal {
    pub fn windows(&self) -> [AnyWindowHandle; 2] {
        [self.audience, self.presenter]
    }

    pub fn canvas(&self, cx: &TestAppContext) -> Entity<SlideCanvas> {
        let view = cx.read(|cx| self.show.read(cx).audience()).expect("the audience's window is open").1;
        cx.read(|cx| view.read(cx).current().clone())
    }

    pub fn counter(&self, cx: &mut TestAppContext) -> String {
        cx.update_window(self.presenter, |_, window, cx| {
            window.render_frame(cx);
            window.find(COUNTER_ID).label().map(str::to_string).expect("a counter")
        })
        .unwrap()
    }

    pub fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.simulate_keystrokes(self.presenter, keys);
        cx.run_until_parked();
    }

    /// A click at (`x`, `y`) on the slide as the audience's window shows it.
    pub fn click_slide(&self, cx: &mut TestAppContext, x: f32, y: f32) {
        let canvas = self.canvas(cx);
        let slide = canvas.read_with(cx, |canvas, _| canvas.slide_bounds()).expect("the slide is drawn");
        let unit = f32::from(slide.size.width) / 1920.;
        let at = slide.origin + Point { x: px(x * unit), y: px(y * unit) };
        cx.update_window(self.audience, |_, window, cx| {
            window.render_frame(cx);
            let modifiers = Modifiers::default();
            window.dispatch_event(MouseMoveEvent { position: at, pressed_button: None, modifiers }.to_platform_input(), cx);
            window.dispatch_event(
                MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false }.to_platform_input(),
                cx,
            );
            window.dispatch_event(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }.to_platform_input(), cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

/// Starts a rehearsal of the talk in `typing`'s window.
pub fn rehearse(typing: &Typing, cx: &mut TestAppContext) -> Rehearsal {
    typing.press(cx, "shift-f5");
    cx.run_until_parked();
    the_show(typing, cx)
}

/// The show that has started from `typing`'s window.
#[allow(dead_code)]
pub fn the_show(typing: &Typing, cx: &mut TestAppContext) -> Rehearsal {
    let show = typing.view.read_with(cx, |view, _| view.current_show()).expect("a show was started");
    let (audience, presenter) = cx.read(|cx| {
        let show = show.read(cx);
        (show.audience().expect("an audience window").0, show.presenter().expect("a presenter window").0)
    });
    let rehearsal = Rehearsal { show, audience, presenter };
    for window in rehearsal.windows() {
        render(cx, window);
    }
    rehearsal
}
