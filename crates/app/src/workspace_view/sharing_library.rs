//! Your library of components, shared by every window of the app: opened once, under the app
//! folder, by the first window that has one; built in the background whenever it's opened or a
//! source in it changes, as a talk's components are; and each window told when that's done.

use crate::inspector::{KEEP_LIBRARYS_ID, LIBRARY_CHANGES_ID, LIBRARY_QUESTION_ID, REPLACE_CHANGES_ID, REPLACE_IN_LIBRARY_ID, UPDATE_CANCEL_ID};
use crate::library::diff::{LineChange, line_changes};
use crate::library::update::{TOO_LONG_TO_SHOW, name_taken, replace_changes};
use crate::library::{LIBRARY_FOLDER, Library, LibraryCopy, LibraryEntry, LibraryFile, LibraryProblem, LibraryWatch, build_imported, build_library};

use super::*;

/// The library the app has open, if any, and what's known of it.
#[derive(Default)]
struct SharedLibrary {
    library: Option<Rc<Library>>,
    /// Why the library couldn't be opened, if it couldn't.
    problem: Option<String>,
    /// Its components as last looked at: after it was opened and after each build, never per
    /// frame, as looking reads and hashes each source.
    entries: Vec<LibraryEntry>,
    /// What stopped its last build.
    build_problems: Vec<Diagnostic>,
    /// What it's built with, the compiler of the window that opened it.
    compile: Option<Compile>,
    building: bool,
    build_again: bool,
    /// Someone else's components asked to be built from the Components… window, by tag and the
    /// hash of the source asked about, built with the next build of the library, before the rest.
    asked: Vec<(String, String)>,
    /// Which library this is, so a build that ends after another was put in its place is
    /// ignored.
    generation: u64,
    _watch: Option<LibraryWatch>,
    _changes: Option<Task<()>>,
    pending: Option<Task<()>>,
}

impl Global for SharedLibrary {}

impl WorkspaceView {
    /// Opens your library, in the app folder's `library` folder, unless the app has it open
    /// already or the window has no app folder. A library that can't be opened is left closed,
    /// and why is kept to be shown with it.
    pub fn open_library(&mut self, cx: &mut Context<Self>) {
        if self.library(cx).is_some() {
            self.offer_library(cx);
            return;
        }
        let Some(app_folder) = self.app_folder.clone() else {
            return;
        };
        let opened = Library::open(&app_folder.join(LIBRARY_FOLDER));
        start_library(opened, self.compile.clone(), self.really_watch, cx);
    }

    /// Uses `library` as the app's, built with this window's compiler, in place of any open.
    pub fn set_library_for_test(&mut self, library: Library, cx: &mut Context<Self>) {
        start_library(Ok(library), self.compile.clone(), self.really_watch, cx);
    }

    /// Builds with no compiler, as a copy of the app without one would.
    pub fn set_no_compiler_for_test(&mut self) {
        self.compile = None;
    }

    /// The library every window shares, if it's open.
    pub fn library(&self, cx: &App) -> Option<Rc<Library>> {
        cx.try_global::<SharedLibrary>().and_then(|shared| shared.library.clone())
    }

    /// The library's components as last looked at.
    pub fn library_entries<'a>(&self, cx: &'a App) -> &'a [LibraryEntry] {
        cx.try_global::<SharedLibrary>().map_or(&[], |shared| &shared.entries)
    }

    /// What stopped the library's last build.
    pub fn library_build_problems<'a>(&self, cx: &'a App) -> &'a [Diagnostic] {
        cx.try_global::<SharedLibrary>().map_or(&[], |shared| &shared.build_problems)
    }

    /// Why the library couldn't be opened, if it couldn't.
    pub fn library_problem(&self, cx: &App) -> Option<String> {
        cx.try_global::<SharedLibrary>().and_then(|shared| shared.problem.clone())
    }

    /// Whether the library is being built.
    pub fn library_building(&self, cx: &App) -> bool {
        cx.try_global::<SharedLibrary>().is_some_and(|shared| shared.building)
    }

    /// The library was built, or looked at again: what the window shows of it is drawn again,
    /// and its Insert tab lists it as it is now.
    fn library_changed(&mut self, cx: &mut Context<Self>) {
        self.offer_library(cx);
        cx.notify();
    }

    /// Has the talk's palette list the library's components as last looked at.
    pub(super) fn offer_library(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let library = self.library(cx);
        let entries = self.library_entries(cx).to_vec();
        document.update(cx, |document, cx| {
            document.offer_library(library.as_deref(), &entries);
            cx.notify();
        });
    }

    /// Puts a copy of `tag` from the library on the slide, if it's built from its source as it
    /// is; if not, says to build it.
    pub(super) fn insert_from_library(&mut self, tag: &str, cx: &mut Context<Self>) {
        let Some(copy) = self.library(cx).and_then(|library| library.copy(tag)) else {
            self.say(palette::BUILD_IT_FIRST.to_string(), cx);
            return;
        };
        // The edit's notice is what has the working copy keep the files added.
        self.edit(|document| document.insert_from_library(&copy), cx);
    }
}

