//! The talk's containers from the window: one for the editor, started on the first *Start* of a
//! terminal and kept while the talk is open, and a fresh one for each show, started as it starts
//! and removed as it ends. Each is started in the background, after its yes, which is asked
//! before anything of the talk's reaches the engine; a terminal waiting for one starts once it's
//! running. When one can't run, a terminal shows its recording, or a plain panel saying why.

use super::*;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::demoing::{ANSWER_FIRST, arrived, off_thread};
use super::running::NotLive;
use crate::demo::container::{Container, Demos, STARTING_DEMO, remove_aside};
use crate::demo::engine;
use crate::demo::jobs::{self, Looked, NO_RECIPE, NOT_ALLOWED};
use crate::demo::recipe::{ImageFile, STOPPED};
use crate::live_terminal::{COULDNT_START, LiveId, TOO_MANY, start_in, words_problem};

/// Which of the talk's containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    Editor,
    Show,
}

/// Where one of the containers is, while it isn't running.
#[derive(Default)]
enum Slot {
    /// None is wanted yet, or the one there is runs.
    #[default]
    Idle,
    /// It is being started, or waits for its yes: `generation` tells this start from a later one,
    /// and `meter` stops it.
    Starting { generation: u64, meter: Arc<Meter> },
    /// It couldn't be started, for this.
    Failed(String),
}

/// A container waiting for its yes.
struct Waiting {
    generation: u64,
    looked: Arc<Looked>,
    before: Before,
    /// Whether its question was put; one that couldn't be, while the other container's question
    /// was open, is put once that one is answered.
    asked: bool,
}

/// What the window knows of the talk's containers, besides those running.
#[derive(Default)]
pub(crate) struct Containers {
    editor: Slot,
    show: Slot,
    /// How many starts there have been.
    made: u64,
    /// The editor's container waiting for its yes, and the show's: each its own.
    waiting_editor: Option<Waiting>,
    waiting_show: Option<Waiting>,
    /// The terminal *Start* was pressed on while the editor's container started.
    start_when_ready: Option<(usize, slides_engine::TerminalLayer)>,
    /// Which container each live terminal runs in, by name.
    live_in: Vec<(LiveId, String)>,
    /// The recipe hash, and the sha256 of the packed image, that the image here was loaded from
    /// in this window: a start is allowed by the yes to that load.
    loaded_from: Option<(String, String)>,
}

impl Containers {
    fn slot(&mut self, which: Which) -> &mut Slot {
        match which {
            Which::Editor => &mut self.editor,
            Which::Show => &mut self.show,
        }
    }

    fn waiting(&mut self, which: Which) -> &mut Option<Waiting> {
        match which {
            Which::Editor => &mut self.waiting_editor,
            Which::Show => &mut self.waiting_show,
        }
    }

    fn is_current(&mut self, which: Which, generation: u64) -> bool {
        matches!(self.slot(which), Slot::Starting { generation: now, .. } if *now == generation)
    }

    /// Stops a start of `which` that's under way, if there is one, and forgets why it failed.
    fn stop(&mut self, which: Which) {
        if let Slot::Starting { meter, .. } = std::mem::take(self.slot(which)) {
            meter.stop().store(true, std::sync::atomic::Ordering::SeqCst);
        }
        *self.waiting(which) = None;
    }
}

fn holding(demos: &Demos, which: Which) -> Option<&Container> {
    match which {
        Which::Editor => demos.editor.as_ref(),
        Which::Show => demos.show.as_ref(),
    }
}

impl WorkspaceView {
    /// Whether the talk has a container, so that its terminals run in it.
    pub(super) fn talk_has_container(&self, cx: &App) -> bool {
        self.document.as_ref().is_some_and(|document| document.read(cx).has_demo_recipe())
    }

    /// The container terminals run in now: the show's while one is on, else the editor's.
    fn wanted(&self) -> Which {
        if self.live.show_on() { Which::Show } else { Which::Editor }
    }

    fn container_name(&self, which: Which) -> Option<String> {
        holding(&self.demos.borrow(), which).map(|container| container.name().to_string())
    }

