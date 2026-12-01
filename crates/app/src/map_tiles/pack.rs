//! *Pack for travel* for a talk's background maps: the tiles each map with a background shows at
//! each of its views, and their ancestors, fetched as one download the person starts, held to
//! OpenFreeMap's offline rule (3,000 tiles and 50 MB), written as the talk's
//! `assets/basemap.pmtiles`. Nothing of the talk changes until every tile is in: the file is
//! written in scratch, then moved into a folder talk, or put into a packed talk through its own
//! way of being written again. Stopped or failed, the talk is as it was.
//!
//! The tiles are stored gzipped, every one, and the file says so: a tile that came gzipped is kept
//! as it came, any other is gzipped.

use std::collections::BTreeSet;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use slides_engine::{
    Basemap, Deck, FileSource, FolderFiles, MAP_ATTRIBUTION, MAP_MOST_TILE_ZOOM, MAP_TILES_FILE, MapOn, MapTiles, MapView, TalkFiles, TileId, TilesBox, open_packed,
    repack_replacing_from, tile_gzipped, tile_zoom, tiles_box, write_pmtiles,
};

use crate::demo::recipe::{STOPPED, Scratch};
use crate::net::NetFailure;
use crate::workspace_view::Meter;

/// The most tiles one pack may fetch: OpenFreeMap's offline rule.
pub const PACK_MOST_TILES: usize = 3_000;
/// The most bytes one pack may fetch: OpenFreeMap's offline rule, 50 MB.
pub const PACK_MOST_BYTES: u64 = 50_000_000;
/// How many tiles are fetched at once: the fetcher's four requests.
const AT_ONCE: usize = super::fetcher::MAP_MOST_REQUESTS;
/// How often the stop is looked at while tiles come.
const TICK: Duration = Duration::from_millis(20);

/// Said, while fetching, once the tiles come to more than 50 MB.
pub const PACK_TOO_LARGE: &str = "The background maps came to more than 50 MB, the most OpenFreeMap allows in one download, so nothing was packed. Give the maps fewer views, or views less far in, then Pack for travel again.";
/// Said when a tile can't be had.
pub const PACK_TILE_FAILED: &str = "Some background tiles couldn't be loaded, so nothing was packed. Check the internet connection, then Pack for travel again.";
/// Said of an untitled talk with a map with a background.
pub const PACK_SAVE_FIRST: &str = "Save this talk first, then Pack for travel.";
/// What the status line says while the tiles come.
pub const PACKING_MAPS: &str = "Packing background maps";

/// Said, before any request, of maps needing more than 3,000 tiles: `count` of them.
pub fn pack_too_many(count: u64) -> String {
    format!(
        "These maps need {} background tiles, more than the 3,000 OpenFreeMap allows in one download, so nothing was packed. Give them fewer views, or views less far in, then Pack for travel again.",
        with_commas(count)
    )
}

/// Said once the maps are packed, `bytes` of them.
pub fn packed_maps(bytes: u64) -> String {
    format!("Packed {} of background maps.", size_words(bytes))
}

/// `bytes` in words: in KB below a megabyte, else in MB, never 0.
fn size_words(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", (bytes.saturating_add(500) / 1_000).max(1))
    } else {
        crate::large_files::megabyte_words(bytes)
    }
}

/// `n` with a comma between each three figures: 3,001.
fn with_commas(n: u64) -> String {
    let figures = n.to_string();
    let mut out = String::new();
    for (at, figure) in figures.chars().enumerate() {
        if at > 0 && (figures.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(figure);
    }
    out
}

/// Where the pack is written: a talk in a folder, or a packed talk's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackPlace {
    Folder(PathBuf),
    Packed(PathBuf),
}

/// The maps with a background on every slide of `deck`, each once.
pub fn background_maps(deck: &mut Deck) -> Vec<MapOn> {
    let mut maps: Vec<MapOn> = Vec::new();
    for index in 0..deck.slide_count() {
        for map in deck.maps(index) {
            if map.on.basemap != Basemap::None && !maps.contains(&map.on) {
                maps.push(map.on);
            }
        }
    }
    maps
}

/// The tiles a pack of `maps` needs: how many, and which, each once, sorted, listed only up to
/// one past [`PACK_MOST_TILES`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needed {
    pub count: u64,
    pub tiles: Vec<TileId>,
}

