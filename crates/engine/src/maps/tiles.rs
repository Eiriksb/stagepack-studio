//! A background map's tiles: which a view needs, and where each comes from. A tile is looked for
//! in the talk's packed file, then among the tiles decoded already, then in the app's cache. The
//! engine never fetches one: the app does, puts it in its cache, and says so with
//! [`note_tiles_arrived`], so that a frame looks again.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use super::mvt::{VectorTile, read_tile};
use super::pmtiles::PackedTiles;
use super::{LonLat, MAP_WORLD, MapView, to_world};
use crate::files::TalkFiles;

/// The talk's packed background maps, one file for all its maps.
pub const MAP_TILES_FILE: &str = "assets/basemap.pmtiles";
/// The most bytes of decoded tiles a [`TileSet`] holds, as [`VectorTile::held_bytes`] counts them.
pub const MAP_TILE_MEMORY: usize = 96 << 20;
/// The nearest zoom a tile is of: nearer views draw these larger.
pub const MAP_MOST_TILE_ZOOM: u8 = 14;
/// What a tile that couldn't be read is counted as holding, while it's remembered as such.
const UNREAD_BYTES: usize = 64;
/// The nearest zoom a tile's Hilbert id can be given for.
const MOST_HILBERT_ZOOM: u8 = 31;

/// A tile: its zoom, and its column and row there, from the world's west and north.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileId {
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

impl TileId {
    /// The tile of one zoom out that holds this one, or `None` at zoom 0.
    pub fn parent(self) -> Option<TileId> {
        (self.z > 0).then(|| TileId { z: self.z - 1, x: self.x / 2, y: self.y / 2 })
    }

    /// The four tiles of one zoom in that this one holds: the north two, west first, then the
    /// south two.
    pub fn children(self) -> [TileId; 4] {
        let (z, x, y) = (self.z + 1, self.x * 2, self.y * 2);
        [TileId { z, x, y }, TileId { z, x: x + 1, y }, TileId { z, x, y: y + 1 }, TileId { z, x: x + 1, y: y + 1 }]
    }

    /// This tile with its column taken round the world, and its row held within it.
    pub fn wrapped(self) -> TileId {
        let side = 1u64 << self.z.min(63);
        let x = (u64::from(self.x) % side) as u32;
        let y = u64::from(self.y).min(side - 1) as u32;
        TileId { x, y, ..self }
    }

    /// Its PMTiles id: every tile of the zooms before it, then its place along a Hilbert curve
    /// across its zoom. Zoom 0 is 0, zoom 1 is 1 to 4, and so on. It's given for the tile
    /// [`Self::wrapped`]; one past zoom 31, which no id is given for, is `u64::MAX`.
    pub fn hilbert(self) -> u64 {
        if self.z > MOST_HILBERT_ZOOM {
            return u64::MAX;
        }
        let tile = self.wrapped();
        let side = 1u64 << tile.z;
        let (mut x, mut y) = (u64::from(tile.x), u64::from(tile.y));
        let mut along = 0u64;
        let mut s = side / 2;
        while s > 0 {
            let rx = u64::from(x & s > 0);
            let ry = u64::from(y & s > 0);
            along += s * s * ((3 * rx) ^ ry);
            (x, y) = rotate(side, x, y, rx, ry);
            s /= 2;
        }
        zooms_before(tile.z) + along
    }

    /// The tile whose PMTiles id is `id`, or `None` if it's past zoom 31.
    pub fn from_hilbert(id: u64) -> Option<TileId> {
        let z = (0..=MOST_HILBERT_ZOOM).find(|&z| id < zooms_before(z + 1))?;
        let side = 1u64 << z;
        let mut along = id - zooms_before(z);
        let (mut x, mut y) = (0u64, 0u64);
        let mut s = 1u64;
        while s < side {
            let rx = 1 & (along / 2);
            let ry = 1 & (along ^ rx);
            (x, y) = rotate(s, x, y, rx, ry);
            x += s * rx;
            y += s * ry;
            along /= 4;
            s *= 2;
        }
        Some(TileId { z, x: x as u32, y: y as u32 })
    }
}

