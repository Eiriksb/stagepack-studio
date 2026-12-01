//! The dialog that asks for the yes to fetch background maps: *Load background maps from
//! OpenFreeMap?*, what that sends and where, with *Allow* and *Not now*. It has the look of
//! `demo::ask` and `live_terminal::ask`: *Not now* has the keyboard, and is what Escape and Enter
//! choose; a click beside the dialog does nothing; nothing is asked while another dialog is open.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

use super::{MAP_TILES_LINE, MAP_TILES_QUESTION, TilesAnswer};

pub const MAP_TILES_ASK_ID: &str = "map-tiles-ask";
pub const MAP_TILES_TITLE_ID: &str = "map-tiles-title";
/// The line under the question.
pub const MAP_TILES_LINE_ID: &str = "map-tiles-line";
pub const MAP_TILES_ALLOW_ID: &str = "map-tiles-allow";
pub const MAP_TILES_NOT_NOW_ID: &str = "map-tiles-not-now";

/// Asks in `window` whether to load background maps, and tells `answer` what was chosen, once:
/// [`TilesAnswer::Allowed`] or [`TilesAnswer::NotNow`]. While another dialog is showing nothing is
/// asked, `answer` hears nothing, and this says `false`: the question is for the caller to ask
/// again.
pub fn ask_tiles(window: &mut Window, cx: &mut App, answer: impl Fn(TilesAnswer, &mut Window, &mut App) + 'static) -> bool {
    if window.has_active_dialog(cx) {
        return false;
    }
    let answered = Rc::new(Cell::new(false));
    let answer = Rc::new(answer);
    let not_now_focus = cx.focus_handle();
    let not_now_later = not_now_focus.clone();
    let finish = Rc::new(move |chosen: TilesAnswer, window: &mut Window, cx: &mut App| -> bool {
        if answered.replace(true) {
            return false;
        }
        answer(chosen, window, cx);
        true
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let choose = |chosen: TilesAnswer| {
            let finish = finish.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                if finish(chosen, window, cx) {
                    window.close_dialog(cx);
                }
            }
        };
        let (escape, enter) = (finish.clone(), finish.clone());
        dialog
            .title(div().id(MAP_TILES_TITLE_ID).test_support().aria_label(MAP_TILES_QUESTION).child(MAP_TILES_QUESTION))
            .close_button(false)
            .overlay_closable(false)
            .on_cancel(move |_, window, cx| escape(TilesAnswer::NotNow, window, cx))
            // Enter with the keyboard on nothing in particular is not a yes.
            .on_ok(move |_, window, cx| enter(TilesAnswer::NotNow, window, cx))
            .child(
                v_flex()
                    .id(MAP_TILES_ASK_ID)
                    .test_support()
                    .aria_label(MAP_TILES_QUESTION)
                    .gap_2()
                    .child(div().id(MAP_TILES_LINE_ID).test_support().aria_label(MAP_TILES_LINE).whitespace_normal().child(MAP_TILES_LINE)),
            )
            .footer(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(Button::new(MAP_TILES_NOT_NOW_ID).primary().label("Not now").track_focus(&not_now_focus).on_click(choose(TilesAnswer::NotNow)))
                    .child(Button::new(MAP_TILES_ALLOW_ID).ghost().label("Allow").on_click(choose(TilesAnswer::Allowed))),
            )
    });
    // The keyboard starts on Not now.
    window.defer(cx, move |window, cx| not_now_later.focus(window, cx));
    true
}