/// The tiles packing `deck`'s background maps needs, by the rule: sorted and each once. Counting
/// stops one past [`PACK_MOST_TILES`], so a list longer than that is never made.
pub fn tiles_for(deck: &mut Deck) -> Vec<TileId> {
    let maps = background_maps(deck);
    needed(&maps, deck.talk_files()).tiles
}

/// What packing `maps` needs, their data read from `files` for a map whose tag gives no view: so
/// for a thread that can wait. Each view, the start and every `views` item, is seen at a pixel a
/// slide unit, its box grown by half its width and height on each side, at its tile zoom and one
/// either side, held within 0 to 14; and every ancestor of those tiles, down to zoom 0. The count
/// is worked out from the boxes, never by listing them.
pub fn needed(maps: &[MapOn], files: &dyn TalkFiles) -> Needed {
    let boxes = boxes_of(maps, files);
    let count = count_with_ancestors(&boxes);
    let mut tiles = BTreeSet::new();
    'boxes: for tiles_box in &boxes {
        for tile in tiles_box.tiles() {
            let mut at = Some(tile);
            // A tile already listed has its ancestors listed too.
            while let Some(tile) = at.filter(|&tile| tiles.insert(tile)) {
                if tiles.len() > PACK_MOST_TILES {
                    break 'boxes;
                }
                at = tile.parent();
            }
        }
    }
    Needed { count, tiles: tiles.into_iter().collect() }
}

/// The boxes of tiles each view of each of `maps` needs, before their ancestors.
fn boxes_of(maps: &[MapOn], files: &dyn TalkFiles) -> Vec<TilesBox> {
    let mut boxes = Vec::new();
    for on in maps {
        let (w, h) = (f64::from(on.rect.w.max(1.0)), f64::from(on.rect.h.max(1.0)));
        let (w, h) = (if w.is_finite() { w } else { 1.0 }, if h.is_finite() { h } else { 1.0 });
        let start = on.start.unwrap_or_else(|| slides_engine::map_starting_view(on, files));
        for view in std::iter::once(start).chain(on.views.iter().copied()) {
            let view = view.cleaned();
            let zoom = tile_zoom(view.zoom, 1.0);
            for z in zoom.saturating_sub(1)..=(zoom + 1).min(MAP_MOST_TILE_ZOOM) {
                // The same stretch of the world, seen at a whole zoom of `z`: its box as many
                // pixels across as that zoom gives it.
                let grow = (f64::from(z) - view.zoom).exp2();
                let at_z = MapView { zoom: f64::from(z), ..view };
                boxes.push(tiles_box(at_z, 2.0 * w * grow, 2.0 * h * grow, 1.0));
            }
        }
    }
    boxes.sort_by_key(|b| (b.z, b.west, b.east, b.north, b.south));
    boxes.dedup();
    boxes
}

/// A stretch of tiles of one zoom: columns `x0` to before `x1`, within the world, and rows `y0`
/// to before `y1`.
type Span = (u64, u64, u64, u64);

/// How many tiles `boxes` and every ancestor of theirs come to, each once: zoom by zoom, the
/// area of the union of the boxes of that zoom and those of the zooms after it, made coarser.
fn count_with_ancestors(boxes: &[TilesBox]) -> u64 {
    let mut total = 0u64;
    for z in 0..=MAP_MOST_TILE_ZOOM {
        let mut spans: Vec<Span> = boxes
            .iter()
            .filter(|b| b.z >= z)
            .flat_map(|b| spans_of(b).into_iter().map(move |span| coarser(span, b.z - z)))
            .collect();
        spans.sort_unstable();
        spans.dedup();
        total = total.saturating_add(union_area(&spans));
    }
    total
}

/// The box `b` as stretches within the world: two if it goes past its east edge.
fn spans_of(b: &TilesBox) -> Vec<Span> {
    let side = 1u64 << b.z;
    let across = u64::try_from((i128::from(b.east) - i128::from(b.west) + 1).clamp(0, i128::from(side))).unwrap_or(0);
    if across == 0 || b.south < b.north {
        return Vec::new();
    }
    let x0 = b.west.rem_euclid(side as i64) as u64;
    let (y0, y1) = (b.north as u64, b.south as u64 + 1);
    if x0 + across <= side { vec![(x0, x0 + across, y0, y1)] } else { vec![(x0, side, y0, y1), (0, x0 + across - side, y0, y1)] }
}

/// The ancestors `by` zooms out of the tiles of `span`.
fn coarser(span: Span, by: u8) -> Span {
    let (x0, x1, y0, y1) = span;
    (x0 >> by, ((x1 - 1) >> by) + 1, y0 >> by, ((y1 - 1) >> by) + 1)
}