impl WorkspaceView {
    /// Updates the talk's copy of `tag` to your library's newer one, as one edit, asking first
    /// if the talk's copy was changed since it was copied. Nothing happens unless the form offers
    /// it; one whose build isn't up to date is said to need building.
    pub(crate) fn update_from_library(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(offer) = document.read(cx).library_actions(tag).update else {
            return;
        };
        let copy = document.read(cx).copied_from(tag).and_then(|origin| self.library(cx)?.copy(&origin.name));
        let Some(copy) = copy.filter(|_| offer.ready) else {
            return self.say(palette::BUILD_IT_FIRST.to_string(), cx);
        };
        if !offer.changed {
            return self.update_now(copy, cx);
        }
        let asked = replace_changes(tag);
        self.ask_about_library(asked, (REPLACE_CHANGES_ID, "Replace"), (UPDATE_CANCEL_ID, "Cancel"), window, cx, move |view, cx| {
            view.update_now(copy, cx)
        });
    }

    fn update_now(&mut self, copy: LibraryCopy, cx: &mut Context<Self>) {
        // The edit's notice is what has the working copy hear of it.
        self.edit(|document| document.update_from_library(&copy).map(|()| Vec::new()), cx);
    }

    /// Shows how your library's `tag` differs from the talk's copy, line by line: `-` for a line
    /// only the talk's has, `+` for one only the library's has.
    pub(crate) fn show_library_changes(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let (origin, talks) = {
            let document = document.read(cx);
            (document.copied_from(tag), document.component_source(tag))
        };
        let theirs = origin.and_then(|origin| self.library(cx)?.source(&origin.name));
        let (Some(talks), Some(theirs)) = (talks, theirs) else {
            return;
        };
        if window.has_active_dialog(cx) {
            return;
        }
        let changes = line_changes(&String::from_utf8_lossy(&talks), &String::from_utf8_lossy(&theirs));
        let lines: Vec<String> = match &changes {
            Some(changes) => changes
                .iter()
                .map(|change| match change {
                    LineChange::Same(line) => format!("  {line}"),
                    LineChange::Gone(line) => format!("- {line}"),
                    LineChange::Added(line) => format!("+ {line}"),
                })
                .collect(),
            None => vec![TOO_LONG_TO_SHOW.to_string()],
        };
        let said = SharedString::from(lines.join("\n"));
        let lines: Vec<SharedString> = lines.into_iter().map(SharedString::from).collect();
        let (mono, gone, added) = (cx.theme().mono_font_family.clone(), cx.theme().danger, cx.theme().success);
        let title = format!("Your library's {tag}");
        let long = changes.is_none();
        window.open_dialog(cx, move |dialog, _, _| {
            let shown = lines.iter().map(|line| {
                let color = if line.starts_with("- ") { Some(gone) } else if line.starts_with("+ ") { Some(added) } else { None };
                div().whitespace_nowrap().when_some(color, |this, color| this.text_color(color)).child(line.clone())
            });
            dialog.title(title.clone()).w(px(720.)).child(
                div()
                    .id(LIBRARY_CHANGES_ID)
                    .test_support()
                    .aria_label(said.clone())
                    .max_h(px(480.))
                    .overflow_scroll()
                    .text_xs()
                    .when(!long, |this| this.font_family(mono.clone()))
                    .children(shown),
            )
        });
    }