/// How many tiles there are of the zooms before `z`: (4^z − 1) / 3. Past zoom 31 it's held at
/// `u64::MAX`.
fn zooms_before(z: u8) -> u64 {
    if z > MOST_HILBERT_ZOOM + 1 {
        return u64::MAX;
    }
    ((1u128 << (2 * u32::from(z))) - 1) as u64 / 3
}

/// A quarter of the Hilbert curve turned and flipped as its place in the square `n` wide says.
fn rotate(n: u64, x: u64, y: u64, rx: u64, ry: u64) -> (u64, u64) {
    if ry != 0 {
        return (x, y);
    }
    let (x, y) = if rx == 1 { (n - 1 - x, n - 1 - y) } else { (x, y) };
    (y, x)
}

/// The zoom of the tiles a view at `zoom`, drawn at `scale` pixels per slide unit, uses: the
/// nearest whole zoom to `zoom + log2(scale)`, held within 0 to 14.
pub fn tile_zoom(zoom: f64, scale: f32) -> u8 {
    let scale = if scale.is_finite() && scale > 0.0 { f64::from(scale) } else { 1.0 };
    let zoom = if zoom.is_finite() { zoom } else { 0.0 };
    (zoom + scale.log2()).round().clamp(0.0, f64::from(MAP_MOST_TILE_ZOOM)) as u8
}

/// The tiles a box `w` by `h` pixels showing `view`, drawn at `scale` pixels per slide unit,
/// reaches, of [`tile_zoom`]: each once, their columns taken round the world, rows north first.
pub fn tiles_seen(view: MapView, w: u32, h: u32, scale: f32) -> Vec<TileId> {
    tiles_box(view, f64::from(w), f64::from(h), scale).tiles().collect()
}

/// The tiles of one zoom a box reaches, as columns and rows: its columns from `west` to `east`,
/// counted on past the world's edge and never more than the world has, its rows from `north` to
/// `south`, held within the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TilesBox {
    pub z: u8,
    pub west: i64,
    pub east: i64,
    pub north: i64,
    pub south: i64,
}

impl TilesBox {
    /// How many tiles it holds, worked out, never listed.
    pub fn count(&self) -> u64 {
        let across = (i128::from(self.east) - i128::from(self.west) + 1).max(0);
        let down = (i128::from(self.south) - i128::from(self.north) + 1).max(0);
        u64::try_from(across * down).unwrap_or(u64::MAX)
    }

    /// Its tiles, their columns taken round the world, rows north first: made one at a time, so
    /// that a box of very many is never held as a list.
    pub fn tiles(self) -> impl Iterator<Item = TileId> {
        let side = 1i64 << self.z;
        (self.north..=self.south).flat_map(move |y| (self.west..=self.east).map(move |x| TileId { z: self.z, x: x.rem_euclid(side) as u32, y: y as u32 }))
    }
}

/// The box of tiles of [`tile_zoom`] a box `w` by `h` pixels showing `view`, drawn at `scale`
/// pixels per slide unit, reaches: what [`tiles_seen`] lists.
pub fn tiles_box(view: MapView, w: f64, h: f64, scale: f32) -> TilesBox {
    let view = view.cleaned();
    let z = tile_zoom(view.zoom, scale);
    let scale = if scale.is_finite() && scale > 0.0 { f64::from(scale) } else { 1.0 };
    let middle = to_world(LonLat { lon: view.lon, lat: view.lat });
    let k = view.zoom.exp2() * scale;
    let (sin, cos) = view.turn.to_radians().sin_cos();
    let size = |length: f64| if length.is_finite() { length.max(0.0) } else { 0.0 };
    let (half_w, half_h) = (size(w) / 2.0, size(h) / 2.0);
    let corners = [(-half_w, -half_h), (half_w, -half_h), (-half_w, half_h), (half_w, half_h)]
        .map(|(u, v)| (middle.0 + (u * cos - v * sin) / k, middle.1 + (u * sin + v * cos) / k));
    let side = 1i64 << z;
    let per_unit = side as f64 / MAP_WORLD;
    let tile = |world: f64| (world * per_unit).floor();
    let (west, east) = corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(tile(c.0)), hi.max(tile(c.0))));
    let (north, south) = corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(tile(c.1)), hi.max(tile(c.1))));
    // A box wider than the world reaches each column once.
    let west = west as i64;
    let east = (east as i64).min(west.saturating_add(side - 1));
    let north = (north as i64).clamp(0, side - 1);
    let south = (south as i64).clamp(0, side - 1);
    TilesBox { z, west, east, north, south }
}