/// How many tiles `spans` cover, each once.
fn union_area(spans: &[Span]) -> u64 {
    let mut xs: Vec<u64> = spans.iter().flat_map(|span| [span.0, span.1]).collect();
    xs.sort_unstable();
    xs.dedup();
    let mut area = 0u64;
    for pair in xs.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let mut rows: Vec<(u64, u64)> = spans.iter().filter(|span| span.0 <= a && b <= span.1).map(|span| (span.2, span.3)).collect();
        rows.sort_unstable();
        let mut covered = 0u64;
        let mut reached = 0u64;
        for (from, to) in rows {
            let from = from.max(reached);
            if to > from {
                covered += to - from;
                reached = to;
            }
        }
        area = area.saturating_add((b - a).saturating_mul(covered));
    }
    area
}

/// Fetches `tiles`, at most [`PACK_MOST_TILES`], at most four at once, the cache's reused, and
/// writes them into the talk at `into` as `assets/basemap.pmtiles`, in place of one it had; says
/// how many bytes the file is. Stops within moments of the meter's stop, at more than 50 MB, or
/// at a tile that can't be had, leaving the talk as it was.
pub fn pack_tiles(tiles: &[TileId], into: PackPlace, meter: &Meter) -> Result<u64, String> {
    pack_tiles_holding(tiles, into, meter, None)
}

/// [`pack_tiles`], letting go of the talk's packed file held open by `held`, the talk's tiles,
/// while the file is replaced, and opening it again after, so that what's drawn reads the new one.
pub fn pack_tiles_holding(tiles: &[TileId], into: PackPlace, meter: &Meter, held: Option<&MapTiles>) -> Result<u64, String> {
    if tiles.len() > PACK_MOST_TILES {
        return Err(pack_too_many(tiles.len() as u64));
    }
    let fetched = fetch_all(tiles, meter)?;
    let scratch = Scratch::make().ok_or_else(|| couldnt_write("there's no room for them"))?;
    let part = scratch.path().join("basemap.pmtiles");
    let written = write_part(&part, fetched)?;
    if meter.stop().load(Ordering::SeqCst) {
        return Err(STOPPED.to_string());
    }
    let set = held.and_then(|held| held.get().cloned());
    match into {
        PackPlace::Folder(folder) => {
            let assets = folder.join("assets");
            check_no_links(&assets)?;
            match std::fs::symlink_metadata(&assets) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&assets).map_err(|e| couldnt_write(&e.to_string()))?,
                _ => {}
            }
            // Looked at again right before anything is put there: the folder may have changed.
            check_no_links(&assets)?;
            if let Some(set) = &set {
                set.let_go_of_pack();
            }
            let moved = crate::demo::jobs::move_into(&part, &assets, "basemap.pmtiles");
            if let Some(set) = &set {
                set.reopen_pack(&FolderFiles::new(folder.clone()));
            }
            moved.map_err(|e| couldnt_write(&e.to_string()))?;
        }
        PackPlace::Packed(sptx) => {
            let failed = |e: slides_engine::PackError| format!("The background maps couldn't be put in the talk: {e}.");
            let slides = open_packed(&sptx).and_then(|files| files.slides()).map_err(failed)?;
            let extra = vec![(MAP_TILES_FILE.to_string(), FileSource::At(part.clone()))];
            meter.say("putting them in the talk");
            if let Some(set) = &set {
                set.let_go_of_pack();
            }
            let repacked = repack_replacing_from(&sptx, &sptx, &slides, env!("CARGO_PKG_VERSION"), &[MAP_TILES_FILE], &extra, &|done, total| meter.tell(done, total), meter.stop());
            if let Some(set) = &set
                && let Ok(files) = open_packed(&sptx)
            {
                set.reopen_pack(&files);
            }
            repacked.map_err(|e| if meter.stop().load(Ordering::SeqCst) { STOPPED.to_string() } else { failed(e) })?;
        }
    }
    Ok(written)
}

fn couldnt_write(why: &str) -> String {
    format!("The background maps couldn't be written: {}.", why.trim_end_matches('.'))
}

