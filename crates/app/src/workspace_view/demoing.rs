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
use crate::map_tiles::TilesAnswer;
use crate::map_tiles::pack::{self, PACK_MOST_TILES, PACK_SAVE_FIRST, PACKING_MAPS, PackPlace, pack_too_many, packed_maps};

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

/// An item of the File menu for the demo, off and saying why when it is.
fn demo_item(id: &'static str, words: &'static str, on: bool) -> impl IntoElement {
    let label: SharedString = if on { words.into() } else { format!("{words} ({NO_RECIPE})").into() };
    div().id(id).test_support().aria_label(label).child(words).when(!on, |item| {
        item.tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new(NO_RECIPE).build(window, cx))
    })
}

/// Adds the demo's items to the File menu: *Pack for travel* is on with a recipe or a map with a
/// background, as `pack_on` says; the others with a recipe.
pub(super) fn demo_items(menu: gpui_kit::component::menu::PopupMenu, has_recipe: bool, pack_on: bool) -> gpui_kit::component::menu::PopupMenu {
    menu.separator()
        .menu_element_with_disabled(Box::new(PrepareDemo), !has_recipe, move |_, _| demo_item(PREPARE_DEMO_ITEM_ID, "Prepare demo", has_recipe))
        .menu_element_with_disabled(Box::new(PackDemo), !pack_on, move |_, _| demo_item(PACK_DEMO_ITEM_ID, "Pack for travel", pack_on))
        .menu_element_with_disabled(Box::new(ResetDemo), !has_recipe, move |_, _| demo_item(RESET_DEMO_ITEM_ID, "Reset demo", has_recipe))
}

/// What *Pack for travel* keeps of the talk's background maps.
#[derive(Default)]
pub(crate) struct MapsPack {
    /// What packing the maps said, to be said before what packing the demo says.
    said: Option<String>,
    /// Whether a pack waits for the answer to the tiles question.
    waiting_yes: bool,
    /// For the File menu: the talk and the version of its text last looked at, and whether it
    /// had a map with a background.
    seen: Option<(EntityId, u64, bool)>,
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

    /// Ends the demo's job, saying `said`, after what packing the maps said if they were.
    fn demo_finished(&mut self, said: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.demo_busy = false;
        self.packing_in_place = false;
        self.say_after_maps(said, cx);
        self.refresh_demo(cx);
    }

    /// Says `said`, after what packing the maps said if they were: that alone, if the talk has no
    /// recipe.
    fn say_after_maps(&mut self, said: impl Into<SharedString>, cx: &mut Context<Self>) {
        let said: SharedString = said.into();
        match self.maps_pack.said.take() {
            Some(maps) if said.as_ref() == NO_RECIPE => self.say(maps, cx),
            Some(maps) => self.say(format!("{maps} {said}"), cx),
            None => self.say(said, cx),
        }
    }

    /// Whether *Pack for travel* is on: the talk has a recipe, or a map with a background.
    pub(super) fn pack_on(&mut self, cx: &mut Context<Self>) -> bool {
        self.has_demo_recipe() || self.has_background_maps(cx)
    }

    /// Whether the talk has a map with a background on any slide: looked at again only once its
    /// text has changed, and then only if it says `basemap` at all.
    fn has_background_maps(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(document) = self.document.clone() else { return false };
        let (talk, version) = (document.entity_id(), document.read(cx).text_version());
        if let Some((seen, at, has)) = self.maps_pack.seen
            && seen == talk
            && at == version
        {
            return has;
        }
        let has = document.read(cx).source().contains("basemap") && document.update(cx, |document, _| !document.background_maps().is_empty());
        self.maps_pack.seen = Some((talk, version, has));
        has
    }

    /// *Prepare demo* or *Pack for travel*. A pack of a talk with a map with a background packs
    /// the maps first, with the yes to fetch tiles, and then the demo, if it has one.
    pub(super) fn demo_job(&mut self, job: DemoJob, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        // Nothing said by an earlier pack is said again.
        self.maps_pack.said = None;
        if job == DemoJob::Pack && !document.update(cx, |document, _| document.background_maps()).is_empty() {
            return self.pack_maps(window, cx);
        }
        self.demo_job_now(job, window, cx);
    }