    /// Whether the session of `id` runs in the container wanted now.
    pub(super) fn runs_in_wanted_container(&self, id: &LiveId) -> bool {
        let Some(name) = self.container_name(self.wanted()) else { return false };
        self.containers.live_in.iter().any(|(known, runs_in)| known == id && *runs_in == name)
    }

    /// [`Self::live_step`] for a talk with a container: `command` runs in the one wanted now, by
    /// `exec`, once it's running, and with no question of its own. Words that can't be run are
    /// refused before anything reaches the engine.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn container_step(
        &mut self,
        slide: usize,
        terminal: &slides_engine::TerminalLayer,
        id: LiveId,
        command: &[String],
        helper: &Path,
        explicit: bool,
        cx: &mut Context<Self>,
    ) -> Result<LiveStep, NotLive> {
        if let Some(why) = words_problem(command) {
            return Err(NotLive::Said(format!("{COULDNT_START}{why}")));
        }
        let which = self.wanted();
        let running = self.container_name(which).is_some();
        // One running in the other container isn't shown here, nor kept.
        if self.live.get(&id).is_some() && !self.runs_in_wanted_container(&id) {
            self.live.end(&id);
            self.containers.live_in.retain(|(known, _)| *known != id);
        }
        if !running {
            // *Start* in the editor tries again after a failure; the show doesn't.
            if explicit && matches!(self.containers.slot(which), Slot::Failed(_)) {
                *self.containers.slot(which) = Slot::Idle;
            }
            match self.containers.slot(which) {
                Slot::Failed(why) => return Err(NotLive::Said(why.clone())),
                Slot::Starting { .. } => {}
                Slot::Idle => self.begin_container(which, cx),
            }
            if which == Which::Editor && explicit {
                self.containers.start_when_ready = Some((slide, terminal.clone()));
            }
            return Err(NotLive::Starting);
        }
        if self.live.is_full() {
            return Err(NotLive::Said(TOO_MANY.to_string()));
        }
        let started = {
            let demos = self.demos.borrow();
            let container = holding(&demos, which).expect("it runs");
            start_in(container, command, helper, (terminal.on.cols, terminal.on.rows)).map(|session| (session, container.name().to_string()))
        };
        match started {
            Ok((session, name)) => {
                self.containers.live_in.retain(|(known, _)| *known != id);
                self.containers.live_in.push((id.clone(), name));
                self.live.add(id, session);
                if let Some(document) = &self.document {
                    document.update(cx, |document, _| document.keep_moves(true));
                }
                self.watch_live(cx);
                cx.notify();
                Ok(LiveStep::Going)
            }
            Err(_) => Err(NotLive::Failed),
        }
    }

    /// Starts `which` of the talk's containers in the background: the recipe is looked at, the
    /// yes had (asking for it if need be), and only then is the engine looked for, the image made
    /// ready (loading the packed one if that was said yes to) and the container started.
    fn begin_container(&mut self, which: Which, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
        if self.demos.borrow().closed().load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let place = document.read(cx).place().clone();
        self.containers.made += 1;
        let generation = self.containers.made;
        let meter = Arc::new(Meter::default());
        *self.containers.slot(which) = Slot::Starting { generation, meter: meter.clone() };
        let looked = off_thread(move || jobs::look(&place, false, &meter));
        cx.spawn(async move |this, cx| {
            let looked = arrived(looked, cx.background_executor().clone()).await.unwrap_or_else(|| Err(STOPPED.to_string()));
            this.update(cx, |this, cx| this.container_looked(which, generation, looked, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    /// The recipe of the container `which` starts is found: it goes on with a yes, or asks for
    /// one. A packed image that isn't known to be loaded is what's asked about, as its load.
    fn container_looked(&mut self, which: Which, generation: u64, looked: Result<Option<Looked>, String>, cx: &mut Context<Self>) {
        if !self.containers.is_current(which, generation) {
            return;
        }
        let looked = match looked {
            Ok(Some(looked)) => Arc::new(looked),
            Ok(None) => return self.container_failed(which, NO_RECIPE.to_string(), cx),
            Err(why) => return self.container_failed(which, why, cx),
        };
        let hex = looked.recipe.hex();
        // An image loaded here runs only with this talk's yes to load that archive.
        if let Some(archive) = self.loaded_here(&looked.recipe, cx) {
            return self.container_go(which, generation, looked, Some(archive), cx);
        }
        let loaded = self.containers.loaded_from.as_ref().is_some_and(|(loaded, _)| *loaded == hex);
        match self.demo_decision(&looked.recipe, &Before::Start, None, cx) {
            Decision::Run => self.container_go(which, generation, looked, None, cx),
            Decision::Refused => self.container_failed(which, NOT_ALLOWED.to_string(), cx),
            Decision::Ask => {
                let load_refused = self.demo_load_refused.as_ref().is_some_and(|(refused, _)| *refused == hex);
                // Built here: its start is asked about. Loaded for another place, it isn't this one's.
                let ready_here = self.demo_ready.as_ref() == Some(&hex) && !loaded;
                if looked.image() == ImageFile::Current && !load_refused && !ready_here {
                    self.container_digest(which, generation, looked, cx);
                } else {
                    self.container_ask(which, generation, looked, Before::Start, cx);
                }
            }
        }
    }

    /// Takes the sha256 of the packed image in the background, for its load to be asked about.
    fn container_digest(&mut self, which: Which, generation: u64, looked: Arc<Looked>, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
        let place = document.read(cx).place().clone();
        let Slot::Starting { meter, .. } = self.containers.slot(which) else { return };
        let meter = meter.clone();
        let reading = looked.clone();
        let digest = off_thread(move || {
            let files = reading.files(&place).ok_or_else(|| "The packed demo image can't be read.".to_string())?;
            crate::demo::archive_digest(&*files, meter.stop())
        });
        cx.spawn(async move |this, cx| {
            let digest = arrived(digest, cx.background_executor().clone()).await.unwrap_or_else(|| Err(STOPPED.to_string()));
            this.update(cx, |this, cx| {
                if !this.containers.is_current(which, generation) {
                    return;
                }
                match digest {
                    Err(why) => this.container_failed(which, why, cx),
                    Ok(archive) => {
                        let bytes = looked.packed.as_ref().map_or(0, |packed| packed.bytes);
                        let before = Before::Load { archive: archive.clone(), bytes };
                        match this.demo_decision(&looked.recipe, &before, None, cx) {
                            Decision::Run => this.container_go(which, generation, looked, Some(archive), cx),
                            Decision::Refused => this.container_failed(which, NOT_ALLOWED.to_string(), cx),
                            Decision::Ask => this.container_ask(which, generation, looked, before, cx),
                        }
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Has the yes for the container `which` asked: the show's in the window the presenter looks
    /// at, the editor's in this one.
    fn container_ask(&mut self, which: Which, generation: u64, looked: Arc<Looked>, before: Before, cx: &mut Context<Self>) {
        *self.containers.waiting(which) = Some(Waiting { generation, looked, before, asked: false });
        self.put_container_question(which, cx);
    }

    /// Has the question of the container `which` waits on put, once the window is free to.
    fn put_container_question(&mut self, which: Which, cx: &mut Context<Self>) {
        if which == Which::Show
            && let Some(show) = self.current_show()
        {
            show.update(cx, |show, cx| show.ask_for_demo(cx));
            return;
        }
        let window = self.window_handle;
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.ask_waiting_container(which, window, cx)).ok();
                })
                .ok();
        });
    }

    /// Asks in `window` about the container `which` waiting for its yes, if it is.
    pub(crate) fn ask_waiting_container(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let Some(waiting) = self.containers.waiting(which).as_ref() else { return };
        if waiting.asked {
            return;
        }
        let (recipe, before) = (waiting.looked.recipe.clone(), waiting.before.clone());
        if self.ask_for_demo(&recipe, before, None, window, cx) {
            if let Some(waiting) = self.containers.waiting(which).as_mut() {
                waiting.asked = true;
            }
            return;
        }
        // Not asked: it was answered meanwhile, or another question is open. While the other
        // container's is, this one waits, to be asked once that's answered.
        let other = match which {
            Which::Editor => Which::Show,
            Which::Show => Which::Editor,
        };
        let other_asks = self.containers.waiting(other).as_ref().is_some_and(|waiting| waiting.asked);
        if other_asks && self.waiting_decision(which, cx) == Some(Decision::Ask) {
            return;
        }
        self.container_answered_for(which, cx);
    }

    /// What may be done now about the container `which` waits to start.
    fn waiting_decision(&mut self, which: Which, cx: &App) -> Option<Decision> {
        let (recipe, before) = self.containers.waiting(which).as_ref().map(|waiting| (waiting.looked.recipe.clone(), waiting.before.clone()))?;
        Some(self.demo_decision(&recipe, &before, None, cx))
    }

    /// The demo's question was answered: each container waiting goes on with a yes, stops with
    /// a no, and one still to be asked is asked now.
    pub(super) fn container_answered(&mut self, cx: &mut Context<Self>) {
        for which in [Which::Editor, Which::Show] {
            let Some(decision) = self.waiting_decision(which, cx) else { continue };
            let asked = self.containers.waiting(which).as_ref().is_some_and(|waiting| waiting.asked);
            match decision {
                // Its own question is still open, in another window.
                Decision::Ask if asked => {}
                Decision::Ask => self.put_container_question(which, cx),
                _ => self.container_answered_for(which, cx),
            }
        }
    }

    /// The container `which` waiting for its yes goes on with one, stops with a no, and says to
    /// answer the open question first without either.
    fn container_answered_for(&mut self, which: Which, cx: &mut Context<Self>) {
        let Some(Waiting { generation, looked, before, .. }) = self.containers.waiting(which).take() else { return };
        if !self.containers.is_current(which, generation) {
            return;
        }
        match self.demo_decision(&looked.recipe, &before, None, cx) {
            Decision::Run => {
                let approved = match &before {
                    Before::Load { archive, .. } => Some(archive.clone()),
                    _ => None,
                };
                self.container_go(which, generation, looked, approved, cx);
            }
            Decision::Refused => {
                if let Before::Load { archive, .. } = &before {
                    self.demo_load_refused = Some((looked.recipe.hex(), archive.clone()));
                }
                self.container_failed(which, NOT_ALLOWED.to_string(), cx);
            }
            Decision::Ask => self.container_failed(which, ANSWER_FIRST.to_string(), cx),
        }
    }

    /// The sha256 of the packed image the talk's image was loaded from in this window, if it is
    /// `recipe`'s and this talk, where it is now, has the yes to load that archive: only then
    /// does it run, or travel, as that image.
    pub(super) fn loaded_here(&self, recipe: &crate::demo::recipe::Recipe, cx: &App) -> Option<String> {
        let (hex, archive) = self.containers.loaded_from.as_ref()?;
        let load = Before::Load { archive: archive.clone(), bytes: 0 };
        (*hex == recipe.hex() && self.demo_decision(recipe, &load, None, cx) == Decision::Run).then(|| archive.clone())
    }

    /// The talk was saved somewhere else, and is kept there from now on: the editor's container,
    /// which sees the old place as `/talk`, is taken away, and the next *Start* mounts the new one.
    pub(super) fn demo_moved(&mut self, cx: &mut Context<Self>) {
        self.containers.start_when_ready = None;
        if self.end_editor_demo(cx) {
            self.watch_live(cx);
        }
    }

    /// Notes that the talk's image was loaded from the packed image `archive`, for `hex`'s recipe,
    /// or, with `None`, that it was built here.
    pub(super) fn note_loaded(&mut self, hex: &str, archive: Option<String>) {
        self.containers.loaded_from = archive.map(|archive| (hex.to_string(), archive));
    }

    /// With its yes, the container `which` is started in the background: the engine is looked
    /// for, the image is made ready (loaded from the packed image only with `approved`, the sha256
    /// its load was said yes to; never built), and the container is run.
    fn container_go(&mut self, which: Which, generation: u64, looked: Arc<Looked>, approved: Option<String>, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
        let Slot::Starting { meter, .. } = self.containers.slot(which) else { return };
        let meter = meter.clone();
        let place = document.read(cx).place().clone();
        let hex = looked.recipe.hex();
        let loading = approved.clone();
        let closed = self.demos.borrow().closed();
        let work = off_thread(move || -> Result<Container, String> {
            let folder = match &place {
                TalkPlace::Folder(folder) => folder.canonicalize().ok(),
                _ => None,
            };
            let engine = engine::find_or_stop(folder.as_deref(), meter.stop())?;
            let files = looked.files(&place).ok_or_else(|| "The packed demo image can't be read.".to_string())?;
            let tag = jobs::ensure_image(&engine, &looked.recipe, &*files, approved.as_deref(), &meter)?;
            let container = Container::start(&engine, &tag, &place, meter.stop())?;
            // The window closed meanwhile: nothing will take it in.
            if closed.load(std::sync::atomic::Ordering::SeqCst) {
                let _ = container.remove();
                return Err(STOPPED.to_string());
            }
            Ok(container)
        });
        cx.spawn(async move |this, cx| {
            let started = arrived(work, cx.background_executor().clone()).await.unwrap_or_else(|| Err(STOPPED.to_string()));
            // Had the window gone meanwhile, what was started goes with what it's dropped in.
            this.update(cx, |this, cx| this.container_started(which, generation, started, hex, loading, cx)).ok();
        })
        .detach();
    }

    /// What came of starting the container `which`. One no longer wanted is taken away.
    fn container_started(
        &mut self,
        which: Which,
        generation: u64,
        started: Result<Container, String>,
        hex: String,
        loading: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let closed = self.demos.borrow().closed().load(std::sync::atomic::Ordering::SeqCst);
        if closed || !self.containers.is_current(which, generation) {
            if let Ok(container) = started {
                remove_aside(container);
            }
            return;
        }
        match started {
            Ok(container) => {
                *self.containers.slot(which) = Slot::Idle;
                self.demo_ready = Some(hex.clone());
                if let Some(archive) = loading {
                    self.containers.loaded_from = Some((hex, archive));
                }
                {
                    let mut demos = self.demos.borrow_mut();
                    match which {
                        Which::Editor => demos.editor = Some(container),
                        Which::Show => demos.show = Some(container),
                    }
                }
                if which == Which::Editor
                    && let Some((_, terminal)) = self.containers.start_when_ready.take()
                    && let Some(document) = self.document.clone()
                {
                    // The terminal as it is now: if the talk changed meanwhile, nothing starts.
                    let (slide, now) = document.update(cx, |document, _| (document.current(), document.selected_terminal()));
                    if let Some(now) = now.filter(|now| now.source == terminal.source && now.on.run == terminal.on.run) {
                        self.start_live(slide, &now, true, cx);
                    }
                }
                cx.notify();
            }
            Err(why) => {
                if let Some(archive) = loading
                    && jobs::refuses_the_archive(&why)
                {
                    self.demo_load_refused = Some((hex.clone(), archive));
                }
                if why == jobs::NOT_PREPARED && self.demo_ready.as_deref() == Some(hex.as_str()) {
                    self.demo_ready = None;
                }
                self.container_failed(which, why, cx);
            }
        }
    }

    /// The container `which` couldn't be started, for `why`: the editor says so now; the show's
    /// terminals say it as they're come to.
    fn container_failed(&mut self, which: Which, why: String, cx: &mut Context<Self>) {
        *self.containers.slot(which) = Slot::Failed(why.clone());
        if which == Which::Editor {
            self.containers.start_when_ready = None;
            self.say(why, cx);
        }
        cx.notify();
    }

    /// Starts a fresh container for the show that starts, if the talk has one, taking away any
    /// left from the show before.
    pub(super) fn begin_show_demo(&mut self, cx: &mut Context<Self>) {
        self.end_show_demo(cx);
        if self.talk_has_container(cx) {
            self.begin_container(Which::Show, cx);
        }
    }

    /// Takes the show's container away, in the background, or stops its start.
    pub(super) fn end_show_demo(&mut self, cx: &mut Context<Self>) {
        self.containers.stop(Which::Show);
        if let Some(name) = self.container_name(Which::Show) {
            self.containers.live_in.retain(|(_, runs_in)| *runs_in != name);
        }
        self.demos.borrow_mut().end_show();
        cx.notify();
    }

    /// *Reset demo*: the editor's container is taken away, what runs in it ends, and a clean one
    /// is started. Says so if there's none.
    pub(super) fn reset_editor_demo(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.end_editor_demo(cx) {
            return false;
        }
        self.begin_container(Which::Editor, cx);
        self.watch_live(cx);
        true
    }

    /// Takes the editor's container away, in the background, or stops its start, and ends what
    /// runs in it, as *Reset demo* does. Says whether there was one.
    pub(super) fn end_editor_demo(&mut self, cx: &mut Context<Self>) -> bool {
        let name = self.container_name(Which::Editor);
        let starting = matches!(self.containers.editor, Slot::Starting { .. });
        if name.is_none() && !starting {
            return false;
        }
        self.containers.stop(Which::Editor);
        if let Some(name) = name {
            let ids: Vec<LiveId> = self.containers.live_in.iter().filter(|(_, runs_in)| *runs_in == name).map(|(id, _)| id.clone()).collect();
            for id in &ids {
                self.live.end(id);
            }
            self.containers.live_in.retain(|(_, runs_in)| *runs_in != name);
        }
        self.demos.borrow_mut().reset_editor();
        cx.notify();
        true
    }

    /// Stops every start under way, and has the containers taken down without waiting, as the
    /// window goes.
    pub(super) fn drop_demos(&mut self) {
        self.containers.stop(Which::Editor);
        self.containers.stop(Which::Show);
        let mut demos = self.demos.borrow_mut();
        demos.closed().store(true, std::sync::atomic::Ordering::SeqCst);
        drop(demos.editor.take());
        drop(demos.show.take());
    }

    /// What the plain panel over `terminal` in the show says, if it has one: that the show's
    /// container is starting, or, for a terminal with no recording to show, why it can't run.
    pub(crate) fn show_demo_says(&self, terminal: &slides_engine::TerminalLayer, cx: &App) -> Option<SharedString> {
        if terminal.on.run.is_none() || !self.talk_has_container(cx) {
            return None;
        }
        if let (Some(source), Some(run)) = (&terminal.source, &terminal.on.run)
            && self.live.is_running(&LiveId::new(source.clone(), run.clone()))
        {
            return None;
        }
        match &self.containers.show {
            Slot::Starting { .. } => Some(STARTING_DEMO.into()),
            Slot::Failed(why) if terminal.on.src.is_empty() => Some(why.clone().into()),
            _ => None,
        }
    }

    /// The names of the editor's container and the show's, while they run.
    pub fn demo_containers(&self) -> (Option<String>, Option<String>) {
        (self.container_name(Which::Editor), self.container_name(Which::Show))
    }

    /// Gives the talk's demo, whose recipe hash is `hex`, its yes for this session.
    #[cfg(feature = "test-hooks")]
    pub fn allow_demo_for_test(&mut self, hex: &str, cx: &mut Context<Self>) {
        let Some(document) = &self.document else { return };
        let place = document.read(cx).place().clone();
        self.run_yes.allow_container_for_tests(&place, hex, None);
    }

    /// Whether the talk's recipe has been looked at and found.
    pub fn has_demo_recipe_for_test(&self) -> bool {
        self.has_demo_recipe()
    }
}

/// The window's containers, shared with what ends them when the window closes.
pub(super) fn new_demos() -> Rc<RefCell<Demos>> {
    Rc::new(RefCell::new(Demos::default()))
}
