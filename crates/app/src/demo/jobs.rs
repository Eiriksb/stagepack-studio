//! What is done with a talk's container image: *Prepare demo* builds it from the recipe (the one
//! thing that goes online), *Pack for travel* saves it into the talk compressed, and a packed
//! image is loaded on a computer that hasn't it. Each runs the engine's own command line, on the
//! thread it is called on, and stops within moments of its meter's stop being set, killing the
//! engine's child: never anything found by name. Nothing here asks: the caller has had the yes.

use std::io::{BufRead as _, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use slides_engine::{DEMO_IMAGE, FileSource, MAX_LARGE_FILE, TalkFiles, open_packed, repack_replacing_from};

use super::engine::Engine;
use super::recipe::{HOLDS_A_LINK, IMAGE_OVER_4_GB, ImageFile, NOT_THE_RECIPES_IMAGE, Packed, Recipe, STOPPED, Scratch, image_state, unpack_demo};
use crate::document::TalkPlace;
use crate::large_files::megabyte_words;
use crate::workspace_view::Meter;

/// What the File menu's demo items say they need, when the talk hasn't it.
pub const NO_RECIPE: &str = "This talk has no demo/Containerfile.";
pub const NOT_PREPARED: &str = "This talk's demo isn't prepared yet. Choose File → Prepare demo.";
/// Said when the talk's demo was said no to in this window.
pub const NOT_ALLOWED: &str = "This talk's demo isn't allowed to run in this window.";
/// Said when the recipe copied to be built isn't the one that was allowed.
pub const RECIPE_CHANGED: &str = "The demo's recipe changed after it was allowed. Prepare demo again.";
pub const PREPARED: &str = "The demo is prepared.";
pub const PACKED: &str = "The demo is packed for travel.";
const IMAGE_UNREADABLE: &str = "The packed demo image can't be read.";

/// What the status line says each is doing.
pub const PREPARING: &str = "Preparing the demo";
pub const PACKING: &str = "Packing the demo for travel";
pub const LOADING: &str = "Loading the demo";
pub const LOOKING: &str = "Looking at the demo";

const IMAGE_JSON: &str = "demo/image.json";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long a short question of the engine may take: whether an image is there, or taking one away.
const SHORT: Duration = Duration::from_secs(60);
/// The most of the engine's line that is said.
const MOST_SAID: usize = 200;
/// How often a stop is looked for while the engine runs.
const TICK: Duration = Duration::from_millis(10);
/// The pieces an image is moved in.
const PIECE: usize = 256 * 1024;

/// Whether the recipe's image is there in the engine: `<e> image inspect --format {{.Id}} <tag>`.
pub fn ready(engine: &Engine, recipe: &Recipe) -> bool {
    let tag = recipe.tag();
    begin(&tag);
    engine
        .run_to_end(&["image", "inspect", "--format", "{{.Id}}", &tag], &AtomicBool::new(false), SHORT)
        .is_ok_and(|output| output.status.success())
}

/// Whether the recipe's image is there, asked so that `stop` ends the asking.
fn ready_or_stop(engine: &Engine, recipe: &Recipe, stop: &AtomicBool) -> Result<bool, String> {
    let tag = recipe.tag();
    begin(&tag);
    match engine.run_to_end(&["image", "inspect", "--format", "{{.Id}}", &tag], stop, SHORT) {
        Ok(output) => Ok(output.status.success()),
        Err(_) if stop.load(Ordering::SeqCst) => Err(STOPPED.to_string()),
        Err(_) => Ok(false),
    }
}

/// How long tidying away after a job may take.
const TIDY_LIMIT: Duration = Duration::from_secs(30);

/// How many tidyings after a job are still running.
static TIDYING: AtomicUsize = AtomicUsize::new(0);

/// How many tidyings after a cancelled or refused job are still running, for tests.
pub fn cleanups_running() -> usize {
    TIDYING.load(Ordering::SeqCst)
}

/// How many times a job has begun, or looked whether the image is there, for each tag.
static BEGUN: Mutex<Option<std::collections::HashMap<String, u64>>> = Mutex::new(None);

/// A job for `tag` begins, or finds its image: a tidying scheduled before this leaves the tag be.
fn begin(tag: &str) {
    let mut begun = BEGUN.lock().unwrap_or_else(|e| e.into_inner());
    *begun.get_or_insert_with(Default::default).entry(tag.to_string()).or_insert(0) += 1;
}

/// How many times a job for `tag` has begun.
fn begun(tag: &str) -> u64 {
    BEGUN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|begun| begun.get(tag).copied()).unwrap_or(0)
}

/// How long a tidying waits before it looks, in a test.
#[cfg(feature = "test-hooks")]
static TIDY_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Makes each tidying after a cancelled job wait `delay` first, in a build with `test-hooks`.
#[cfg(feature = "test-hooks")]
pub fn delay_tidying_for_tests(delay: Duration) {
    TIDY_DELAY_MS.store(delay.as_millis() as u64, Ordering::SeqCst);
}

/// Takes the tag `tag` away from the engine, which made it for a job that didn't finish, on a
/// thread of its own, after the job has ended, for [`TIDY_LIMIT`] at most. Only a tag that wasn't
/// there before the job is ever given here: nothing of the owner's is taken away. If another job
/// for the tag begins meanwhile, as a Prepare demo straight after, the tag is left to it.
fn tidy_away_later(engine: &Engine, tag: String) {
    let engine = engine.clone();
    let when = begun(&tag);
    TIDYING.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        #[cfg(feature = "test-hooks")]
        std::thread::sleep(Duration::from_millis(TIDY_DELAY_MS.load(Ordering::SeqCst)));
        if begun(&tag) == when {
            let _ = engine.run_to_end(&["rmi", &tag], &AtomicBool::new(false), TIDY_LIMIT);
        }
        TIDYING.fetch_sub(1, Ordering::SeqCst);
    });
}

