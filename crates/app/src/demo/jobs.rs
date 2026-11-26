//! What is done with a talk's container image: *Prepare demo* builds it from the recipe (the one
//! thing that goes online), *Pack for travel* saves it into the talk compressed, and a packed
//! image is loaded on a computer that hasn't it. Each runs the engine's own command line, on the
//! thread it is called on, and stops within moments of its meter's stop being set, killing the
//! engine's child: never anything found by name. Nothing here asks: the caller has had the yes.

use std::io::{BufRead as _, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use slides_engine::{DEMO_IMAGE, FileSource, MAX_LARGE_FILE, TalkFiles, open_packed, repack_replacing_from};

use super::engine::Engine;
use super::recipe::{IMAGE_OVER_4_GB, ImageFile, NOT_THE_RECIPES_IMAGE, Packed, Recipe, STOPPED, Scratch, image_state, unpack_demo};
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
const PART: &str = "demo/image.tar.zst.part";
const JSON_PART: &str = "demo/image.json.part";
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
    engine
        .run_to_end(&["image", "inspect", "--format", "{{.Id}}", &tag], &AtomicBool::new(false), SHORT)
        .is_ok_and(|output| output.status.success())
}

/// Takes the images `names` away from the engine, as far as it will.
fn remove(engine: &Engine, names: &[String]) {
    for name in names {
        let _ = engine.run_to_end(&["rmi", name], &AtomicBool::new(false), SHORT);
    }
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
    let there_before = ready(engine, recipe);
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
        // A tag made as it was stopped is taken away again.
        if !there_before && ready(engine, recipe) {
            remove(engine, &[tag]);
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
/// output compressed with zstd as it comes to `demo/image.tar.zst.part`, renamed to
/// `demo/image.tar.zst` once whole, and then `demo/image.json` written. The image is never held
/// whole. Refused with [`NOT_PREPARED`] if the engine hasn't the image; stopped or failed, no
/// `.part` file is left, and a packed image there before is left as it was.
pub fn pack(engine: &Engine, recipe: &Recipe, files_root: &Path, meter: &Meter) -> Result<Packed, String> {
    if !ready(engine, recipe) {
        return Err(NOT_PREPARED.to_string());
    }
    let demo = files_root.join("demo");
    std::fs::create_dir_all(&demo).map_err(|e| format!("The demo image couldn't be written: {e}."))?;
    let part = files_root.join(PART);
    let result = save_into(engine, recipe, &part, meter);
    let written = match result {
        Ok(written) => written,
        Err(why) => {
            let _ = std::fs::remove_file(&part);
            return Err(why);
        }
    };
    let packed = Packed { recipe: recipe.hex(), bytes: written };
    let json = format!(r#"{{"recipe":"{}","bytes":{}}}"#, packed.recipe, packed.bytes);
    let json_part = files_root.join(JSON_PART);
    let placed = (|| -> std::io::Result<()> {
        // What says of the old image goes before the new one takes its place.
        match std::fs::remove_file(files_root.join(IMAGE_JSON)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        std::fs::rename(&part, files_root.join(DEMO_IMAGE))?;
        let mut file = std::fs::File::create(&json_part)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&json_part, files_root.join(IMAGE_JSON))
    })();
    if let Err(error) = placed {
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&json_part);
        return Err(format!("The demo image couldn't be written: {error}."));
    }
    Ok(packed)
}

/// Runs `<e> save <tag>` into `part`, compressed, and says how long the file is.
fn save_into(engine: &Engine, recipe: &Recipe, part: &Path, meter: &Meter) -> Result<u64, String> {
    let stop = meter.stop();
    let tag = recipe.tag();
    let file = std::fs::File::create(part).map_err(|e| format!("The demo image couldn't be written: {e}."))?;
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

/// The talk's packed image as it is read, hashed as it goes, and told of on the meter.
struct Hashed<'a> {
    inner: Box<dyn slides_engine::ReadSeek>,
    hash: Sha256,
    read: u64,
    total: u64,
    meter: &'a Meter,
}

impl Read for Hashed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hash.update(&buf[..n]);
        self.read += n as u64;
        self.meter.tell(self.read, self.total);
        self.meter.say(format!("{} of {}", megabyte_words(self.read), megabyte_words(self.total)));
        Ok(n)
    }
}

/// Why the image didn't all go into the engine.
enum Fed {
    Unreadable,
    /// The engine stopped reading, having ended or been killed.
    Gone,
}

