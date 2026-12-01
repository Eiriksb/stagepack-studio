//! Packed background maps: a PMTiles file, version 3, of vector tiles. It's read in place, a
//! directory and a tile at a time, every offset checked against the file and its section before
//! anything is read, and written clustered, its tiles in Hilbert order.

use std::io::{self, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex, PoisonError};

use flate2::Compression;
use flate2::write::GzEncoder;

use super::mvt::{gunzip, is_gzip, varint};
use super::tiles::TileId;
use super::{LonLat, MAP_WORLD, from_world};
use crate::files::{ReadSeek, TalkFiles};

/// The largest packed file of background maps a talk reads.
pub const MAP_MOST_TILES_FILE: u64 = 512 << 20;
/// How long a header is.
const HEADER: usize = 127;
/// How far into the file its root directory must end.
const ROOT_WITHIN: u64 = 16_384;
/// The most a directory may unzip to.
const MOST_DIRECTORY: usize = 1 << 20;
/// The most levels of directories a tile is looked for through, the root among them.
const MOST_LEVELS: usize = 4;
/// The most bytes a tile may be as stored.
const MOST_TILE: u64 = 2 << 20;
/// The most bytes the metadata may be, stored or unzipped.
const MOST_METADATA: usize = 1 << 20;
/// The most characters of an attribution kept.
const MOST_ATTRIBUTION: usize = 120;
/// How many leaf directories are kept, read, for the next tile.
const LEAVES_KEPT: usize = 8;
/// How many entries a leaf directory is first given when the root would be too large.
const FIRST_LEAF_ENTRIES: usize = 4096;
/// The kinds of compression a file names.
const NONE: u8 = 1;
const GZIP: u8 = 2;
/// The kind of tile it names: Mapbox Vector Tiles.
const MVT: u8 = 1;

/// What a talk says when its packed file is over [`MAP_MOST_TILES_FILE`].
pub fn tiles_too_large(path: &str) -> String {
    format!("{path} is larger than 512 MB, so it's left out.")
}

/// What a talk says when its packed file can't be read.
pub fn tiles_unread(path: &str) -> String {
    format!("{path} can't be read as packed background maps, so it's left out.")
}

/// Where a part of the file lies: its offset and length.
#[derive(Clone, Copy, Debug)]
struct Section {
    at: u64,
    len: u64,
}

impl Section {
    /// Whether it lies after the header and within a file `file_len` long, as a part that holds
    /// nothing does wherever it is.
    fn fits(self, file_len: u64) -> bool {
        self.len == 0 || (self.at >= HEADER as u64 && self.at.checked_add(self.len).is_some_and(|end| end <= file_len))
    }

    /// The part `len` long at `at` within it, if it lies wholly within it.
    fn part(self, at: u64, len: u64) -> Option<Section> {
        let end = at.checked_add(len)?;
        (end <= self.len).then_some(Section { at: self.at + at, len })
    }
}

/// What a header says.
struct Header {
    root: Section,
    metadata: Section,
    leaves: Section,
    data: Section,
    internal_compression: u8,
}

/// The header at the start of `head`, if it's PMTiles version 3 of vector tiles, its directories
/// and tiles zipped with gzip or not at all.
fn read_header(head: &[u8]) -> Option<Header> {
    if head.len() < HEADER || &head[..7] != b"PMTiles" || head[7] != 3 {
        return None;
    }
    let number = |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().expect("eight bytes"));
    let section = |at: usize| Section { at: number(at), len: number(at + 8) };
    let (internal_compression, tile_compression, tile_type) = (head[97], head[98], head[99]);
    // A tile zipped another way couldn't be read; one of unknown compression is told by its bytes.
    if !matches!(internal_compression, NONE | GZIP) || !matches!(tile_compression, 0 | NONE | GZIP) || tile_type != MVT {
        return None;
    }
    Some(Header { root: section(8), metadata: section(24), leaves: section(40), data: section(56), internal_compression })
}