/// `line` as it is said: trimmed, and at most [`MOST_SAID`] characters.
fn said(line: &str) -> String {
    line.trim().chars().take(MOST_SAID).collect()
}

/// The last line of `bytes` with anything on it, as it is said. A line redrawn with `\r` is read
/// as it was last drawn.
fn last_line(bytes: &[u8]) -> Option<String> {
    String::from_utf8_lossy(bytes)
        .split(['\n', '\r'])
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map(said)
}

/// Reads `pipe` a line at a time on a thread of its own, sending each line that has anything on
/// it to `lines`, with whether the pipe is the error output. The thread ends when the pipe does, or when nothing listens any more; it is
/// never waited for, as a grandchild of the engine may keep the pipe open.
fn send_lines(pipe: impl Read + Send + 'static, errors: bool, lines: mpsc::Sender<(bool, String)>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(pipe);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if let Some(text) = last_line(&line)
                        && lines.send((errors, text)).is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
}

/// Reads `pipe` to its end on a thread of its own, and sends all of it, at most a megabyte kept.
fn send_all(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(1 << 20).read_to_end(&mut all);
        }
        let _ = sender.send(all);
    });
    receiver
}

/// Waits for `child` to end, killing it if `stop` is set meanwhile: `None` then.
fn wait_or_stop(child: &Mutex<Child>, stop: &AtomicBool) -> Result<Option<ExitStatus>, String> {
    loop {
        let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
        if stop.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => {}
            Err(error) => return Err(format!("The engine couldn't be waited for: {error}")),
        }
        drop(child);
        std::thread::sleep(TICK);
    }
}

/// Runs `work` while `child` runs, killing the child as soon as `stop` is set, so that work
/// waiting on the child's pipes ends.
fn killed_on_stop<T>(child: &Mutex<Child>, stop: &AtomicBool, work: impl FnOnce() -> T) -> T {
    let finished = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !finished.load(Ordering::SeqCst) {
                if stop.load(Ordering::SeqCst) {
                    let _ = child.lock().unwrap_or_else(|e| e.into_inner()).kill();
                    break;
                }
                std::thread::sleep(TICK);
            }
        });
        let result = work();
        finished.store(true, Ordering::SeqCst);
        result
    })
}

fn spawn_failed(error: std::io::Error) -> String {
    format!("The engine couldn't be run: {error}")
}

/// Builds the recipe's image: a scratch copy of its files, checked to be the files that were
/// allowed, is built with `<e> build -f <file> -t <tag> <context>`. The engine's latest line shows
/// on the status line meanwhile. Stopped, the engine is killed, and a tag it made is taken away.
pub fn prepare(engine: &Engine, recipe: &Recipe, meter: &Meter) -> Result<(), String> {
    begin(&recipe.tag());
    let stop = meter.stop();
    let scratch = Scratch::make().ok_or_else(|| "The demo files couldn't be copied: there's no room for them.".to_string())?;
    let context = scratch.path().join("demo");
    recipe.copy_context(&context, stop)?;
    // The bytes built are the bytes that were allowed.
    match Recipe::find(scratch.path()) {
        Ok(Some(copied)) if copied.hash == recipe.hash && copied.file.file_name() == recipe.file.file_name() => {}
        _ if stop.load(Ordering::SeqCst) => return Err(STOPPED.to_string()),
        _ => return Err(RECIPE_CHANGED.to_string()),
    }
    let file = context.join(recipe.file.file_name().unwrap_or_default());
    let tag = recipe.tag();
    let there_before = ready_or_stop(engine, recipe, stop)?;
    let (file, context_word) = (file.to_string_lossy().into_owned(), context.to_string_lossy().into_owned());
    let mut child = engine
        .command(&["build", "-f", &file, "-t", &tag, &context_word])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(spawn_failed)?;
    let (sender, lines) = mpsc::channel();
    if let Some(out) = child.stdout.take() {
        send_lines(out, false, sender.clone());
    }
    if let Some(err) = child.stderr.take() {
        send_lines(err, true, sender);
    }
    let child = Mutex::new(child);
    // The latest line shows; a failure is told by the latest on the error output, where
    // engines say why, or else by the latest of all.
    let (mut last, mut last_error) = (None, None);
    let mut hear = |(error, line): (bool, String)| {
        meter.say(line.clone());
        if error {
            last_error = Some(line.clone());
        }
        last = Some(line);
    };
    let status = loop {
        while let Ok(line) = lines.try_recv() {
            hear(line);
        }
        match wait_or_stop_once(&child, stop)? {
            Waited::Ended(status) => break Some(status),
            Waited::Stopped => break None,
            Waited::Running => {}
        }
        if let Ok(line) = lines.recv_timeout(TICK) {
            hear(line);
        }
    };
    let Some(status) = status else {
        // A tag made as it was stopped is taken away again, once the job has ended.
        if !there_before {
            tidy_away_later(engine, tag);
        }
        return Err(STOPPED.to_string());
    };
    // What the engine said last, which may still be on its way.
    let until = Instant::now() + Duration::from_millis(200);
    while let Ok(line) = lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
        hear(line);
    }
    if !status.success() {
        let line = last_error.or(last).unwrap_or_else(|| "the engine said nothing".to_string());
        return Err(format!("The demo couldn't be prepared: {}.", line.trim_end_matches('.')));
    }
    if !ready(engine, recipe) {
        return Err(format!("The demo couldn't be prepared: the engine has no {tag} afterwards."));
    }
    Ok(())
}

/// What a look at the engine's child found.
enum Waited {
    Running,
    Ended(ExitStatus),
    Stopped,
}

