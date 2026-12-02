//! Reads a talk's pictures and draws icons, as pixmaps.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use image::{ImageReader, Limits};
use resvg::usvg;
use tiny_skia::{ColorU8, Pixmap, Transform};
use toolkit::Color;

use slides_model::{CantDraw, View};
use slides_terminal::{CantPlay as CantReplay, Player};

use crate::terminal_screen::{GridKey, LaidScreen, Placed, Shaped, grid, lay_out_screen, panel_alone, place, placed_bytes, shape, shaped_bytes};

use crate::{MapOn, MapView, ReadSeek, Rect, TalkFiles};
use toolkit::Theme;

/// The longest edge a picture is kept at.
const MAX_EDGE: u32 = 4096;

/// The longest edge a video's still is kept at: as large as a slide is shown, and no larger.
const MAX_STILL_EDGE: u32 = 1920;

/// What the pictures of a talk can add up to in memory, in pixel bytes, unless it's told otherwise.
const DEFAULT_MEMORY_BUDGET: usize = 512 * 1024 * 1024;

// What a picture file can ask for while it is decoded. A file can claim any dimensions,
// so one that claims too much has to fail before anything is allocated for it.
const MAX_DECODED_SIDE: u32 = 16384;
const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;

/// The most an SVG can need while it's drawn, in pixels of 4 bytes.
const MAX_SVG_PIXELS: u64 = 256 * 1024 * 1024 / 4;
/// How much resvg pads a layer by, past the edges of what's in it.
const LAYER_MARGIN: u32 = 4;

const CARBON_ICONS: &str = include_str!("../assets/icons/carbon.json");
/// The side of the square every Carbon icon is drawn in.
const ICON_VIEW_BOX: f32 = 32.0;

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// What tells a file from a later version of itself: its stamp, or a hash of its bytes
/// where there's no stamp to go by.
#[derive(Clone, Debug, PartialEq, Hash)]
pub(crate) enum FileVersion {
    Stamp(u64, SystemTime),
    Hash(u64),
}

impl FileVersion {
    pub(crate) fn of_bytes(bytes: &[u8]) -> FileVersion {
        let mut hasher = DefaultHasher::new();
        hasher.write(bytes);
        FileVersion::Hash(hasher.finish())
    }

    /// The version of `path` as it is now, or `None` if it can't be read.
    pub(crate) fn of_file(path: &str, files: &dyn TalkFiles) -> Option<FileVersion> {
        match files.stamp(path) {
            Some((length, modified)) => Some(FileVersion::Stamp(length, modified)),
            None => files.read(path).map(|bytes| FileVersion::of_bytes(&bytes)),
        }
    }
}

struct CachedPicture {
    /// `None` once it has been let go. What its file was stays, so that a change to the file
    /// still shows.
    picture: Option<Arc<Pixmap>>,
    version: FileVersion,
    /// The value of `PictureCache::asked_for` when it was last asked for.
    last_used: u64,
}

impl CachedPicture {
    fn bytes(&self) -> usize {
        self.picture.as_ref().map_or(0, |picture| picture.data().len())
    }
}

/// The pictures read so far, by their path in the talk. One that couldn't be read isn't
/// kept, so it appears the next time its slide is laid out after the file is fixed.
///
/// Past its budget it lets go of the pictures asked for longest ago. A picture that something
/// else still holds, such as a laid-out slide, stays: letting go of it would free nothing, and
/// it keeps every picture in memory counted here, once each.
pub struct PictureCache {
    pictures: HashMap<String, CachedPicture>,
    memory_budget: usize,
    /// The pixel bytes of the pictures held.
    bytes: usize,
    asked_for: u64,
    /// The stills of the talk's videos, by the video's path in the talk.
    stills: HashMap<String, CachedStill>,
    /// The videos whose stills were asked for since [`Self::take_stills_asked`].
    stills_asked: Vec<String>,
    /// Where stills are decoded off the caller's thread, if they are.
    aside: Option<Aside>,
    /// The stills of the talk's 3D models, each drawn at its view and size.
    model_stills: HashMap<ModelKey, CachedModelStill>,
    /// What draws a model's still, if anything can: the engine itself can't.
    draw_model: Option<DrawModel>,
    /// What draws a tilted map's still in 3D, if anything can: without it, it's drawn flat.
    draw_scene: Option<DrawScene>,
    /// The stills of the talk's maps, each drawn at its starting view and size.
    map_stills: HashMap<MapKey, CachedMapStill>,
    /// The talk's background maps' tiles, once a map with a background has asked for them,
    /// opened by the first still that draws them, and what its packed file was then.
    map_tiles: Option<(MapTiles, Option<FileVersion>)>,
    /// What [`crate::tiles_changed`] was when the deck was last told tiles had arrived.
    tiles_told: u64,
    /// The last screens of the talk's terminal recordings, by the recording's path in the talk,
    /// counted among the pictures' bytes.
    terminal_stills: HashMap<String, CachedTerminal>,
    /// `asked_for` as the slide being laid out now started: what was asked for since is in use.
    layout_began: u64,
}

impl Default for PictureCache {
    fn default() -> PictureCache {
        PictureCache {
            pictures: HashMap::new(),
            memory_budget: DEFAULT_MEMORY_BUDGET,
            bytes: 0,
            asked_for: 0,
            stills: HashMap::new(),
            stills_asked: Vec::new(),
            aside: None,
            model_stills: HashMap::new(),
            draw_model: None,
            draw_scene: None,
            map_stills: HashMap::new(),
            map_tiles: None,
            tiles_told: 0,
            terminal_stills: HashMap::new(),
            layout_began: 0,
        }
    }
}

/// What a video shows while it isn't playing.
#[derive(Clone)]
pub(crate) enum Still {
    /// Its first picture, made no larger than a slide, and the video's own width and height.
    Frame(Arc<Pixmap>, (u32, u32)),
    /// Why it can't be played.
    Cannot(slides_video::CantPlay),
    /// Being made on another thread, with the video's own width and height if they're known.
    Coming(Option<(u32, u32)>),
}

impl Still {
    fn bytes(&self) -> usize {
        match self {
            Still::Frame(frame, _) => frame.data().len(),
            _ => 0,
        }
    }
}

struct CachedStill {
    still: Still,
    /// What its file was when it was asked for, if the files can say.
    version: Option<FileVersion>,
    /// The value of `PictureCache::asked_for` when it was last asked for.
    last_used: u64,
}

/// Told, on the thread laying a slide out, each time a still is wanted that's to be made aside.
pub type StillWanted = Arc<dyn Fn() + Send + Sync>;

/// Says how wide and high the video at a path in the talk is, from what its file says of itself,
/// decoding nothing; `None` if that can't be known now.
pub type MeasureVideo = Arc<dyn Fn(&str) -> Option<(u32, u32)> + Send + Sync>;

/// Draws the 3D model `reader` reads, seen from a view, or from where the whole of it is seen
/// with none, into a picture of the width and height given, or says why it can't. It reads the
/// whole model and waits for it to be drawn, so it's for a thread other than the window's. The
/// engine draws no 3D itself: what it's given does.
pub type DrawModel = Arc<dyn Fn(Box<dyn ReadSeek>, Option<View>, u32, u32) -> Result<slides_model::Picture, CantDraw> + Send + Sync>;

/// Draws the 3D scene of a tilted map, a model already built, seen from a view, into a picture of
/// the width and height given, or says why it can't. It waits for it to be drawn, so it's for a
/// thread other than the window's. The engine draws no 3D itself: what it's given does.
pub type DrawScene = Arc<dyn Fn(slides_model::Model, View, u32, u32) -> Result<slides_model::Picture, CantDraw> + Send + Sync>;

/// A video's or a 3D model's still the deck wants made, which can be made on any thread: see
/// [`crate::Deck::still_jobs`].
pub struct StillJob {
    path: String,
    version: Option<FileVersion>,
    /// What's drawn of a model, if it's a model's still.
    model: Option<ModelWanted>,
    /// Whether it's a terminal recording's last screen.
    terminal: bool,
    /// The text of a terminal recording's last screen to be shaped, rather than its file read.
    shape: Option<ShapeWanted>,
    /// A map's still to be read and drawn, from files of its own, rather than a file read.
    map: Option<Box<MapStillJob>>,
}

/// A recording's last screen, laid out in cells, to have its text shaped for rows of a height, with
/// fonts of its own, unless it's `shaped` for them already, and placed in the box it was asked for
/// in: a screen with too much to shape or place on the thread laying it out.
#[derive(Clone)]
struct ShapeWanted {
    laid: Arc<LaidScreen>,
    row: f32,
    rect: Rect,
    shaped: Option<Shaped>,
    fonts: crate::FontsSeed,
}

/// The most characters and runs of cells a recording's last screen has that are shaped and placed
/// on the thread laying it out, when stills are made aside: one with more is shaped and placed
/// aside, about two milliseconds of it.
const MOST_PIECES_LAID_HERE: usize = 4_000;

/// The still of a model wanted: where it's seen from, how large it's drawn, and what draws it.
#[derive(Clone)]
struct ModelWanted {
    key: ModelKey,
    view: Option<View>,
    draw: Option<DrawModel>,
}

impl StillJob {
    /// The path in the talk of the video or model whose still it is.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether it's a 3D model's still, drawn rather than decoded.
    pub fn is_model(&self) -> bool {
        self.model.is_some()
    }

    /// Whether it's a terminal recording's last screen, played to its end rather than decoded, or
    /// its text shaped.
    pub fn is_terminal(&self) -> bool {
        self.terminal
    }

    /// Whether it's a map's still, read from its files and drawn.
    pub fn is_map(&self) -> bool {
        self.map.is_some()
    }

    /// Whether it's made from its file: all are but a recording's screen to have its text shaped,
    /// and a map's still, which reads its files itself.
    pub fn reads_a_file(&self) -> bool {
        self.shape.is_none() && self.map.is_none()
    }