/// Whether `head`, the first bytes of a file, say it's packed background maps a talk can read:
/// PMTiles version 3 of vector tiles. Whether all of it can be read is found when it's opened.
pub fn pmtiles_head_fits(head: &[u8]) -> bool {
    read_header(head).is_some()
}

/// How many bytes of a file's start [`pmtiles_head_fits`] is given.
pub const PMTILES_HEAD_BYTES: usize = HEADER;

/// An entry of a directory: a run of tiles from `tile`, each the same bytes, or a leaf directory
/// when the run is 0.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    tile: u64,
    offset: u64,
    length: u32,
    run: u32,
}

/// A talk's packed background maps, opened, its root directory read.
pub struct PackedTiles {
    header: Header,
    root: Vec<Entry>,
    file: Mutex<Box<dyn ReadSeek>>,
    /// The leaf directories read last, by where they lie in the leaves, the newest first.
    leaves: Mutex<Vec<(u64, Arc<Vec<Entry>>)>>,
    attribution: Option<String>,
}

impl PackedTiles {
    /// The packed file at `path` in `files`, its header and root directory read: or the sentence
    /// saying it's larger than 512 MB, which is known before it's opened when `files` can say its
    /// length, or that it can't be read.
    pub fn open(files: &dyn TalkFiles, path: &str) -> Result<PackedTiles, String> {
        PackedTiles::open_if_there(files, path)?.ok_or_else(|| tiles_unread(path))
    }

    /// [`Self::open`], or `None` if there's no file at `path` at all.
    pub(crate) fn open_if_there(files: &dyn TalkFiles, path: &str) -> Result<Option<PackedTiles>, String> {
        let said_len = files.len(path);
        if said_len.is_some_and(|len| len > MAP_MOST_TILES_FILE) {
            return Err(tiles_too_large(path));
        }
        let Some(mut file) = files.open(path) else {
            return if said_len.is_some() { Err(tiles_unread(path)) } else { Ok(None) };
        };
        let file_len = file.seek(SeekFrom::End(0)).map_err(|_| tiles_unread(path))?;
        if file_len > MAP_MOST_TILES_FILE {
            return Err(tiles_too_large(path));
        }
        let unread = || tiles_unread(path);
        let mut head = [0u8; HEADER];
        read_at(&mut *file, 0, &mut head).ok_or_else(unread)?;
        let header = read_header(&head).ok_or_else(unread)?;
        let root_end = header.root.at.checked_add(header.root.len).ok_or_else(unread)?;
        let fits = [header.root, header.metadata, header.leaves, header.data].iter().all(|section| section.fits(file_len));
        if !fits || header.root.at < HEADER as u64 || root_end > ROOT_WITHIN {
            return Err(unread());
        }
        let root = read_section(&mut *file, header.root).ok_or_else(unread)?;
        let root = read_directory(&root, header.internal_compression).ok_or_else(unread)?;
        let attribution = (header.metadata.len <= MOST_METADATA as u64)
            .then(|| read_section(&mut *file, header.metadata))
            .flatten()
            .and_then(|metadata| read_attribution(&metadata, header.internal_compression));
        Ok(Some(PackedTiles { header, root, file: Mutex::new(file), leaves: Mutex::new(Vec::new()), attribution }))
    }

    /// The bytes of the tile `id`, as stored, if the file has it and they can be read.
    pub fn tile(&self, id: TileId) -> Option<Vec<u8>> {
        let entry = self.find(id)?;
        if u64::from(entry.length) > MOST_TILE {
            return None;
        }
        let section = self.header.data.part(entry.offset, u64::from(entry.length))?;
        read_section(&mut **self.file(), section)
    }

    /// Whether the file has the tile `id`.
    pub fn covers(&self, id: TileId) -> bool {
        self.find(id).is_some()
    }

    /// The attribution its metadata gives, without its tags and cut to 120 characters, if
    /// there's any left.
    pub fn attribution(&self) -> Option<String> {
        self.attribution.clone()
    }