/// Looks once whether `child` has ended, killing it if `stop` is set.
fn wait_or_stop_once(child: &Mutex<Child>, stop: &AtomicBool) -> Result<Waited, String> {
    let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
    if stop.load(Ordering::SeqCst) {
        let _ = child.kill();
        let _ = child.wait();
        return Ok(Waited::Stopped);
    }
    match child.try_wait() {
        Ok(Some(status)) => Ok(Waited::Ended(status)),
        Ok(None) => Ok(Waited::Running),
        Err(error) => Err(format!("The engine couldn't be waited for: {error}")),
    }
}

/// The engine's output, as the compressor reads it: in pieces from a thread that reads the pipe,
/// so that a stop is seen even while the engine says nothing. It ends, as if the output had, when
/// it is stopped or told to give up.
struct Pieces<'a> {
    pieces: mpsc::Receiver<Vec<u8>>,
    held: Vec<u8>,
    at: usize,
    stop: &'a AtomicBool,
    give_up: &'a AtomicBool,
    /// How many bytes the engine has given.
    read: u64,
    meter: &'a Meter,
}

impl Read for Pieces<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.at == self.held.len() {
            if self.stop.load(Ordering::SeqCst) || self.give_up.load(Ordering::SeqCst) {
                return Ok(0);
            }
            match self.pieces.recv_timeout(Duration::from_millis(50)) {
                Ok(piece) => {
                    self.held = piece;
                    self.at = 0;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let n = buf.len().min(self.held.len() - self.at);
        buf[..n].copy_from_slice(&self.held[self.at..self.at + n]);
        self.at += n;
        self.read += n as u64;
        self.meter.say(format!("{} saved", megabyte_words(self.read)));
        Ok(n)
    }
}

/// Where the compressor writes: the file, counting, refusing to grow past [`MAX_LARGE_FILE`]. It
/// never fails the compressor, which can't be told of a failure: it keeps the first, and gives up.
struct Counted<'a> {
    file: std::fs::File,
    written: u64,
    failed: Option<String>,
    give_up: &'a AtomicBool,
}

impl Write for Counted<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.failed.is_some() {
            return Ok(bytes.len());
        }
        if self.written + bytes.len() as u64 > MAX_LARGE_FILE {
            self.failed = Some(IMAGE_OVER_4_GB.to_string());
            self.give_up.store(true, Ordering::SeqCst);
            return Ok(bytes.len());
        }
        if let Err(error) = self.file.write_all(bytes) {
            self.failed = Some(format!("The demo image couldn't be written: {error}."));
            self.give_up.store(true, Ordering::SeqCst);
            return Ok(bytes.len());
        }
        self.written += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Saves the recipe's image into the talk whose folder is `files_root`: `<e> save <tag>`, its
/// output compressed with zstd as it comes into a private scratch file, never held whole. Then,
/// once `demo/` and the files it is to hold are checked not to be links, `demo/image.json` goes,
/// the image takes the place of `demo/image.tar.zst`, and the new `demo/image.json` is put
/// beside it. Refused with [`NOT_PREPARED`] if the engine hasn't the image; stopped or failed,
/// nothing is written into the talk, and a packed image there before is left as it was.
pub fn pack(engine: &Engine, recipe: &Recipe, files_root: &Path, meter: &Meter) -> Result<Packed, String> {
    let stop = meter.stop();
    let demo = files_root.join("demo");
    check_no_links(&demo)?;
    if !ready_or_stop(engine, recipe, stop)? {
        return Err(NOT_PREPARED.to_string());
    }
    let scratch = Scratch::make().ok_or_else(|| "The demo image couldn't be written: there's no room for it.".to_string())?;
    let part = scratch.path().join("image.tar.zst");
    let written = save_into(engine, recipe, &part, meter)?;
    let packed = Packed { recipe: recipe.hex(), bytes: written };
    let json_part = scratch.path().join("image.json");
    let json = format!(r#"{{"recipe":"{}","bytes":{}}}"#, packed.recipe, packed.bytes);
    let wrote = |e: std::io::Error| format!("The demo image couldn't be written: {e}.");
    write_new(&json_part, json.as_bytes()).map_err(wrote)?;
    if stop.load(Ordering::SeqCst) {
        return Err(STOPPED.to_string());
    }
    match std::fs::symlink_metadata(&demo) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&demo).map_err(wrote)?,
        _ => {}
    }
    // Looked at again right before anything is put there: the folder may have changed.
    check_no_links(&demo)?;
    match std::fs::remove_file(files_root.join(IMAGE_JSON)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(wrote(e)),
        _ => {}
    }
    move_into(&part, &demo, "image.tar.zst").map_err(wrote)?;
    move_into(&json_part, &demo, "image.json").map_err(wrote)?;
    Ok(packed)
}

/// Refuses, with [`HOLDS_A_LINK`], a `demo` folder that is a link or not a folder, or one whose
/// packed image or `image.json` is a link or not a file. A `demo` that isn't there is no link.
fn check_no_links(demo: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(demo) {
        Ok(there) if there.file_type().is_symlink() || !there.is_dir() => return Err(HOLDS_A_LINK.to_string()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("The demo folder can't be read: {e}.")),
    }
    for name in ["image.tar.zst", "image.json"] {
        match std::fs::symlink_metadata(demo.join(name)) {
            Ok(there) if there.file_type().is_symlink() || !there.is_file() => return Err(HOLDS_A_LINK.to_string()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("The demo folder can't be read: {e}.")),
        }
    }
    Ok(())
}

/// Writes `bytes` to `path`, a file that mustn't be there yet.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// A name in `folder` that nothing has yet, for `name` to be written under first.
fn fresh_name(folder: &Path, name: &str) -> PathBuf {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    folder.join(format!(".{name}.{}-{nanos}-{}", std::process::id(), MADE.fetch_add(1, Ordering::SeqCst)))
}

