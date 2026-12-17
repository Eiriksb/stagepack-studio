//! Putting things on the slide from the window: pictures, videos, 3D models and terminal
//! recordings chosen in the system's dialog, dropped on the slide or pasted, shapes and text
//! boxes from the Insert tab.

use super::*;
use crate::added_files::{FileKind, MAX_ADDED_BYTES, NotAdded};
use crate::clipboard::{LargeCopied, PastedFiles};
use crate::clipboard_tools::ClipboardThing;
use crate::document::{InsertFailed, LargeCopy};
use crate::insert::{ICON_SIZE, INSERT_ICON};
use crate::large_files::{LargeSource, ask_before_copying, ask_to_copy_of};
use std::sync::Arc;
use slides_model::{CantDraw, ModelKind, View};
use slides_video::CantPlay;

/// What the window says when a file that isn't a picture, a video, a 3D model or a terminal
/// recording is dropped on the slide.
pub const ONLY_PICTURES: &str = "Only pictures, videos, 3D models, terminal recordings and map files can be dropped on a slide.";
/// What the window says when the dialog to choose pictures couldn't be shown.
pub const DIALOG_FAILED: &str = "The file chooser couldn't be opened.";
/// The most files a drop, a paste of files, or the dialog puts on the slide.
pub const MOST_DROPPED: usize = 20;
/// What the window says when more files than that were dropped or chosen.
pub const ONLY_THE_FIRST: &str = "Only the first 20 files were added.";
/// What a picture pasted from the clipboard is named, as like as is safe.
const PASTED_PICTURE: &str = "pasted-picture.png";
/// What the status line says while a large file called `noun`, as a video or a model, is copied
/// into the talk.
fn copying(noun: &str) -> String {
    format!("Copying {noun}")
}

/// What the files being copied by `copies` are called, in one word: their kind's if they're all of
/// one, otherwise a plain "file".
fn noun_of(copies: &[(usize, LargeCopy)]) -> &'static str {
    crate::large_files::noun_of_kinds(copies.iter().map(|(_, copy)| copy.kind()))
}

/// A video or a 3D model, of `kind`, waiting to be copied in, from the file at `path`, and put on
/// slide `slide`, the slide shown when it was asked for.
pub(super) struct WaitingLarge {
    kind: FileKind,
    path: PathBuf,
    slide: usize,
}

/// A terminal recording from outside the talk waiting to be checked and put on slide `slide` of
/// the talk `asked_of`, as `suggested`.
pub(super) struct WaitingRecording {
    path: PathBuf,
    slide: usize,
    asked_of: gpui_kit::EntityId,
    suggested: String,
}

/// What the status line says while a terminal recording is checked before it's added.
pub const READING_RECORDING: &str = "Reading the terminal recording";

static CHECKS_RUNNING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static CHECKS_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How many terminal recordings are being checked before they're added, now: for tests.
#[doc(hidden)]
pub fn recording_checks_running() -> usize {
    CHECKS_RUNNING.load(std::sync::atomic::Ordering::SeqCst)
}

/// For tests: holds each check of a recording, once its file is read, until it's let go or told
/// to stop, as a check of a recording that takes long to play would take.
#[doc(hidden)]
pub fn hold_recording_checks_for_tests(held: bool) {
    CHECKS_HELD.store(held, std::sync::atomic::Ordering::SeqCst);
}

/// Counts a check while it runs.
struct Checking;

impl Checking {
    fn new() -> Checking {
        CHECKS_RUNNING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Checking
    }
}

impl Drop for Checking {
    fn drop(&mut self) {
        CHECKS_RUNNING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// What looking at a large file before it's copied in found: a video's size, or the view a
/// model is framed whole from.
enum Found {
    Video((u32, u32)),
    Model(View),
}

/// Why a large file wasn't copied in: what's said of it, and whether it was cancelled.
struct NotCopied {
    said: String,
    cancelled: bool,
}

/// What pastes, once the large files a paste carries are copied in, or not.
type Paste = Box<dyn FnOnce(&mut WorkspaceView, PastedFiles, &mut Context<WorkspaceView>)>;

/// A paste waiting to be told whether to copy the large files it carries into the talk.
struct WaitingPaste {
    copies: Vec<(usize, LargeCopy)>,
    files: PastedFiles,
    paste: Paste,
}

impl WorkspaceView {
    /// Puts the web page `chosen` in the Web page tool's panel on the slide, or makes the one
    /// being changed what was chosen, as one step.
    pub(super) fn use_web_page(&mut self, chosen: &crate::web_page_tool::WebPageChosen, cx: &mut Context<Self>) {
        let crate::web_page_tool::WebPageChosen { change, src, run, stop, wait } = chosen;
        let (run, stop) = (run.as_deref(), stop.as_deref());
        let Some(thing) = change else {
            self.edit(|document| document.insert_web_page(src, run, stop, *wait), cx);
            return;
        };
        let wait = wait.map(|wait| wait.to_string());
        let mut values = vec![("src", Some(src.as_str())), ("run", run), ("stop", stop)];
        // How long it's waited for stays as it was, unless a way that was found says.
        if wait.is_some() {
            values.push(("wait", wait.as_deref()));
        }
        self.edit(|document| document.set_attrs_of(thing, &values), cx);
    }

    /// Opens the Web page tool's panel to change the web page selected, if one is.
    pub(super) fn change_web_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = &self.document else { return };
        let document = document.read(cx);
        let Some(thing) = document.selected().cloned() else { return };
        let Some(tag) = slides_format::find_tag(document.talk(), thing.slide, &thing.source).filter(|tag| tag.name == slides_engine::WEB_TAG) else { return };
        let values = ["src", "run", "stop"].map(|name| tag.attr(name).unwrap_or_default().to_string());
        self.ribbon.update(cx, |ribbon, cx| ribbon.change_web_page(thing, values, window, cx));
    }

    /// Puts the live terminal `chosen` in the Terminal tool's panel on the slide, or makes the one
    /// being changed run what was chosen, as one step.
    pub(super) fn use_live_terminal(&mut self, chosen: &crate::live_terminal_tool::LiveTerminalChosen, cx: &mut Context<Self>) {
        match &chosen.change {
            Some(thing) => self.edit(|document| document.set_attrs_of(thing, &[("run", Some(chosen.run.as_str()))]), cx),
            None => self.edit(|document| document.insert_live_terminal(&chosen.run), cx),
        };
    }

    /// Opens the Terminal tool's panel to change the terminal selected, if one is.
    pub(super) fn change_live_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = &self.document else { return };
        let document = document.read(cx);
        let Some(thing) = document.selected().cloned() else { return };
        let Some(tag) = slides_format::find_tag(document.talk(), thing.slide, &thing.source).filter(|tag| tag.name == "Terminal") else { return };
        let run = tag.attr("run").unwrap_or_default().to_string();
        self.ribbon.update(cx, |ribbon, cx| ribbon.change_live_terminal(thing, run, window, cx));
    }