/// Decompresses `archive`, frame by frame, into `stdin`.
fn feed(archive: &mut BufReader<Hashed<'_>>, mut stdin: impl Write, stop: &AtomicBool) -> Result<(), Fed> {
    let mut buffer = vec![0u8; PIECE];
    loop {
        if archive.fill_buf().map_err(|_| Fed::Unreadable)?.is_empty() {
            return Ok(());
        }
        let mut frame = ruzstd::decoding::StreamingDecoder::new(&mut *archive).map_err(|_| Fed::Unreadable)?;
        loop {
            if stop.load(Ordering::SeqCst) {
                return Err(Fed::Gone);
            }
            let n = frame.read(&mut buffer).map_err(|_| Fed::Unreadable)?;
            if n == 0 {
                break;
            }
            stdin.write_all(&buffer[..n]).map_err(|_| Fed::Gone)?;
        }
    }
}

/// What `<e> load` said it loaded: the tags it named, and the ids of images it loaded untagged.
fn loaded(output: &str) -> (Vec<String>, Vec<String>) {
    let (mut tags, mut ids) = (Vec::new(), Vec::new());
    for line in output.lines().map(str::trim) {
        if let Some(id) = line.strip_prefix("Loaded image ID:") {
            ids.push(id.trim().to_string());
        } else if let Some(names) = line.strip_prefix("Loaded image(s):") {
            tags.extend(names.split(',').map(str::trim).filter(|name| !name.is_empty()).map(str::to_string));
        } else if let Some(name) = line.strip_prefix("Loaded image:") {
            tags.push(name.trim().to_string());
        }
    }
    (tags, ids)
}

/// Whether `name`, as the engine said it, is `tag`: Podman says a local name with `localhost/`
/// before it, and Docker may say its own registry's name in full.
fn is_tag(name: &str, tag: &str) -> bool {
    let bare = name.strip_prefix("localhost/").or_else(|| name.strip_prefix("docker.io/library/")).unwrap_or(name);
    bare == tag
}

/// Loads the talk's packed image into the engine: `demo/image.tar.zst`, read once, is
/// decompressed into the stdin of `<e> load` while its sha256 is taken. It must be `approved`,
/// the sha256 the yes was for; the load must name no tag but the recipe's own; and the recipe's
/// image must be there afterwards. Otherwise every image it named is taken away again, and it is
/// refused with [`NOT_THE_RECIPES_IMAGE`]. Its bytes show on the status line as they go.
pub fn load(engine: &Engine, recipe: &Recipe, files: &dyn TalkFiles, approved: &str, meter: &Meter) -> Result<(), String> {
    let stop = meter.stop();
    let total = files.len(DEMO_IMAGE).ok_or_else(|| IMAGE_UNREADABLE.to_string())?;
    let inner = files.open(DEMO_IMAGE).ok_or_else(|| IMAGE_UNREADABLE.to_string())?;
    let tag = recipe.tag();
    let there_before = ready(engine, recipe);
    let mut archive = BufReader::with_capacity(PIECE, Hashed { inner, hash: Sha256::new(), read: 0, total, meter });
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
    let out = said_out.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    let (tags, ids) = loaded(&String::from_utf8_lossy(&out));
    // What a load that is refused leaves is taken away: all it named, and the tag if it wasn't
    // there before.
    let undo = || {
        let mut named: Vec<String> = tags.iter().chain(&ids).cloned().collect();
        if !there_before && !named.iter().any(|name| is_tag(name, &tag)) {
            named.push(tag.clone());
        }
        remove(engine, &named);
    };
    let Some(status) = status else {
        undo();
        return Err(STOPPED.to_string());
    };
    if stop.load(Ordering::SeqCst) {
        undo();
        return Err(STOPPED.to_string());
    }
    if matches!(fed, Err(Fed::Unreadable)) {
        undo();
        return Err(IMAGE_UNREADABLE.to_string());
    }
    // The rest of the archive, if the engine stopped reading early, is hashed too.
    let mut rest = vec![0u8; PIECE];
    while archive.read(&mut rest).is_ok_and(|n| n > 0) {}
    let digest: String = archive.into_inner().hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if digest != approved {
        undo();
        return Err(NOT_THE_RECIPES_IMAGE.to_string());
    }
    if !status.success() {
        undo();
        let said = said_err.recv_timeout(Duration::from_secs(2)).ok().and_then(|bytes| last_line(&bytes));
        let line = said.unwrap_or_else(|| "the engine said nothing".to_string());
        return Err(format!("The packed demo image couldn't be loaded: {}.", line.trim_end_matches('.')));
    }
    if tags.iter().any(|name| !is_tag(name, &tag)) || !ready(engine, recipe) {
        undo();
        return Err(NOT_THE_RECIPES_IMAGE.to_string());
    }
    Ok(())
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