/// Puts the file `from` in `folder` as `name`, in place of what is there. A rename takes the
/// place of a link itself and never follows it. Across file systems the file is copied in beside
/// it under a fresh name, a new file, then renamed into place.
fn move_into(from: &Path, folder: &Path, name: &str) -> std::io::Result<()> {
    let target = folder.join(name);
    if std::fs::rename(from, &target).is_ok() {
        return Ok(());
    }
    let temp = fresh_name(folder, name);
    let copied = (|| {
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        std::io::copy(&mut std::fs::File::open(from)?, &mut out)?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&temp, &target)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    copied
}

/// Runs `<e> save <tag>` into `part`, compressed, and says how long the file is.
fn save_into(engine: &Engine, recipe: &Recipe, part: &Path, meter: &Meter) -> Result<u64, String> {
    let stop = meter.stop();
    let tag = recipe.tag();
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(part)
        .map_err(|e| format!("The demo image couldn't be written: {e}."))?;
    let mut child = engine
        .command(&["save", &tag])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(spawn_failed)?;
    let errors = send_all(child.stderr.take());
    let (sender, pieces) = mpsc::sync_channel::<Vec<u8>>(8);
    if let Some(mut out) = child.stdout.take() {
        std::thread::spawn(move || {
            loop {
                let mut piece = vec![0u8; PIECE];
                match out.read(&mut piece) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        piece.truncate(n);
                        if sender.send(piece).is_err() {
                            break;
                        }
                    }
                }
            }
        });
    }
    let child = Mutex::new(child);
    let give_up = AtomicBool::new(false);
    let source = Pieces { pieces, held: Vec::new(), at: 0, stop, give_up: &give_up, read: 0, meter };
    let drain = Counted { file, written: 0, failed: None, give_up: &give_up };
    let mut compressor = ruzstd::encoding::FrameCompressor::new(ruzstd::encoding::CompressionLevel::Fastest);
    compressor.set_source(source);
    compressor.set_drain(drain);
    compressor.compress();
    let (written, failed, synced) = match compressor.drain_mut() {
        Some(drain) => (drain.written, drain.failed.take(), drain.file.sync_all()),
        None => return Err("The demo image couldn't be written.".to_string()),
    };
    // The reader is let go of, so that the thread reading the engine ends, and the file closed.
    drop(compressor);
    if give_up.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst) {
        let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }
    if stop.load(Ordering::SeqCst) {
        return Err(STOPPED.to_string());
    }
    if let Some(failed) = failed {
        return Err(failed);
    }
    let Some(status) = wait_or_stop(&child, stop)? else {
        return Err(STOPPED.to_string());
    };
    if !status.success() {
        let said = errors.recv_timeout(Duration::from_secs(2)).ok().and_then(|bytes| last_line(&bytes));
        let line = said.unwrap_or_else(|| "the engine said nothing".to_string());
        return Err(format!("The demo image couldn't be packed: {}.", line.trim_end_matches('.')));
    }
    synced.map_err(|e| format!("The demo image couldn't be written: {e}."))?;
    Ok(written)
}

/// Packs the recipe's image for travel into the packed talk `sptx`, as [`pack`] does into a
/// folder: compressed into a scratch folder first, then written into the pack in place of the
/// packed image it had, through the pack's own way of being written again, which leaves `sptx`
/// as it was if it's stopped or fails. The talk's `slides.md` is the one in the pack.
pub fn pack_into(engine: &Engine, recipe: &Recipe, sptx: &Path, meter: &Meter) -> Result<Packed, String> {
    let scratch = Scratch::make().ok_or_else(|| "The demo image couldn't be written: there's no room for it.".to_string())?;
    let packed = pack(engine, recipe, scratch.path(), meter)?;
    let failed = |e: slides_engine::PackError| format!("The demo image couldn't be put in the talk: {e}.");
    let slides = open_packed(sptx).and_then(|files| files.slides()).map_err(failed)?;
    let extra = vec![
        (DEMO_IMAGE.to_string(), FileSource::At(scratch.path().join(DEMO_IMAGE))),
        (IMAGE_JSON.to_string(), FileSource::At(scratch.path().join(IMAGE_JSON))),
    ];
    meter.say("putting it in the talk");
    repack_replacing_from(sptx, sptx, &slides, APP_VERSION, &[DEMO_IMAGE, IMAGE_JSON], &extra, &|done, total| meter.tell(done, total), meter.stop())
        .map_err(|e| if meter.stop().load(Ordering::SeqCst) { STOPPED.to_string() } else { failed(e) })?;
    Ok(packed)
}

/// A reader of the talk's packed image, or of the private copy of it, telling the meter how far
/// it has got, and taking the sha256 of what it reads if it was given a hash to.
struct Told<'a, R> {
    inner: R,
    hash: Option<Sha256>,
    read: u64,
    total: u64,
    meter: &'a Meter,
}

impl<R: Read> Read for Told<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if let Some(hash) = &mut self.hash {
            hash.update(&buf[..n]);
        }
        self.read += n as u64;
        self.meter.tell(self.read, self.total);
        self.meter.say(format!("{} of {}", megabyte_words(self.read), megabyte_words(self.total)));
        Ok(n)
    }
}

/// What a zstd file holds, decompressed frame after frame to its end.
struct Frames<R: std::io::BufRead> {
    current: Option<ruzstd::decoding::StreamingDecoder<R, ruzstd::decoding::FrameDecoder>>,
    idle: Option<R>,
}

impl<R: std::io::BufRead> Frames<R> {
    fn new(source: R) -> Frames<R> {
        Frames { current: None, idle: Some(source) }
    }
}

impl<R: std::io::BufRead> Read for Frames<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if let Some(frame) = &mut self.current {
                let n = frame.read(buf)?;
                if n > 0 || buf.is_empty() {
                    return Ok(n);
                }
                self.idle = self.current.take().map(ruzstd::decoding::StreamingDecoder::into_inner);
            }
            let Some(mut source) = self.idle.take() else {
                return Ok(0);
            };
            if source.fill_buf()?.is_empty() {
                self.idle = Some(source);
                return Ok(0);
            }
            self.current = Some(ruzstd::decoding::StreamingDecoder::new(source).map_err(std::io::Error::other)?);
        }
    }
}

