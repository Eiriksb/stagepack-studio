//! What a share file holds, offered before any of it is added: one row per component with its
//! tag, its comment, and whether it's built and by which version; *Replace* or *Keep mine* for
//! each your library has already, *Keep mine* to start with; then *Add to my library* or
//! *Cancel*. Everything added is marked as someone else's, and nothing is built.

use std::collections::BTreeSet;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Library;
use super::share::{Share, import};
use crate::workspace_view::{self, WorkspaceView};

pub const IMPORT_DIALOG_ID: &str = "import-dialog";
/// *Add to my library*.
pub const IMPORT_ADD_ID: &str = "import-add";
/// *Cancel*.
pub const IMPORT_CANCEL_ID: &str = "import-cancel";
/// What came of *Add to my library*, when it didn't go as asked.
pub const IMPORT_SAID_ID: &str = "import-said";
/// What the dialog says when there's no library to add to.
pub const NO_LIBRARY: &str = "Your library couldn't be opened, so nothing was added.";

/// The id of the row of the component `tag`.
pub fn import_row_id(tag: &str) -> SharedString {
    format!("import-row-{tag}").into()
}

/// The id of *Replace* on the row of `tag`, shown when your library has a `tag`.
pub fn replace_id(tag: &str) -> SharedString {
    format!("import-replace-{tag}").into()
}

/// The id of *Keep mine* on the row of `tag`, shown when your library has a `tag`.
pub fn keep_id(tag: &str) -> SharedString {
    format!("import-keep-{tag}").into()
}

/// What a row says of how a component came: built, and by which version of the app, or not.
pub fn built_words(built: bool, app_version: &str) -> String {
    if built { format!("Built by version {app_version}") } else { "Not built".to_string() }
}

/// The dialog, kept while it's open.
pub struct ImportDialog {
    view: WeakEntity<WorkspaceView>,
    share: Share,
    /// The tags your library has that are to be replaced by the share's.
    replace: BTreeSet<String>,
    said: Option<SharedString>,
    adding: bool,
    _observing: Option<Subscription>,
}

impl ImportDialog {
    fn choose(&mut self, tag: &str, replace: bool, cx: &mut Context<Self>) {
        if replace {
            self.replace.insert(tag.to_string());
        } else {
            self.replace.remove(tag);
        }
        cx.notify();
    }

    /// Adds the share's components to your library off the window's thread, as that reads and
    /// writes every source, then has the app look at the library again, and closes.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding {
            return;
        }
        let Some(library) = self.view.upgrade().and_then(|view| view.read(cx).library(cx)) else {
            self.said = Some(NO_LIBRARY.into());
            cx.notify();
            return;
        };
        let library = Library::clone(&library);
        let (share, replace) = (self.share.clone(), self.replace.clone());
        self.adding = true;
        self.said = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let added = cx.background_spawn(async move { import(&library, &share, &replace) }).await;
            // Looked at again even if the dialog was closed meanwhile.
            cx.update(|_, cx| workspace_view::look_at_library_now(cx)).ok();
            this.update_in(cx, |this, window, cx| {
                this.adding = false;
                match added {
                    Ok(_) => window.close_dialog(cx),
                    Err(error) => {
                        this.said = Some(format!("{error}.").into());
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }
}

impl Render for ImportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let yours: BTreeSet<String> = match self.view.upgrade() {
            Some(view) => view.read(cx).library_entries(cx).iter().map(|entry| entry.tag.clone()).collect(),
            None => BTreeSet::new(),
        };
        let (muted, danger, border) = (cx.theme().muted_foreground, cx.theme().danger, cx.theme().border);
        let version = self.share.app_version.clone();
        let rows = self.share.components.iter().map(|shared| {
            let tag = shared.file.tag.clone();
            let replacing = self.replace.contains(&tag);
            let (to_replace, to_keep) = (tag.clone(), tag.clone());
            h_flex()
                .id(import_row_id(&tag))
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
                        .child(said(format!("import-tag-{tag}"), tag.clone()))
                        .when_some(shared.comment.clone(), |this, comment| {
                            this.child(div().text_sm().text_color(muted).child(said(format!("import-comment-{tag}"), comment)))
                        })
                        .child(div().text_sm().text_color(muted).child(said(format!("import-built-{tag}"), built_words(shared.built, &version)))),
                )
                .when(yours.contains(&tag), |this| {
                    let replace = Button::new(replace_id(&tag)).small().label("Replace");
                    let keep = Button::new(keep_id(&tag)).small().label("Keep mine");
                    let (replace, keep) = if replacing { (replace.primary(), keep.ghost()) } else { (replace.ghost(), keep.primary()) };
                    this.child(
                        h_flex()
                            .gap_2()
                            .flex_none()
                            .child(keep.on_click(cx.listener(move |this, _, _, cx| this.choose(&to_keep, false, cx))))
                            .child(replace.on_click(cx.listener(move |this, _, _, cx| this.choose(&to_replace, true, cx)))),
                    )
                })
        });
        let adding = self.adding;
        v_flex()
            .id(IMPORT_DIALOG_ID)
            .test_support()
            .gap_3()
            .child(div().id("import-rows").max_h(px(420.)).overflow_y_scroll().child(v_flex().children(rows)))
            .when_some(self.said.clone(), |this, said_now| this.child(div().text_sm().text_color(danger).child(said(IMPORT_SAID_ID, said_now))))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(Button::new(IMPORT_CANCEL_ID).ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        Button::new(IMPORT_ADD_ID)
                            .primary()
                            .label("Add to my library")
                            .disabled(adding)
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
            )
    }
}

/// Words shown, by `id`, with the same words as their name for anything that reads them out.
fn said(id: impl Into<SharedString>, words: impl Into<SharedString>) -> impl IntoElement {
    let words = words.into();
    div().id(ElementId::from(id.into())).test_support().aria_label(words.clone()).child(words)
}

/// Offers what `share` holds in a dialog over `window`, for the library of the app `view`
/// belongs to. Nothing is added until *Add to my library*. It opens over any dialog showing,
/// such as *Components…*, which is shown again once it closes.
pub fn open(view: &Entity<WorkspaceView>, share: Share, window: &mut Window, cx: &mut App) {
    let watched = view.clone();
    let shown = cx.new(|cx| ImportDialog {
        view: view.downgrade(),
        share,
        replace: BTreeSet::new(),
        said: None,
        adding: false,
        // Which names your library has is drawn again whenever the window hears it changed.
        _observing: Some(cx.observe(&watched, |_, _, cx| cx.notify())),
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Add components to your library").w(px(640.)).child(shown.clone()));
}