/// The box of tiles of zoom `z` that packing and `check` hold a `view` of a box `room` slide units
/// large to need, at a pixel a slide unit: for a flat view, the box grown by half its width and
/// height on each side; for a tilted one, the ground square its 3D map is laid on, north-up. Each
/// is the same stretch of the world seen at a whole zoom of `z`.
pub fn view_tiles_box(view: MapView, room: (f64, f64), z: u8) -> TilesBox {
    let view = view.cleaned();
    let size = |length: f64| if length.is_finite() { length.max(1.0) } else { 1.0 };
    let (w, h) = (size(room.0), size(room.1));
    // The same stretch of the world, seen at a whole zoom of `z`: its box as many pixels across
    // as that zoom gives it.
    let grow = (f64::from(z) - view.zoom).exp2();
    let (across, down, view) = if view.tilt > 0.0 {
        let ground = super::scene::ground_view(view, (w, h), 1.0);
        (ground.side, ground.side, ground.view)
    } else {
        (2.0 * w, 2.0 * h, view)
    };
    tiles_box(MapView { zoom: f64::from(z), ..view }, across * grow, down * grow, 1.0)
}

/// Where the app keeps the tiles it has fetched: what [`TileSet::get`] looks in after the talk's
/// own packed tiles. It never waits on the network.
pub trait TileCache: Send + Sync {
    /// The bytes of the tile `id`, if the cache has them, zipped or not.
    fn cached(&self, id: TileId) -> Option<Vec<u8>>;
}

static TILE_CACHE: RwLock<Option<Arc<dyn TileCache>>> = RwLock::new(None);
static TILES_CHANGED: AtomicU64 = AtomicU64::new(0);

/// Makes `cache` the one every [`TileSet`] looks in, for the whole program. Tiles may have changed.
pub fn set_tile_cache(cache: Arc<dyn TileCache>) {
    *TILE_CACHE.write().unwrap_or_else(PoisonError::into_inner) = Some(cache);
    note_tiles_arrived();
}