    /// The entry of the tile `id`, looked for through at most four levels of directories.
    fn find(&self, id: TileId) -> Option<Entry> {
        let target = id.hilbert();
        let mut directory: Option<Arc<Vec<Entry>>> = None;
        for _ in 0..MOST_LEVELS {
            let entry = find_entry(directory.as_deref().map_or(&self.root, |leaf| leaf), target)?;
            if entry.run > 0 {
                return Some(entry);
            }
            directory = Some(self.leaf(entry.offset, entry.length)?);
        }
        None
    }

    /// The leaf directory `length` bytes long at `offset` in the leaves.
    fn leaf(&self, offset: u64, length: u32) -> Option<Arc<Vec<Entry>>> {
        let mut kept = self.leaves.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = kept.iter().position(|(there, _)| *there == offset) {
            let leaf = kept.remove(at);
            kept.insert(0, leaf.clone());
            return Some(leaf.1);
        }
        drop(kept);
        if length as usize > MOST_DIRECTORY {
            return None;
        }
        let section = self.header.leaves.part(offset, u64::from(length))?;
        let bytes = read_section(&mut **self.file(), section)?;
        let leaf = Arc::new(read_directory(&bytes, self.header.internal_compression)?);
        let mut kept = self.leaves.lock().unwrap_or_else(PoisonError::into_inner);
        kept.insert(0, (offset, leaf.clone()));
        kept.truncate(LEAVES_KEPT);
        Some(leaf)
    }

    fn file(&self) -> std::sync::MutexGuard<'_, Box<dyn ReadSeek>> {
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The entry of `directory` that holds `target`: the run that has it, or the leaf it may be in.
fn find_entry(directory: &[Entry], target: u64) -> Option<Entry> {
    let after = directory.partition_point(|entry| entry.tile <= target);
    let entry = *directory.get(after.checked_sub(1)?)?;
    (entry.run == 0 || target - entry.tile < u64::from(entry.run)).then_some(entry)
}

fn read_at(file: &mut dyn ReadSeek, at: u64, into: &mut [u8]) -> Option<()> {
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(into).ok()
}

/// The bytes of `section`, which must be checked to lie within the file and to be small enough
/// to hold.
fn read_section(file: &mut dyn ReadSeek, section: Section) -> Option<Vec<u8>> {
    let mut bytes = vec![0u8; usize::try_from(section.len).ok()?];
    read_at(file, section.at, &mut bytes)?;
    Some(bytes)
}

/// `bytes` unzipped as the header's internal compression says, to at most `most`.
fn unzipped(bytes: &[u8], compression: u8, most: usize) -> Option<Vec<u8>> {
    match compression {
        GZIP => gunzip(bytes, most).ok(),
        _ => (bytes.len() <= most).then(|| bytes.to_vec()),
    }
}

/// The entries of a directory, from its bytes: a count, then the entries' tile ids, each from
/// the one before, their runs, their lengths, and their offsets, each one more than it is, or 0
/// for just after the one before. `None` if it unzips past 1 MB, counts more entries than its
/// bytes could hold, or runs out, or a number in it overflows or is more than it may be.
fn read_directory(bytes: &[u8], compression: u8) -> Option<Vec<Entry>> {
    let bytes = unzipped(bytes, compression, MOST_DIRECTORY)?;
    let mut at = 0;
    let count = varint(&bytes, &mut at)?;
    // Each entry takes at least a byte for each of its four numbers.
    if count > (bytes.len() / 4) as u64 {
        return None;
    }
    let mut entries = vec![Entry { tile: 0, offset: 0, length: 0, run: 0 }; count as usize];
    let mut tile = 0u64;
    for entry in &mut entries {
        tile = tile.checked_add(varint(&bytes, &mut at)?)?;
        entry.tile = tile;
    }
    for entry in &mut entries {
        entry.run = u32::try_from(varint(&bytes, &mut at)?).ok()?;
    }
    for entry in &mut entries {
        entry.length = u32::try_from(varint(&bytes, &mut at)?).ok()?;
    }
    for index in 0..entries.len() {
        let written = varint(&bytes, &mut at)?;
        entries[index].offset = match (written, index) {
            (0, 0) => return None,
            (0, _) => entries[index - 1].offset.checked_add(u64::from(entries[index - 1].length))?,
            (written, _) => written - 1,
        };
    }
    Some(entries)
}

/// The attribution the metadata `bytes` give, as [`PackedTiles::attribution`] says.
fn read_attribution(bytes: &[u8], compression: u8) -> Option<String> {
    let bytes = unzipped(bytes, compression, MOST_METADATA)?;
    let metadata: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let written = metadata.get("attribution")?.as_str()?;
    let mut plain = String::new();
    let mut in_tag = false;
    for c in written.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => plain.push(c),
            _ => {}
        }
    }
    let plain = plain.replace("&copy;", "©").replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&");
    let plain: String = plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MOST_ATTRIBUTION).collect();
    let plain = plain.trim_end().to_string();
    (!plain.is_empty()).then_some(plain)
}