/// Copies the talk's packed image, `total` bytes, to the new private file `to`, reading the
/// talk's file once, and gives the sha256 of what was copied.
fn copy_hashed(files: &dyn TalkFiles, to: &Path, total: u64, meter: &Meter) -> Result<String, String> {
    let stop = meter.stop();
    let inner = files.open(DEMO_IMAGE).ok_or_else(|| IMAGE_UNREADABLE.to_string())?;
    let mut from = Told { inner: inner.take(MAX_LARGE_FILE + 1), hash: Some(Sha256::new()), read: 0, total, meter };
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(|e| format!("The packed demo image couldn't be copied: {e}."))?;
    let mut buffer = vec![0u8; PIECE];
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err(STOPPED.to_string());
        }
        let n = from.read(&mut buffer).map_err(|_| IMAGE_UNREADABLE.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buffer[..n]).map_err(|e| format!("The packed demo image couldn't be copied: {e}."))?;
    }
    if from.read > MAX_LARGE_FILE {
        return Err(IMAGE_OVER_4_GB.to_string());
    }
    out.sync_all().map_err(|e| format!("The packed demo image couldn't be copied: {e}."))?;
    let hash = from.hash.take().unwrap_or_default();
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The most a `manifest.json`, an `index.json` or a pax header in an image may be.
const MOST_MANIFEST: u64 = 1 << 20;
/// The most the image's tar may be once decompressed, while it is looked through: past it, it is
/// refused as [`NOT_THE_RECIPES_IMAGE`], so that a small archive can't unpack without end.
const MOST_SCANNED: u64 = 64 << 30;

/// The decompressed tar as it is looked through, counted, and ending once it is past
/// [`MOST_SCANNED`].
struct Bounded<R> {
    inner: R,
    read: u64,
    over: bool,
}

impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.read > MOST_SCANNED {
            self.over = true;
            return Err(std::io::Error::other(NOT_THE_RECIPES_IMAGE));
        }
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        Ok(n)
    }
}

/// A number in a tar header: octal, or base-256 when its first byte has its top bit set.
fn tar_number(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|first| first & 0x80 != 0) {
        if field[0] & 0x40 != 0 {
            // Negative.
            return None;
        }
        let mut value: u64 = u64::from(field[0] & 0x3f);
        for &byte in &field[1..] {
            value = value.checked_mul(256)?.checked_add(u64::from(byte))?;
        }
        return Some(value);
    }
    let text = std::str::from_utf8(field).ok()?;
    let text = text.trim_matches(|c: char| c == '\0' || c == ' ');
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(text, 8).ok()
}

/// A text field of a tar header, up to its first NUL.
fn tar_text(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// Whether the header's checksum is right, summed as unsigned bytes or as signed ones.
fn checksum_holds(header: &[u8; 512]) -> bool {
    let Some(stated) = tar_number(&header[148..156]) else {
        return false;
    };
    let (mut unsigned, mut signed) = (0i64, 0i64);
    for (at, &byte) in header.iter().enumerate() {
        let byte = if (148..156).contains(&at) { b' ' } else { byte };
        unsigned += i64::from(byte);
        signed += i64::from(byte as i8);
    }
    stated as i64 == unsigned || stated as i64 == signed
}

/// The pax keys a header may have: none of them names an entry or what it links to.
fn pax_key_allowed(key: &str) -> bool {
    matches!(key, "mtime" | "atime" | "ctime" | "size" | "uid" | "gid" | "uname" | "gname")
        || key.starts_with("SCHILY.")
        || key.starts_with("LIBARCHIVE.")
}

/// The records of a pax header, each `<length> <key>=<value>\n` with the length counting the
/// whole record, read exactly. Refused (`None`) if one is malformed, a key comes twice, or a key
/// isn't one [`pax_key_allowed`] allows. Gives the `size` it states, if it states one.
fn pax_size(records: &[u8]) -> Option<Option<u64>> {
    let mut seen: Vec<&str> = Vec::new();
    let mut size = None;
    let mut at = 0;
    while at < records.len() {
        let rest = &records[at..];
        let space = rest.iter().position(|&b| b == b' ')?;
        let digits = std::str::from_utf8(&rest[..space]).ok()?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || (digits.len() > 1 && digits.starts_with('0')) {
            return None;
        }
        let len: usize = digits.parse().ok()?;
        if len <= space + 1 || len > rest.len() || rest[len - 1] != b'\n' {
            return None;
        }
        let body = std::str::from_utf8(&rest[space + 1..len - 1]).ok()?;
        let (key, value) = body.split_once('=')?;
        if seen.contains(&key) || !pax_key_allowed(key) {
            return None;
        }
        seen.push(key);
        if key == "size" {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            size = Some(value.parse().ok()?);
        }
        at += len;
    }
    Some(size)
}

/// An entry's name, held to what reads the same however it is read: no leading `/`, no `..`, `.`
/// or empty part (one leading `./` aside), no `\`, and a trailing `/` only on a folder. It is
/// given back in its parts.
fn plain_name(name: &str, folder: bool) -> Option<Vec<String>> {
    let name = name.strip_prefix("./").unwrap_or(name);
    let name = if folder { name.strip_suffix('/').unwrap_or(name) } else { name };
    if name.is_empty() || name.starts_with('/') || name.contains('\\') {
        return None;
    }
    let parts: Vec<String> = name.split('/').map(str::to_string).collect();
    if parts.iter().any(|part| part.is_empty() || part == "." || part == "..") {
        return None;
    }
    Some(parts)
}

/// Whether a link at `parts` to `target` stays inside the archive: relative, and never climbing
/// above its top.
fn link_stays_inside(parts: &[String], target: &str) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains('\\') {
        return false;
    }
    let mut at: Vec<&str> = parts[..parts.len() - 1].iter().map(String::as_str).collect();
    for part in target.split('/') {
        match part {
            "" => return false,
            "." => {}
            ".." => {
                if at.pop().is_none() {
                    return false;
                }
            }
            part => at.push(part),
        }
    }
    true
}