    /// Asks for pictures in the system's dialog, and puts each on the slide.
    pub(super) fn ask_for_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            match chosen.await {
                Ok(Ok(Some(paths))) => {
                    this.update_in(cx, |this, window, cx| {
                        this.chosen_pictures(paths, cx);
                        this.keyboard_to_the_slide(window, cx);
                    })
                    .ok();
                }
                Ok(Err(_)) => {
                    this.update(cx, |this, cx| this.say(DIALOG_FAILED, cx)).ok();
                }
                _ => {}
            }
        })
        .detach();
    }

    /// Asks for videos in the system's dialog, and puts each on the slide.
    pub(super) fn ask_for_videos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            match chosen.await {
                Ok(Ok(Some(paths))) => {
                    this.update(cx, |this, cx| this.chosen_videos(paths, cx)).ok();
                }
                Ok(Err(_)) => {
                    this.update(cx, |this, cx| this.say(DIALOG_FAILED, cx)).ok();
                }
                _ => {}
            }
        })
        .detach();
    }

    /// Asks for 3D models in the system's dialog, and puts each on the slide.
    pub(super) fn ask_for_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        // The system's dialog can't be told which kinds to show: a file that isn't a model is
        // said once it's chosen.
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            match chosen.await {
                Ok(Ok(Some(paths))) => {
                    this.update(cx, |this, cx| this.chosen_models(paths, cx)).ok();
                }
                Ok(Err(_)) => {
                    this.update(cx, |this, cx| this.say(DIALOG_FAILED, cx)).ok();
                }
                _ => {}
            }
        })
        .detach();
    }

    /// Asks for maps' files in the system's dialog, and puts a map of each on the slide.
    pub(super) fn ask_for_maps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        // The system's dialog can't be told which kinds to show: a file that isn't map data is
        // said once it's chosen.
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            match chosen.await {
                Ok(Ok(Some(paths))) => {
                    this.update(cx, |this, cx| this.chosen_maps(paths, cx)).ok();
                }
                Ok(Err(_)) => {
                    this.update(cx, |this, cx| this.say(DIALOG_FAILED, cx)).ok();
                }
                _ => {}
            }
        })
        .detach();
    }

    /// Asks for terminal recordings in the system's dialog, and puts each on the slide.
    pub(super) fn ask_for_recordings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        // The system's dialog can't be told which kinds to show: a file that isn't a recording
        // is said once it's chosen.
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            match chosen.await {
                Ok(Ok(Some(paths))) => {
                    this.update(cx, |this, cx| this.chosen_recordings(paths, cx)).ok();
                }
                Ok(Err(_)) => {
                    this.update(cx, |this, cx| this.say(DIALOG_FAILED, cx)).ok();
                }
                _ => {}
            }
        })
        .detach();
    }

    /// Puts the pictures in the files at `paths` on the slide, each in turn, one step each, as
    /// the dialog to choose them gives them, the first [`MOST_DROPPED`] of them. What isn't a
    /// picture is said, and left out. A video among them is copied in, and put on the slide
    /// once it's there.
    pub fn chosen_pictures(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.insert_files(paths, false, cx);
    }

    /// Puts the videos in the files at `paths`, as the Video tool's dialog gives them, the first
    /// [`MOST_DROPPED`] of them, on the slide, each once it's copied into the talk, the status
    /// line showing how far that's got. A file that isn't a video is said, and left out.
    pub fn chosen_videos(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let more = paths.len() > MOST_DROPPED;
        for path in paths.into_iter().take(MOST_DROPPED) {
            if is_kind(&path, FileKind::Video) {
                self.insert_large_file(FileKind::Video, path, cx);
            } else {
                self.say(CantPlay::NotAVideo.to_string(), cx);
            }
        }
        if more {
            self.say_later(ONLY_THE_FIRST, cx);
        }
    }

    /// Puts the 3D models in the files at `paths`, as the Model tool's dialog gives them, the
    /// first [`MOST_DROPPED`] of them, on the slide, each once it's copied into the talk, framed
    /// whole, the status line showing how far that's got. A file that isn't a model is said, and
    /// left out, as is why a kind of model this app doesn't read can't be drawn.
    pub fn chosen_models(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let more = paths.len() > MOST_DROPPED;
        for path in paths.into_iter().take(MOST_DROPPED) {
            if is_kind(&path, FileKind::Model) {
                self.insert_large_file(FileKind::Model, path, cx);
            } else {
                self.say(other_model_kind(&path).unwrap_or(CantDraw::NotAModel).to_string(), cx);
            }
        }
        if more {
            self.say_later(ONLY_THE_FIRST, cx);
        }
    }

    /// Puts a map of each of the GeoJSON, GPX and CSV files at `paths`, as the Map tool's dialog
    /// gives them, the first [`MOST_DROPPED`] of them, on the slide, each once it's been read off
    /// the window's thread and found to be map data, starting at the view that fits it. A file
    /// that isn't map data is said, and left out.
    pub fn chosen_maps(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let more = paths.len() > MOST_DROPPED;
        for path in paths.into_iter().take(MOST_DROPPED) {
            if is_map_file(&path) {
                self.insert_map_file(path, cx);
            } else {
                self.say(NotAdded::NotMapData.to_string(), cx);
            }
        }
        if more {
            self.say_later(ONLY_THE_FIRST, cx);
        }
    }

    /// Puts the terminal recordings in the files at `paths`, as the Terminal recording tool's
    /// dialog gives them, the first [`MOST_DROPPED`] of them, on the slide, each once it's been
    /// read and found to play, off the window's thread. A file that isn't a recording, or can't
    /// be played, is said, and left out.
    pub fn chosen_recordings(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let more = paths.len() > MOST_DROPPED;
        for path in paths.into_iter().take(MOST_DROPPED) {
            if is_kind(&path, FileKind::Recording) {
                self.insert_recording(path, cx);
            } else {
                self.say(slides_terminal::CantPlay::NotARecording.to_string(), cx);
            }
        }
        if more {
            self.say_later(ONLY_THE_FIRST, cx);
        }
    }

    /// Puts the pictures, videos, 3D models and terminal recordings in the files at `paths`,
    /// dropped on the slide from outside the app, on it, each in turn, one step each, the first
    /// [`MOST_DROPPED`] of them. A file that's none of them is said, and left out.
    pub(super) fn dropped(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.insert_files(paths, true, cx);
    }

    /// Puts the pictures, videos and 3D models in the first [`MOST_DROPPED`] of the files at
    /// `paths` on the slide, and says if there were more. A picture goes on at once; a video or a
    /// model once it's copied in. A kind of model this app doesn't read says why it can't be drawn.
    fn insert_files(&mut self, paths: Vec<PathBuf>, dropped: bool, cx: &mut Context<Self>) {
        let more = paths.len() > MOST_DROPPED;
        for path in paths.iter().take(MOST_DROPPED) {
            if let Some(kind) = [FileKind::Video, FileKind::Model].into_iter().find(|kind| is_kind(path, *kind)) {
                self.insert_large_file(kind, path.clone(), cx);
            } else if is_kind(path, FileKind::Recording) {
                self.insert_recording(path.clone(), cx);
            } else if is_map_file(path) {
                self.insert_map_file(path.clone(), cx);
            } else if let Some(why) = other_model_kind(path) {
                self.say(why.to_string(), cx);
            } else {
                self.insert_file(path, dropped, cx);
            }
        }
        if more {
            self.say_later(ONLY_THE_FIRST, cx);
        }
    }

    /// Puts `said` on the status line once the line has heard what's selected, so that this is
    /// what it says: once the videos and models being copied in are all in, if any are.
    fn say_later(&mut self, said: &'static str, cx: &mut Context<Self>) {
        if self.large_copying {
            self.said_after_large = Some(said);
            return;
        }
        cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| this.say(said, cx)).ok();
        })
        .detach();
    }

    /// Copies the video or the 3D model, of `kind`, in the file at `path`, from outside the talk,
    /// into it, the status line showing how far that's got, with a Cancel, and then puts it on
    /// the slide shown now, selected: that slide is shown again then, as any edit shows its
    /// slide. A video goes on at its own size, and a model framed whole. They're copied one at a
    /// time, in the order they were asked for. The file is looked at first, off the window's
    /// thread: one that isn't of its kind is said, and nothing is copied. Cancelled or refused,
    /// nothing is put on the slide; cancelled, the files waiting after it aren't copied either.
    fn insert_large_file(&mut self, kind: FileKind, path: PathBuf, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        let slide = document.read(cx).current();
        self.large_waiting.push_back(WaitingLarge { kind, path, slide });
        self.copy_next_large(cx);
    }

    /// Copies in the next video or model waiting, unless one is being copied. In a window
    /// closing, none is.
    fn copy_next_large(&mut self, cx: &mut Context<Self>) {
        if self.large_copying {
            return;
        }
        if self.is_closing_window() {
            self.large_waiting.clear();
            self.said_after_large = None;
            return;
        }
        let Some(WaitingLarge { kind, path, slide }) = self.large_waiting.pop_front() else {
            if let Some(said) = self.said_after_large.take() {
                self.say_later(said, cx);
            }
            return;
        };
        self.large_copying = true;
        let finished = move |this: &mut Self, copied: Result<(String, Found), NotCopied>, cx: &mut Context<Self>| {
            this.large_copying = false;
            match copied {
                Ok((name, found)) => {
                    this.edit(
                        |document| match found {
                            Found::Video(size) => document.insert_video_on(slide, name, size),
                            Found::Model(view) => document.insert_model_on(slide, name, Some(view)),
                        },
                        cx,
                    );
                    // Its Delete and its arrow keys are the slide's, as a picture's are once it's put on.
                    let (window, view) = (this.window_handle, cx.weak_entity());
                    cx.defer(move |cx| {
                        window
                            .update(cx, |_, window, cx| view.update(cx, |view, cx| view.keyboard_to_the_slide(window, cx)).ok())
                            .ok();
                    });
                }
                Err(NotCopied { said, cancelled }) => {
                    if cancelled {
                        this.large_waiting.clear();
                        this.said_after_large = None;
                    }
                    this.say(said, cx);
                }
            }
            this.copy_next_large(cx);
        };
        match kind {
            FileKind::Model => self.copy_in_looked_at(kind, path, |path, meter| model_framing(path, meter).map(Found::Model), finished, cx),
            _ => self.copy_in_looked_at(kind, path, |path, _| video_shape(path).map(Found::Video), finished, cx),
        }
    }

    /// Reads the terminal recording in the file at `path`, from outside the talk, off the
    /// window's thread, and plays it there to its end, and then adds it to the talk and puts it on
    /// the slide shown now, selected, at its screen's own size: that slide is shown again then,
    /// as any edit shows its slide. One that isn't a recording, or can't be played, is said, with
    /// why, and nothing is added. Recordings are checked one at a time, in turn, the status line
    /// saying so meanwhile, with a Cancel, which stops the one being checked and those waiting;
    /// the window closing stops them too, and nothing is added.
    fn insert_recording(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        let slide = document.read(cx).current();
        let asked_of = document.entity_id();
        let suggested = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        self.recordings_waiting.push_back(WaitingRecording { path, slide, asked_of, suggested });
        self.check_next_recording(cx);
    }

    /// Checks the next recording waiting, if none is being checked, and puts it on its slide if it
    /// plays.
    fn check_next_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording_checking {
            return;
        }
        if self.is_closing_window() {
            self.recordings_waiting.clear();
            return;
        }
        let Some(WaitingRecording { path, slide, asked_of, suggested }) = self.recordings_waiting.pop_front() else {
            return;
        };
        self.recording_checking = true;
        let meter = self.start_progress(READING_RECORDING, true, cx);
        meter.tell(0, 2);
        let (checking, executor) = (meter.clone(), cx.background_executor().clone());
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move { playable_recording(&path, &checking, &executor).await }).await;
            this.update(cx, |this, cx| {
                this.recording_checking = false;
                this.end_progress(&meter, cx);
                // Nor into another talk shown in the window since.
                let same_talk = this.document.as_ref().is_some_and(|document| document.entity_id() == asked_of);
                match read {
                    Some(read) if same_talk && !this.is_closing_window() => this.put_recording_on(slide, &suggested, read, cx),
                    Some(_) => {}
                    // Cancelled, those waiting go with it.
                    None => this.recordings_waiting.clear(),
                }
                this.check_next_recording(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Adds the recording read as `read` to the talk as `suggested`, and puts it on slide `slide`,
    /// or says why it can't be.
    fn put_recording_on(&mut self, slide: usize, suggested: &str, read: Result<(Vec<u8>, (u16, u16)), String>, cx: &mut Context<Self>) {
        let (bytes, screen) = match read {
            Ok(read) => read,
            Err(why) => return self.say(why, cx),
        };
        let mut not_added = None;
        // The edit's notice is what has the working copy keep the file added.
        self.edit(
            |document| match document.insert_terminal_on(slide, suggested, bytes, screen) {
                Ok(()) => Ok(Vec::new()),
                Err(InsertFailed::Edit(refused)) => Err(refused),
                Err(InsertFailed::File(why)) => {
                    not_added = Some(why);
                    Ok(Vec::new())
                }
            },
            cx,
        );
        if let Some(why) = not_added {
            return self.say(why.to_string(), cx);
        }
        // Its Delete and its arrow keys are the slide's, as a picture's are once it's put on. It
        // loads its background online: the yes is asked for now if the talk has no answer yet.
        let (window, view) = (self.window_handle, cx.weak_entity());
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| {
                        view.keyboard_to_the_slide(window, cx);
                        view.look_at_tiles(window, cx);
                        view.watch_tiles(cx);
                    })
                    .ok()
                })
                .ok();
        });
    }

    /// Reads the map data in the file at `path`, from outside the talk, off the window's thread,
    /// and then adds it to the talk and puts a map of it on the slide shown now, selected,
    /// starting at the view that fits its data: that slide is shown again then, as any edit shows
    /// its slide. One that can't be read as map data is said, and nothing is added; nor is it
    /// into another talk shown in the window since, or a window closing.
    fn insert_map_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        let slide = document.read(cx).current();
        let asked_of = document.entity_id();
        let suggested = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let kind = if is_kind(&path, FileKind::Data) { FileKind::Data } else { FileKind::MapData };
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move { read_map_file(&path, kind) }).await;
            this.update(cx, |this, cx| {
                let same_talk = this.document.as_ref().is_some_and(|document| document.entity_id() == asked_of);
                if !same_talk || this.is_closing_window() {
                    return;
                }
                match read {
                    Ok((bytes, view)) => this.put_map_on(slide, kind, &suggested, bytes, view, cx),
                    Err(why) => this.say(why, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Adds `bytes`, map data of `kind`, to the talk as `suggested`, and puts a map of it on slide
    /// `slide` starting at `view`, or says why it can't be.
    fn put_map_on(&mut self, slide: usize, kind: FileKind, suggested: &str, bytes: Vec<u8>, view: Option<slides_engine::MapView>, cx: &mut Context<Self>) {
        let mut not_added = None;
        // The edit's notice is what has the working copy keep the file added.
        self.edit(
            |document| match document.insert_map_file_on(slide, kind, suggested, bytes, view) {
                Ok(()) => Ok(Vec::new()),
                Err(InsertFailed::Edit(refused)) => Err(refused),
                Err(InsertFailed::File(why)) => {
                    not_added = Some(why);
                    Ok(Vec::new())
                }
            },
            cx,
        );
        if let Some(why) = not_added {
            return self.say(why.to_string(), cx);
        }
        // Its Delete and its arrow keys are the slide's, as a picture's are once it's put on. It
        // loads its background online: the yes is asked for now if the talk has no answer yet.
        let (window, view) = (self.window_handle, cx.weak_entity());
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| {
                        view.keyboard_to_the_slide(window, cx);
                        view.look_at_tiles(window, cx);
                        view.watch_tiles(cx);
                    })
                    .ok()
                })
                .ok();
        });
    }

    /// Puts the picture in the file at `path`, from outside the talk, on the slide.
    fn insert_file(&mut self, path: &Path, dropped: bool, cx: &mut Context<Self>) {
        let suggested = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        match Document::read_outside_file(path) {
            Ok(bytes) => self.insert_picture(&suggested, bytes, dropped, cx),
            Err(why) => self.say(not_added(why, dropped), cx),
        }
    }

    /// Puts the picture on the clipboard on the slide.
    pub(super) fn paste_picture(&mut self, picture: Image, cx: &mut Context<Self>) {
        // Checked before it's looked at any closer.
        if picture.bytes.len() > MAX_ADDED_BYTES {
            return self.say(NotAdded::TooLarge.to_string(), cx);
        }
        self.insert_picture(PASTED_PICTURE, picture.bytes, false, cx);
    }

    /// Puts what's on the clipboard, a picture or the files it names, on the slide.
    pub(super) fn paste_thing(&mut self, thing: ClipboardThing, cx: &mut Context<Self>) {
        match thing {
            ClipboardThing::Picture(picture) => self.paste_picture(picture, cx),
            ClipboardThing::Paths(paths) => self.dropped(paths, cx),
        }
    }

    /// Adds `bytes`, a picture named `suggested`, to the talk, and puts it on the slide, as one
    /// edit. Why it couldn't be is said, as dropped on the slide if `dropped`.
    fn insert_picture(&mut self, suggested: &str, bytes: Vec<u8>, dropped: bool, cx: &mut Context<Self>) {
        let mut not_a_file = None;
        // The edit's notice is what has the working copy keep the file added.
        self.edit(
            |document| match document.insert_picture(suggested, bytes) {
                // What changed is seen in the talk itself.
                Ok(()) => Ok(Vec::new()),
                Err(InsertFailed::Edit(refused)) => Err(refused),
                Err(InsertFailed::File(why)) => {
                    not_a_file = Some(why);
                    Ok(Vec::new())
                }
            },
            cx,
        );
        if let Some(why) = not_a_file {
            self.say(not_added(why, dropped), cx);
        }
    }

    /// Copies the large file at `path`, of `kind`, such as a video, into the talk on a background
    /// task, the status line showing how far it's got, with a Cancel, and then hands its path in
    /// the talk to `then`. Why it wasn't copied is said instead, and a copy cancelled or refused
    /// leaves nothing.
    pub fn copy_in_large_file(
        &mut self,
        kind: FileKind,
        path: PathBuf,
        then: impl FnOnce(&mut Self, String, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let finished = move |this: &mut Self, copied: Result<(String, ()), NotCopied>, cx: &mut Context<Self>| match copied {
            Ok((path, ())) => then(this, path, cx),
            Err(why) => this.say(why.said, cx),
        };
        self.copy_in_looked_at(kind, path, |_, _| Ok(()), finished, cx);
    }

    /// [`Self::copy_in_large_file`], looking at the file with `look` first, on the same
    /// background task, before anything is copied, with the copy's meter to tell how far it's got
    /// and to see whether it's been stopped: what it finds is handed to `finished` with the path,
    /// or why the file wasn't copied: `look` refused it, or the copy was refused or cancelled.
    /// Whatever comes of it, `finished` hears of it once, unless the window has gone.
    fn copy_in_looked_at<Found: Send + 'static>(
        &mut self,
        kind: FileKind,
        path: PathBuf,
        look: impl FnOnce(&Path, &Arc<Meter>) -> Result<Found, String> + Send + 'static,
        finished: impl FnOnce(&mut Self, Result<(String, Found), NotCopied>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let looked_at = path.clone();
        let suggested = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let copy = match document.read(cx).large_copy(kind, &suggested, LargeSource::File(path), None) {
            Ok(copy) => copy,
            Err(why) => return finished(self, Err(NotCopied { said: why.to_string(), cancelled: false }), cx),
        };
        let meter = self.start_progress(copying(kind.noun()), true, cx);
        let running = meter.clone();
        let start = move |_: &mut Self, cx: &mut Context<Self>| cx.spawn(async move |this, cx| {
            let copied = cx
                .background_spawn(async move {
                    // Refused, the copy is dropped, and with it the room kept for it.
                    let found = look(&looked_at, &running)?;
                    Ok::<_, String>((found, copy.run(&|done, total| running.tell(done, total), running.stop())))
                })
                .await;
            this.update(cx, |this, cx| {
                // Stopped, by its Cancel or the window closing, it counts as cancelled however it
                // came back: nothing waiting after it is copied.
                let stopped = meter.stop.load(std::sync::atomic::Ordering::SeqCst);
                this.end_progress(&meter, cx);
                let (found, copied) = match copied {
                    Ok(copied) => copied,
                    Err(said) => return finished(this, Err(NotCopied { said, cancelled: stopped }), cx),
                };
                let taken = document.update(cx, |document, cx| {
                    let taken = document.take_large_copy(copied);
                    cx.notify();
                    taken
                });
                let copied = match taken {
                    Ok(path) => Ok((path, found)),
                    Err(why) => Err(NotCopied { said: why.to_string(), cancelled: stopped || why == NotAdded::Cancelled }),
                };
                finished(this, copied, cx);
            })
            .ok();
        })
        .detach();
        self.start_work(false, start, cx);
    }

    /// Copies the large files `files` carries that `markdown`, a pasted thing's or slide's, uses
    /// into the talk first, then pastes with `paste`, each marked with what became of it. One
    /// that's gone, or changed, since it was copied isn't copied. More than
    /// [`ask_before_copying`] is copied only once whoever pasted says to; told not to, the paste
    /// goes on without them. Cancelled while they're copied, nothing is pasted, and nothing is
    /// left.
    pub(super) fn bring_large_first(
        &mut self,
        markdown: &str,
        mut files: PastedFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
        paste: impl FnOnce(&mut Self, PastedFiles, &mut Context<Self>) + 'static,
    ) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let mut copies = Vec::new();
        for at in document.read(cx).large_to_bring(markdown, &files) {
            match document.read(cx).large_copy_for_paste(&files.large[at]) {
                Ok(copy) => copies.push((at, copy)),
                // Not where the copy said, or not as it was.
                Err(NotAdded::Unreadable | NotAdded::Changed) => files.large[at].copied = LargeCopied::Gone,
                Err(why) => files.large[at].copied = LargeCopied::Refused(why),
            }
        }
        if copies.is_empty() {
            return paste(self, files, cx);
        }
        let bytes: u64 = copies.iter().map(|(_, copy)| copy.len()).sum();
        let waiting = WaitingPaste { copies, files, paste: Box::new(paste) };
        if bytes <= ask_before_copying() {
            return self.copy_large_then(waiting, cx);
        }
        if window.has_active_dialog(cx) {
            // Nothing is asked while another question is up, so nothing is pasted.
            return self.say(crate::clipboard::ANSWER_FIRST, cx);
        }
        let noun = noun_of(&waiting.copies);
        let asked = ask_to_copy_of(waiting.copies.len(), bytes, noun);
        let waiting = std::rc::Rc::new(std::cell::RefCell::new(Some(waiting)));
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let answer = |copy: bool| {
                let (view, waiting) = (view.clone(), waiting.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    let Some(mut waiting) = waiting.borrow_mut().take() else { return };
                    view.update(cx, |view, cx| {
                        if copy {
                            view.copy_large_then(waiting, cx);
                        } else {
                            for (at, _) in std::mem::take(&mut waiting.copies) {
                                waiting.files.large[at].copied = LargeCopied::Declined;
                            }
                            (waiting.paste)(view, waiting.files, cx);
                        }
                    })
                    .ok();
                }
            };
            let cancelled = waiting.clone();
            dialog
                .title(format!("Copy the {noun}?"))
                // Escape, a click beside it, or its close button: nothing is pasted.
                .on_cancel(move |_, _, _| {
                    cancelled.borrow_mut().take();
                    true
                })
                .child(asked.clone())
                .footer(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(Button::new(DONT_COPY_LARGE_ID).ghost().label("Don't copy").on_click(answer(false)))
                        .child(Button::new(COPY_LARGE_ID).primary().label("Copy").on_click(answer(true))),
                )
        });
    }

    /// Copies the large files `waiting` holds into the talk on a background task, the status line
    /// showing how far it's got, with a Cancel, then pastes as it says.
    fn copy_large_then(&mut self, waiting: WaitingPaste, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let WaitingPaste { copies, mut files, paste } = waiting;
        let meter = self.start_progress(copying(noun_of(&copies)), true, cx);
        let running = meter.clone();
        let start = move |_: &mut Self, cx: &mut Context<Self>| cx.spawn(async move |this, cx| {
            let copied = cx
                .background_spawn(async move {
                    let total: u64 = copies.iter().map(|(_, copy)| copy.len()).sum();
                    let mut before = 0u64;
                    let mut copied = Vec::new();
                    for (at, copy) in copies {
                        let len = copy.len();
                        // A copy that hashes first counts its bytes twice: told as a share of its own.
                        let told = |done: u64, of: u64| {
                            let share = (u128::from(done) * u128::from(len)).checked_div(u128::from(of)).unwrap_or(0) as u64;
                            running.tell(before + share, total);
                        };
                        let one = copy.run(&told, running.stop());
                        before += len;
                        let cancelled = one.refused() == Some(NotAdded::Cancelled);
                        copied.push((at, one));
                        if cancelled {
                            break;
                        }
                    }
                    copied
                })
                .await;
            this.update(cx, |this, cx| {
                this.end_progress(&meter, cx);
                if copied.iter().any(|(_, one)| one.refused() == Some(NotAdded::Cancelled)) {
                    // Dropped, what was copied goes with it.
                    drop(copied);
                    return this.say(NotAdded::Cancelled.to_string(), cx);
                }
                for (at, one) in copied {
                    let taken = document.update(cx, |document, _| document.take_large_copy(one));
                    files.large[at].copied = match taken {
                        Ok(path) => LargeCopied::To(path),
                        Err(NotAdded::Changed) => LargeCopied::Gone,
                        Err(why) => LargeCopied::Refused(why),
                    };
                }
                paste(this, files, cx);
            })
            .ok();
        })
        .detach();
        self.start_work(false, start, cx);
    }

    /// Gives the slide the keyboard once a thing just put on it is selected there, from
    /// wherever it was, so that the next keys type in it or take it away. Left in the list of
    /// slides, Delete would take the whole slide away.
    pub(super) fn keyboard_to_the_slide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected_here = self.document.as_ref().is_some_and(|document| {
            let document = document.read(cx);
            document.selection().is_some_and(|selection| selection.slide == document.current())
        });
        if selected_here {
            let slide = self.slide_editor.read(cx).focus_handle().clone();
            slide.focus(window, cx);
        }
    }

    /// Puts a shape of kind `kind` on the slide.
    pub(super) fn insert_shape(&mut self, kind: &str, cx: &mut Context<Self>) {
        self.edit(|document| document.insert_shape(kind), cx);
    }

    /// Puts icon `name` on the slide, as big as a new icon is.
    pub(super) fn insert_icon(&mut self, name: &str, cx: &mut Context<Self>) {
        self.edit(|document| document.insert_tag(INSERT_ICON, "Icon", &[("name", name), ("size", ICON_SIZE)], None), cx);
    }

    /// Starts typing in a new text box on the slide, which isn't written until something is
    /// typed in it. The editor hears of it as it hears of any change to the document.
    pub(super) fn insert_text_box(&mut self, cx: &mut Context<Self>) {
        self.edit(Document::insert_text_box, cx);
        if let Some(document) = &self.document {
            document.update(cx, |_, cx| cx.notify());
        }
    }
}