/// A tile's bytes as a packed file stores them: gzipped, as they are if they came gzipped. A file
/// whose tiles are all gzipped says so, and is read as such.
pub fn tile_gzipped(bytes: &[u8]) -> io::Result<Vec<u8>> {
    if is_gzip(bytes) { Ok(bytes.to_vec()) } else { gzip(bytes) }
}

/// Writes `tiles` to `out` as a PMTiles file, version 3, with `attribution` in its metadata, and
/// says how many bytes it wrote. The tiles are written clustered, in Hilbert order, the first of
/// any tile given twice kept, and their bytes as given. The directories are gzipped, in leaf
/// directories when the root would end past 16,384 bytes.
pub fn write_pmtiles(tiles: &mut dyn Iterator<Item = (TileId, Vec<u8>)>, attribution: &str, out: &mut dyn Write) -> io::Result<u64> {
    write_with(tiles, attribution, out, None)
}

/// [`write_pmtiles`], always with leaf directories, of `leaf_entries` entries each or more if the
/// root would end past 16,384 bytes: for the tests of reading them.
#[doc(hidden)]
pub fn write_pmtiles_in_leaves(tiles: &mut dyn Iterator<Item = (TileId, Vec<u8>)>, attribution: &str, out: &mut dyn Write, leaf_entries: usize) -> io::Result<u64> {
    write_with(tiles, attribution, out, Some(leaf_entries.max(1)))
}