/// Refuses an `assets` folder that is a link or not a folder, or a packed file in it that is a
/// link or not a file: a pack never writes through a link.
fn check_no_links(assets: &Path) -> Result<(), String> {
    let refused = || couldnt_write("assets/ or assets/basemap.pmtiles is a link");
    match std::fs::symlink_metadata(assets) {
        Ok(there) if there.file_type().is_symlink() || !there.is_dir() => return Err(refused()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(couldnt_write(&e.to_string())),
    }
    match std::fs::symlink_metadata(assets.join("basemap.pmtiles")) {
        Ok(there) if there.file_type().is_symlink() || !there.is_file() => Err(refused()),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(couldnt_write(&e.to_string())),
    }
}

/// Writes `fetched` into the new file `part` as a PMTiles file, every tile gzipped, and says how
/// long it is.
fn write_part(part: &Path, fetched: Vec<(TileId, Vec<u8>)>) -> Result<u64, String> {
    let wrote = |e: std::io::Error| couldnt_write(&e.to_string());
    let mut zipped = Vec::with_capacity(fetched.len());
    for (id, bytes) in fetched {
        zipped.push((id, tile_gzipped(&bytes).map_err(wrote)?));
    }
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(part).map_err(wrote)?;
    let mut out = BufWriter::new(file);
    let written = write_pmtiles(&mut zipped.into_iter(), MAP_ATTRIBUTION, &mut out).map_err(wrote)?;
    let file = out.into_inner().map_err(|e| wrote(e.into_error()))?;
    file.sync_all().map_err(wrote)?;
    Ok(written)
}

/// Every one of `tiles`, fetched by four threads of their own, each through the fetcher, which
/// looks in the cache first. Returns within moments of the meter's stop, of more than 50 MB, or
/// of a tile that can't be had: the threads are told to stop, and a request still open ends on
/// its own, its tile kept in the cache only.
fn fetch_all(tiles: &[TileId], meter: &Meter) -> Result<Vec<(TileId, Vec<u8>)>, String> {
    if tiles.is_empty() {
        return Ok(Vec::new());
    }
    let fetch = super::pack_fetch().ok_or_else(|| PACK_TILE_FAILED.to_string())?;
    let tiles: Arc<Vec<TileId>> = Arc::new(tiles.to_vec());
    let next = Arc::new(AtomicUsize::new(0));
    let quit = Arc::new(AtomicBool::new(false));
    let (sender, came) = mpsc::channel::<(usize, Result<Vec<u8>, NetFailure>)>();
    let mut started = 0;
    for n in 0..AT_ONCE.min(tiles.len()) {
        let (tiles, next, quit, sender, fetch) = (tiles.clone(), next.clone(), quit.clone(), sender.clone(), fetch.clone());
        let thread = std::thread::Builder::new().name(format!("map-pack-{n}")).spawn(move || {
            loop {
                let at = next.fetch_add(1, Ordering::SeqCst);
                if at >= tiles.len() || quit.load(Ordering::SeqCst) {
                    break;
                }
                if sender.send((at, fetch(tiles[at], &quit))).is_err() {
                    break;
                }
            }
        });
        if thread.is_ok() {
            started += 1;
        }
    }
    drop(sender);
    let stop_all = || quit.store(true, Ordering::SeqCst);
    if started == 0 {
        return Err(PACK_TILE_FAILED.to_string());
    }
    let mut got: Vec<Option<Vec<u8>>> = vec![None; tiles.len()];
    let (mut done, mut bytes) = (0usize, 0u64);
    meter.say(format!("0 of {} tiles", tiles.len()));
    while done < tiles.len() {
        if meter.stop().load(Ordering::SeqCst) {
            stop_all();
            return Err(STOPPED.to_string());
        }
        match came.recv_timeout(TICK) {
            Ok((at, Ok(tile))) => {
                bytes = bytes.saturating_add(tile.len() as u64);
                if bytes > PACK_MOST_BYTES {
                    stop_all();
                    return Err(PACK_TOO_LARGE.to_string());
                }
                if got[at].replace(tile).is_none() {
                    done += 1;
                }
                meter.tell(done as u64, tiles.len() as u64);
                meter.say(format!("{done} of {} tiles", tiles.len()));
            }
            Ok((_, Err(NetFailure::Cancelled))) if meter.stop().load(Ordering::SeqCst) => {
                stop_all();
                return Err(STOPPED.to_string());
            }
            Ok((_, Err(_))) => {
                stop_all();
                return Err(PACK_TILE_FAILED.to_string());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // Every thread has ended, and not every tile came.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                stop_all();
                return Err(if meter.stop().load(Ordering::SeqCst) { STOPPED } else { PACK_TILE_FAILED }.to_string());
            }
        }
    }
    Ok(tiles.iter().zip(got).filter_map(|(&id, tile)| Some((id, tile?))).collect())
}