    /// Makes a terminal recording's still from its file, read with [`recording_bytes`], or why
    /// that couldn't be read. As [`Self::make`], it's for a thread other than the window's.
    pub fn make_recording(self, bytes: Result<Vec<u8>, CantReplay>) -> MadeStill {
        let still = Made::Terminal(make_terminal_still(bytes));
        MadeStill { path: self.path, version: self.version, model: self.model, terminal: self.terminal, shape: self.shape, map: self.map, still }
    }

    /// Makes the still from what `reader` reads, the video's, model's or recording's file, or,
    /// with none, says it couldn't be read. It decodes, draws, or plays a recording through, so
    /// it's for a thread other than the window's.
    pub fn make(self, reader: Option<Box<dyn ReadSeek>>) -> MadeStill {
        let still = match &self.model {
            _ if let Some(map) = &self.map => {
                let (drawn, complete, flat) = map.make();
                Made::Map(drawn, complete, flat)
            }
            _ if let Some(wanted) = &self.shape => {
                let shaped: Shaped = wanted.shaped.clone().unwrap_or_else(|| Arc::from(shape(&wanted.laid, wanted.row, &mut wanted.fonts.clone().fonts())));
                let placed = grid(wanted.laid.columns, wanted.laid.rows, wanted.rect).map(|grid| (grid.key(), Placed::from(place(&wanted.laid, &grid, &shaped))));
                Made::Shaped(shaped, placed)
            }
            _ if self.terminal => Made::Terminal(make_terminal_still(read_recording(reader))),
            Some(wanted) => Made::Model(make_model_still(reader, wanted)),
            None => Made::Video(make_still(reader)),
        };
        MadeStill { path: self.path, version: self.version, model: self.model, terminal: self.terminal, shape: self.shape, map: self.map, still }
    }
}

/// What came of making a still.
enum Made {
    Video(Still),
    Model(ModelStill),
    Terminal(TerminalStill),
    /// A recording's screen's text, shaped, and placed in a box.
    Shaped(Shaped, Option<(GridKey, Placed)>),
    /// A map's starting view, drawn, whether every tile of its background was at hand, and
    /// whether it's tilted and was drawn flat, as nothing could draw it in 3D.
    Map(Arc<Pixmap>, bool, bool),
}

/// A still made aside, for [`crate::Deck::take_still`] to take in.
pub struct MadeStill {
    path: String,
    version: Option<FileVersion>,
    model: Option<ModelWanted>,
    terminal: bool,
    shape: Option<ShapeWanted>,
    map: Option<Box<MapStillJob>>,
    still: Made,
}

impl MadeStill {
    /// Whether no still could be made: why is said once it's taken in.
    pub fn failed(&self) -> bool {
        matches!(self.still, Made::Video(Still::Cannot(_)) | Made::Model(ModelStill::Cannot(_)) | Made::Terminal(TerminalStill::Cannot(_)))
    }

    /// The still to be made again, as when its file was taken away while it was read.
    pub fn again(self) -> StillJob {
        StillJob { path: self.path, version: self.version, model: self.model, terminal: self.terminal, shape: self.shape, map: self.map }
    }
}

/// What a terminal recording shows while it isn't playing.
#[derive(Clone)]
pub(crate) enum TerminalStill {
    /// Its screen as it ends, laid out in cells, and how many times it stops until the next click.
    Laid(Arc<LaidScreen>, usize),
    /// Why it can't be played.
    Cannot(CantReplay),
    /// Being read and played through on another thread.
    Coming,
}

struct CachedTerminal {
    still: TerminalStill,
    /// What its file was when it was asked for, if it could be read.
    version: Option<FileVersion>,
    /// The screen's size its header gives, read as the recording was first asked for.
    size: Option<(u16, u16)>,
    /// Its text shaped for rows of a height, and what it was last placed as, for a box.
    shaped: Option<(u32, Shaped, usize)>,
    placed: Option<(GridKey, Placed)>,
    /// The box it's being shaped and placed for aside, if it is.
    shaping: Option<GridKey>,
    /// The bytes of all of that, as counted among the pictures'.
    bytes: usize,
    last_used: u64,
}

impl CachedTerminal {
    fn count(&self) -> usize {
        let laid = match &self.still {
            TerminalStill::Laid(laid, _) => laid.bytes,
            _ => 0,
        };
        let shaped = self.shaped.as_ref().map_or(0, |(_, _, bytes)| *bytes);
        let placed = self.placed.as_ref().map_or(0, |(_, items)| placed_bytes(items));
        laid + shaped + placed
    }
}

/// The bytes of the terminal recording at `path` to play, read as any of the talk's data files is,
/// or why they can't be. One larger than a recording can be is read only as far as a byte more,
/// which is enough to tell what it is, where it can be read in pieces, and is too large where it
/// can't.
pub fn recording_bytes(files: &dyn TalkFiles, path: &str) -> Result<Vec<u8>, CantReplay> {
    let most = slides_terminal::MOST_BYTES + 1;
    if files.len(path).is_some_and(|len| len > most as u64) {
        // One that doesn't start as a recording does isn't one, however large.
        let reader = files.open(path).ok_or(CantReplay::TooLarge)?;
        if let Some(why) = not_a_recording(&header_of(path, files).ok_or(CantReplay::CouldNotRead)?) {
            return Err(why);
        }
        return read_recording(Some(reader));
    }
    let mut bytes = files.read(path).ok_or(CantReplay::CouldNotRead)?;
    bytes.truncate(most);
    Ok(bytes)
}

/// Why the file starting with `prefix` isn't a recording that can be played, if its header says
/// it isn't: what its first line says, read alone.
fn not_a_recording(prefix: &[u8]) -> Option<CantReplay> {
    if slides_terminal::screen_size(prefix).is_some() {
        return None;
    }
    let header = prefix.split(|b| *b == b'\n').next().unwrap_or_default();
    Some(slides_terminal::read(header).err().unwrap_or(CantReplay::NotARecording))
}

/// What `reader` reads of a recording, as far as a byte more than one can be.
fn read_recording(reader: Option<Box<dyn ReadSeek>>) -> Result<Vec<u8>, CantReplay> {
    let reader = reader.ok_or(CantReplay::CouldNotRead)?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(reader, slides_terminal::MOST_BYTES as u64 + 1), &mut bytes).map_err(|_| CantReplay::CouldNotRead)?;
    Ok(bytes)
}

/// The screen's size the header of the recording at `path` gives, reading no more than its header,
/// even of a file a pack holds compressed.
fn header_size(path: &str, files: &dyn TalkFiles) -> Option<(u16, u16)> {
    slides_terminal::screen_size(&header_of(path, files)?)
}

/// As much of a recording as its header is looked for in at most: the most a header can be, a
/// mark of the order of its bytes, and the end of its line.
const HEADER_READ: usize = slides_terminal::MOST_HEADER + 4;
/// As much as is read first, which holds any header but a crafted one.
const HEADER_FIRST: usize = 4096;

/// The start of the file at `path`, as far as its first line's end: what's read of it first, or,
/// if that hasn't the end of a line, as much as a header can be.
fn header_of(path: &str, files: &dyn TalkFiles) -> Option<Vec<u8>> {
    let first = files.read_prefix(path, HEADER_FIRST)?;
    if first.len() < HEADER_FIRST || first.contains(&b'\n') {
        return Some(first);
    }
    files.read_prefix(path, HEADER_READ)
}

/// The last screen of the recording read as `bytes` laid out in cells, and its stops, or why it
/// can't be played. The recording read, and the screen it was played on, are let go of before this
/// returns: a recording can hold far more than the screen it ends on.
fn make_terminal_still(bytes: Result<Vec<u8>, CantReplay>) -> TerminalStill {
    STILLS_MADE_HERE.with(|made| made.set(made.get() + 1));
    let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let bytes = bytes?;
        let recording = slides_terminal::read(&bytes)?;
        drop(bytes);
        let player = Player::new(Arc::new(recording));
        let stops = player.stops().len();
        player.last().map(|screen| (lay_out_screen(&screen), stops))
    }));
    match played {
        Ok(Ok((laid, stops))) => TerminalStill::Laid(Arc::new(laid), stops),
        Ok(Err(why)) => TerminalStill::Cannot(why),
        Err(_) => TerminalStill::Cannot(CantReplay::Damaged),
    }
}

/// What a 3D model shows while it isn't being turned.
#[derive(Clone)]
pub(crate) enum ModelStill {
    /// It drawn at its view.
    Drawn(Arc<Pixmap>),
    /// Why it can't be drawn.
    Cannot(CantDraw),
    /// Being drawn on another thread, with a still of it drawn before, at another size, to show
    /// meanwhile, if there is one.
    Coming(Option<Arc<Pixmap>>),
}

impl ModelStill {
    fn bytes(&self) -> usize {
        match self {
            ModelStill::Drawn(still) => still.data().len(),
            _ => 0,
        }
    }
}

/// Which still of a model: its file, the view it's seen from as written, or nothing for the one
/// it's framed by, and the size it's drawn at, in pixels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ModelKey {
    path: String,
    view: String,
    size: (u32, u32),
}

struct CachedModelStill {
    still: ModelStill,
    version: Option<FileVersion>,
    last_used: u64,
}

/// What a map shows on the slide while it isn't live: its starting view, drawn.
#[derive(Clone)]
pub(crate) enum MapStill {
    Drawn(Arc<Pixmap>),
    /// Being read and drawn on another thread, with a still of it drawn before, at another size,
    /// to show meanwhile, if there is one.
    Coming(Option<Arc<Pixmap>>),
}

impl MapStill {
    fn bytes(&self) -> usize {
        match self {
            MapStill::Drawn(still) => still.data().len(),
            MapStill::Coming(_) => 0,
        }
    }
}