fn write_with(tiles: &mut dyn Iterator<Item = (TileId, Vec<u8>)>, attribution: &str, out: &mut dyn Write, leaf_entries: Option<usize>) -> io::Result<u64> {
    let mut tiles: Vec<(u64, TileId, Vec<u8>)> = tiles.map(|(id, bytes)| (id.hilbert(), id.wrapped(), bytes)).filter(|(at, ..)| *at != u64::MAX).collect();
    tiles.sort_by_key(|(at, ..)| *at);
    tiles.dedup_by_key(|(at, ..)| *at);
    let mut entries = Vec::with_capacity(tiles.len());
    let mut offset = 0u64;
    for (at, _, bytes) in &tiles {
        let length = u32::try_from(bytes.len()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a tile is over 4 GB"))?;
        entries.push(Entry { tile: *at, offset, length, run: 1 });
        offset += u64::from(length);
    }
    let data_len = offset;

    let room = ROOT_WITHIN as usize - HEADER;
    let whole = gzip(&directory_bytes(&entries))?;
    let (root, leaves) = match leaf_entries {
        None if whole.len() <= room => (whole, Vec::new()),
        _ => {
            let mut size = leaf_entries.unwrap_or(FIRST_LEAF_ENTRIES);
            loop {
                let mut leaves = Vec::new();
                let mut pointers = Vec::new();
                for chunk in entries.chunks(size) {
                    let leaf = gzip(&directory_bytes(chunk))?;
                    pointers.push(Entry { tile: chunk[0].tile, offset: leaves.len() as u64, length: leaf.len() as u32, run: 0 });
                    leaves.extend(leaf);
                }
                let root = gzip(&directory_bytes(&pointers))?;
                if root.len() <= room {
                    break (root, leaves);
                }
                size *= 2;
            }
        }
    };
    let metadata = gzip(serde_json::json!({ "attribution": attribution }).to_string().as_bytes())?;

    let root_at = HEADER as u64;
    let metadata_at = root_at + root.len() as u64;
    let leaves_at = metadata_at + metadata.len() as u64;
    let data_at = leaves_at + leaves.len() as u64;
    let compression = if !tiles.is_empty() && tiles.iter().all(|(_, _, bytes)| is_gzip(bytes)) {
        GZIP
    } else if tiles.iter().all(|(_, _, bytes)| !is_gzip(bytes)) {
        NONE
    } else {
        0
    };
    let mut head = Vec::with_capacity(HEADER);
    head.extend_from_slice(b"PMTiles");
    head.push(3);
    let count = entries.len() as u64;
    for number in [root_at, root.len() as u64, metadata_at, metadata.len() as u64, leaves_at, leaves.len() as u64, data_at, data_len, count, count, count] {
        head.extend_from_slice(&number.to_le_bytes());
    }
    let min_zoom = tiles.iter().map(|(_, id, _)| id.z).min().unwrap_or(0);
    let max_zoom = tiles.iter().map(|(_, id, _)| id.z).max().unwrap_or(0);
    head.extend_from_slice(&[1, GZIP, compression, MVT, min_zoom, max_zoom]);
    let (west, south, east, north) = bounds(tiles.iter().map(|(_, id, _)| *id));
    for degrees in [west, south, east, north] {
        head.extend_from_slice(&e7(degrees).to_le_bytes());
    }
    head.push(min_zoom);
    head.extend_from_slice(&e7((west + east) / 2.0).to_le_bytes());
    head.extend_from_slice(&e7((south + north) / 2.0).to_le_bytes());
    debug_assert_eq!(head.len(), HEADER);

    out.write_all(&head)?;
    out.write_all(&root)?;
    out.write_all(&metadata)?;
    out.write_all(&leaves)?;
    for (_, _, bytes) in &tiles {
        out.write_all(bytes)?;
    }
    Ok(data_at + data_len)
}

/// The bytes of a directory of `entries`, before it's zipped, as [`read_directory`] reads them.
fn directory_bytes(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, entries.len() as u64);
    let mut last = 0;
    for entry in entries {
        put_varint(&mut out, entry.tile - last);
        last = entry.tile;
    }
    for entry in entries {
        put_varint(&mut out, u64::from(entry.run));
    }
    for entry in entries {
        put_varint(&mut out, u64::from(entry.length));
    }
    for (at, entry) in entries.iter().enumerate() {
        let follows = at > 0 && entries[at - 1].offset + u64::from(entries[at - 1].length) == entry.offset;
        put_varint(&mut out, if follows { 0 } else { entry.offset + 1 });
    }
    out
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn gzip(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    encoder.finish()
}

/// Where `tiles` lie, in degrees west, south, east and north: the whole world if there are none.
fn bounds(tiles: impl Iterator<Item = TileId>) -> (f64, f64, f64, f64) {
    let (mut left, mut top, mut right, mut bottom) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for id in tiles {
        let size = MAP_WORLD / f64::from(id.z).exp2();
        left = left.min(f64::from(id.x) * size);
        top = top.min(f64::from(id.y) * size);
        right = right.max(f64::from(id.x + 1) * size);
        bottom = bottom.max(f64::from(id.y + 1) * size);
    }
    if !left.is_finite() {
        (left, top, right, bottom) = (0.0, 0.0, MAP_WORLD, MAP_WORLD);
    }
    let north_west: LonLat = from_world((left, top));
    let south_east: LonLat = from_world((right, bottom));
    // The world's east edge wraps to its west: held at 180.
    let east = if right >= MAP_WORLD { 180.0 } else { south_east.lon };
    (north_west.lon, south_east.lat, east, north_west.lat)
}

fn e7(degrees: f64) -> i32 {
    (degrees * 1e7).round() as i32
}