/// Whether the file at `path` is named as a file of `kind` is.
fn is_kind(path: &Path, kind: FileKind) -> bool {
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_ascii_lowercase());
    extension.is_some_and(|extension| kind.extensions().contains(&extension.as_str()))
}

/// Whether the file at `path` is named as a map's data: GeoJSON, GPX or CSV.
fn is_map_file(path: &Path) -> bool {
    is_kind(path, FileKind::MapData) || is_kind(path, FileKind::Data)
}

/// The map data in the file at `path`, outside the talk, to be added as a file of `kind`, and the
/// view that fits it in a new map, if it has anything to fit; or why it's refused: for a
/// background task. It's read as a map reads it, within a map's limits: one over a limit says
/// which, and one a map would leave out, or say anything else of, isn't map data.
fn read_map_file(path: &Path, kind: FileKind) -> Result<(Vec<u8>, Option<slides_engine::MapView>), String> {
    let bytes = crate::added_files::read_outside_as(path, kind).map_err(|why| why.to_string())?;
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let named = format!("assets/map.{extension}");
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let files = OneFile { path: &named, bytes: &bytes };
        let data = slides_engine::read_map_data(&files, std::slice::from_ref(&named));
        let (w, h) = crate::insert::MAP_SIZE;
        match data.notices.first().cloned() {
            None => Ok(slides_engine::map_bounds(&data).map(|bounds| slides_engine::MapView::fitting(bounds, f64::from(w), f64::from(h)))),
            Some(said) => Err(said),
        }
    }));
    match read {
        Ok(Ok(view)) => Ok((bytes, view)),
        // Over one of a map's limits: that limit, as the map would say it, or as adding a file
        // too large says it.
        Ok(Err(said)) if said == slides_engine::MAP_TOO_MANY_VERTICES || said == slides_engine::MAP_TOO_MANY_FIELDS => Err(said),
        Ok(Err(said)) if said == slides_engine::map_too_large(&named) => Err(NotAdded::too_large(kind).to_string()),
        _ => Err(NotAdded::NotMapData.to_string()),
    }
}