/// Which still of a map: what its tag gives and the theme, as text, the box it's drawn in, in
/// slide units' bits, the size it's drawn at, in pixels, and for a map with a background, what
/// [`crate::tiles_changed`] was when it was asked for, so that it's drawn again when tiles arrive.
/// One drawn with every tile of its background at hand has none: tiles arriving change nothing
/// of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MapKey {
    text: String,
    room: (u32, u32),
    size: (u32, u32),
    tiles: Option<u64>,
}

struct CachedMapStill {
    still: MapStill,
    /// Whether it's tilted and was drawn flat, as nothing could draw it in 3D.
    flat: bool,
    /// The files it was drawn from, its data files and their style files, and what each was.
    paths: Vec<String>,
    versions: Vec<Option<FileVersion>>,
    last_used: u64,
}

/// A map's still wanted: its starting view of its files, read and drawn as its tag and theme say,
/// in a box `room` slide units large, at its key's size. It reads the talk's files itself, so it's
/// made by [`StillJob::make`] with no reader, on whatever thread makes stills.
#[derive(Clone)]
pub struct MapStillJob {
    key: MapKey,
    on: MapOn,
    room: (f32, f32),
    theme: Theme,
    /// What its files were when it was asked for.
    versions: Vec<Option<FileVersion>>,
    fonts: crate::FontsSeed,
    files: Option<Arc<dyn TalkFiles + Send + Sync>>,
    /// The talk's tiles, for a map with a background.
    tiles: Option<MapTiles>,
    /// What draws it in 3D, if it's tilted and anything can.
    draw: Option<DrawScene>,
}

/// A talk's tiles, opened from its files where they're first wanted: on the thread that draws a
/// still, or reads a map for the show, not the one laying its slide out.
pub type MapTiles = Arc<std::sync::OnceLock<Arc<crate::TileSet>>>;

impl MapStillJob {
    /// The still, read from the files it was given and drawn, whether every tile of its
    /// background was at hand, and whether it's tilted and was drawn flat: for a thread other
    /// than the window's.
    fn make(&self) -> (Arc<Pixmap>, bool, bool) {
        let mut fonts = self.fonts.clone().fonts();
        let (drawn, complete, flat) = match &self.files {
            Some(files) => draw_map_still(self, &**files, &mut fonts),
            None => draw_map_still(self, &crate::MemoryFiles::new(Vec::new()), &mut fonts),
        };
        (numbered_still(drawn), complete, flat)
    }
}

/// The map stills drawn, each by where it is, with its number: a weak hold keeps its place from
/// being any other picture's while it's here. Those let go of are forgotten as stills are drawn.
static STILL_NUMBERS: std::sync::Mutex<Vec<(std::sync::Weak<Pixmap>, u64)>> = std::sync::Mutex::new(Vec::new());
static NEXT_STILL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// `still`, a map's still just drawn, numbered: no other still drawn has its number.
fn numbered_still(still: Pixmap) -> Arc<Pixmap> {
    let still = Arc::new(still);
    let number = NEXT_STILL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut numbers = STILL_NUMBERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    numbers.retain(|(held, _)| held.strong_count() > 0);
    numbers.push((Arc::downgrade(&still), number));
    still
}

/// The number of the map still `picture`, if it is one: a still drawn again, as when tiles of its
/// background have come, has another, so that its layer is drawn again.
pub(crate) fn still_number(picture: &Arc<Pixmap>) -> Option<u64> {
    let numbers = STILL_NUMBERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    numbers.iter().find(|(held, _)| std::ptr::eq(held.as_ptr(), Arc::as_ptr(picture))).map(|(_, number)| *number)
}

/// What keys the still of the map `on` in `theme`, but for its box, size and tiles.
fn map_key_text(on: &MapOn, theme: &Theme) -> String {
    format!("map {:?} {:?} {:?} {:?} {:?}", on.srcs, on.start, on.style, on.basemap, theme)
}

/// The paths in the talk a map's still is drawn from: each data file, and the style file beside
/// it, and for a map with a background, the talk's packed tiles.
fn map_paths(on: &MapOn) -> Vec<String> {
    let mut paths: Vec<String> = on.srcs.iter().take(crate::MAP_MOST_FILES).filter_map(|src| crate::packed::normalise(src)).flat_map(|path| {
        let style = crate::maps::style_path(&path);
        std::iter::once(path).chain(style)
    }).collect();
    if on.basemap != crate::Basemap::None {
        paths.push(crate::MAP_TILES_FILE.to_string());
    }
    paths
}

/// What each of `paths` is now, found without reading them.
fn map_versions(paths: &[String], files: &dyn TalkFiles) -> Vec<Option<FileVersion>> {
    paths.iter().map(|path| large_file_version(path, files)).collect()
}

/// The still `job` wants, its files read from `files` and drawn with `fonts`: the map's starting
/// view, or, with none, a view fitting all its data. A tilted view is drawn in 3D by what the job
/// was given; with nothing, or if that can't draw it for any reason, it's drawn flat, as a map
/// always shows something. A map that couldn't be drawn shows its ground. And whether every tile
/// its background asked for was at hand: none was found missing while it was drawn, by it or
/// anything else drawing from the talk's tiles then; and whether it's tilted and was drawn flat.
fn draw_map_still(job: &MapStillJob, files: &dyn TalkFiles, fonts: &mut crate::Fonts) -> (Pixmap, bool, bool) {
    STILLS_MADE_HERE.with(|made| made.set(made.get() + 1));
    let (w, h) = job.key.size;
    let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let data = crate::read_map_data(files, &job.on.srcs);
        let (styles, _) = crate::layer_styles(&job.on, &data, files, &job.theme);
        let room = (f64::from(job.room.0.max(1.0)), f64::from(job.room.1.max(1.0)));
        let fitted = || crate::map_bounds(&data).map(|bounds| MapView::fitting(bounds, room.0, room.1));
        let view = job.on.start.or_else(fitted).unwrap_or(MapView { lat: 0.0, lon: 0.0, zoom: 0.0, turn: 0.0, tilt: 0.0 });
        let projected = crate::Projected::new(&data, &styles);
        let tiles = job.tiles.as_ref().map(|tiles| tiles.get_or_init(|| crate::TileSet::for_talk(files).0).clone());
        let ground = tiles.as_deref().map(|tiles| crate::Ground { basemap: job.on.basemap, tiles });
        let missed = tiles.as_deref().map(crate::TileSet::missed);
        let look = crate::MapLook { view, hidden: &[], highlight: &[], scale: w as f32 / room.0 as f32, ground, attribution: true };
        let tilted = view.tilt > 0.0;
        let in_3d = job.draw.as_ref().filter(|_| tilted).and_then(|draw| {
            let heights = crate::feature_heights(&data, &styles);
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::draw_tilted_map(&projected, &styles, &heights, &look, room, &job.theme, fonts, (w, h), |model, view, w, h| draw(model, view, w, h))
            }));
            // No adapter, the card refusing it, or anything else: it's drawn flat instead.
            drawn.ok()?.ok()
        });
        let (drawn, flat) = match in_3d {
            Some(drawn) => (drawn, false),
            None => (crate::draw_map(&projected, &styles, &look, &job.theme, fonts, w, h), tilted),
        };
        (drawn, tiles.as_deref().map(crate::TileSet::missed) == missed, flat)
    }));
    drawn.unwrap_or_else(|_| {
        let mut ground = Pixmap::new(w.max(1), h.max(1)).unwrap_or_else(|| Pixmap::new(1, 1).expect("a pixel"));
        let colour = crate::map_ground(&job.theme);
        ground.fill(tiny_skia::Color::from_rgba8(colour.r, colour.g, colour.b, 255));
        (ground, false, job.on.start.is_some_and(|view| view.tilt > 0.0))
    })
}

/// Where the map `on`, in a box `room` slide units large, starts: its tag's view, or, with none,
/// a view fitting all its data, read from `files`.
fn starting_view(on: &MapOn, files: &dyn TalkFiles, room: (f64, f64)) -> MapView {
    let fitted = || {
        let data = crate::read_map_data(files, &on.srcs);
        crate::map_bounds(&data).map(|bounds| MapView::fitting(bounds, room.0, room.1))
    };
    on.start.or_else(fitted).unwrap_or(MapView { lat: 0.0, lon: 0.0, zoom: 0.0, turn: 0.0, tilt: 0.0 })
}

/// The view the map `on` starts at, in its box: its tag's, or else one fitting its data, read
/// from `files`, so it's for a thread that can wait for them.
pub fn map_starting_view(on: &MapOn, files: &dyn TalkFiles) -> MapView {
    starting_view(on, files, map_room(on))
}

/// How large the box of the map `on` is, in slide units, as its still is drawn in it.
fn map_room(on: &MapOn) -> (f64, f64) {
    (f64::from(on.rect.w.max(1.0)), f64::from(on.rect.h.max(1.0)))
}

/// The tiles the still of the map `on` shows: of its starting view, at the size its still is
/// drawn. Its data is read from `files` if its tag gives no view, so it's for a thread that can
/// wait for them.
pub fn map_still_tiles(on: &MapOn, files: &dyn TalkFiles) -> Vec<crate::TileId> {
    let room = map_room(on);
    let (w, h) = model_still_size(on.rect.w, on.rect.h);
    let scale = w as f32 / room.0 as f32;
    let view = starting_view(on, files, room);
    if view.cleaned().tilt > 0.0 {
        // A tilted still is drawn on the ground square, at the pixels it's given.
        let ground = crate::ground_view(view, room, scale);
        let per_unit = f64::from(ground.pixels) / ground.side;
        // The box is given in the ground picture's pixels, as `tiles_box` takes it.
        let pixels = f64::from(ground.pixels);
        return crate::tiles_box(ground.view, pixels, pixels, per_unit as f32).tiles().collect();
    }
    crate::tiles_seen(view, w, h, scale)
}