    /// Adds the talk's own component `tag` to your library, with its build if it's up to date,
    /// asking first if the library has a component of that name. It counts as from someone else
    /// unless the talk's folder is one whose components are always built and the talk's copy
    /// says it came from no library, or from this one.
    pub(crate) fn add_to_library(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        if !document.read(cx).library_actions(tag).add {
            return;
        }
        let Some(file) = document.read(cx).library_file(tag) else {
            return;
        };
        let id = self.library(cx).map(|library| library.id().to_string());
        let theirs = document.read(cx).copied_from(tag).is_some_and(|origin| Some(&origin.library) != id.as_ref());
        let imported = !self.always_build || theirs;
        if !self.library_entries(cx).iter().any(|entry| entry.tag == tag) {
            return self.add_now(file, false, imported, cx);
        }
        let asked = name_taken(tag);
        self.ask_about_library(asked, (REPLACE_IN_LIBRARY_ID, "Replace"), (KEEP_LIBRARYS_ID, "Keep the library's"), window, cx, move |view, cx| {
            view.add_now(file, true, imported, cx)
        });
    }

    fn add_now(&mut self, file: LibraryFile, replace: bool, imported: bool, cx: &mut Context<Self>) {
        let Some(library) = self.library(cx) else {
            return;
        };
        let tag = file.tag.clone();
        match library.add(file, replace, imported) {
            Ok(true) => self.say_for_a_while(added_to_library(&tag), cx),
            Ok(false) => {}
            Err(error) => self.say(format!("{tag} couldn't be added to your library: {error}."), cx),
        }
        library_changed_soon(cx);
    }

    /// Asks `asked`, with `no` and `yes` as its buttons, by id and label; `yes` does `answer`.
    /// Escape, or a click beside it, is `no`. Nothing is asked while another question is up.
    fn ask_about_library(
        &mut self,
        asked: String,
        yes: (&'static str, &'static str),
        no: (&'static str, &'static str),
        window: &mut Window,
        cx: &mut Context<Self>,
        answer: impl FnOnce(&mut WorkspaceView, &mut Context<WorkspaceView>) + 'static,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let view = cx.weak_entity();
        let answer = Rc::new(RefCell::new(Some(answer)));
        let asked = SharedString::from(asked);
        window.open_dialog(cx, move |dialog, _, _| {
            let (view, answer) = (view.clone(), answer.clone());
            dialog
                .child(div().id(LIBRARY_QUESTION_ID).test_support().aria_label(asked.clone()).child(asked.clone()))
                .footer(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(Button::new(no.0).ghost().label(no.1).on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(Button::new(yes.0).primary().label(yes.1).on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            let Some(answer) = answer.borrow_mut().take() else { return };
                            view.update(cx, |view, cx| answer(view, cx)).ok();
                        })),
                )
        });
    }
}

/// What's said once `tag` was added to your library from a talk.
fn added_to_library(tag: &str) -> String {
    format!("Added {tag} to your library.")
}

/// Makes `opened` the app's library, in place of any open, watched for changes if `watch`, and
/// builds it with `compile`. One that couldn't be opened leaves none open, and says why.
fn start_library(opened: Result<Library, LibraryProblem>, compile: Option<Compile>, watch: bool, cx: &mut App) {
    let generation = cx.try_global::<SharedLibrary>().map_or(0, |shared| shared.generation + 1);
    let library = match opened {
        Ok(library) => Rc::new(library),
        Err(problem) => {
            cx.set_global(SharedLibrary { problem: Some(problem.to_string()), generation, ..SharedLibrary::default() });
            cx.defer(tell_windows);
            return;
        }
    };
    let (watch, changes) = if watch { watch_library(library.clone(), cx) } else { (None, None) };
    cx.set_global(SharedLibrary {
        library: Some(library),
        compile,
        generation,
        _watch: watch,
        _changes: changes,
        ..SharedLibrary::default()
    });
    build_library_now(cx);
}

