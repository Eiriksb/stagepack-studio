//! The one yes a talk's container needs: *Run this talk's demo?*, asked before anything of the
//! talk's reaches the engine, even its version. It is the dialog of `live_terminal::ask` in the
//! same look: the same buttons (*Run*, *Always for this folder* for a talk kept in a folder,
//! *Don't run*, which has the keyboard and is what Escape and Enter choose), the same scrolling
//! box with an always-drawn scrollbar, and the same rule that nothing is asked while another
//! dialog is open.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::recipe::Recipe;
use crate::large_files::megabyte_words;
use crate::live_terminal::{RUN_WORDS_SCROLLBAR, RunAnswer, hides};

pub const DEMO_ASK_ID: &str = "demo-ask";
pub const DEMO_YES_ID: &str = "demo-yes";
/// Not there for a packed talk, whose yes is never remembered.
pub const DEMO_ALWAYS_ID: &str = "demo-always";
pub const DEMO_NO_ID: &str = "demo-no";
/// The whole recipe, which scrolls: shown before a build only.
pub const DEMO_RECIPE_ID: &str = "demo-recipe";
/// Each line of the recipe, as it is shown, has this id with its number.
pub const DEMO_RECIPE_LINE_ID: &str = "demo-recipe-line";
pub const DEMO_TITLE_ID: &str = "demo-title";
/// Each `FROM` line, one to a line, has this id with its number.
pub const DEMO_FROM_ID: &str = "demo-from";
/// The packed image's size: shown before a load only.
pub const DEMO_SIZE_ID: &str = "demo-size";
/// Each of the sentences under the `FROM` lines has this id with its number.
pub const DEMO_LINE_ID: &str = "demo-line";

pub const DEMO_TITLE: &str = "Run this talk's demo?";
pub const DEMO_NETWORK: &str = "It can use the network.";
pub const DEMO_SEES_TALK: &str = "It sees this talk's folder as /talk.";
/// Said before a load: the yes is for these bytes, which the recipe can't vouch for.
pub const DEMO_UNCHECKED: &str = "This image was built on another computer, and can't be checked against its recipe.";
/// The most the recipe's box, and the `FROM` lines' box, is high.
const RECIPE_HEIGHT: f32 = 240.;
const FROM_HEIGHT: f32 = 96.;

/// What the container is about to do, which decides what the question shows, and what a yes is
/// for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    /// Build the image from the recipe: the whole recipe is shown.
    Build,
    /// Load the packed image: its size is shown, and the yes is for this exact archive (its
    /// sha256 as 64 hex digits, and its length in bytes).
    Load { archive: String, bytes: u64 },
    /// Start a container from an image that is there.
    Start,
}

/// What is asked.
#[derive(Clone, Debug)]
pub struct DemoQuestion {
    pub recipe: Recipe,
    /// The talk's folder, or none for a packed talk, which has no *Always for this folder*.
    pub folder: Option<PathBuf>,
    pub before: Before,
}

/// One line of a recipe as it can be seen: a trailing `\r` (a file with Windows line ends) is
/// dropped, and anything that hides is written out, so what shows is what the recipe says. A tab
/// stays.
fn shown_line(line: &str) -> String {
    let line = line.strip_suffix('\r').unwrap_or(line);
    line.chars().map(|c| if c == '\t' || !hides(c) { c.to_string() } else { format!("\\u{{{:X}}}", c as u32) }).collect()
}

/// The sentence about the size of the image, in whole megabytes.
fn size_line(bytes: u64) -> String {
    format!("The packed image is {}.", megabyte_words(bytes))
}

/// A box of `lines`, one to a line, that scrolls when it is higher than `height`, with a
/// scrollbar that is always drawn. Long lines wrap inside it. Each line has the id `line_id` with
/// its number, and the text it shows as its label.
fn scroll_box(id: &'static str, line_id: &'static str, handle: &ScrollHandle, height: f32, mono: SharedString, lines: Vec<SharedString>) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .relative()
        .max_h(px(height))
        .flex()
        .flex_col()
        .child(div().id((id, 1usize)).max_h(px(height)).overflow_y_scroll().track_scroll(handle).child(
            v_flex().min_w_0().pr(Scrollbar::width()).font_family(mono).children(lines.into_iter().enumerate().map(|(index, line)| {
                // A blank line still takes a line's room.
                let content: SharedString = if line.is_empty() { "\u{a0}".into() } else { line.clone() };
                div().id((line_id, index)).test_support().aria_label(line).min_w_0().w_full().whitespace_normal().child(content)
            })),
        ))
        .child(
            div()
                .id((id, 2usize))
                .test_support()
                .absolute()
                .inset_0()
                .child(Scrollbar::vertical(handle).id((id, 3usize)).mode(RUN_WORDS_SCROLLBAR).viewport_from_layout()),
        )
}