/// Whether every tile of the starting view of the map `on`, seen at a pixel a slide unit, is in
/// the talk's packed tiles in `files`: false if it has none, or they can't be read. Its data is
/// read if its tag gives no view, so it's for a thread that can wait for them.
pub fn map_background_packed(on: &MapOn, files: &dyn TalkFiles) -> bool {
    let Ok(Some(packed)) = crate::PackedTiles::open_if_there(files, crate::MAP_TILES_FILE) else {
        return false;
    };
    let room = map_room(on);
    let view = starting_view(on, files, room);
    if view.cleaned().tilt > 0.0 {
        // A tilted map's tiles are its ground square's, at the zoom pack and the ground share.
        return crate::view_tiles_box(view, room, crate::tile_zoom(view.cleaned().zoom, 1.0)).tiles().all(|id| packed.covers(id));
    }
    crate::tiles_seen(view, room.0.round() as u32, room.1.round() as u32, 1.0).into_iter().all(|id| packed.covers(id))
}

/// The longest edge a model's still is drawn at: as large as a slide is shown, and no larger.
const MAX_MODEL_STILL_EDGE: f32 = 1920.0;

/// The size in pixels a model's still is drawn at for a box `w` by `h` in slide units: a pixel
/// a unit, made smaller to [`MAX_MODEL_STILL_EDGE`], and a pixel a side at least.
pub(crate) fn model_still_size(w: f32, h: f32) -> (u32, u32) {
    let (w, h) = (if w.is_finite() { w.max(1.0) } else { 1.0 }, if h.is_finite() { h.max(1.0) } else { 1.0 });
    let scale = (MAX_MODEL_STILL_EDGE / w.max(h)).min(1.0);
    let side = |length: f32| ((length * scale).round() as u32).max(1);
    (side(w), side(h))
}

/// The still of the model `reader` reads, as `wanted` says, or why there's none.
fn make_model_still(reader: Option<Box<dyn ReadSeek>>, wanted: &ModelWanted) -> ModelStill {
    let Some(reader) = reader else {
        return ModelStill::Cannot(CantDraw::CouldNotRead);
    };
    let Some(draw) = &wanted.draw else {
        return ModelStill::Cannot(CantDraw::NoAdapter);
    };
    let (width, height) = wanted.key.size;
    let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw(reader, wanted.view, width, height))).unwrap_or(Err(CantDraw::Damaged));
    match drawn {
        Ok(picture) => match model_pixmap(&picture) {
            Some(pixmap) => ModelStill::Drawn(Arc::new(pixmap)),
            None => ModelStill::Cannot(CantDraw::Damaged),
        },
        Err(why) => ModelStill::Cannot(why),
    }
}

/// A model's picture, straight-alpha BGRA, as a pixmap.
fn model_pixmap(picture: &slides_model::Picture) -> Option<Pixmap> {
    if picture.bgra.len() as u64 != u64::from(picture.width) * u64::from(picture.height) * 4 {
        return None;
    }
    let mut pixmap = Pixmap::new(picture.width, picture.height)?;
    for (pixel, bgra) in pixmap.pixels_mut().iter_mut().zip(picture.bgra.as_chunks::<4>().0) {
        *pixel = ColorU8::from_rgba(bgra[2], bgra[1], bgra[0], bgra[3]).premultiply();
    }
    Some(pixmap)
}

/// Stills to be made aside, as the window's thread mustn't decode a video.
struct Aside {
    wanted: StillWanted,
    measure: MeasureVideo,
    jobs: Vec<StillJob>,
}

/// The version of a large file, found without reading it: its stamp, or else its length.
fn large_file_version(path: &str, files: &dyn TalkFiles) -> Option<FileVersion> {
    match files.stamp(path) {
        Some((length, modified)) => Some(FileVersion::Stamp(length, modified)),
        None => files.len(path).map(|length| FileVersion::Stamp(length, SystemTime::UNIX_EPOCH)),
    }
}

thread_local! {
    static STILLS_MADE_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many videos' stills have been decoded, and terminal recordings read and played through,
/// on this thread, for tests that none is on the window's.
#[doc(hidden)]
pub fn stills_decoded_on_this_thread() -> usize {
    STILLS_MADE_HERE.with(std::cell::Cell::get)
}

/// The still of the video `reader` reads, or why there's none: its first picture.
fn make_still(reader: Option<Box<dyn ReadSeek>>) -> Still {
    STILLS_MADE_HERE.with(|made| made.set(made.get() + 1));
    let Some(reader) = reader else {
        return Still::Cannot(slides_video::CantPlay::CouldNotRead);
    };
    let frame = slides_video::open(Box::new(reader)).and_then(|mut video| video.first_frame());
    match frame {
        Ok(frame) => match frame_pixmap(&frame) {
            Some(pixmap) => Still::Frame(Arc::new(pixmap), (frame.width, frame.height)),
            None => Still::Cannot(slides_video::CantPlay::Damaged),
        },
        Err(why) => Still::Cannot(why),
    }
}

/// A video's picture as a pixmap, made smaller to [`MAX_STILL_EDGE`] if it's larger.
fn frame_pixmap(frame: &slides_video::Frame) -> Option<Pixmap> {
    let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra.clone())?;
    let mut image = image::DynamicImage::ImageRgba8(image);
    if frame.width.max(frame.height) > MAX_STILL_EDGE {
        image = image.thumbnail(MAX_STILL_EDGE, MAX_STILL_EDGE);
    }
    let image = image.to_rgba8();
    let mut pixmap = Pixmap::new(image.width(), image.height())?;
    // The picture is blue, green, red and opaque, so it needs no premultiplying.
    for (pixel, bgra) in pixmap.pixels_mut().iter_mut().zip(image.pixels()) {
        *pixel = ColorU8::from_rgba(bgra[2], bgra[1], bgra[0], 255).premultiply();
    }
    Some(pixmap)
}

impl PictureCache {
    /// How many pixel bytes the pictures can add up to, from the next picture read on.
    pub fn set_memory_budget(&mut self, bytes: usize) {
        self.memory_budget = bytes;
    }

    /// Lets go of every picture, keeping the budget: they're read again when next asked for.
    /// The stills of videos whose files in `files`, the talk's files now, are as they were stay:
    /// a still takes decoding to make again.
    pub(crate) fn files_replaced(&mut self, files: &dyn TalkFiles) {
        self.pictures.clear();
        self.stills.retain(|path, cached| large_file_version(path, files) == cached.version);
        self.model_stills.retain(|key, cached| large_file_version(&key.path, files) == cached.version);
        self.map_stills.retain(|_, cached| map_versions(&cached.paths, files) == cached.versions);
        self.map_tiles = None;
        self.terminal_stills.retain(|path, cached| FileVersion::of_file(path, files) == cached.version);
        self.bytes = self.stills.values().map(|cached| cached.still.bytes()).sum::<usize>()
            + self.model_stills.values().map(|cached| cached.still.bytes()).sum::<usize>()
            + self.map_stills.values().map(|cached| cached.still.bytes()).sum::<usize>()
            + self.terminal_stills.values().map(|cached| cached.bytes).sum::<usize>();
    }

    /// Leaves videos' stills to be made aside from now on, telling `wanted` each time one is
    /// wanted: it's then among [`Self::still_jobs`], and until it's taken in, with
    /// [`Self::take_still`], the video shows a plain panel, as large as `measure` says it is.
    /// Stills already wanted stay wanted.
    pub(crate) fn make_stills_aside(&mut self, wanted: StillWanted, measure: MeasureVideo) {
        let jobs = self.aside.take().map(|aside| aside.jobs).unwrap_or_default();
        self.aside = Some(Aside { wanted, measure, jobs });
    }

    /// Whether stills are made aside: what's told when one is wanted is told too when anything
    /// else is wanted made aside.
    pub(crate) fn tell_wanted(&self) -> bool {
        match &self.aside {
            Some(aside) => {
                (aside.wanted)();
                true
            }
            None => false,
        }
    }

    /// Whether stills are made aside.
    pub(crate) fn makes_aside(&self) -> bool {
        self.aside.is_some()
    }

    /// The stills wanted to be made aside since last asked.
    pub(crate) fn still_jobs(&mut self) -> Vec<StillJob> {
        self.aside.as_mut().map(|aside| std::mem::take(&mut aside.jobs)).unwrap_or_default()
    }

    /// The still of the video at `path`, made once for each version of its file.
    pub(crate) fn still(&mut self, path: &str, files: &dyn TalkFiles) -> Still {
        self.stills_asked.push(path.to_string());
        self.asked_for += 1;
        let asked_for = self.asked_for;
        if let Some(cached) = self.stills.get_mut(path) {
            cached.last_used = asked_for;
            return cached.still.clone();
        }
        let version = large_file_version(path, files);
        let still = match &mut self.aside {
            // A file that isn't there is known not to be read without decoding anything.
            Some(_) if version.is_none() && files.len(path).is_none() => Still::Cannot(slides_video::CantPlay::CouldNotRead),
            Some(aside) => {
                aside.jobs.push(StillJob { path: path.to_string(), version: version.clone(), model: None, terminal: false, shape: None, map: None });
                (aside.wanted)();
                Still::Coming((aside.measure)(path))
            }
            None => make_still(files.open(path)),
        };
        self.bytes += still.bytes();
        self.stills.insert(path.to_string(), CachedStill { still: still.clone(), version, last_used: asked_for });
        self.let_go_of_unused();
        still
    }

    /// Why the video at `path` can't be played, if its still has been made and it can't.
    pub(crate) fn still_problem(&self, path: &str) -> Option<slides_video::CantPlay> {
        match self.stills.get(path)?.still {
            Still::Cannot(why) => Some(why),
            _ => None,
        }
    }

