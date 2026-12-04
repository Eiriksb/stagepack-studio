//! *Components…*: your library, one row per component with its comment and its state, and on
//! each a way to open its file, to build it and to take it out of the library.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use slides_engine::{COMPONENTS_FOLDER, ComponentState};

use super::LibraryEntry;
use super::opener::Opener;
use crate::workspace_view::{self, WorkspaceView};

pub const LIBRARY_WINDOW_ID: &str = "library-window";
/// Why the library can't be shown, in place of its rows.
pub const LIBRARY_PROBLEM_ID: &str = "library-problem";
/// What came of the last thing asked of the window, when it didn't go as asked.
pub const LIBRARY_SAID_ID: &str = "library-said";
/// The question asked before a component is removed, or someone else's built.
pub const LIBRARY_ASKED_ID: &str = "library-asked";
/// The question's yes, *Remove* or *Build*.
pub const LIBRARY_YES_ID: &str = "library-yes";
/// The question's *Cancel*.
pub const LIBRARY_NO_ID: &str = "library-no";

/// The id of the row of the component `tag`.
pub fn row_id(tag: &str) -> SharedString {
    format!("library-row-{tag}").into()
}

/// The id of the *Open file* of the component `tag`.
pub fn open_id(tag: &str) -> SharedString {
    format!("library-open-{tag}").into()
}

/// The id of the *Build* of the component `tag`.
pub fn build_id(tag: &str) -> SharedString {
    format!("library-build-{tag}").into()
}

/// The id of the *Remove* of the component `tag`.
pub fn remove_id(tag: &str) -> SharedString {
    format!("library-remove-{tag}").into()
}

/// The id of the state of the component `tag`.
pub fn state_id(tag: &str) -> SharedString {
    format!("library-state-{tag}").into()
}

/// What a row says of `entry`'s state.
pub fn state_words(entry: &LibraryEntry) -> &'static str {
    if entry.imported {
        return "From someone else, not built";
    }
    match entry.state {
        ComponentState::UpToDate => "Built",
        ComponentState::NeedsBuilding => "Needs building",
        ComponentState::OutOfDate => "Out of date",
    }
}

/// What's asked before `tag` is taken out of the library.
pub fn remove_question(tag: &str) -> String {
    format!("Remove {tag} from your library? Talks that use it keep their own copy.")
}

/// What's asked before someone else's `tag` is built.
pub fn build_question(tag: &str) -> String {
    format!("{tag} came from someone else. Build its code on this computer?")
}

/// What's said when no program opened `file`, which is at `path`.
pub fn not_opened(file: &str, path: &std::path::Path) -> String {
    format!("No program opened {file}. It's at {}.", path.display())
}

/// What's asked, and of which component.
#[derive(Clone)]
enum Asking {
    Remove(String),
    /// Someone else's component, by tag and the hash of the source shown when it was asked.
    Build(String, String),
}

/// The window, kept while it's open. What it lists is the library's entries as the app last
/// looked at them, read from the window that opened it each time it's drawn.
pub struct LibraryWindow {
    view: WeakEntity<WorkspaceView>,
    opener: Opener,
    asking: Option<Asking>,
    said: Option<SharedString>,
    _observing: Option<Subscription>,
}

impl LibraryWindow {
    fn open_file(&mut self, entry: &LibraryEntry, cx: &mut Context<Self>) {
        let Some(library) = self.library(cx) else { return };
        // Only ever a file of the library's own, of a name a component's file can have.
        if !slides_components::safe_stem(&entry.file) {
            return;
        }
        let name = format!("{}.rs", entry.file);
        let path = library.root().join(COMPONENTS_FOLDER).join(&name);
        let opener = self.opener.clone();
        self.said = None;
        // The system's opener is waited for, so it's run off the window's thread.
        cx.spawn(async move |this, cx| {
            let opening = path.clone();
            let opened = cx.background_spawn(async move { opener(&opening) }).await;
            if opened.is_err() {
                this.update(cx, |this, cx| this.say(not_opened(&name, &path), cx)).ok();
            }
        })
        .detach();
        cx.notify();
    }

    /// Builds `entry`: someone else's once asked, and only the source asked about; yours by
    /// building the library, which builds each of yours that isn't up to date, with its checks.
    fn build(&mut self, entry: &LibraryEntry, cx: &mut Context<Self>) {
        self.said = None;
        if entry.imported {
            self.asking = Some(Asking::Build(entry.tag.clone(), entry.source_hash.clone()));
        } else {
            workspace_view::look_at_library_now(cx);
        }
        cx.notify();
    }

    fn ask_to_remove(&mut self, entry: &LibraryEntry, cx: &mut Context<Self>) {
        self.said = None;
        self.asking = Some(Asking::Remove(entry.tag.clone()));
        cx.notify();
    }

    fn answer(&mut self, yes: bool, cx: &mut Context<Self>) {
        let Some(asking) = self.asking.take() else { return };
        cx.notify();
        if !yes {
            return;
        }
        match asking {
            Asking::Build(tag, asked_about) => workspace_view::build_imported_in_library(tag, asked_about, cx),
            Asking::Remove(tag) => self.remove(tag, cx),
        }
    }

