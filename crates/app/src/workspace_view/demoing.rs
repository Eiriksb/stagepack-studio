//! The talk's container image from the window: *Prepare demo*, *Pack for travel* and *Reset
//! demo* on the File menu, the bar that offers *Prepare demo*, and the work each starts, in the
//! background with its progress and a Cancel on the status line. Each looks at the recipe first,
//! then has the yes (asking for it if need be), and only then lets the engine be looked for.

use super::*;

use std::sync::Arc;

use futures::channel::oneshot;

use crate::demo::engine;
use crate::demo::jobs::{self, Looked, NO_RECIPE, NOT_ALLOWED, NOT_PREPARED, PACKED, PREPARED};
use crate::demo::recipe::{ImageFile, OUT_OF_DATE, STOPPED};

pub const DEMO_BAR_ID: &str = "demo-bar";
/// The bar's sentence, as its label.
pub const DEMO_BAR_SAYS_ID: &str = "demo-bar-says";
/// The bar's *Prepare demo*.
pub const PREPARE_DEMO_ID: &str = "prepare-demo";
/// The File menu's items, labelled with why they're off when they are.
pub const PREPARE_DEMO_ITEM_ID: &str = "prepare-demo-item";
pub const PACK_DEMO_ITEM_ID: &str = "pack-demo-item";
pub const RESET_DEMO_ITEM_ID: &str = "reset-demo-item";

/// Said while one of the demo's jobs runs and another is asked for.
pub const DEMO_BUSY: &str = "The demo is busy. Wait for it to finish, then try again.";
/// Said when a save is asked for while *Pack for travel* writes into the packed talk.
pub const PACKING_IN_PLACE: &str = "Pack for travel is writing into this talk. Save once it's done.";
/// Said when *Pack for travel* is asked for while the packed talk is being saved.
const SAVING_FIRST: &str = "This talk is being saved. Pack for travel once it's done.";
/// Said when the demo's question can't be asked, as another is open.
pub(super) const ANSWER_FIRST: &str = "Answer the question that's open first, then try again.";
/// What *Reset demo* says while no container of the talk's runs.
pub const NOTHING_TO_RESET: &str = "This talk's demo isn't running, so there's nothing to reset.";

/// What was last found of the talk's demo, for the menu and the bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DemoSeen {
    /// Not looked at yet.
    #[default]
    Unknown,
    /// The talk has no recipe.
    None,
    /// It has one, refused for this.
    Refused(String),
    /// It has this one, with this packed image.
    Recipe { hex: String, image: ImageFile },
}

impl DemoSeen {
    fn of(looked: &Result<Option<Looked>, String>) -> DemoSeen {
        match looked {
            Ok(None) => DemoSeen::None,
            Err(why) => DemoSeen::Refused(why.clone()),
            Ok(Some(looked)) => DemoSeen::Recipe { hex: looked.recipe.hex(), image: looked.image() },
        }
    }

    /// Whether the talk has a recipe, refused or not: the menu's items are on then.
    pub(crate) fn has_recipe(&self) -> bool {
        matches!(self, DemoSeen::Refused(_) | DemoSeen::Recipe { .. })
    }
}

/// Which of the demo's jobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DemoJob {
    Prepare,
    Pack,
}

/// A job waiting for its yes.
pub(crate) struct WaitingDemo {
    job: DemoJob,
    looked: Arc<Looked>,
    before: Before,
    /// For Pack for travel, the packed image the talk's image was loaded from here, whose load
    /// this talk has the yes to: that image is the one packed.
    in_place: Option<String>,
}

/// What came of a job that worked.
enum Done {
    Prepared,
    Packed,
    /// Packed into the packed talk, which was opened again.
    PackedIn(Result<slides_engine::PackedFiles, String>),
}

/// Runs `work` on a thread of its own, and hands back what it gives. A real thread, not the
/// executor's, as the engine is waited on.
pub(super) fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    receiver
}