/// Reads and drops `count` bytes of `from`, a piece at a time, ending early if `stop` is set.
fn skip(from: &mut Bounded<impl Read>, count: u64, stop: &AtomicBool) -> Result<(), String> {
    let mut left = count;
    let mut buffer = vec![0u8; PIECE];
    while left > 0 {
        if stop.load(Ordering::SeqCst) {
            return Err(STOPPED.to_string());
        }
        let want = left.min(PIECE as u64) as usize;
        from.read_exact(&mut buffer[..want]).map_err(|_| scan_failed(from))?;
        left -= want as u64;
    }
    Ok(())
}

/// What a read of the tar that failed says: past [`MOST_SCANNED`] it is refused; otherwise it
/// can't be read.
fn scan_failed<R>(tar: &Bounded<R>) -> String {
    if tar.over { NOT_THE_RECIPES_IMAGE.to_string() } else { IMAGE_UNREADABLE.to_string() }
}

/// Looks through the image in the private copy `archive`, decompressed, a tar, before anything of
/// it reaches the engine. It is read more strictly than any engine reads one, and what it can't
/// read plainly is refused rather than read the way it guesses an engine would:
/// - only files, folders and symbolic links (the last two with a size of 0, and no file named with
///   a trailing `/`) and pax headers, the last naming nothing (no `path`,
///   `linkpath` or `GNU.*` key, no key twice, every record exact, its `size` the header's);
/// - only ustar (`ustar\0` `00`, with its prefix) or GNU (`ustar  \0`, without one) headers, each
///   with its checksum right;
/// - plain names ([`plain_name`]), and none through an earlier link;
/// - links relative, staying inside the archive, and never at `manifest.json` or `index.json`;
/// - one `manifest.json`, which must name only `tag`, and at most one `index.json`, which must
///   name nothing else; each a file of at most a megabyte;
/// - at most [`MOST_SCANNED`] bytes decompressed, read to the tar's end.
///
/// Anything else is [`NOT_THE_RECIPES_IMAGE`].
fn check_names(archive: &Path, tag: &str, stop: &AtomicBool) -> Result<(), String> {
    let refused = || NOT_THE_RECIPES_IMAGE.to_string();
    let file = std::fs::File::open(archive).map_err(|_| IMAGE_UNREADABLE.to_string())?;
    let mut tar = Bounded { inner: Frames::new(BufReader::with_capacity(PIECE, file)), read: 0, over: false };
    let mut header = [0u8; 512];
    let mut links: Vec<Vec<String>> = Vec::new();
    let mut seen: Vec<Vec<String>> = Vec::new();
    let (mut manifest, mut index) = (false, false);
    // The size the pax header before an entry gives it, and whether there was one.
    let mut pax: Option<Option<u64>> = None;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err(STOPPED.to_string());
        }
        match tar.read_exact(&mut header) {
            Ok(()) => {}
            // The tar ends with blocks of zeros: one cut short is refused.
            Err(_) => return Err(if tar.over { refused() } else { IMAGE_UNREADABLE.to_string() }),
        }
        if header.iter().all(|&b| b == 0) {
            if pax.is_some() {
                return Err(refused());
            }
            break;
        }
        if !checksum_holds(&header) {
            return Err(refused());
        }
        let prefix = match &header[257..265] {
            b"ustar\x0000" => tar_text(&header[345..500]),
            b"ustar  \0" => String::new(),
            _ => return Err(refused()),
        };
        let size = tar_number(&header[124..136]).ok_or_else(refused)?;
        let padded = size.div_ceil(512).checked_mul(512).ok_or_else(refused)?;
        let kind = header[156];
        if kind == b'x' {
            // A pax header for the next entry, which must be one.
            if pax.is_some() || size > MOST_MANIFEST {
                return Err(refused());
            }
            let mut records = vec![0u8; size as usize];
            tar.read_exact(&mut records).map_err(|_| scan_failed(&tar))?;
            skip(&mut tar, padded - size, stop)?;
            pax = Some(pax_size(&records).ok_or_else(refused)?);
            continue;
        }
        if let Some(Some(stated)) = pax.take()
            && stated != size
        {
            return Err(refused());
        }
        let name = tar_text(&header[..100]);
        let name = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if !matches!(kind, b'0' | 0 | b'5' | b'2') {
            return Err(refused());
        }
        // A folder or a link holds no data, whatever its size says, as an engine reads it: one that
        // says it holds some is refused, so nothing is skipped that the engine reads as headers.
        // A file named like a folder is refused too, rather than read as one.
        let folder = kind == b'5';
        if ((folder || kind == b'2') && size != 0) || (!folder && kind != b'2' && name.ends_with('/')) {
            return Err(refused());
        }
        let parts = plain_name(&name, folder).ok_or_else(refused)?;
        // Nothing reached through a link, nor a link where something already is.
        if (1..parts.len()).any(|end| links.iter().any(|link| link[..] == parts[..end])) || (kind == b'2' && seen.contains(&parts)) {
            return Err(refused());
        }
        if links.contains(&parts) {
            return Err(refused());
        }
        let top = parts.len() == 1;
        let watched = top && (parts[0] == "manifest.json" || parts[0] == "index.json");
        if kind == b'2' {
            if watched || !link_stays_inside(&parts, &tar_text(&header[157..257])) {
                return Err(refused());
            }
            links.push(parts.clone());
            seen.push(parts);
            continue;
        }
        seen.push(parts.clone());
        if !watched || folder {
            if watched {
                return Err(refused());
            }
            skip(&mut tar, padded, stop)?;
            continue;
        }
        if size > MOST_MANIFEST {
            return Err(refused());
        }
        let mut json = vec![0u8; size as usize];
        tar.read_exact(&mut json).map_err(|_| scan_failed(&tar))?;
        skip(&mut tar, padded - size, stop)?;
        let fine = if parts[0] == "manifest.json" {
            let first = !manifest;
            manifest = true;
            first && manifest_names_only(&json, tag)
        } else {
            let first = !index;
            index = true;
            first && index_names_only(&json, tag)
        };
        if !fine {
            return Err(refused());
        }
    }
    if !manifest {
        return Err(refused());
    }
    Ok(())
}