    /// Takes `tag` out of the library off the window's thread, as that reads every source, then
    /// has the app look at the library again.
    fn remove(&mut self, tag: String, cx: &mut Context<Self>) {
        let Some(library) = self.library(cx) else { return };
        let library = super::Library::clone(&library);
        cx.spawn(async move |this, cx| {
            let removing = tag.clone();
            let removed = cx.background_spawn(async move { library.remove(&removing) }).await;
            // Looked at again even if the window was closed meanwhile.
            cx.update(workspace_view::look_at_library_now);
            if let Err(error) = removed {
                this.update(cx, |this, cx| this.say(format!("{tag} couldn't be removed from your library: {error}."), cx)).ok();
            }
        })
        .detach();
    }

    fn library(&self, cx: &App) -> Option<std::rc::Rc<super::Library>> {
        self.view.upgrade().and_then(|view| view.read(cx).library(cx))
    }

    fn say(&mut self, said: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.said = Some(said.into());
        cx.notify();
    }
}

impl Render for LibraryWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (problem, entries) = match self.view.upgrade() {
            Some(view) => {
                let view = view.read(cx);
                (view.library_problem(cx), view.library_entries(cx).to_vec())
            }
            None => (None, Vec::new()),
        };
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let border = cx.theme().border;
        let asking = self.asking.clone();
        let rows = entries.into_iter().map(|entry| {
            let tag = entry.tag.clone();
            let up_to_date = entry.state == ComponentState::UpToDate && !entry.imported;
            let (opened, built, removed) = (entry.clone(), entry.clone(), entry.clone());
            h_flex()
                .id(row_id(&tag))
                .test_support()
                .aria_label(SharedString::from(tag.clone()))
                .gap_3()
                .py_2()
                .border_b_1()
                .border_color(border)
                .justify_between()
                .child(
                    v_flex()
                        .gap_1()
                        .min_w_0()
                        .child(said(format!("library-tag-{tag}"), tag.clone()))
                        .when_some(entry.comment.clone(), |this, comment| {
                            this.child(div().text_sm().text_color(muted).child(said(format!("library-comment-{tag}"), comment)))
                        })
                        .child(div().text_sm().text_color(muted).child(said(state_id(&tag), state_words(&entry)))),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_none()
                        .child(
                            Button::new(open_id(&tag))
                                .small()
                                .ghost()
                                .label("Open file")
                                .on_click(cx.listener(move |this, _, _, cx| this.open_file(&opened, cx))),
                        )
                        .when(!up_to_date, |this| {
                            this.child(
                                Button::new(build_id(&tag))
                                    .small()
                                    .label("Build")
                                    .on_click(cx.listener(move |this, _, _, cx| this.build(&built, cx))),
                            )
                        })
                        .child(
                            Button::new(remove_id(&tag))
                                .small()
                                .ghost()
                                .label("Remove")
                                .on_click(cx.listener(move |this, _, _, cx| this.ask_to_remove(&removed, cx))),
                        ),
                )
        });
        let listed = div().id("library-rows").max_h(px(420.)).overflow_y_scroll().child(v_flex().children(rows));
        v_flex()
            .id(LIBRARY_WINDOW_ID)
            .test_support()
            .gap_3()
            .map(|this| match problem {
                // Nothing in a library that can't be read is offered.
                Some(problem) => this.child(div().text_color(danger).child(said(LIBRARY_PROBLEM_ID, problem))),
                None => this.child(listed),
            })
            .when_some(asking, |this, asking| {
                let (asked, yes) = match &asking {
                    Asking::Remove(tag) => (remove_question(tag), "Remove"),
                    Asking::Build(tag, _) => (build_question(tag), "Build"),
                };
                this.child(
                    v_flex().gap_2().child(said(LIBRARY_ASKED_ID, asked)).child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(Button::new(LIBRARY_NO_ID).small().ghost().label("Cancel").on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))))
                            .child(Button::new(LIBRARY_YES_ID).small().primary().label(yes).on_click(cx.listener(|this, _, _, cx| this.answer(true, cx)))),
                    ),
                )
            })
            .when_some(self.said.clone(), |this, said_now| this.child(div().text_sm().text_color(danger).child(said(LIBRARY_SAID_ID, said_now))))
    }
}

/// Words shown, by `id`, with the same words as their name for anything that reads them out.
fn said(id: impl Into<SharedString>, words: impl Into<SharedString>) -> impl IntoElement {
    let words = words.into();
    div().id(ElementId::from(id.into())).test_support().aria_label(words.clone()).child(words)
}

/// Opens *Your components* in `window`, for the library of the app `view` belongs to, opening
/// its files with `opener`. Nothing opens over another dialog.
pub fn open(view: &Entity<WorkspaceView>, opener: Opener, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let weak = view.downgrade();
    let watched = view.clone();
    let shown = cx.new(|cx| LibraryWindow {
        view: weak,
        opener,
        asking: None,
        said: None,
        // What it lists is drawn again whenever the window's view hears the library changed.
        _observing: Some(cx.observe(&watched, |_, _, cx| cx.notify())),
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title("Your components").w(px(640.)).child(shown.clone()).footer(
            h_flex().justify_end().child(Button::new("library-close").ghost().label("Close").on_click(|_, window, cx| window.close_dialog(cx))),
        )
    });
}