/// How often work on a thread of its own is looked at.
const POLL: Duration = Duration::from_millis(20);

/// What `receiver` is given, looked at now and then on the executor's clock: the thread that
/// gives it must never wake the window's tasks itself.
pub(super) async fn arrived<T>(mut receiver: oneshot::Receiver<T>, executor: BackgroundExecutor) -> Option<T> {
    loop {
        match receiver.try_recv() {
            Ok(Some(given)) => return Some(given),
            Ok(None) => {}
            Err(_) => return None,
        }
        executor.timer(POLL).await;
    }
}

/// An item of the File menu for the demo, off and saying why without a recipe.
fn demo_item(id: &'static str, words: &'static str, has_recipe: bool) -> impl IntoElement {
    let label: SharedString = if has_recipe { words.into() } else { format!("{words} ({NO_RECIPE})").into() };
    div().id(id).test_support().aria_label(label).child(words).when(!has_recipe, |item| {
        item.tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new(NO_RECIPE).build(window, cx))
    })
}

/// Adds the demo's items to the File menu.
pub(super) fn demo_items(menu: gpui_kit::component::menu::PopupMenu, has_recipe: bool) -> gpui_kit::component::menu::PopupMenu {
    menu.separator()
        .menu_element_with_disabled(Box::new(PrepareDemo), !has_recipe, move |_, _| demo_item(PREPARE_DEMO_ITEM_ID, "Prepare demo", has_recipe))
        .menu_element_with_disabled(Box::new(PackDemo), !has_recipe, move |_, _| demo_item(PACK_DEMO_ITEM_ID, "Pack for travel", has_recipe))
        .menu_element_with_disabled(Box::new(ResetDemo), !has_recipe, move |_, _| demo_item(RESET_DEMO_ITEM_ID, "Reset demo", has_recipe))
}