    /// Takes in a still made aside, and gives the path of its video if it was still wanted:
    /// one whose file has changed since it was asked for isn't, and is asked for again.
    pub(crate) fn take_still(&mut self, made: MadeStill) -> Option<String> {
        let MadeStill { path, version, model, shape: shaped_for, map, still, .. } = made;
        match (still, model) {
            (Made::Map(drawn, all_tiles, flat), _) => {
                let job = map?;
                let cached = self.map_stills.get_mut(&job.key)?;
                if !matches!(cached.still, MapStill::Coming(_)) || cached.versions != job.versions {
                    return None;
                }
                let still = MapStill::Drawn(drawn);
                self.bytes += still.bytes();
                cached.still = still;
                cached.flat = flat;
                // Drawn with every tile at hand, it's kept as the same whatever arrives since.
                if all_tiles && job.key.tiles.is_some() {
                    let complete = MapKey { tiles: None, ..job.key.clone() };
                    if let Some(cached) = self.map_stills.remove(&job.key)
                        && let Some(replaced) = self.map_stills.insert(complete, cached)
                    {
                        self.bytes -= replaced.still.bytes();
                    }
                }
                self.let_go_of_unused();
                // The slides that asked for it name it by what keys it, not by a file.
                return Some(job.key.text);
            }
            (Made::Shaped(shaped, placed), _) => {
                let wanted = shaped_for?;
                let cached = self.terminal_stills.get_mut(&path)?;
                let same = matches!(&cached.still, TerminalStill::Laid(laid, _) if Arc::ptr_eq(laid, &wanted.laid));
                if !same || cached.version != version {
                    return None;
                }
                let row = wanted.row.to_bits();
                if cached.shaping.is_some() && cached.shaping == placed.as_ref().map(|(on, _)| *on) {
                    cached.shaping = None;
                }
                let bytes = shaped_bytes(&shaped);
                (cached.shaped, cached.placed) = (Some((row, shaped, bytes)), placed);
                let bytes = cached.count();
                self.bytes = self.bytes - cached.bytes + bytes;
                cached.bytes = bytes;
            }
            (Made::Terminal(still), _) => {
                let cached = self.terminal_stills.get_mut(&path)?;
                if !matches!(cached.still, TerminalStill::Coming) || cached.version != version {
                    return None;
                }
                cached.still = still;
                (cached.shaped, cached.placed) = (None, None);
                let bytes = cached.count();
                self.bytes = self.bytes - cached.bytes + bytes;
                cached.bytes = bytes;
            }
            (Made::Video(still), _) => {
                let cached = self.stills.get_mut(&path)?;
                if !matches!(cached.still, Still::Coming(_)) || cached.version != version {
                    return None;
                }
                self.bytes += still.bytes();
                cached.still = still;
            }
            (Made::Model(still), Some(wanted)) => {
                let cached = self.model_stills.get_mut(&wanted.key)?;
                if !matches!(cached.still, ModelStill::Coming(_)) || cached.version != version {
                    return None;
                }
                self.bytes += still.bytes();
                cached.still = still;
            }
            (Made::Model(_), None) => return None,
        }
        self.let_go_of_unused();
        Some(path)
    }

    /// Draws models' stills with `draw` from now on. Those that couldn't be drawn as nothing
    /// could draw them are drawn when next asked for.
    pub(crate) fn draw_models_with(&mut self, draw: DrawModel) {
        self.draw_model = Some(draw);
        self.model_stills.retain(|_, cached| !matches!(cached.still, ModelStill::Cannot(CantDraw::NoAdapter)));
    }

    /// Draws tilted maps' stills in 3D with `draw` from now on. Those drawn flat, as nothing
    /// could draw them in 3D, are drawn again when next asked for.
    pub(crate) fn draw_scenes_with(&mut self, draw: DrawScene) {
        self.draw_scene = Some(draw);
        let mut freed = 0;
        self.map_stills.retain(|_, cached| {
            if cached.flat {
                freed += cached.still.bytes();
            }
            !cached.flat
        });
        self.bytes -= freed;
    }

    /// Whether the still of the map `on`, in `theme`, has been drawn, tilted, and drawn flat, as
    /// nothing could draw it in 3D: at any size.
    pub(crate) fn map_drawn_flat(&self, on: &MapOn, theme: &Theme) -> bool {
        let text = map_key_text(on, theme);
        self.map_stills.iter().any(|(key, cached)| key.text == text && cached.flat && matches!(cached.still, MapStill::Drawn(_)))
    }

    /// The still of the model at `path` seen from `view`, written as `view_text`, or framed with
    /// none, drawn `size` pixels: made once for each version of its file, view and size. While
    /// it's made aside, a still of it drawn before at another size shows.
    pub(crate) fn model_still(&mut self, path: &str, view: Option<View>, size: (u32, u32), files: &dyn TalkFiles) -> ModelStill {
        self.stills_asked.push(path.to_string());
        self.asked_for += 1;
        let asked_for = self.asked_for;
        let view_text = view.map(|view| view.to_string()).unwrap_or_default();
        let key = ModelKey { path: path.to_string(), view: view_text, size };
        if let Some(cached) = self.model_stills.get_mut(&key) {
            cached.last_used = asked_for;
            return cached.still.clone();
        }
        let version = large_file_version(path, files);
        let wanted = ModelWanted { key: key.clone(), view, draw: self.draw_model.clone() };
        let still = match &mut self.aside {
            // A file that isn't there is known not to be read without reading anything.
            Some(_) if version.is_none() && files.len(path).is_none() => ModelStill::Cannot(CantDraw::CouldNotRead),
            Some(aside) => {
                // One of the same view still being made at another size isn't wanted now, as when
                // the model is being resized: it's asked for again if it's wanted after all.
                let older: Vec<ModelKey> = self
                    .model_stills
                    .iter()
                    .filter(|(other, cached)| other.path == key.path && other.view == key.view && matches!(cached.still, ModelStill::Coming(_)))
                    .map(|(other, _)| other.clone())
                    .collect();
                for other in &older {
                    self.model_stills.remove(other);
                }
                aside.jobs.retain(|job| job.model.as_ref().is_none_or(|model| !older.contains(&model.key)));
                aside.jobs.push(StillJob { path: path.to_string(), version: version.clone(), model: Some(wanted), terminal: false, shape: None, map: None });
                (aside.wanted)();
                let before = self
                    .model_stills
                    .iter()
                    .filter(|(other, cached)| other.path == key.path && cached.version == version)
                    .filter_map(|(other, cached)| match &cached.still {
                        ModelStill::Drawn(still) => Some((other.view == key.view, cached.last_used, still.clone())),
                        _ => None,
                    })
                    .max_by_key(|(same_view, last_used, _)| (*same_view, *last_used))
                    .map(|(_, _, still)| still);
                ModelStill::Coming(before)
            }
            None => make_model_still(files.open(path), &wanted),
        };
        self.bytes += still.bytes();
        self.model_stills.insert(key, CachedModelStill { still: still.clone(), version, last_used: asked_for });
        self.let_go_of_unused();
        still
    }

    /// The still of the map `on`, in a box `room` slide units large, in `theme`, drawn at its
    /// starting view `size` pixels large: made once for each version of its files and their style
    /// files, its tag, theme, box and size. If stills are made aside, it's read and drawn aside,
    /// and a still of it drawn before at another size shows meanwhile; if the files can't be read
    /// on another thread, it isn't drawn at all. Otherwise it's read and drawn here.
    pub(crate) fn map_still(&mut self, on: &MapOn, room: (f32, f32), size: (u32, u32), theme: &Theme, fonts: &mut crate::Fonts, files: &dyn TalkFiles) -> MapStill {
        let text = map_key_text(on, theme);
        self.stills_asked.push(text.clone());
        self.asked_for += 1;
        let asked_for = self.asked_for;
        let background = on.basemap != crate::Basemap::None;
        let key = MapKey { text, room: (room.0.to_bits(), room.1.to_bits()), size, tiles: background.then(crate::tiles_changed) };
        // One drawn with every tile at hand is the same whatever has arrived since.
        let complete = MapKey { tiles: None, ..key.clone() };
        for key in [&complete, &key] {
            if let Some(cached) = self.map_stills.get_mut(key) {
                cached.last_used = asked_for;
                return cached.still.clone();
            }
        }
        let paths = map_paths(on);
        let versions = map_versions(&paths, files);
        let tiles = background.then(|| self.map_tiles(files));
        let draw = self.draw_scene.clone();
        let job = MapStillJob { key: key.clone(), on: on.clone(), room, theme: theme.clone(), versions: versions.clone(), fonts: fonts.seed(), files: None, tiles, draw };
        let still = match (&mut self.aside, files.shared()) {
            (Some(aside), Some(shared)) => {
                // One of the same map still being drawn at another size isn't wanted now, as when
                // the map is being resized: it's asked for again if it's wanted after all.
                let older: Vec<MapKey> = self
                    .map_stills
                    .iter()
                    .filter(|(other, cached)| other.text == key.text && matches!(cached.still, MapStill::Coming(_)))
                    .map(|(other, _)| other.clone())
                    .collect();
                for other in &older {
                    self.map_stills.remove(other);
                }
                aside.jobs.retain(|job| job.map.as_ref().is_none_or(|map| !older.contains(&map.key)));
                let first = on.srcs.first().cloned().unwrap_or_default();
                let map = Box::new(MapStillJob { files: Some(shared), ..job });
                aside.jobs.push(StillJob { path: first, version: None, model: None, terminal: false, shape: None, map: Some(map) });
                (aside.wanted)();
                let before = self
                    .map_stills
                    .iter()
                    .filter(|(other, cached)| other.text == key.text && cached.versions == versions)
                    .filter_map(|(_, cached)| match &cached.still {
                        MapStill::Drawn(still) => Some((cached.last_used, still.clone())),
                        MapStill::Coming(_) => None,
                    })
                    .max_by_key(|(last_used, _)| *last_used)
                    .map(|(_, still)| still);
                MapStill::Coming(before)
            }
            // Stills are made aside, as this may be the window's thread, but these files can't
            // be read on another: the placeholder shows, and nothing is kept, so nothing waits.
            (Some(_), None) => return MapStill::Coming(None),
            // No stills made aside, as for an export, which lays its slides out on a thread of
            // its own.
            (None, _) => {
                let (drawn, all_tiles, flat) = draw_map_still(&job, files, fonts);
                let still = MapStill::Drawn(numbered_still(drawn));
                self.bytes += still.bytes();
                let key = if all_tiles { complete } else { key };
                self.map_stills.insert(key, CachedMapStill { still: still.clone(), flat, paths, versions, last_used: asked_for });
                self.let_go_of_unused();
                return still;
            }
        };
        self.bytes += still.bytes();
        self.map_stills.insert(key, CachedMapStill { still: still.clone(), flat: false, paths, versions, last_used: asked_for });
        self.let_go_of_unused();
        still
    }