/// One file of a talk, held in memory: what a map reads a file from outside the talk as.
struct OneFile<'a> {
    path: &'a str,
    bytes: &'a [u8],
}

impl slides_engine::TalkFiles for OneFile<'_> {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        (path == self.path).then(|| self.bytes.to_vec())
    }

    fn len(&self, path: &str) -> Option<u64> {
        (path == self.path).then_some(self.bytes.len() as u64)
    }
}

/// Why the file at `path` can't be drawn, if it's named as a kind of 3D model this app doesn't
/// read: a glTF kept as text needs the files beside it, and the others are kinds not drawn.
fn other_model_kind(path: &Path) -> Option<CantDraw> {
    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    match extension.as_str() {
        "gltf" => Some(CantDraw::NeedsOtherFiles),
        "obj" | "stl" | "fbx" => Some(CantDraw::KindNotDrawn),
        _ => None,
    }
}

/// The view the 3D model in the file at `path`, outside the talk, is seen whole from, or why
/// it's refused: for a background task. A mesh's is found from its headers alone; a point
/// cloud's header doesn't say where its points lie, so a cloud is read whole, within the limits
/// a model is read with; the bar shows only the copy that follows. A file that isn't a model, or that no
/// computer could draw, as one damaged, too large or needing other files, is refused before
/// anything is copied, saying why. Stopped by `meter`, by its Cancel or the window closing, the
/// read stops, and it's cancelled.
fn model_framing(path: &Path, meter: &Arc<Meter>) -> Result<View, String> {
    let open = || {
        let file = std::fs::File::open(path).map_err(|_| NotAdded::Unreadable.to_string())?;
        let reader = Watched { inner: std::io::BufReader::new(file), meter: meter.clone(), read: 0 };
        Ok::<_, String>(Box::new(reader) as Box<dyn slides_model::ReadSeek>)
    };
    let said = |why: CantDraw| {
        if meter.stop().load(std::sync::atomic::Ordering::SeqCst) {
            return NotAdded::Cancelled.to_string();
        }
        match why {
            CantDraw::CouldNotRead => NotAdded::Unreadable.to_string(),
            why => why.to_string(),
        }
    };
    let facts = slides_model::facts(open()?).map_err(said)?;
    if facts.kind == ModelKind::Mesh {
        return Ok(View::framing(&facts));
    }
    let model = slides_model::read(open()?).map_err(said)?;
    Ok(View::framing(&model.facts))
}