impl WorkspaceView {
    /// Looks at the talk's demo again, in the background, for the menu and the bar. Nothing of
    /// it reaches the engine.
    pub(super) fn refresh_demo(&mut self, cx: &mut Context<Self>) {
        self.demo_looks += 1;
        let look = self.demo_looks;
        let Some(document) = &self.document else {
            self.demo_seen = DemoSeen::None;
            return;
        };
        let place = document.read(cx).place().clone();
        if matches!(place, TalkPlace::Untitled(_)) {
            self.demo_seen = DemoSeen::None;
            return;
        }
        let found = off_thread(move || DemoSeen::of(&jobs::look(&place, false, &Meter::default())));
        cx.spawn(async move |this, cx| {
            let Some(seen) = arrived(found, cx.background_executor().clone()).await else {
                return;
            };
            this.update(cx, |this, cx| {
                // Only the newest look counts.
                if this.demo_looks == look {
                    this.demo_seen = seen;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The menu's items are on: the talk has a recipe, as last looked at.
    pub(super) fn has_demo_recipe(&self) -> bool {
        self.demo_seen.has_recipe()
    }

    /// Whether *Pack for travel* of a packed talk is looking, asking or writing into it, which no
    /// save, nor a Save As, may meanwhile: it packs into the file it looked at.
    pub(super) fn packing_in_place(&self) -> bool {
        self.packing_in_place
    }

    /// Ends the demo's job, saying `said`.
    fn demo_finished(&mut self, said: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.demo_busy = false;
        self.packing_in_place = false;
        self.say(said, cx);
        self.refresh_demo(cx);
    }

    /// *Prepare demo* or *Pack for travel*: looks at the recipe in the background (and for a
    /// prepare, takes the sha256 of a packed image that is the recipe's, to be loaded in place of
    /// a build), then has the yes, then does the work.
    pub(super) fn demo_job(&mut self, job: DemoJob, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        if self.demo_seen == DemoSeen::None {
            return self.say(NO_RECIPE, cx);
        }
        if self.demo_busy {
            return self.say(DEMO_BUSY, cx);
        }
        let place = document.read(cx).place().clone();
        if job == DemoJob::Pack && matches!(place, TalkPlace::Packed(_)) && self.save_waits() {
            return self.say(SAVING_FIRST, cx);
        }
        self.demo_busy = true;
        // From now until it's done, the packed talk stays where it was looked at.
        self.packing_in_place = job == DemoJob::Pack && matches!(place, TalkPlace::Packed(_));
        let meter = self.start_progress(jobs::LOOKING, true, cx);
        let running = meter.clone();
        let looked = off_thread(move || jobs::look(&place, job == DemoJob::Prepare, &running));
        cx.spawn_in(window, async move |this, cx| {
            let looked = arrived(looked, cx.background_executor().clone()).await.unwrap_or_else(|| Err(STOPPED.to_string()));
            this.update_in(cx, |this, window, cx| {
                this.end_progress(&meter, cx);
                this.demo_seen = DemoSeen::of(&looked);
                let stopped = meter.stop().load(std::sync::atomic::Ordering::SeqCst);
                match looked {
                    _ if stopped => this.demo_finished(STOPPED, cx),
                    Err(why) => this.demo_finished(why, cx),
                    Ok(None) => this.demo_finished(NO_RECIPE, cx),
                    Ok(Some(looked)) => this.demo_looked(job, Arc::new(looked), window, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// The recipe is found: the work goes on with a yes, or asks for one.
    fn demo_looked(&mut self, job: DemoJob, looked: Arc<Looked>, window: &mut Window, cx: &mut Context<Self>) {
        // A packed image said no to, or that failed to load, in this window is built past.
        let load_refused = match (&self.demo_load_refused, &looked.archive) {
            (Some((hex, archive)), Some(this_one)) => *hex == looked.recipe.hex() && archive == this_one,
            _ => false,
        };
        let before = match (job, &looked.archive, &looked.packed) {
            (DemoJob::Prepare, Some(archive), Some(packed)) if !load_refused => Before::Load { archive: archive.clone(), bytes: packed.bytes },
            (DemoJob::Prepare, _, _) => Before::Build,
            (DemoJob::Pack, _, _) => Before::Start,
        };
        // Packing what was loaded here, by the yes to load it.
        let in_place = if job == DemoJob::Pack { self.loaded_here(&looked.recipe, cx) } else { None };
        match self.demo_decision(&looked.recipe, &before, in_place.as_deref(), cx) {
            Decision::Run => self.demo_run(job, looked, before, in_place, cx),
            Decision::Refused => self.demo_finished(NOT_ALLOWED, cx),
            Decision::Ask => {
                let recipe = looked.recipe.clone();
                self.demo_when_yes = Some(WaitingDemo { job, looked, before: before.clone(), in_place: in_place.clone() });
                if !self.ask_for_demo(&recipe, before, in_place.as_deref(), window, cx) {
                    // Nothing was asked, as another question is open.
                    self.demo_when_yes = None;
                    self.demo_finished(ANSWER_FIRST, cx);
                }
            }
        }
    }

    /// The question was answered: the job waiting for it goes on, if the answer was a yes.
    pub(super) fn demo_yes_answered(&mut self, cx: &mut Context<Self>) {
        let Some(WaitingDemo { job, looked, before, in_place }) = self.demo_when_yes.take() else {
            return;
        };
        match self.demo_decision(&looked.recipe, &before, in_place.as_deref(), cx) {
            Decision::Run => self.demo_run(job, looked, before, in_place, cx),
            // Don't run: nothing is done, and nothing more said. Told no to the load, Prepare demo
            // offers the build from now on.
            _ => {
                if let Before::Load { archive, .. } = &before {
                    self.demo_load_refused = Some((looked.recipe.hex(), archive.clone()));
                }
                self.demo_busy = false;
                self.packing_in_place = false;
                cx.notify();
            }
        }
    }

    /// Does the job, with its yes: the engine is looked for, and then it builds, loads or packs.
    fn demo_run(&mut self, job: DemoJob, looked: Arc<Looked>, before: Before, in_place: Option<String>, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            self.demo_busy = false;
            self.packing_in_place = false;
            return;
        };
        let place = document.read(cx).place().clone();
        // Into a packed talk, only the one that was looked at, and never while it's saved.
        if job == DemoJob::Pack && looked.sptx.is_some() {
            if !matches!(&place, TalkPlace::Packed(file) if Some(file) == looked.sptx.as_ref()) {
                return self.demo_finished(STOPPED, cx);
            }
            if self.save_waits() {
                return self.demo_finished(SAVING_FIRST, cx);
            }
        }
        let folder = match &place {
            TalkPlace::Folder(folder) => Some(folder.clone()),
            _ => None,
        };
        let doing = match (job, &before) {
            (DemoJob::Prepare, Before::Load { .. }) => jobs::LOADING,
            (DemoJob::Prepare, _) => jobs::PREPARING,
            (DemoJob::Pack, _) => jobs::PACKING,
        };
        let packing_in_place = job == DemoJob::Pack && looked.sptx.is_some();
        let loading = match &before {
            Before::Load { archive, .. } => Some(archive.clone()),
            _ => None,
        };
        self.packing_in_place = packing_in_place;
        let packed_at = looked.sptx.clone();
        let meter = self.start_progress(doing, true, cx);
        let running = meter.clone();
        let hex = looked.recipe.hex();
        let work = off_thread(move || -> Result<Done, String> {
            let canonical = folder.as_ref().and_then(|folder| folder.canonicalize().ok());
            let engine = engine::find_or_stop(canonical.as_deref(), running.stop())?;
            let recipe = &looked.recipe;
            match (job, before) {
                // A load is done once its own image is there; a build is always done, as the
                // image of another talk's load is never this one's.
                (DemoJob::Prepare, Before::Load { archive, .. }) if jobs::ready(&engine, &recipe.loaded_tag(&archive)) => Ok(Done::Prepared),
                (DemoJob::Prepare, Before::Load { archive, .. }) => {
                    let files = looked.files(&place).ok_or_else(|| "The packed demo image can't be read.".to_string())?;
                    jobs::load(&engine, recipe, &*files, &archive, &running).map(|()| Done::Prepared)
                }
                (DemoJob::Prepare, _) => jobs::prepare(&engine, recipe, &running).map(|()| Done::Prepared),
                (DemoJob::Pack, _) => match (&looked.sptx, &folder) {
                    (Some(sptx), _) => {
                        jobs::pack_into(&engine, recipe, in_place.as_deref(), sptx, &running)?;
                        Ok(Done::PackedIn(slides_engine::open_packed(sptx).map_err(|e| e.to_string())))
                    }
                    (None, Some(folder)) => jobs::pack(&engine, recipe, in_place.as_deref(), folder, &running).map(|_| Done::Packed),
                    (None, None) => Err(NO_RECIPE.to_string()),
                },
            }
        });
        cx.spawn(async move |this, cx| {
            let done = arrived(work, cx.background_executor().clone()).await.unwrap_or_else(|| Err(STOPPED.to_string()));
            this.update(cx, |this, cx| {
                this.end_progress(&meter, cx);
                this.packing_in_place = false;
                let stopped = meter.stop().load(std::sync::atomic::Ordering::SeqCst);
                match done {
                    Ok(Done::Prepared) => {
                        // Loaded, it runs as the loaded image; built, as the built one.
                        this.note_loaded(&hex, loading);
                        this.demo_ready = Some(hex);
                        this.demo_finished(PREPARED, cx);
                    }
                    Ok(Done::Packed) => {
                        // A new archive, asked about afresh.
                        this.demo_load_refused = None;
                        this.demo_ready = Some(hex);
                        this.demo_finished(PACKED, cx);
                    }
                    Ok(Done::PackedIn(files)) => {
                        this.demo_load_refused = None;
                        this.demo_ready = Some(hex);
                        // Read back only into the talk it was written into: had it moved meanwhile,
                        // the window reads it where it is now.
                        let still_there = matches!(document.read(cx).place(), TalkPlace::Packed(file) if Some(file) == packed_at.as_ref());
                        match files {
                            Ok(_) if !still_there => this.demo_finished(PACKED, cx),
                            Ok(files) => {
                                document.update(cx, |document, cx| {
                                    document.pack_rewritten(Arc::new(files));
                                    cx.notify();
                                });
                                this.demo_finished(PACKED, cx);
                            }
                            // Written, but not read back: the talk goes on being read as it was.
                            Err(why) => this.demo_finished(format!("{PACKED} {why}"), cx),
                        }
                    }
                    Err(_) if stopped => this.demo_finished(STOPPED, cx),
                    Err(why) => {
                        // An archive refused as not the recipe's, or unreadable, isn't loaded again
                        // here: Prepare demo builds. A load that couldn't start, with no engine
                        // say, is tried again.
                        if let Some(archive) = loading
                            && jobs::refuses_the_archive(&why)
                        {
                            this.demo_load_refused = Some((hex.clone(), archive));
                        }
                        if why == NOT_PREPARED && this.demo_ready.as_deref() == Some(hex.as_str()) {
                            this.demo_ready = None;
                        }
                        this.demo_finished(why, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// *Reset demo*: the editor's container is taken away and a clean one started. Until one
    /// has been started there's none to reset.
    pub(super) fn reset_demo(&mut self, cx: &mut Context<Self>) {
        if !self.has_demo_recipe() {
            return self.say(NO_RECIPE, cx);
        }
        if !self.reset_editor_demo(cx) {
            self.say(NOTHING_TO_RESET, cx);
        }
    }

    /// The bar that offers *Prepare demo*, while the talk has a recipe whose image isn't known to
    /// be ready here and the talk carries no packed image of it to load, or says what's wrong with
    /// the recipe.
    pub(super) fn demo_bar(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        if self.demo_busy {
            return None;
        }
        let (sentence, offer): (SharedString, bool) = match &self.demo_seen {
            DemoSeen::Recipe { hex, .. } if self.demo_ready.as_ref() == Some(hex) => return None,
            DemoSeen::Recipe { hex, image: ImageFile::Current } if self.demo_load_refused.as_ref().is_some_and(|(refused, _)| refused == hex) => {
                (NOT_PREPARED.into(), true)
            }
            DemoSeen::Recipe { image: ImageFile::Current, .. } => return None,
            DemoSeen::Recipe { image: ImageFile::OutOfDate, .. } => (OUT_OF_DATE.into(), true),
            DemoSeen::Recipe { image: ImageFile::None, .. } => (NOT_PREPARED.into(), true),
            DemoSeen::Refused(why) => (why.clone().into(), false),
            DemoSeen::Unknown | DemoSeen::None => return None,
        };
        Some(
            h_flex()
                .id(DEMO_BAR_ID)
                .test_support()
                .w_full()
                .gap_2()
                .px_2()
                .py_1()
                .items_center()
                .bg(cx.theme().secondary)
                .border_t_1()
                .border_color(cx.theme().border)
                .child(div().id(DEMO_BAR_SAYS_ID).test_support().aria_label(sentence.clone()).text_sm().child(sentence))
                .when(offer, |bar| {
                    bar.child(
                        Button::new(PREPARE_DEMO_ID)
                            .small()
                            .primary()
                            .label("Prepare demo")
                            .on_click(cx.listener(|this, _, window, cx| this.demo_job(DemoJob::Prepare, window, cx))),
                    )
                }),
        )
    }
}