    /// The talk's background maps' tiles, from `files`: opened where they're first drawn, and
    /// again once its files are replaced or its packed tiles change.
    pub(crate) fn map_tiles(&mut self, files: &dyn TalkFiles) -> MapTiles {
        let (tiles, _) = self.map_tiles.get_or_insert_with(|| (MapTiles::default(), large_file_version(crate::MAP_TILES_FILE, files)));
        tiles.clone()
    }

    /// The keys, as the slides that show them name them, of the map stills drawn with a
    /// background before the tiles that have arrived since: none if none have arrived since this
    /// was last asked.
    pub(crate) fn map_stills_before_tiles(&mut self) -> Vec<String> {
        let now = crate::tiles_changed();
        if now == self.tiles_told {
            return Vec::new();
        }
        self.tiles_told = now;
        let mut texts: Vec<String> = self.map_stills.keys().filter(|key| key.tiles.is_some_and(|tiles| tiles != now)).map(|key| key.text.clone()).collect();
        texts.sort();
        texts.dedup();
        texts
    }

    /// Why the model at `path`, seen from `view` and drawn `size` pixels, can't be drawn, if its
    /// still has been tried and it can't.
    pub(crate) fn model_problem(&self, path: &str, view: Option<View>, size: (u32, u32)) -> Option<CantDraw> {
        let key = ModelKey { path: path.to_string(), view: view.map(|view| view.to_string()).unwrap_or_default(), size };
        match self.model_stills.get(&key)?.still {
            ModelStill::Cannot(why) => Some(why),
            _ => None,
        }
    }

    /// The last screen of the terminal recording at `path`, laid out in cells, and its stops, made
    /// once for each version of its file: aside, if stills are made aside. And the screen's size
    /// its header gives, read now, as the talk's data files are read.
    pub(crate) fn terminal_still(&mut self, path: &str, files: &dyn TalkFiles) -> (TerminalStill, Option<(u16, u16)>) {
        self.stills_asked.push(path.to_string());
        self.asked_for += 1;
        let asked_for = self.asked_for;
        if let Some(cached) = self.terminal_stills.get_mut(path) {
            cached.last_used = asked_for;
            return (cached.still.clone(), cached.size);
        }
        // A file without a stamp is read once, for its version and its header both.
        let (version, size) = match files.stamp(path) {
            Some((length, modified)) => (Some(FileVersion::Stamp(length, modified)), header_size(path, files)),
            None => match files.read(path) {
                Some(bytes) => (Some(FileVersion::of_bytes(&bytes)), slides_terminal::screen_size(&bytes)),
                None => (None, None),
            },
        };
        let still = match &mut self.aside {
            // One that can't be read is kept as it is until its file is there, or changes, as
            // every edit and file added checks.
            _ if version.is_none() => TerminalStill::Cannot(CantReplay::CouldNotRead),
            None => make_terminal_still(recording_bytes(files, path)),
            Some(aside) => {
                aside.jobs.push(StillJob { path: path.to_string(), version: version.clone(), model: None, terminal: true, shape: None, map: None });
                (aside.wanted)();
                TerminalStill::Coming
            }
        };
        let mut cached = CachedTerminal { still: still.clone(), version, size, shaped: None, placed: None, shaping: None, bytes: 0, last_used: asked_for };
        cached.bytes = cached.count();
        self.bytes += cached.bytes;
        self.terminal_stills.insert(path.to_string(), cached);
        self.let_go_of_unused();
        (still, size)
    }

    /// The version of the file of the terminal recording at `path` its still was made from, if
    /// it's been asked for.
    pub(crate) fn terminal_version(&self, path: &str) -> Option<&FileVersion> {
        self.terminal_stills.get(path)?.version.as_ref()
    }

    /// Why the terminal recording at `path` can't be played, if it's been tried and it can't.
    pub(crate) fn terminal_problem(&self, path: &str) -> Option<CantReplay> {
        match self.terminal_stills.get(path)?.still {
            TerminalStill::Cannot(why) => Some(why),
            _ => None,
        }
    }

    /// Whether the terminal recording at `path` is being read aside.
    pub(crate) fn terminal_coming(&self, path: &str) -> bool {
        self.terminal_stills.get(path).is_some_and(|cached| matches!(cached.still, TerminalStill::Coming))
    }

    /// The last screen of the recording at `path` laid out in `rect`, its panel and its cells, if
    /// it's been read and they're not being shaped and placed aside: what they were placed as
    /// last, if the box is the same, or placed again, the text shaped again only if its rows are
    /// of another height.
    pub(crate) fn terminal_items(&mut self, path: &str, rect: Rect, fonts: &mut crate::Fonts) -> Option<Placed> {
        self.asked_for += 1;
        let asked_for = self.asked_for;
        let cached = self.terminal_stills.get_mut(path)?;
        cached.last_used = asked_for;
        let TerminalStill::Laid(laid, _) = &cached.still else { return None };
        let Some(grid) = grid(laid.columns, laid.rows, rect) else { return Some(panel_alone(rect)) };
        if let Some((placed_on, items)) = &cached.placed
            && *placed_on == grid.key()
        {
            return Some(items.clone());
        }
        let row = grid.row.to_bits();
        let shaped = cached.shaped.as_ref().filter(|(shaped_for, ..)| *shaped_for == row).map(|(_, shaped, bytes)| (shaped.clone(), *bytes));
        // Too much to shape or place here: it's done aside, and there's nothing until then.
        if laid.pieces() > MOST_PIECES_LAID_HERE
            && let Some(aside) = &mut self.aside
        {
            if cached.shaping != Some(grid.key()) {
                cached.shaping = Some(grid.key());
                let shape = ShapeWanted { laid: laid.clone(), row: grid.row, rect, shaped: shaped.map(|(shaped, _)| shaped), fonts: fonts.seed() };
                aside.jobs.push(StillJob { path: path.to_string(), version: cached.version.clone(), model: None, terminal: true, shape: Some(shape), map: None });
                (aside.wanted)();
            }
            return None;
        }
        let (shaped, shaped_size) = shaped.unwrap_or_else(|| {
            let shaped: Shaped = Arc::from(shape(laid, grid.row, fonts));
            let bytes = shaped_bytes(&shaped);
            (shaped, bytes)
        });
        let items: Placed = place(laid, &grid, &shaped).into();
        cached.shaped = Some((row, shaped, shaped_size));
        cached.placed = Some((grid.key(), items.clone()));
        let bytes = cached.count();
        self.bytes = self.bytes - cached.bytes + bytes;
        cached.bytes = bytes;
        self.let_go_of_unused();
        Some(items)
    }

    /// Forgets every still whose video's file is no longer what it was, as when files are added:
    /// one that couldn't be read may be there now.
    pub(crate) fn drop_replaced_stills(&mut self, files: &dyn TalkFiles) {
        if self.map_tiles.as_ref().is_some_and(|(_, version)| large_file_version(crate::MAP_TILES_FILE, files) != *version) {
            self.map_tiles = None;
        }
        let held = &mut self.bytes;
        self.terminal_stills.retain(|path, cached| {
            let same = FileVersion::of_file(path, files) == cached.version;
            if !same {
                *held -= cached.bytes;
            }
            same
        });
        self.stills.retain(|path, cached| {
            let same = large_file_version(path, files) == cached.version;
            if !same {
                *held -= cached.still.bytes();
            }
            same
        });
        self.model_stills.retain(|key, cached| {
            let same = large_file_version(&key.path, files) == cached.version;
            if !same {
                *held -= cached.still.bytes();
            }
            same
        });
        self.map_stills.retain(|_, cached| {
            let same = map_versions(&cached.paths, files) == cached.versions;
            if !same {
                *held -= cached.still.bytes();
            }
            same
        });
    }

    /// Whether any still is still being made aside.
    pub(crate) fn stills_coming(&self) -> bool {
        self.stills.values().any(|cached| matches!(cached.still, Still::Coming(_)))
            || self.model_stills.values().any(|cached| matches!(cached.still, ModelStill::Coming(_)))
            || self.map_stills.values().any(|cached| matches!(cached.still, MapStill::Coming(_)))
            || self.terminal_stills.values().any(|cached| matches!(cached.still, TerminalStill::Coming))
    }

    /// The videos whose stills were asked for since this was last asked.
    pub(crate) fn take_stills_asked(&mut self) -> Vec<String> {
        self.layout_began = self.asked_for;
        let mut asked = std::mem::take(&mut self.stills_asked);
        asked.sort();
        asked.dedup();
        asked
    }

