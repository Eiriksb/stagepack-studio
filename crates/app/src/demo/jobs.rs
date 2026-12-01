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
use super::tar::{self, Frames, Refusal};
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

/// Whether the image `tag` is there in the engine: `<e> image inspect --format {{.Id}} <tag>`.
/// The built tag is [`Recipe::tag`]; one loaded from a packed image is [`Recipe::loaded_tag`].
pub fn ready(engine: &Engine, tag: &str) -> bool {
    begin(tag);
    engine
        .run_to_end(&["image", "inspect", "--format", "{{.Id}}", tag], &AtomicBool::new(false), SHORT)
        .is_ok_and(|output| output.status.success())
}

/// Whether the image `tag` is there, asked so that `stop` ends the asking.
fn ready_or_stop(engine: &Engine, tag: &str, stop: &AtomicBool) -> Result<bool, String> {
    looked_or_stop(engine, tag, stop).map(|(there, _)| there)
}

/// [`ready_or_stop`], and how many times a job for `tag` had begun, this look among them.
fn looked_or_stop(engine: &Engine, tag: &str, stop: &AtomicBool) -> Result<(bool, u64), String> {
    let when = begin(tag);
    match engine.run_to_end(&["image", "inspect", "--format", "{{.Id}}", tag], stop, SHORT) {
        Ok(output) => Ok((output.status.success(), when)),
        Err(_) if stop.load(Ordering::SeqCst) => Err(STOPPED.to_string()),
        Err(_) => Ok((false, when)),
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

/// A lock for each tag, held across a tidying's look at [`BEGUN`] and its `rmi`, and by
/// [`begin`]: a job for the tag can't begin between the two.
static TAG_LOCKS: Mutex<Option<std::collections::HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None);

fn tag_lock(tag: &str) -> Arc<Mutex<()>> {
    let mut locks = TAG_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    locks.get_or_insert_with(Default::default).entry(tag.to_string()).or_default().clone()
}

/// A job for `tag` begins, or finds its image: a tidying scheduled before this leaves the tag be.
/// Says how many times one has begun, this one among them.
fn begin(tag: &str) -> u64 {
    let lock = tag_lock(tag);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut begun = BEGUN.lock().unwrap_or_else(|e| e.into_inner());
    let count = begun.get_or_insert_with(Default::default).entry(tag.to_string()).or_insert(0);
    *count += 1;
    *count
}

/// Takes the tag `tag` away now, for [`TIDY_LIMIT`] at most, unless a job for it has begun since
/// the `when`th: the lock is held across the look and the `rmi`, so none can begin between.
fn take_away_unless_begun_since(engine: &Engine, tag: &str, when: u64) {
    let lock = tag_lock(tag);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if begun(tag) == when {
        let _ = engine.run_to_end(&["rmi", tag], &AtomicBool::new(false), TIDY_LIMIT);
    }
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
        take_away_unless_begun_since(&engine, &tag, when);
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
    let there_before = ready_or_stop(engine, &tag, stop)?;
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
    if !ready(engine, &tag) {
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

/// The image Pack for travel saves: the one loaded from the packed image whose sha256 is
/// `loaded`, if that's given and it is there, or else the one built here.
fn packed_tag(engine: &Engine, recipe: &Recipe, loaded: Option<&str>, stop: &AtomicBool) -> Result<Option<String>, String> {
    if let Some(archive) = loaded {
        let tag = recipe.loaded_tag(archive);
        if ready_or_stop(engine, &tag, stop)? {
            return Ok(Some(tag));
        }
    }
    let tag = recipe.tag();
    Ok(ready_or_stop(engine, &tag, stop)?.then_some(tag))
}

/// Saves the recipe's image into the talk whose folder is `files_root`: `<e> save <tag>`, its
/// output compressed with zstd as it comes into a private scratch file, never held whole. Then,
/// once `demo/` and the files it is to hold are checked not to be links, `demo/image.json` goes,
/// the image takes the place of `demo/image.tar.zst`, and the new `demo/image.json` is put
/// beside it. Refused with [`NOT_PREPARED`] if the engine hasn't the image; stopped or failed,
/// nothing is written into the talk, and a packed image there before is left as it was. The image
/// is the one loaded here from the packed image whose sha256 is `loaded`, if that's given and
/// there (see [`Recipe::loaded_tag`]), or else the one built here.
pub fn pack(engine: &Engine, recipe: &Recipe, loaded: Option<&str>, files_root: &Path, meter: &Meter) -> Result<Packed, String> {
    let stop = meter.stop();
    let demo = files_root.join("demo");
    check_no_links(&demo)?;
    let Some(tag) = packed_tag(engine, recipe, loaded, stop)? else {
        return Err(NOT_PREPARED.to_string());
    };
    let scratch = Scratch::make().ok_or_else(|| "The demo image couldn't be written: there's no room for it.".to_string())?;
    let part = scratch.path().join("image.tar.zst");
    let written = save_into(engine, &tag, &part, meter)?;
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
pub(crate) fn move_into(from: &Path, folder: &Path, name: &str) -> std::io::Result<()> {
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
fn save_into(engine: &Engine, tag: &str, part: &Path, meter: &Meter) -> Result<u64, String> {
    let stop = meter.stop();
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(part)
        .map_err(|e| format!("The demo image couldn't be written: {e}."))?;
    let mut child = engine
        .command(&["save", tag])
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

/// What holds the talk's file open in its window, let go of right before *Pack for travel*
/// replaces it, as a file held open can't be replaced on some systems, and on others keeps the
/// disk space of what was replaced: the talk's readers, as a save in place lets go of them, and
/// its background maps' tiles. The window reads the talk again afterwards, and ends the
/// readers' wait with `Document::pack_save_ended`, whatever came of it.
#[derive(Clone, Default)]
pub struct PackHolders {
    pub readers: Option<Arc<crate::large_files::Readers>>,
    pub tiles: Option<slides_engine::MapTiles>,
}

impl PackHolders {
    /// Lets go of what holds `file`: nothing of the talk is opened from now until the window ends
    /// the wait, what's being opened is waited for, and the tiles' packed file is closed.
    fn let_go(&self, stop: &AtomicBool) {
        if let Some(readers) = &self.readers {
            readers.begin_saving();
            readers.wait_for_opens(stop);
        }
        if let Some(set) = self.tiles.as_ref().and_then(|tiles| tiles.get()) {
            set.let_go_of_pack();
        }
    }

    /// Opens the tiles' packed file again from `files`, the talk's files now.
    fn read_again(&self, files: &dyn TalkFiles) {
        if let Some(set) = self.tiles.as_ref().and_then(|tiles| tiles.get()) {
            set.reopen_pack(files);
        }
    }

    /// Replaces the file `target` of a talk in a folder by `replace`, having let go of what holds
    /// it, and reads it again after, whatever came of it.
    pub(crate) fn replacing_in_folder<T>(&self, folder: &Path, target: &Path, stop: &AtomicBool, replace: impl FnOnce() -> T) -> T {
        self.let_go(stop);
        #[cfg(feature = "test-hooks")]
        before_replacing(target);
        let done = replace();
        self.read_again(&slides_engine::FolderFiles::new(folder.to_path_buf()));
        done
    }
}

/// Writes the packed talk `sptx` again in place, through the pack's own way of being written
/// again, without its entries `replaced` and with `extra`: what holds it open in the window is
/// let go of first, and the tiles read again after. Stopped or failed, `sptx` is as it was. Both
/// the demo's image and the background maps are put into a packed talk this way.
pub(crate) fn repack_in_place(sptx: &Path, replaced: &[&str], extra: &[slides_engine::NewFileFrom], holders: &PackHolders, meter: &Meter) -> Result<(), slides_engine::PackError> {
    let slides = open_packed(sptx).and_then(|files| files.slides())?;
    holders.let_go(meter.stop());
    if meter.stop().load(Ordering::SeqCst) {
        return Err(slides_engine::PackError::Stopped);
    }
    #[cfg(feature = "test-hooks")]
    before_replacing(sptx);
    let repacked = repack_replacing_from(sptx, sptx, &slides, APP_VERSION, replaced, extra, &|done, total| meter.tell(done, total), meter.stop());
    if let Ok(files) = open_packed(sptx) {
        holders.read_again(&files);
    }
    repacked
}

#[cfg(feature = "test-hooks")]
type BeforeReplacing = Box<dyn Fn(&Path) + Send + Sync>;

#[cfg(feature = "test-hooks")]
static BEFORE_REPLACING: Mutex<Option<BeforeReplacing>> = Mutex::new(None);

/// Has `look` called with the talk's file *Pack for travel* is about to replace, right before
/// it does, once what held it has been let go of: for the tests of what still holds it.
#[cfg(feature = "test-hooks")]
pub fn before_replacing_for_test(look: Option<BeforeReplacing>) {
    *BEFORE_REPLACING.lock().unwrap_or_else(|e| e.into_inner()) = look;
}

#[cfg(feature = "test-hooks")]
fn before_replacing(target: &Path) {
    if let Some(look) = &*BEFORE_REPLACING.lock().unwrap_or_else(|e| e.into_inner()) {
        look(target);
    }
}

/// Packs the recipe's image for travel into the packed talk `sptx`, as [`pack`] does into a
/// folder: compressed into a scratch folder first, then written into the pack in place of the
/// packed image it had, through the pack's own way of being written again, which leaves `sptx`
/// as it was if it's stopped or fails. The talk's `slides.md` is the one in the pack.
pub fn pack_into(engine: &Engine, recipe: &Recipe, loaded: Option<&str>, sptx: &Path, holders: &PackHolders, meter: &Meter) -> Result<Packed, String> {
    let scratch = Scratch::make().ok_or_else(|| "The demo image couldn't be written: there's no room for it.".to_string())?;
    let packed = pack(engine, recipe, loaded, scratch.path(), meter)?;
    let failed = |e: slides_engine::PackError| format!("The demo image couldn't be put in the talk: {e}.");
    let extra = vec![
        (DEMO_IMAGE.to_string(), FileSource::At(scratch.path().join(DEMO_IMAGE))),
        (IMAGE_JSON.to_string(), FileSource::At(scratch.path().join(IMAGE_JSON))),
    ];
    meter.say("putting it in the talk");
    repack_in_place(sptx, &[DEMO_IMAGE, IMAGE_JSON], &extra, holders, meter)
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

/// What a refusal of the image's tar says: a stop is a stop, a tar that can't be read is
/// unreadable, and anything else isn't the recipe's image.
fn refusal_said(refusal: Refusal) -> String {
    match refusal {
        Refusal::Stopped => STOPPED.to_string(),
        Refusal::Unreadable => IMAGE_UNREADABLE.to_string(),
        _ => NOT_THE_RECIPES_IMAGE.to_string(),
    }
}

/// The private copy at `copy`, decompressed, told of on the meter as it is read.
fn decompressed<'a>(copy: &Path, total: u64, meter: &'a Meter) -> Result<Frames<BufReader<Told<'a, std::fs::File>>>, String> {
    let file = std::fs::File::open(copy).map_err(|_| IMAGE_UNREADABLE.to_string())?;
    Ok(Frames::new(BufReader::with_capacity(PIECE, Told { inner: file, hash: None, read: 0, total, meter })))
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

/// Loads the talk's packed image into the engine. The engine never reads the talk's own tar:
/// - the talk's `demo/image.tar.zst` is copied once to a private scratch file, its sha256 taken
///   as it goes, which must be `approved`, the sha256 the yes was for;
/// - the copy, decompressed, is read strictly and rewritten into nothing ([`tar::rewrite`]): the
///   check, before anything reaches the engine;
/// - then it is rewritten again, the same way, into the stdin of `<e> load`: a fresh tar of the
///   app's own, with the app's own manifest naming only the loaded tag,
///   [`Recipe::loaded_tag`] of `approved`: never the built tag, which only a build makes.
///
/// Anything else is refused with [`NOT_THE_RECIPES_IMAGE`]. Afterwards the tag must be there; a
/// load that fails takes the tag away again only if it wasn't there before, and no other job for
/// it has begun since, so no image the owner had is ever removed. Its bytes show on the status line as they go, and the copy is gone when
/// this returns.
pub fn load(engine: &Engine, recipe: &Recipe, files: &dyn TalkFiles, approved: &str, meter: &Meter) -> Result<(), String> {
    let tag = recipe.loaded_tag(approved);
    begin(&tag);
    let stop = meter.stop();
    let total = files.len(DEMO_IMAGE).ok_or_else(|| IMAGE_UNREADABLE.to_string())?;
    if total > MAX_LARGE_FILE {
        return Err(IMAGE_OVER_4_GB.to_string());
    }
    let built = recipe.tag();
    let scratch = Scratch::make().ok_or_else(|| "The packed demo image couldn't be copied: there's no room for it.".to_string())?;
    let copy = scratch.path().join("image.tar.zst");
    let digest = copy_hashed(files, &copy, total, meter)?;
    if digest != approved {
        return Err(NOT_THE_RECIPES_IMAGE.to_string());
    }
    meter.say("checking it");
    tar::rewrite(&mut decompressed(&copy, total, meter)?, &built, &tag, &mut std::io::sink(), stop).map_err(refusal_said)?;
    let (there_before, when) = looked_or_stop(engine, &tag, stop)?;
    let mut archive = decompressed(&copy, total, meter)?;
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
        Some(mut stdin) => tar::rewrite(&mut archive, &built, &tag, &mut stdin, stop),
        None => Err(Refusal::Output),
    });
    // A rewrite that fails partway never lets the engine see the end of a tar: it is killed first.
    if matches!(fed, Err(refusal) if refusal != Refusal::Output) {
        let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }
    let status = wait_or_stop(&child, stop)?;
    // A load refused takes away the tag it made, if it wasn't there before and no other job for
    // it has begun since this one looked: for at most [`TIDY_LIMIT`], as the job's last step.
    let undo = |when: u64| {
        if !there_before {
            take_away_unless_begun_since(engine, &tag, when);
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
    if let Err(refusal) = fed
        && refusal != Refusal::Output
    {
        undo(when);
        return Err(refusal_said(refusal));
    }
    if !status.success() {
        undo(when);
        let said = said_err.recv_timeout(Duration::from_secs(2)).ok().and_then(|bytes| last_line(&bytes));
        let line = said.unwrap_or_else(|| "the engine said nothing".to_string());
        return Err(format!("The packed demo image couldn't be loaded: {}.", line.trim_end_matches('.')));
    }
    let out = said_out.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let tags = loaded(&String::from_utf8_lossy(&out));
    let named_others = tags.iter().any(|name| !tar::is_tag(name, &tag));
    let (there, when) = looked_or_stop(engine, &tag, stop)?;
    if named_others || !there {
        undo(when);
        return Err(NOT_THE_RECIPES_IMAGE.to_string());
    }
    Ok(())
}

/// Whether `why`, what a load said, refuses the archive itself, rather than saying the load
/// couldn't be done now (no engine, a stop): such an archive isn't offered for loading again.
pub fn refuses_the_archive(why: &str) -> bool {
    why == NOT_THE_RECIPES_IMAGE || why == IMAGE_UNREADABLE || why == IMAGE_OVER_4_GB
}

/// Makes sure the image the talk runs is there, and says its tag. With `approved`, the sha256 of
/// the packed image whose load was said yes to for this talk, it is the image loaded from that
/// archive ([`Recipe::loaded_tag`]): there already, or else loaded now from the talk's packed
/// image if it is the recipe's. Without, it is only ever the image built here ([`Recipe::tag`]).
/// Anything else says [`NOT_PREPARED`]. It never builds.
pub fn ensure_image(engine: &Engine, recipe: &Recipe, files: &dyn TalkFiles, approved: Option<&str>, meter: &Meter) -> Result<String, String> {
    let Some(approved) = approved else {
        let tag = recipe.tag();
        return if ready(engine, &tag) { Ok(tag) } else { Err(NOT_PREPARED.to_string()) };
    };
    let tag = recipe.loaded_tag(approved);
    if ready(engine, &tag) {
        return Ok(tag);
    }
    let packed = Packed::from_files(files).ok().flatten();
    match image_state(recipe, packed.as_ref()) {
        ImageFile::Current => load(engine, recipe, files, approved, meter).map(|()| tag),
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