fn tile_cache() -> Option<Arc<dyn TileCache>> {
    TILE_CACHE.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// A number that goes up each time tiles arrive: a frame drawn when it was lower may be drawn
/// again with more of its tiles.
pub fn tiles_changed() -> u64 {
    TILES_CHANGED.load(Ordering::SeqCst)
}

/// Says that tiles have arrived in the cache.
pub fn note_tiles_arrived() {
    TILES_CHANGED.fetch_add(1, Ordering::SeqCst);
}

/// What [`TileSet::get`] found.
#[derive(Clone, Debug)]
pub enum Got {
    Here(Arc<VectorTile>),
    /// Nowhere at hand, or it can't be read.
    Missing,
}

/// A talk's tiles: its packed file, the app's cache, and the tiles decoded from either, held in
/// memory up to [`MAP_TILE_MEMORY`], the least recently used dropped first.
pub struct TileSet {
    /// Let go of while the file is replaced, and opened again after.
    packed: RwLock<Option<PackedTiles>>,
    memory: Mutex<Memory>,
    /// How many times a tile has been asked for and found missing.
    missed: AtomicU64,
}

impl TileSet {
    /// The tiles of the talk whose files are `files`, and what's said of its packed file if it
    /// has one that's left out.
    pub fn for_talk(files: &dyn TalkFiles) -> (Arc<TileSet>, Vec<String>) {
        let (packed, notices) = match PackedTiles::open_if_there(files, MAP_TILES_FILE) {
            Ok(packed) => (packed, Vec::new()),
            Err(why) => (None, vec![why]),
        };
        (Arc::new(TileSet { packed: RwLock::new(packed), memory: Mutex::new(Memory::default()), missed: Default::default() }), notices)
    }

    /// Closes the talk's packed file, so that it can be replaced, as on Windows a file held open
    /// can't be: until [`Self::reopen_pack`], tiles come from memory and the cache only.
    pub fn let_go_of_pack(&self) {
        *self.packed.write().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Opens the talk's packed file again, from `files`, the talk's files now: what's drawn from
    /// now on reads the new one. Tiles that couldn't be found before are looked for again.
    pub fn reopen_pack(&self, files: &dyn TalkFiles) {
        let packed = PackedTiles::open_if_there(files, MAP_TILES_FILE).ok().flatten();
        *self.packed.write().unwrap_or_else(PoisonError::into_inner) = packed;
        note_tiles_arrived();
    }

    /// The tile `id`, its column taken round the world: from memory, else decoded from the
    /// packed file, else from the cache. Never waits on the network. A tile that can't be read
    /// is missing, and isn't read again until tiles arrive.
    pub fn get(&self, id: TileId) -> Got {
        let got = self.find(id);
        if matches!(got, Got::Missing) {
            self.missed.fetch_add(1, Ordering::SeqCst);
        }
        got
    }

    /// How many times a tile has been asked for and found missing, so far: a drawing that leaves
    /// it as it was found every tile it asked for.
    pub fn missed(&self) -> u64 {
        self.missed.load(Ordering::SeqCst)
    }

    /// The tile `id`, as [`Self::get`] gives it.
    fn find(&self, id: TileId) -> Got {
        if id.z > MOST_HILBERT_ZOOM {
            return Got::Missing;
        }
        let id = id.wrapped();
        let changed = tiles_changed();
        if let Some(got) = self.memory().get(id, changed) {
            return got;
        }
        let packed = self.packed.read().unwrap_or_else(PoisonError::into_inner).as_ref().and_then(|packed| packed.tile(id));
        let bytes = packed.or_else(|| tile_cache().and_then(|cache| cache.cached(id)));
        let Some(bytes) = bytes else {
            return Got::Missing;
        };
        // Decoded without holding the memory, so that the frame's other threads go on.
        let tile = read_tile(&bytes, id).ok().map(Arc::new);
        self.memory().keep(id, tile.clone(), changed);
        tile.map_or(Got::Missing, Got::Here)
    }

    /// The packed file's attribution, if it has one.
    pub fn attribution(&self) -> Option<String> {
        self.packed.read().unwrap_or_else(PoisonError::into_inner).as_ref().and_then(PackedTiles::attribution)
    }

    /// How many bytes of decoded tiles are held now.
    pub fn held_bytes(&self) -> usize {
        self.memory().bytes
    }

    fn memory(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The tiles decoded, by when each was last used.
#[derive(Default)]
struct Memory {
    held: HashMap<TileId, Held>,
    by_use: BTreeMap<u64, TileId>,
    uses: u64,
    bytes: usize,
}

struct Held {
    /// `None` if it couldn't be read.
    tile: Option<Arc<VectorTile>>,
    /// What [`tiles_changed`] was when it was read.
    changed: u64,
    bytes: usize,
    used: u64,
}

impl Memory {
    /// The tile `id`, if it's held: missing if it couldn't be read, unless tiles have arrived
    /// since, when it's let go to be read again.
    fn get(&mut self, id: TileId, changed: u64) -> Option<Got> {
        let held = self.held.get(&id)?;
        if held.tile.is_none() && held.changed != changed {
            self.drop_tile(id);
            return None;
        }
        self.uses += 1;
        let held = self.held.get_mut(&id)?;
        self.by_use.remove(&held.used);
        held.used = self.uses;
        self.by_use.insert(self.uses, id);
        Some(held.tile.clone().map_or(Got::Missing, Got::Here))
    }

    /// Holds `tile` as `id`, then drops the least recently used until what's held is within
    /// [`MAP_TILE_MEMORY`].
    fn keep(&mut self, id: TileId, tile: Option<Arc<VectorTile>>, changed: u64) {
        self.drop_tile(id);
        let bytes = tile.as_deref().map_or(UNREAD_BYTES, VectorTile::held_bytes);
        self.uses += 1;
        self.held.insert(id, Held { tile, changed, bytes, used: self.uses });
        self.by_use.insert(self.uses, id);
        self.bytes += bytes;
        while self.bytes > MAP_TILE_MEMORY && self.held.len() > 1 {
            let Some((_, oldest)) = self.by_use.pop_first() else { break };
            self.drop_tile(oldest);
        }
    }

    fn drop_tile(&mut self, id: TileId) {
        if let Some(held) = self.held.remove(&id) {
            self.by_use.remove(&held.used);
            self.bytes -= held.bytes;
        }
    }
}