    /// The pixel bytes of the pictures in memory.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn is_over_budget(&self) -> bool {
        self.bytes > self.memory_budget
    }

    pub(crate) fn get(&mut self, path: &str, files: &dyn TalkFiles) -> Option<Arc<Pixmap>> {
        self.asked_for += 1;
        let asked_for = self.asked_for;
        if let Some(CachedPicture { picture: Some(picture), last_used, .. }) = self.pictures.get_mut(path) {
            *last_used = asked_for;
            return Some(picture.clone());
        }
        // The stamp comes before the read, so a file that changes in between looks changed
        // the next time it's checked, not current.
        let stamp = files.stamp(path);
        let bytes = files.read(path)?;
        let picture = Arc::new(decode(path, &bytes)?);
        self.bytes += picture.data().len();
        match self.pictures.get_mut(path) {
            // It keeps the version it was first read as: if the file has changed since, layers
            // drawn from the old picture are still around, and the next check has to find them.
            Some(let_go) => {
                let_go.picture = Some(picture.clone());
                let_go.last_used = asked_for;
            }
            None => {
                let version = match stamp {
                    Some((length, modified)) => FileVersion::Stamp(length, modified),
                    None => FileVersion::of_bytes(&bytes),
                };
                self.pictures.insert(path.to_string(), CachedPicture { picture: Some(picture.clone()), version, last_used: asked_for });
            }
        }
        self.let_go_of_unused();
        Some(picture)
    }

    /// While over budget, lets go of the pictures only this cache holds, oldest first.
    /// A video's still only this holds is let go of by being forgotten: it's made again when
    /// next asked for.
    pub(crate) fn let_go_of_unused(&mut self) {
        if !self.is_over_budget() {
            return;
        }
        self.let_go_of_terminals();
        if !self.is_over_budget() {
            return;
        }
        let pictures = self
            .pictures
            .iter()
            .filter(|(_, cached)| cached.picture.as_ref().is_some_and(|picture| Arc::strong_count(picture) == 1))
            .map(|(path, cached)| (cached.last_used, false, path.clone()));
        let stills = self
            .stills
            .iter()
            .filter(|(_, cached)| matches!(&cached.still, Still::Frame(frame, _) if Arc::strong_count(frame) == 1))
            .map(|(path, cached)| (cached.last_used, true, path.clone()));
        let mut unused: Vec<(u64, bool, String)> = pictures.chain(stills).collect();
        unused.sort_unstable();
        // A model's still only this holds is forgotten too, the oldest first.
        let mut models: Vec<(u64, ModelKey)> = self
            .model_stills
            .iter()
            .filter(|(_, cached)| matches!(&cached.still, ModelStill::Drawn(still) if Arc::strong_count(still) == 1))
            .map(|(key, cached)| (cached.last_used, key.clone()))
            .collect();
        models.sort_unstable_by_key(|(last_used, _)| *last_used);
        for (_, key) in models {
            if self.bytes <= self.memory_budget {
                break;
            }
            if let Some(cached) = self.model_stills.remove(&key) {
                self.bytes -= cached.still.bytes();
            }
        }
        // And a map's.
        let mut maps: Vec<(u64, MapKey)> = self
            .map_stills
            .iter()
            .filter(|(_, cached)| matches!(&cached.still, MapStill::Drawn(still) if Arc::strong_count(still) == 1))
            .map(|(key, cached)| (cached.last_used, key.clone()))
            .collect();
        maps.sort_unstable_by_key(|(last_used, _)| *last_used);
        for (_, key) in maps {
            if self.bytes <= self.memory_budget {
                break;
            }
            if let Some(cached) = self.map_stills.remove(&key) {
                self.bytes -= cached.still.bytes();
            }
        }
        for (_, still, path) in unused {
            if self.bytes <= self.memory_budget {
                break;
            }
            if still {
                if let Some(cached) = self.stills.remove(&path) {
                    self.bytes -= cached.still.bytes();
                }
            } else if let Some(cached) = self.pictures.get_mut(&path) {
                self.bytes -= cached.bytes();
                cached.picture = None;
            }
        }
    }

    /// While over budget, lets go of what's kept of the terminal recordings not asked for by the
    /// slide being laid out, those asked for longest ago first: their placed and shaped text, and
    /// then their screens, which are read again when next asked for.
    fn let_go_of_terminals(&mut self) {
        let mut unused: Vec<(u64, String)> = self
            .terminal_stills
            .iter()
            .filter(|(_, cached)| cached.last_used <= self.layout_began && cached.bytes > 0)
            .map(|(path, cached)| (cached.last_used, path.clone()))
            .collect();
        unused.sort_unstable();
        for whole in [false, true] {
            for (_, path) in &unused {
                if self.bytes <= self.memory_budget {
                    return;
                }
                let Some(cached) = self.terminal_stills.get_mut(path) else { continue };
                self.bytes -= cached.bytes;
                if whole {
                    if matches!(cached.still, TerminalStill::Laid(..)) {
                        self.terminal_stills.remove(path);
                        continue;
                    }
                } else {
                    (cached.shaped, cached.placed) = (None, None);
                }
                cached.bytes = cached.count();
                self.bytes += cached.bytes;
            }
        }
    }

    /// Forgets every picture whose file is no longer the one that was read, and says
    /// whether there were any.
    pub(crate) fn drop_replaced(&mut self, files: &dyn TalkFiles) -> bool {
        let before = (self.pictures.len(), self.stills.len() + self.model_stills.len() + self.map_stills.len() + self.terminal_stills.len());
        let held = &mut self.bytes;
        self.terminal_stills.retain(|path, cached| {
            let same = FileVersion::of_file(path, files) == cached.version;
            if !same {
                *held -= cached.bytes;
            }
            same
        });
        self.pictures.retain(|path, cached| {
            let same = FileVersion::of_file(path, files).as_ref() == Some(&cached.version);
            if !same {
                *held -= cached.bytes();
            }
            same
        });
        self.stills.retain(|path, cached| {
            let same = large_file_version(path, files) == cached.version;
            if !same {
                *held -= cached.still.bytes();
            }
            same
        });
        self.model_stills.retain(|key, cached| {
            let same = large_file_version(&key.path, files) == cached.version;
            if !same {
                *held -= cached.still.bytes();
            }
            same
        });
        self.map_stills.retain(|_, cached| {
            let same = map_versions(&cached.paths, files) == cached.versions;
            if !same {
                *held -= cached.still.bytes();
            }
            same
        });
        (self.pictures.len(), self.stills.len() + self.model_stills.len() + self.map_stills.len() + self.terminal_stills.len()) != before
    }
}

/// What kind of picture a file holds, told from its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
    Tiff,
    Svg,
    /// Another kind the engine reads, such as an icon file.
    Other,
}

/// What kind of picture `bytes` hold, if they're a picture the engine draws, decoded with the
/// same limits as when it's shown. Told from the bytes alone: a raster picture says what it is
/// in its first bytes, and anything else is read as an SVG.
pub fn picture_format(bytes: &[u8]) -> Option<PictureFormat> {
    let format = image::guess_format(bytes).ok();
    let drawn = match format {
        Some(_) => decode("", bytes),
        None => decode("picture.svg", bytes),
    };
    drawn?;
    Some(match format {
        None => PictureFormat::Svg,
        Some(image::ImageFormat::Png) => PictureFormat::Png,
        Some(image::ImageFormat::Jpeg) => PictureFormat::Jpeg,
        Some(image::ImageFormat::WebP) => PictureFormat::Webp,
        Some(image::ImageFormat::Gif) => PictureFormat::Gif,
        Some(image::ImageFormat::Bmp) => PictureFormat::Bmp,
        Some(image::ImageFormat::Tiff) => PictureFormat::Tiff,
        Some(_) => PictureFormat::Other,
    })
}

/// The raster picture in `bytes` written again as a PNG, at its own size, if the engine reads
/// it. An animated one gives its first frame.
pub fn picture_as_png(bytes: &[u8]) -> Option<Vec<u8>> {
    std::panic::catch_unwind(|| {
        let image = limited_reader(bytes)?.decode().ok()?;
        let mut png = Vec::new();
        image.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
        Some(png)
    })
    .ok()
    .flatten()
}

/// A reader of the raster picture in `bytes` that refuses one that claims too much.
fn limited_reader(bytes: &[u8]) -> Option<ImageReader<Cursor<&[u8]>>> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODED_SIDE);
    limits.max_image_height = Some(MAX_DECODED_SIDE);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(limits);
    Some(reader)
}

fn decode(path: &str, bytes: &[u8]) -> Option<Pixmap> {
    // The file is untrusted and the decoders are large, so a bug in one of them shows as
    // a bad picture instead of taking the app down.
    std::panic::catch_unwind(|| if is_svg(path) { decode_svg(bytes) } else { decode_raster(bytes) }).ok().flatten()
}

fn is_svg(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}

fn decode_raster(bytes: &[u8]) -> Option<Pixmap> {
    let mut image = limited_reader(bytes)?.decode().ok()?;
    // Shrunk before it becomes RGBA, which can be four times what the limits allowed.
    if image.width().max(image.height()) > MAX_EDGE {
        image = image.thumbnail(MAX_EDGE, MAX_EDGE);
    }
    let image = image.to_rgba8();
    let mut pixmap = Pixmap::new(image.width(), image.height())?;
    for (pixel, rgba) in pixmap.pixels_mut().iter_mut().zip(image.pixels()) {
        *pixel = ColorU8::from_rgba(rgba[0], rgba[1], rgba[2], rgba[3]).premultiply();
    }
    Some(pixmap)
}

fn decode_svg(bytes: &[u8]) -> Option<Pixmap> {
    // From text, because `Tree::from_data` would unpack a gzipped file of any size.
    draw_svg(std::str::from_utf8(bytes).ok()?, |size| (MAX_EDGE as f32 / size.width().max(size.height())).min(1.0))
}

fn svg_options() -> usvg::Options<'static> {
    usvg::Options {
        // A linked picture could be any file on the computer, which a talk must never reach,
        // and an embedded one would be decoded without the limits above.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    }
}