/// Whether a `manifest.json` names only `tag`, in every image it lists, and lists one.
fn manifest_names_only(json: &[u8], tag: &str) -> bool {
    let Ok(serde_json::Value::Array(images)) = serde_json::from_slice::<serde_json::Value>(json) else {
        return false;
    };
    !images.is_empty()
        && images.iter().all(|image| match image.get("RepoTags") {
            Some(serde_json::Value::Array(tags)) => tags.len() == 1 && tags[0].as_str().is_some_and(|name| is_tag(name, tag)),
            _ => false,
        })
}

/// Whether an OCI `index.json` names nothing but `tag`, where it names anything.
fn index_names_only(json: &[u8], tag: &str) -> bool {
    let Ok(index) = serde_json::from_slice::<serde_json::Value>(json) else {
        return false;
    };
    let short = tag.rsplit_once(':').map_or(tag, |(_, short)| short);
    let Some(manifests) = index.get("manifests").and_then(serde_json::Value::as_array) else {
        return true;
    };
    manifests.iter().all(|manifest| {
        let Some(annotations) = manifest.get("annotations").and_then(serde_json::Value::as_object) else {
            return true;
        };
        annotations.iter().all(|(key, value)| match key.as_str() {
            "io.containerd.image.name" => value.as_str().is_some_and(|name| is_tag(name, tag)),
            "org.opencontainers.image.ref.name" => value.as_str().is_some_and(|name| name == short || is_tag(name, tag)),
            _ => true,
        })
    })
}

/// Why the image didn't all go into the engine.
enum Fed {
    Unreadable,
    /// The engine stopped reading, having ended or been killed.
    Gone,
}

/// Decompresses `archive` into `stdin`.
fn feed(archive: &mut impl Read, mut stdin: impl Write, stop: &AtomicBool) -> Result<(), Fed> {
    let mut buffer = vec![0u8; PIECE];
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err(Fed::Gone);
        }
        let n = archive.read(&mut buffer).map_err(|_| Fed::Unreadable)?;
        if n == 0 {
            return Ok(());
        }
        stdin.write_all(&buffer[..n]).map_err(|_| Fed::Gone)?;
    }
}

/// What `<e> load` said it loaded: the tags it named.
fn loaded(output: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for line in output.lines().map(str::trim) {
        if let Some(names) = line.strip_prefix("Loaded image(s):") {
            tags.extend(names.split(',').map(str::trim).filter(|name| !name.is_empty()).map(str::to_string));
        } else if let Some(name) = line.strip_prefix("Loaded image:") {
            tags.push(name.trim().to_string());
        }
    }
    tags
}

/// Whether `name`, as the engine said it, is `tag`: Podman says a local name with `localhost/`
/// before it, and Docker may say its own registry's name in full.
fn is_tag(name: &str, tag: &str) -> bool {
    let bare = name.strip_prefix("localhost/").or_else(|| name.strip_prefix("docker.io/library/")).unwrap_or(name);
    bare == tag
}

