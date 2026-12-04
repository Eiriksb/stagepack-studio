//! Your library of components, shared by every window of the app: opened once, under the app
//! folder, by the first window that has one; built in the background whenever it's opened or a
//! source in it changes, as a talk's components are; and each window told when that's done.

use crate::library::{LIBRARY_FOLDER, Library, LibraryEntry, LibraryProblem, LibraryWatch, build_library};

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
    let library = Library::clone(&library);
    // Not now: this may be asked from within a window's own update.
    cx.defer(tell_windows);
    cx.spawn(async move |cx| {
        let (outcome, entries) = cx
            .background_spawn(async move {
                let outcome = compile.map(|compile| build_library(&library, &compile)).unwrap_or_default();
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

/// Has every open window draw what it shows of the library again.
fn tell_windows(cx: &mut App) {
    for view in starting::open_views(cx) {
        view.update(cx, |view, cx| view.library_changed(cx));
    }
}