/// A watch on `library`, and the task that hears it.
fn watch_library(library: Rc<Library>, cx: &mut App) -> (Option<LibraryWatch>, Option<Task<()>>) {
    let (changed, mut changes) = mpsc::unbounded();
    let Some(watch) = LibraryWatch::start(library, move || {
        changed.unbounded_send(()).ok();
    }) else {
        return (None, None);
    };
    let task = cx.spawn(async move |cx| {
        // Dropped with the library it watches, which ends it.
        while changes.next().await.is_some() {
            cx.update(library_changed_soon);
        }
    });
    (Some(watch), Some(task))
}

/// Builds the library once its sources have been quiet for a moment.
pub fn library_changed_soon(cx: &mut App) {
    if !cx.has_global::<SharedLibrary>() {
        return;
    }
    // Replacing the task cancels the one waiting, so the wait starts again from now.
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(RELOAD_DELAY).await;
        cx.update(build_library_now);
    });
    cx.global_mut::<SharedLibrary>().pending = Some(task);
}

/// Builds the library's components that need it, if there's a compiler, on a background task,
/// then looks at them again. A build asked for while one runs follows it.
fn build_library_now(cx: &mut App) {
    let Some(shared) = cx.try_global::<SharedLibrary>() else {
        return;
    };
    let Some(library) = shared.library.clone() else {
        return;
    };
    let shared = cx.global_mut::<SharedLibrary>();
    if shared.building {
        shared.build_again = true;
        return;
    }
    shared.building = true;
    let (generation, compile) = (shared.generation, shared.compile.clone());
    let asked = std::mem::take(&mut shared.asked);
    let library = Library::clone(&library);
    // Not now: this may be asked from within a window's own update.
    cx.defer(tell_windows);
    // One build at a time, so that no two write the library's index at once.
    cx.spawn(async move |cx| {
        let (outcome, entries) = cx
            .background_spawn(async move {
                let outcome = compile
                    .map(|compile| {
                        let mut outcome = BuildOutcome::default();
                        for (tag, asked_about) in &asked {
                            let one = build_imported(&library, &compile, tag, asked_about);
                            outcome.built.extend(one.built);
                            outcome.built_from.extend(one.built_from);
                            outcome.problems.extend(one.problems);
                        }
                        let rest = build_library(&library, &compile);
                        outcome.built.extend(rest.built);
                        outcome.built_from.extend(rest.built_from);
                        outcome.problems.extend(rest.problems);
                        outcome
                    })
                    .unwrap_or_default();
                (outcome, library.entries())
            })
            .await;
        cx.update(|cx| finish_library_build(generation, outcome, entries, cx));
    })
    .detach();
}

fn finish_library_build(generation: u64, outcome: BuildOutcome, entries: Vec<LibraryEntry>, cx: &mut App) {
    let Some(shared) = cx.try_global::<SharedLibrary>() else {
        return;
    };
    if shared.generation != generation {
        return;
    }
    let shared = cx.global_mut::<SharedLibrary>();
    shared.building = false;
    shared.entries = entries;
    shared.build_problems = outcome.problems;
    if std::mem::take(&mut shared.build_again) {
        build_library_now(cx);
    }
    cx.defer(tell_windows);
}

/// Builds someone else's `tag`, as asked in the Components… window about its source of the hash
/// `asked_about`, with the library's next build, which starts now unless one is going on. With
/// no compiler, nothing is built.
pub(crate) fn build_imported_in_library(tag: String, asked_about: String, cx: &mut App) {
    let Some(shared) = cx.try_global::<SharedLibrary>() else {
        return;
    };
    if shared.library.is_none() || shared.compile.is_none() {
        return;
    }
    let shared = cx.global_mut::<SharedLibrary>();
    let asked = (tag, asked_about);
    if !shared.asked.contains(&asked) {
        shared.asked.push(asked);
    }
    build_library_now(cx);
}

/// Looks at the library again now, building what needs it first, as something in it was just
/// changed from the app.
pub(crate) fn look_at_library_now(cx: &mut App) {
    build_library_now(cx);
}

/// Has every open window draw what it shows of the library again.
fn tell_windows(cx: &mut App) {
    for view in starting::open_views(cx) {
        view.update(cx, |view, cx| view.library_changed(cx));
    }
}