/// Draws SVG markup at the scale `scale_for` picks from the size the markup declares.
fn draw_svg(markup: &str, scale_for: impl FnOnce(usvg::Size) -> f32) -> Option<Pixmap> {
    let tree = usvg::Tree::from_str(markup, &svg_options()).ok()?;
    let scale = scale_for(tree.size());
    let side = |length: f32| ((length * scale).round() as u32).clamp(1, MAX_EDGE);
    let canvas = (side(tree.size().width()), side(tree.size().height()));
    if !fits_in_memory(&tree, scale, canvas) {
        return None;
    }
    let mut pixmap = Pixmap::new(canvas.0, canvas.1)?;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(pixmap)
}

/// Whether drawing `tree` at `scale` on a canvas of `canvas` pixels stays within
/// `MAX_SVG_PIXELS`. resvg allocates a buffer for every pattern tile, layer, clip, mask and
/// filter step, sized by what the SVG says, and running out of memory aborts the app. This
/// follows the steps resvg's drawing would take, without its recursion, and adds up those
/// buffers as if they were all held at once.
fn fits_in_memory(tree: &usvg::Tree, scale: f32, canvas: (u32, u32)) -> bool {
    // resvg's own limit on the side of a layer.
    let bounds = (canvas.0.saturating_mul(5), canvas.1.saturating_mul(5));
    let root = DrawStep::Children { group: tree.root(), transform: Transform::from_scale(scale, scale), bounds };
    let mut count = BufferCount { pixels: pixel_count(canvas.0, canvas.1), steps: vec![root] };
    // Anything drawn more than once costs at least a pixel each time, so this ends even
    // when patterns refer to patterns many times over.
    while count.pixels <= MAX_SVG_PIXELS {
        let Some(step) = count.steps.pop() else { return true };
        count.follow(step);
    }
    false
}

fn pixel_count(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height)
}

/// Something resvg would draw, still to be counted.
enum DrawStep<'a> {
    /// A group's children, through `transform`, with layers up to `bounds` pixels a side.
    Children { group: &'a usvg::Group, transform: Transform, bounds: (u32, u32) },
    /// A clip path over a layer of `layer` pixels.
    Clip { clip: &'a usvg::ClipPath, layer: u64 },
    /// A group inside a clip path over a layer of `layer` pixels.
    ClipChildren { group: &'a usvg::Group, layer: u64 },
}

struct BufferCount<'a> {
    pixels: u64,
    steps: Vec<DrawStep<'a>>,
}

impl<'a> BufferCount<'a> {
    fn add(&mut self, pixels: u64) {
        self.pixels = self.pixels.saturating_add(pixels);
    }

    fn follow(&mut self, step: DrawStep<'a>) {
        match step {
            DrawStep::Children { group, transform, bounds } => {
                for child in group.children() {
                    match child {
                        usvg::Node::Group(group) => self.group(group, transform, bounds),
                        usvg::Node::Path(path) => {
                            let paints = [path.fill().map(usvg::Fill::paint), path.stroke().map(usvg::Stroke::paint)];
                            for paint in paints.into_iter().flatten() {
                                if let usvg::Paint::Pattern(pattern) = paint {
                                    self.pattern(pattern, transform, bounds);
                                }
                            }
                        }
                        usvg::Node::Text(text) => self.group(text.flattened(), transform, bounds),
                        // `draw_svg` turns pictures off, so an SVG has none of these.
                        usvg::Node::Image(_) => {}
                    }
                }
            }
            DrawStep::Clip { clip, layer } => {
                self.add(layer);
                self.steps.extend(clip.clip_path().map(|clip| DrawStep::Clip { clip, layer }));
                self.steps.push(DrawStep::ClipChildren { group: clip.root(), layer });
            }
            DrawStep::ClipChildren { group, layer } => {
                for child in group.children() {
                    match child {
                        usvg::Node::Group(group) => {
                            if let Some(clip) = group.clip_path() {
                                self.add(layer);
                                self.steps.push(DrawStep::Clip { clip, layer });
                            }
                            self.steps.push(DrawStep::ClipChildren { group, layer });
                        }
                        usvg::Node::Text(text) => self.steps.push(DrawStep::ClipChildren { group: text.flattened(), layer }),
                        _ => {}
                    }
                }
            }
        }
    }

    fn group(&mut self, group: &'a usvg::Group, transform: Transform, bounds: (u32, u32)) {
        let transform = transform.pre_concat(group.transform());
        if group.should_isolate() {
            let Some(area) = group.layer_bounding_box().transform(transform) else { return };
            let side = |length: f32, bound: u32| (length.ceil() as u32).saturating_add(LAYER_MARGIN).min(bound);
            let layer = pixel_count(side(area.width(), bounds.0), side(area.height(), bounds.1));
            self.add(layer);
            for filter in group.filters() {
                self.filter(filter, transform, layer);
            }
            self.steps.extend(group.clip_path().map(|clip| DrawStep::Clip { clip, layer }));
            let mut mask = group.mask();
            while let Some(this_mask) = mask {
                self.add(layer);
                self.steps.push(DrawStep::Children { group: this_mask.root(), transform, bounds });
                mask = this_mask.mask();
            }
        }
        self.steps.push(DrawStep::Children { group, transform, bounds });
    }

    /// A pattern is drawn to a tile of its own, as big as one repeat at this scale.
    fn pattern(&mut self, pattern: &'a usvg::Pattern, transform: Transform, bounds: (u32, u32)) {
        let (scale_x, scale_y) = transform.pre_concat(pattern.transform()).get_scale();
        let tile = pixel_count((pattern.rect().width() * scale_x).round() as u32, (pattern.rect().height() * scale_y).round() as u32);
        if tile > 0 {
            self.add(tile);
            self.steps.push(DrawStep::Children { group: pattern.root(), transform: Transform::from_scale(scale_x, scale_y), bounds });
        }
    }

    /// A filter works on its own region, which nothing keeps to the size of its layer, and
    /// holds on to the result of every step until it's done.
    fn filter(&mut self, filter: &'a usvg::filter::Filter, transform: Transform, layer: u64) {
        let Some(region) = filter.rect().transform(transform) else { return };
        let (width, height) = (region.width().ceil() as u32, region.height().ceil() as u32);
        let results = filter.primitives().len() as u64 + 1;
        self.add(pixel_count(width, height).max(layer).saturating_mul(results));
        let (scale_x, scale_y) = transform.get_scale();
        for primitive in filter.primitives() {
            if let usvg::filter::Kind::Image(image) = primitive.kind() {
                let transform = Transform::from_scale(scale_x, scale_y);
                self.steps.push(DrawStep::Children { group: image.root(), transform, bounds: (width, height) });
            }
        }
    }
}

fn svg_color(color: Color) -> String {
    format!("rgba({},{},{},{})", color.r, color.g, color.b, f32::from(color.a) / 255.0)
}

/// The markup of each icon, by name.
fn icons() -> &'static HashMap<String, String> {
    static ICONS: OnceLock<HashMap<String, String>> = OnceLock::new();
    ICONS.get_or_init(|| {
        let set: serde_json::Value = serde_json::from_str(CARBON_ICONS).expect("the bundled icon set is valid JSON");
        let icons = set["icons"].as_object().expect("the bundled icon set has icons");
        icons
            .iter()
            .map(|(name, icon)| (name.clone(), icon["body"].as_str().expect("every icon has a body").to_string()))
            .collect()
    })
}

/// The name of every icon, in order.
pub fn icon_names() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names: Vec<&'static str> = icons().keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    })
}

/// Icon `name` drawn `size` pixels square in `color`, as red, green, blue and alpha, for
/// showing it to pick it. `None` if there's no such icon or the size is 0. A size bigger
/// than a picture is kept at is held to that.
pub fn icon_preview(name: &str, size: u32, color: [u8; 4]) -> Option<Pixmap> {
    if size == 0 {
        return None;
    }
    let [r, g, b, a] = color;
    let icon = icon_pixmap(name, size.min(MAX_EDGE) as f32, Color { r, g, b, a })?;
    Some(Arc::unwrap_or_clone(icon))
}

/// The size in pixels the picture at `path`, whose file is `bytes`, would be drawn at,
/// found without drawing it. `None` if it can't be read, or is bigger than can be.
pub(crate) fn picture_size(path: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    std::panic::catch_unwind(|| if is_svg(path) { svg_size(bytes) } else { raster_size(bytes) }).ok().flatten()
}

fn raster_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let (width, height) = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    if width == 0 || height == 0 || width > MAX_DECODED_SIDE || height > MAX_DECODED_SIDE {
        return None;
    }
    // As `decode_raster` shrinks it.
    let scale = (MAX_EDGE as f64 / f64::from(width.max(height))).min(1.0);
    let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
    Some((side(width), side(height)))
}

fn svg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let size = usvg::Tree::from_str(std::str::from_utf8(bytes).ok()?, &svg_options()).ok()?.size();
    // As `decode_svg` scales it.
    let scale = (MAX_EDGE as f32 / size.width().max(size.height())).min(1.0);
    let side = |length: f32| ((length * scale).round() as u32).clamp(1, MAX_EDGE);
    Some((side(size.width()), side(size.height())))
}

/// Draws icon `name`, `size` units square, or `None` if there's no such icon.
pub(crate) fn icon_pixmap(name: &str, size: f32, color: Color) -> Option<Arc<Pixmap>> {
    let body = icons().get(name)?.replace("currentColor", &svg_color(color));
    let markup = format!("<svg xmlns=\"{SVG_NAMESPACE}\" viewBox=\"0 0 {ICON_VIEW_BOX} {ICON_VIEW_BOX}\">{body}</svg>");
    draw_svg(&markup, |_| size / ICON_VIEW_BOX).map(Arc::new)
}