    /// *Pack for travel* of a talk with a map with a background: with the yes to fetch tiles, or
    /// once it's given. An untitled talk is to be saved first.
    fn pack_maps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
        if matches!(document.read(cx).place(), TalkPlace::Untitled(_)) {
            return self.say(PACK_SAVE_FIRST, cx);
        }
        if self.demo_busy {
            return self.say(DEMO_BUSY, cx);
        }
        if matches!(document.read(cx).place(), TalkPlace::Packed(_)) && self.save_waits() {
            return self.say(SAVING_FIRST, cx);
        }
        if document.read(cx).tiles_answer() == TilesAnswer::Allowed || self.allowed_by_folder(true, cx) {
            return self.pack_maps_now(window, cx);
        }
        self.maps_pack.waiting_yes = true;
        if !self.ask_for_tiles(window, cx) {
            self.maps_pack.waiting_yes = false;
            self.say(ANSWER_FIRST, cx);
        }
    }

    /// Whether a pack waits for the answer to the tiles question: it no longer does.
    pub(super) fn take_pack_waiting_yes(&mut self) -> bool {
        std::mem::take(&mut self.maps_pack.waiting_yes)
    }

    /// Packs the talk's background maps, with the yes: the tiles are counted, fetched and written
    /// into the talk in the background, with the progress and a Cancel on the status line. Done,
    /// the demo is packed next.
    pub(super) fn pack_maps_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
        let into = match document.read(cx).place() {
            TalkPlace::Folder(folder) => PackPlace::Folder(folder.clone()),
            TalkPlace::Packed(file) => PackPlace::Packed(file.clone()),
            TalkPlace::Untitled(_) => return self.say(PACK_SAVE_FIRST, cx),
        };
        if self.demo_busy {
            return self.say(DEMO_BUSY, cx);
        }
        let packed_at = match &into {
            PackPlace::Packed(file) => Some(file.clone()),
            PackPlace::Folder(_) => None,
        };
        if packed_at.is_some() && self.save_waits() {
            return self.say(SAVING_FIRST, cx);
        }
        let (maps, files, tiles, readers) =
            document.update(cx, |document, _| (document.background_maps(), document.files_for_export(), document.map_tiles(), document.readers()));
        // A packed talk's readers are let go of, as a save in place does, right before it's
        // written again; a folder talk's file of tiles is held by its tiles only.
        let holders = jobs::PackHolders { readers: packed_at.is_some().then_some(readers), tiles: Some(tiles) };
        self.demo_busy = true;
        // From now until it's done, the packed talk stays where it is.
        self.packing_in_place = packed_at.is_some();
        let meter = self.start_progress(PACKING_MAPS, true, cx);
        let running = meter.clone();
        let work = off_thread(move || -> Result<u64, String> {
            let needed = pack::needed(&maps, &*files);
            // Nothing of the talk is held while it's written.
            drop(files);
            if needed.count > PACK_MOST_TILES as u64 {
                return Err(pack_too_many(needed.count));
            }
            pack::pack_tiles_holding(&needed.tiles, into, &running, &holders)
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = arrived(work, cx.background_executor().clone()).await.unwrap_or_else(|| Err(STOPPED.to_string()));
            this.update_in(cx, |this, window, cx| {
                this.end_progress(&meter, cx);
                this.packing_in_place = false;
                let stopped = meter.stop().load(std::sync::atomic::Ordering::SeqCst);
                // A packed talk is read again from its file, which now holds the maps, if it's
                // still the talk shown here; then its files can be opened again, whatever came of it.
                if let Some(file) = &packed_at {
                    let still_there = matches!(document.read(cx).place(), TalkPlace::Packed(now) if now == file);
                    let reopened = (done.is_ok() && still_there).then(|| slides_engine::open_packed(file).ok()).flatten();
                    document.update(cx, |document, cx| {
                        if let Some(files) = reopened {
                            document.pack_rewritten(Arc::new(files));
                        }
                        document.pack_save_ended();
                        cx.notify();
                    });
                }
                // What's said of the map selected is found again, from the maps as they are now.
                this.slide_editor.update(cx, |editor, cx| editor.forget_map_said(cx));
                match done {
                    // Packed, but Cancel came as it was put in place: the demo isn't started.
                    Ok(bytes) if stopped => this.demo_finished(packed_maps(bytes), cx),
                    Ok(bytes) => {
                        this.maps_pack.seen = None;
                        this.demo_busy = false;
                        this.maps_pack.said = Some(packed_maps(bytes));
                        this.demo_job_now(DemoJob::Pack, window, cx);
                    }
                    Err(_) if stopped => this.demo_finished(STOPPED, cx),
                    Err(why) => this.demo_finished(why, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// *Prepare demo* or *Pack for travel* of the demo: looks at the recipe in the background (and
    /// for a prepare, takes the sha256 of a packed image that is the recipe's, to be loaded in
    /// place of a build), then has the yes, then does the work.
    fn demo_job_now(&mut self, job: DemoJob, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        if self.demo_seen == DemoSeen::None {
            return self.say_after_maps(NO_RECIPE, cx);
        }
        if self.demo_busy {
            return self.say_after_maps(DEMO_BUSY, cx);
        }
        let place = document.read(cx).place().clone();
        if job == DemoJob::Pack && matches!(place, TalkPlace::Packed(_)) && self.save_waits() {
            return self.say_after_maps(SAVING_FIRST, cx);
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
            // Don't run: nothing is done, and nothing more said than what packing the maps said.
            // Told no to the load, Prepare demo offers the build from now on.
            _ => {
                if let Before::Load { archive, .. } = &before {
                    self.demo_load_refused = Some((looked.recipe.hex(), archive.clone()));
                }
                self.demo_busy = false;
                self.packing_in_place = false;
                if let Some(maps) = self.maps_pack.said.take() {
                    self.say(maps, cx);
                }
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
        // What holds the packed talk open here is let go of right before it's written again.
        let holders = if packing_in_place {
            document.update(cx, |document, _| jobs::PackHolders { readers: Some(document.readers()), tiles: Some(document.map_tiles()) })
        } else {
            jobs::PackHolders::default()
        };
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
                        jobs::pack_into(&engine, recipe, in_place.as_deref(), sptx, &holders, &running)?;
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
                // Read back, or as it was: the talk's files can be opened again, whatever came of
                // it, as after a save in place.
                if packing_in_place {
                    document.update(cx, |document, cx| {
                        document.pack_save_ended();
                        cx.notify();
                    });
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