/// Asks `question` in `window`, and tells `answer` what was chosen, once. While another dialog is
/// showing nothing is asked, `answer` hears nothing, and this says `false`: the question is for the
/// caller to ask again.
pub fn ask_demo(
    window: &mut Window,
    cx: &mut App,
    question: DemoQuestion,
    answer: impl Fn(RunAnswer, &mut Window, &mut App) + 'static,
) -> bool {
    if window.has_active_dialog(cx) {
        return false;
    }
    let answered = Rc::new(Cell::new(false));
    let answer = Rc::new(answer);
    let no_focus = cx.focus_handle();
    let no_focus_later = no_focus.clone();
    let recipe_scroll = ScrollHandle::new();
    let from_scroll = ScrollHandle::new();
    let finish = {
        let (answered, answer) = (answered.clone(), answer.clone());
        move |chosen: RunAnswer, window: &mut Window, cx: &mut App| -> bool {
            if answered.replace(true) {
                return false;
            }
            answer(chosen, window, cx);
            true
        }
    };
    let finish = Rc::new(finish);
    window.open_dialog(cx, {
        let finish = finish.clone();
        move |dialog, _, cx| {
            let choose = |chosen: RunAnswer| {
                let finish = finish.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if finish(chosen, window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            let (escape, enter) = (finish.clone(), finish.clone());
            let mono = cx.theme().mono_font_family.clone();
            let from: Vec<SharedString> = question.recipe.from.iter().map(|line| SharedString::from(shown_line(line))).collect();
            let mut sentences: Vec<SharedString> = vec![DEMO_NETWORK.into(), DEMO_SEES_TALK.into()];
            let size = match &question.before {
                Before::Load { bytes, .. } => {
                    sentences.push(DEMO_UNCHECKED.into());
                    Some(SharedString::from(size_line(*bytes)))
                }
                _ => None,
            };
            let recipe_lines: Option<Vec<SharedString>> = (question.before == Before::Build)
                .then(|| question.recipe.text.split('\n').map(|line| SharedString::from(shown_line(line))).collect());
            dialog
                .title(div().id(DEMO_TITLE_ID).test_support().aria_label(DEMO_TITLE).child(DEMO_TITLE))
                .close_button(false)
                .overlay_closable(false)
                .on_cancel(move |_, window, cx| escape(RunAnswer::DontRun, window, cx))
                // Enter with the keyboard on nothing in particular is not a yes.
                .on_ok(move |_, window, cx| enter(RunAnswer::DontRun, window, cx))
                .child(
                    v_flex()
                        .id(DEMO_ASK_ID)
                        .test_support()
                        .aria_label(DEMO_TITLE)
                        .gap_2()
                        .child(scroll_box("demo-froms", DEMO_FROM_ID, &from_scroll, FROM_HEIGHT, mono.clone(), from))
                        .children(size.map(|line| div().id(DEMO_SIZE_ID).test_support().aria_label(line.clone()).child(line)))
                        .child(v_flex().gap_1().children(sentences.into_iter().enumerate().map(|(index, line)| {
                            div().id((DEMO_LINE_ID, index)).test_support().aria_label(line.clone()).min_w_0().whitespace_normal().text_sm().child(line)
                        })))
                        .children(recipe_lines.map(|lines| {
                            let whole = SharedString::from(lines.iter().map(|line| line.as_ref()).collect::<Vec<_>>().join("\n"));
                            div()
                                .id(DEMO_RECIPE_ID)
                                .test_support()
                                .aria_label(whole)
                                .child(scroll_box("demo-recipe-box", DEMO_RECIPE_LINE_ID, &recipe_scroll, RECIPE_HEIGHT, mono, lines))
                        })),
                )
                .footer(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(Button::new(DEMO_NO_ID).primary().label("Don't run").track_focus(&no_focus).on_click(choose(RunAnswer::DontRun)))
                        .when(question.folder.is_some(), |footer| {
                            footer.child(Button::new(DEMO_ALWAYS_ID).ghost().label("Always for this folder").on_click(choose(RunAnswer::Always)))
                        })
                        .child(Button::new(DEMO_YES_ID).ghost().label("Run").on_click(choose(RunAnswer::Run))),
                )
        }
    });
    // The keyboard starts on Don't run.
    window.defer(cx, move |window, cx| no_focus_later.focus(window, cx));
    true
}