/// Loads the talk's packed image into the engine. Nothing of it reaches the engine until it has
/// been checked:
/// - the talk's `demo/image.tar.zst` is copied once to a private scratch file, its sha256 taken
///   as it goes, which must be `approved`, the sha256 the yes was for;
/// - the copy is looked through, decompressed: every `manifest.json` in it must name the
///   recipe's tag and nothing else ([`check_names`]);
/// - only then is the copy decompressed into the stdin of `<e> load`.
///
/// Anything else is refused with [`NOT_THE_RECIPES_IMAGE`]. Afterwards the tag must be there; a
/// load that fails takes the tag away again only if it wasn't there before, so no image the owner
/// had is ever removed. Its bytes show on the status line as they go, and the copy is gone when
/// this returns.
pub fn load(engine: &Engine, recipe: &Recipe, files: &dyn TalkFiles, approved: &str, meter: &Meter) -> Result<(), String> {
    begin(&recipe.tag());
    let stop = meter.stop();
    let total = files.len(DEMO_IMAGE).ok_or_else(|| IMAGE_UNREADABLE.to_string())?;
    if total > MAX_LARGE_FILE {
        return Err(IMAGE_OVER_4_GB.to_string());
    }
    let tag = recipe.tag();
    let scratch = Scratch::make().ok_or_else(|| "The packed demo image couldn't be copied: there's no room for it.".to_string())?;
    let copy = scratch.path().join("image.tar.zst");
    let digest = copy_hashed(files, &copy, total, meter)?;
    if digest != approved {
        return Err(NOT_THE_RECIPES_IMAGE.to_string());
    }
    meter.say("checking it");
    check_names(&copy, &tag, stop)?;
    let there_before = ready_or_stop(engine, recipe, stop)?;
    let file = std::fs::File::open(&copy).map_err(|_| IMAGE_UNREADABLE.to_string())?;
    let told = Told { inner: file, hash: None, read: 0, total, meter };
    let mut archive = Frames::new(BufReader::with_capacity(PIECE, told));
    let mut child = engine
        .command(&["load"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(spawn_failed)?;
    let stdin = child.stdin.take();
    let said_out = send_all(child.stdout.take());
    let said_err = send_all(child.stderr.take());
    let child = Mutex::new(child);
    let fed = killed_on_stop(&child, stop, || match stdin {
        // Dropped at the end, so that the engine sees the end of its input.
        Some(stdin) => feed(&mut archive, stdin, stop),
        None => Err(Fed::Gone),
    });
    let status = wait_or_stop(&child, stop)?;
    // A load refused takes away the tag it made, if it wasn't there before: for at most
    // [`TIDY_LIMIT`], as the job's last step.
    let undo = || {
        if !there_before {
            let _ = engine.run_to_end(&["rmi", &tag], &AtomicBool::new(false), TIDY_LIMIT);
        }
    };
    let status = match status {
        Some(status) if !stop.load(Ordering::SeqCst) => status,
        // Stopped: the job ends now, and what it made is tidied away after.
        _ => {
            if !there_before {
                tidy_away_later(engine, tag.clone());
            }
            return Err(STOPPED.to_string());
        }
    };
    if matches!(fed, Err(Fed::Unreadable)) {
        undo();
        return Err(IMAGE_UNREADABLE.to_string());
    }
    if !status.success() {
        undo();
        let said = said_err.recv_timeout(Duration::from_secs(2)).ok().and_then(|bytes| last_line(&bytes));
        let line = said.unwrap_or_else(|| "the engine said nothing".to_string());
        return Err(format!("The packed demo image couldn't be loaded: {}.", line.trim_end_matches('.')));
    }
    let out = said_out.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let tags = loaded(&String::from_utf8_lossy(&out));
    if tags.iter().any(|name| !is_tag(name, &tag)) || !ready_or_stop(engine, recipe, stop)? {
        undo();
        return Err(NOT_THE_RECIPES_IMAGE.to_string());
    }
    Ok(())
}

/// Whether `why`, what a load said, refuses the archive itself, rather than saying the load
/// couldn't be done now (no engine, a stop): such an archive isn't offered for loading again.
pub fn refuses_the_archive(why: &str) -> bool {
    why == NOT_THE_RECIPES_IMAGE || why == IMAGE_UNREADABLE || why == IMAGE_OVER_4_GB
}

/// Makes sure the recipe's image is there: it is, or else the talk's packed image is loaded, if it
/// is the recipe's and `approved` is the sha256 it was allowed by, or else this says
/// [`NOT_PREPARED`]. It never builds.
pub fn ensure_image(engine: &Engine, recipe: &Recipe, files: &dyn TalkFiles, approved: Option<&str>, meter: &Meter) -> Result<(), String> {
    if ready(engine, recipe) {
        return Ok(());
    }
    let packed = Packed::from_files(files).ok().flatten();
    match (image_state(recipe, packed.as_ref()), approved) {
        (ImageFile::Current, Some(approved)) => load(engine, recipe, files, approved, meter),
        _ => Err(NOT_PREPARED.to_string()),
    }
}

/// A talk's demo, as it was looked at before anything is asked.
pub struct Looked {
    pub recipe: Recipe,
    /// What its packed image says of itself, if it has one that can be read.
    pub packed: Option<Packed>,
    /// For a packed talk, the file; a folder talk's files are in its folder.
    pub sptx: Option<PathBuf>,
    /// The sha256 of the packed image, if it was asked for and it is the recipe's.
    pub archive: Option<String>,
    /// For a packed talk, where its `demo/` was unpacked to be built from; gone with this.
    _scratch: Option<Arc<Scratch>>,
}

impl Looked {
    pub fn image(&self) -> ImageFile {
        image_state(&self.recipe, self.packed.as_ref())
    }

    /// The talk's files, from which its packed image is read.
    pub fn files(&self, place: &TalkPlace) -> Option<Box<dyn TalkFiles>> {
        match place {
            TalkPlace::Folder(folder) => Some(Box::new(slides_engine::FolderFiles::new(folder.clone()))),
            TalkPlace::Packed(file) => open_packed(file).ok().map(|files| Box::new(files) as Box<dyn TalkFiles>),
            TalkPlace::Untitled(_) => None,
        }
    }
}

/// Looks at the demo of the talk kept at `place`: its recipe, and its packed image, whose sha256
/// is taken too if `digest` and it is the recipe's. `None` for a talk with no recipe. A packed
/// talk's `demo/` is unpacked into a scratch folder, which the recipe is read from.
pub fn look(place: &TalkPlace, digest: bool, meter: &Meter) -> Result<Option<Looked>, String> {
    let stop = meter.stop();
    let (recipe, packed, sptx, scratch) = match place {
        TalkPlace::Untitled(_) => return Ok(None),
        TalkPlace::Folder(folder) => {
            let Some(recipe) = Recipe::find(folder)? else {
                return Ok(None);
            };
            (recipe, Packed::read(folder).ok().flatten(), None, None)
        }
        TalkPlace::Packed(file) => {
            let files = open_packed(file).map_err(|e| e.to_string())?;
            if !files.names().iter().any(|name| name == "demo/Containerfile" || name == "demo/Dockerfile") {
                return Ok(None);
            }
            let scratch = Scratch::make().ok_or_else(|| "The demo files couldn't be unpacked: there's no room for them.".to_string())?;
            let talk = scratch.path().join("talk");
            unpack_demo(file, &talk, stop)?;
            let Some(recipe) = Recipe::find(&talk)? else {
                return Ok(None);
            };
            (recipe, Packed::from_files(&files).ok().flatten(), Some(file.clone()), Some(Arc::new(scratch)))
        }
    };
    let mut looked = Looked { recipe, packed, sptx, archive: None, _scratch: scratch };
    if digest && looked.image() == ImageFile::Current {
        meter.say("checking its packed image");
        let files = looked.files(place).ok_or_else(|| IMAGE_UNREADABLE.to_string())?;
        looked.archive = Some(super::archive_digest(&*files, stop)?);
    }
    Ok(Some(looked))
}