/// A model's file read before it's copied in, failing once `meter` is stopped, by its Cancel or
/// the window closing. It fails as a broken read does, never as one interrupted: a read for an
/// exact length tries an interrupted one again, for ever.
struct Watched {
    inner: std::io::BufReader<std::fs::File>,
    meter: Arc<Meter>,
    /// How many bytes it's read.
    read: u64,
}

/// For tests: the bytes a model's framing read gets through before it's stopped as its Cancel
/// stops it, or none.
static STOP_FRAMING_AFTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// For tests: has a model's framing read stopped as its Cancel stops it once it has read `bytes`
/// of the file, until what's given is dropped, even by a test that fails.
#[doc(hidden)]
pub fn stop_framing_after(bytes: u64) -> StopsFraming {
    STOP_FRAMING_AFTER.store(bytes, std::sync::atomic::Ordering::SeqCst);
    StopsFraming(())
}

/// A model's framing read stopped part-way, while it's held: see [`stop_framing_after`].
#[doc(hidden)]
#[must_use]
pub struct StopsFraming(());

impl Drop for StopsFraming {
    fn drop(&mut self) {
        STOP_FRAMING_AFTER.store(u64::MAX, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Watched {
    fn stopped(&self) -> std::io::Result<()> {
        use std::sync::atomic::Ordering::SeqCst;
        if self.read >= STOP_FRAMING_AFTER.load(SeqCst) {
            self.meter.stop().store(true, SeqCst);
        }
        if self.meter.stop().load(SeqCst) {
            return Err(std::io::Error::other("stopped"));
        }
        Ok(())
    }
}

impl std::io::Read for Watched {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stopped()?;
        let read = self.inner.read(buf)?;
        self.read += read as u64;
        Ok(read)
    }
}

impl std::io::Seek for Watched {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.stopped()?;
        self.inner.seek(to)
    }
}

/// The size of the video in the file at `path`, outside the talk, from its headers alone, or why
/// it isn't one, as a file with no video track isn't: for a background task. A video whose size
/// can't be read, as one damaged or of a kind that isn't played, is still a video, and says why
/// once it's on the slide: it's given the room a video's put in.
fn video_shape(path: &Path) -> Result<(u32, u32), String> {
    let mut file = std::fs::File::open(path).map_err(|_| NotAdded::Unreadable.to_string())?;
    match slides_video::video_size(&mut file) {
        Ok(size) => Ok(size),
        // A file with no pictures in it is no video.
        Err(CantPlay::NotAVideo | CantPlay::NoPicture) => Err(CantPlay::NotAVideo.to_string()),
        Err(CantPlay::CouldNotRead) => Err(NotAdded::Unreadable.to_string()),
        Err(_) => Ok((crate::insert::VIDEO_ROOM.0 as u32, crate::insert::VIDEO_ROOM.1 as u32)),
    }
}

/// The bytes of the terminal recording in the file at `path`, outside the talk, and its screen's
/// columns and rows as it starts, once it's been read and played to its end, within the limits a
/// recording is played with: for a background task. Why it can't be put on a slide is said
/// instead, in the words a recording that can't be played is shown with. `meter` is told how far
/// it's got, and nothing comes of it if it's told to stop first.
async fn playable_recording(path: &Path, meter: &Meter, executor: &gpui_kit::BackgroundExecutor) -> Option<Result<(Vec<u8>, (u16, u16)), String>> {
    use std::sync::atomic::Ordering::SeqCst;
    let _checking = Checking::new();
    // One that can't be read says so as a recording does.
    let bytes = match Document::read_outside_file(path) {
        Ok(bytes) => bytes,
        Err(NotAdded::TooLarge) => return Some(Err(slides_terminal::CantPlay::TooLarge.to_string())),
        Err(_) => return Some(Err(slides_terminal::CantPlay::CouldNotRead.to_string())),
    };
    meter.tell(1, 2);
    while CHECKS_HELD.load(SeqCst) && !meter.stop().load(SeqCst) {
        executor.timer(std::time::Duration::from_millis(1)).await;
    }
    // Played as its still is, in case it holds what the screen refuses as too much work, and
    // stopped if the window closes meanwhile.
    let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if meter.stop().load(SeqCst) {
            return None;
        }
        let recording = match slides_terminal::read(&bytes) {
            Ok(recording) => recording,
            Err(why) => return Some(Err(why)),
        };
        let screen = (recording.width, recording.height);
        Some(slides_terminal::Player::new(Arc::new(recording)).last_within(meter.stop())?.map(|_| screen))
    }));
    match played {
        Ok(None) => None,
        Ok(Some(Ok(screen))) => Some(Ok((bytes, screen))),
        Ok(Some(Err(why))) => Some(Err(why.to_string())),
        Err(_) => Some(Err(slides_terminal::CantPlay::Damaged.to_string())),
    }
}

/// What the window says when a file wasn't added for `why`, dropped on the slide if `dropped`.
fn not_added(why: NotAdded, dropped: bool) -> String {
    match why {
        NotAdded::NotAPicture | NotAdded::NotThatKind if dropped => ONLY_PICTURES.to_string(),
        why => why.to_string(),
    }
}
