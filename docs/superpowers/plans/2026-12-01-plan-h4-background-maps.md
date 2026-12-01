# Plan H4: The background map — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A `<Map>` with `basemap="streets"`, `"light"` or `"dark"` draws a background map under the talk's own data, from vector tiles in the OpenMapTiles scheme, in our own three styles, with labels and the attribution. The tiles come from a packed file in the talk first, then the app's cache, then OpenFreeMap online, but online only for a talk whose map says `online="true"` and which the person has allowed. *Pack for travel* saves the tiles the talk's maps need into `assets/basemap.pmtiles`. Exports keep the background and its attribution.

This is the second of three map plans. H3 drew the talk's own data on a plain ground. **H5** adds 3D (tilt, raised buildings, and this background laid flat under them).

**Architecture:**
- **The engine reads and draws tiles, and never goes online.** New files in `crates/engine/src/maps/`:
  - `mvt.rs`: our own Mapbox Vector Tile reader;
  - `pmtiles.rs`: our own PMTiles v3 reader and writer;
  - `tiles.rs`: tile ids, which tiles a view needs, the decoded-tile memory cache, and the hook through which the app's disk cache is read;
  - `basemap.rs`: the three styles, drawing the tiles, their labels, and the attribution.
- **The background is drawn into the same pixmap, under the data.** `draw_map` gains the background through `MapLook`. Each band fills the tiles' shapes, then the data's marks, as now. A missing tile is drawn from its nearest ancestor that is at hand.
- **The app fetches.** New module `crates/app/src/map_tiles/`:
  - `source.rs`: the TileJSON and the tile address;
  - `cache.rs`: the disk cache;
  - `fetcher.rs`: at most 4 requests at once;
  - `permission.rs`: the yes, kept by the app;
  - `ask.rs`: the question;
  - `pack.rs`: *Pack for travel*'s share.

  The careful HTTP that the add-on download uses moves into `crates/app/src/net.rs`, where the add-on download and the tile fetcher share it.
- **Who asks for tiles.** The slide canvas decides which tiles a map on screen needs, through the engine's `tiles_seen`. It asks the fetcher for them only when the talk has the yes and the map says `online="true"`. When a tile arrives, the engine's tile generation goes up, and the live map and the editor's still are drawn again.

**Tech Stack:**
- Rust 1.98, GPUI through gpui-kit 0.9.0, tiny-skia 0.11.4, cosmic-text 0.19.
- `ureq =3.5.2` (present already).
- `flate2 =1.1.11` (in the lock already, built for `zip`) as a direct engine dependency, for gzip in tiles and PMTiles directories. It must appear in the NOTICES walk.
- No `pmtiles`, `mvt-reader`, `geozero` or `prost` crate. My call: the `pmtiles` crate has a breaking release every few weeks (0.24 to 0.28 in two months), pulls in `zlib-rs` and `fast_hilbert`, and our tile files come from talks, which are untrusted and need our own hard limits. The MVT format and the PMTiles v3 format are each a few hundred lines to read.

**Spec:** `docs/superpowers/specs/2026-11-25-live-demos-design.md`, project 3 ("Maps"), the section "The background map (owner's 'both')", with the network rule in "Constraints", and "Exports". The builder's choices left by the spec (the tile source, the crates, the look of the three styles) are made here.

## Global Constraints

- **The source** (my call, checked on 2026-12-01 against openfreemap.org, its terms and quick start):
  - The source is OpenFreeMap, with the OpenMapTiles scheme, no key, and commercial use allowed.
  - Its TileJSON is `https://tiles.openfreemap.org/planet`, read at most 64 KB.
  - The tile template it gives must start with `https://tiles.openfreemap.org/` and hold `{z}`, `{x}` and `{y}`. Its path segment before `/{z}` is the source's **version**, which keys the disk cache. Otherwise the TileJSON is refused, and the last template kept in the cache folder's `source.json` is used.
  - Zoom levels go from 0 to 14. Above 14, tiles of zoom 14 are drawn larger.
  - Requests carry `User-Agent: stagepack-studio/<version>` and nothing personal. They send no `Accept-Encoding`. A tile that comes gzipped anyway (`1f 8b`) is unzipped.
  - At most **4 requests at once**, for every purpose.
  - *Pack for travel* is one download, started by the person. It is held to OpenFreeMap's offline rule: at most **3,000 tiles and 50 MB**.
  - The attribution, drawn exactly so: *OpenFreeMap © OpenMapTiles Data from OpenStreetMap*.
- **The tag.**
  - `basemap` keeps `streets`, `light`, `dark` and `none`, with `none` the default as in H3.
  - `online` defaults to `false`.
  - H3's notice `MAP_BASEMAP_LATER` goes. A background is now drawn, so a map has no notice for having one.
  - *Insert → Map* and a dropped map file write `basemap="light" online="true"` (my call: light is the quietest under data, and the owner sees all three at the look check), and ask the question if the talk has no answer yet.
- **Where tiles come from, in order:**
  1. the talk's `assets/basemap.pmtiles`;
  2. the decoded tiles in memory;
  3. the disk cache, for the current version;
  4. online, only if the map says `online="true"`, the talk has the yes, and the map is on screen.

  This file is one per talk, for all its maps (my call: one download, shared tiles, one limit). The spec's `assets/<map>.pmtiles` names a file per map. It's the owner's to overrule at review.
- **The tile zoom.** A view at zoom *z*, drawn at *s* pixels per slide unit, uses tiles of zoom `clamp(round(z + log2(s)), 0, 14)`.
  - A missing tile is drawn from its nearest ancestor at hand, up to 6 levels up, clipped to its own square.
  - Tiles wrap in x.
- **The yes** (spec, my calls marked):
  - The question is *Load background maps from OpenFreeMap?*, with the line *While this talk's maps are on screen, the app fetches map tiles from tiles.openfreemap.org. Nothing of the talk is sent.*
  - The buttons are *Allow* and *Not now*. *Not now* has the keyboard, and Escape and Enter choose it.
  - For a folder talk, *Allow* is remembered for that folder in the app's data folder, in `map-permissions.json`, never in the talk. For a packed or untitled talk, it lasts for that talk in that window.
  - *Not now* lasts for that talk in that window.
  - It is asked in the editor only: when a map with a background and `online="true"` is first on screen, on *Insert → Map*, on a dropped map file, and on *Pack for travel*.
  - My call: **it is never asked in the show.** A show without the yes uses the pack and the cache only.
- **Notes in the editor**, on the selected map's line in the editor bar as H3's layer problems are. They are not on the slide:
  - *Background maps aren't loaded for this talk, so this map is blank where its background isn't packed.* This comes with a button *Load background maps* (`MAP_LOAD_TILES_ID`), which asks again.
  - *This map doesn't load its background online, so it's blank where it isn't packed. Set online to true to load it.*
  - *Background maps can't be reached right now, so parts of this map are blank.*
  - *This map's background comes from the internet. Pack for travel to take it along.*
- **`check`** (the AI tool's, and *Check*): a map with a background whose starting view's tiles aren't all in `assets/basemap.pmtiles` gives *This map's background isn't packed, so the show needs the internet for it. Pack for travel to take it along.*
- **Packed files.** `.pmtiles` joins `LARGE_KINDS`, so a packed talk stores it as it is and reads it in place.
  - It is a new `FileKind::MapTiles` in `assets/`, of at most **512 MB**.
  - The sentences:
    - *assets/basemap.pmtiles is larger than 512 MB, so it's left out.*
    - *assets/basemap.pmtiles can't be read as packed background maps, so it's left out.*
  - Its metadata's `attribution`, stripped of tags and cut to 120 characters, is drawn in place of the default when there is one.
- **Reading limits** (my calls):
  - Header, magic `PMTiles`, version 3, and tile type 1 (MVT) only.
  - Root directory within the first 16,384 bytes. A leaf directory at most 1 MB unzipped. At most 4 levels of directories.
  - A tile at most 2 MB as stored and 8 MB unzipped.
  - An MVT tile at most 64 layers, 100,000 features and 200,000 vertices.
  - Decoded tiles in memory at most **96 MB** (`MAP_TILE_MEMORY`), least recently used dropped first.
  - The disk cache at most **512 MB**, other versions dropped first, then the least recently used.
- **Pack for travel.**
  - *Pack for travel* is on whenever the talk has a recipe **or** a map with a background. It packs the maps first, then the demo, and says both.
  - The tiles are those of each such map's views: the start and every `views` item.
    - Each view is drawn at *s* = 1, with its box grown by half its width and height on each side.
    - The tile zooms are that view's tile zoom −1 to +1, clamped to 0..14, and every ancestor of those tiles down to zoom 0.
  - The sentences:
    - Before any request: *These maps need {n} background tiles, more than the 3,000 OpenFreeMap allows in one download, so nothing was packed. Give them fewer views, or views less far in, then Pack for travel again.*
    - While fetching, past 50 MB: *The background maps came to more than 50 MB, the most OpenFreeMap allows in one download, so nothing was packed. Give the maps fewer views, or views less far in, then Pack for travel again.*
    - A tile that fails: *Some background tiles couldn't be loaded, so nothing was packed. Check the internet connection, then Pack for travel again.*
    - An untitled talk: *Save this talk first, then Pack for travel.*
    - Done: *Packed {size} of background maps.*
  - Cancel and failure leave the talk as it was. The file is written to scratch and moved, or repacked with `repack_replacing_from`.
- **Drawing** (my calls, shown at the look check):
  - **Layer order:**
    1. `water`;
    2. `landcover`, `landuse` and `park`;
    3. `waterway`;
    4. `building`, from zoom 14;
    5. `transportation`, by class, with widths growing with zoom;
    6. `boundary`, admin_level ≤ 4;
    7. the background's labels;
    8. then the data and its labels, as H3.
  - **Labels:**
    - They come from `place`, `water_name` and `transportation_name`.
    - A road name lies along the longest straight run of its line that fits it, turned to read upright.
    - A name is `name:latin`, else `name`, cut to 40 characters.
    - At most 200 background labels a frame. The data's labels are placed first, and background labels never overlap them.
  - **The attribution** sits bottom-right in the box, 6 units in, at 13 units, in the text colour at 70 % on the background at 80 %. It is drawn whenever a map has a background, tiles or not, so it's in every still and export.
- **The network rule** (spec): nothing goes online but tiles, only with the yes, only for an online map on screen in the editor or the show, and the packing download. Opening a talk, exporting, `check`, stills of slides not on screen, and the show without the yes send nothing.
  - A tile that fails isn't asked for again for 60 s.
  - The queue keeps the 256 newest requests, the newest first.
- **Performance** (my call, a release timing test): a 1920×1080 frame of a `streets` background at zoom 14 over the fixture tiles, with the example's data, has a median of at most 16 ms at 4 threads. A tile is projected once when it's decoded, never per frame.
- **Rules (as H3):**
  - No real decks, clients or organisations. The fixture tiles are of a real public place (Bergen's harbour), and their attribution goes with them.
  - Stage by name, never `git add -A`. Never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`.
  - Use `scripts/cargo-safe.sh`. Never `cargo fmt`, never `pkill`, and never the GUI on the real display.
  - Never touch `~/.local/share/stagepack-studio`, `~/.cache/stagepack-studio`, `~/Documents`, or the real `~/.local/bin` or `~/.local/lib`. Tests set the cache and data folders to scratch folders. Never run the real `docker`.
  - No git stash, reset or restore. No GitHub Actions.
  - The commit trailer is `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
  - **Tests never reach the internet.** Every network test uses the loopback server in `crates/app/tests/support/server.rs`.

## Review Focus

1. **A hostile packed file or tile.** This covers:
   - a PMTiles whose directory points into itself or past the file's end;
   - offsets that overflow;
   - a gzip bomb as a tile or a directory;
   - an MVT with a command count of 2³²;
   - a feature with no geometry;
   - a layer with an extent of 0.

   Each is refused or skipped in one sentence, or drawn blank, never panics, and stops at the limit. Task 1 pins this, with a proptest over random bytes for both readers.
2. **The network rule leaks.** These must send nothing:
   - a stranger's folder talk with `online="true"`, opened, shown and exported;
   - *Not now*;
   - the show without the yes;
   - `check`.

   A redirect to another host, or a host that resolves to a private address, is refused. Tasks 3 and 4 pin this by counting requests at the loopback server.
3. **No network at the venue.**
   - With the source unreachable, panning stays responsive and frames are never waited for.
   - Failed tiles are not asked for again within 60 s.
   - The pack is used first.
   - Missing areas show the nearest ancestor, else the ground.

   Tasks 3 and 4 pin this.
4. **A pack that half-happens.**
   - Cancel mid-fetch, a 3,001-tile pack, a pack crossing 50 MB, and a failing tile each leave the talk's files byte-for-byte as they were.
   - A 3,001-tile pack sends no request at all.

   Task 5 pins this, for a folder talk and a packed talk.
5. **Memory over a long show.**
   - Decoded tiles stay within 96 MB after panning across 1,000 tiles.
   - The disk cache stays within 512 MB.
   - Retired frames are dropped as in H3.

   Tasks 1, 3 and 4 pin this.

---

### Task 1: Reading tiles: MVT, PMTiles, and the tile cache

**Files:**
- Create: `crates/engine/src/maps/mvt.rs`, `crates/engine/src/maps/pmtiles.rs`, `crates/engine/src/maps/tiles.rs`
- Modify:
  - `crates/engine/src/maps/mod.rs` and `crates/engine/src/lib.rs` (exports);
  - `crates/engine/Cargo.toml` (`flate2 = "=1.1.11"`, with a comment that `zip` builds it already);
  - `crates/engine/src/files.rs` (`LARGE_KINDS` gains `pmtiles`);
  - `crates/app/src/added_files.rs` (`FileKind::MapTiles`, `.pmtiles`, at most 512 MB, checked by its header);
  - the NOTICES walk's expectations.
- Test: `crates/engine/tests/map_tiles.rs`, `crates/app/tests/added_files.rs`

**Interfaces:**
- **Produces:**
  - `pub struct TileId { pub z: u8, pub x: u32, pub y: u32 }`, with `parent()`, `children()`, `wrapped()`, and `hilbert() -> u64` / `from_hilbert(u64)` (the PMTiles id);
  - `pub struct VectorTile { pub layers: Vec<TileLayer> }`;
  - `pub struct TileLayer { pub name: String, pub features: Vec<TileFeature> }`;
  - `pub struct TileFeature { pub shape: TileShape, pub fields: Vec<(String, TileValue)> }`.
    - `TileShape` holds world-unit coordinates, projected once from the tile's extent.
    - `TileValue` is text, number or bool.
  - `pub fn read_tile(bytes: &[u8], id: TileId) -> Result<VectorTile, TileUnread>`, which unzips gzip within the limits;
  - `pub struct PackedTiles`, with:
    - `PackedTiles::open(files: &dyn TalkFiles, path: &str) -> Result<PackedTiles, String>`, giving the sentences in Global Constraints;
    - `.tile(id) -> Option<Vec<u8>>`;
    - `.attribution() -> Option<String>`;
    - `.covers(id) -> bool`;
  - `pub fn write_pmtiles(tiles: &mut dyn Iterator<Item = (TileId, Vec<u8>)>, attribution: &str, out: &mut dyn Write) -> io::Result<u64>`. It writes clustered, with tiles sorted by Hilbert id, gzipped directories, and leaf directories when the root would pass 16,384 bytes.
  - `pub trait TileCache: Send + Sync { fn cached(&self, id: TileId) -> Option<Vec<u8>>; }`, with `pub fn set_tile_cache(cache: Arc<dyn TileCache>)`;
  - `pub fn tiles_changed() -> u64` and `pub fn note_tiles_arrived()`;
  - `pub struct TileSet`, the packed file, the global cache and the memory cache together, with:
    - `TileSet::for_talk(files: &dyn TalkFiles) -> (Arc<TileSet>, Vec<String>)`, giving its notices;
    - `.get(id) -> Got` with `enum Got { Here(Arc<VectorTile>), Missing }`, never blocking on the network;
  - `pub fn tiles_seen(view: MapView, w: u32, h: u32, scale: f32) -> Vec<TileId>`;
  - `pub const MAP_TILE_MEMORY: usize = 96 << 20`, `MAP_MOST_TILES_FILE: u64 = 512 << 20`, and `MAP_TILES_FILE = "assets/basemap.pmtiles"`.
- **Consumes:** H3's `MapView`, `to_world`, `MAP_WORLD`, and `TalkFiles::open`/`len`.

- [ ] **Step 1: Write the failing tests.** In `map_tiles.rs`:
  - `a_tile_reads_its_layers_features_and_fields`, from a tile made by a small test-only MVT writer in the test file;
  - `geometry_commands_move_line_and_close_into_world_units`;
  - `a_gzipped_tile_is_unzipped_and_a_gzip_bomb_is_refused`;
  - `a_command_count_of_two_to_the_32_is_refused_not_looped`;
  - `a_tile_past_200000_vertices_is_refused`;
  - `pmtiles_round_trips_300_tiles_with_leaf_directories`;
  - `pmtiles_with_a_directory_pointing_into_itself_or_past_the_end_is_refused`;
  - `a_pmtiles_over_512_mb_is_left_out_before_it_is_read` (a `TalkFiles` stand-in whose `open` panics);
  - `hilbert_ids_match_the_spec_for_zooms_0_to_3`, with z0 id 0, z1 ids 1–4, and the spec's examples;
  - `tiles_seen_uses_the_rounded_zoom_and_wraps_x`;
  - `tiles_seen_clamps_to_14_above_it`;
  - `decoded_tiles_stay_within_96_mb_across_1000_tiles`;
  - `the_packed_file_comes_before_the_cache`;
  - `proptest_random_bytes_never_panic_either_reader` (256 cases each, up to 8 KB).

  In `added_files.rs`: `a_pmtiles_is_added_as_map_tiles` and `a_pmtiles_over_512_mb_is_not_added`.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p slides-engine --test map_tiles` and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test added_files`. Expected: they fail to compile.
- [ ] **Step 3: Implement it.**
  - The MVT reader is a protobuf reader over a byte slice, with varint and zigzag, and with every length checked against what is left.
  - Coordinates go from tile extent to world units once, in `read_tile`.
  - The memory cache counts each tile's bytes as its vertices × 16 plus its fields' text.
- [ ] **Step 4:** Run the two commands, `scripts/cargo-safe.sh test -p slides-engine`, `scripts/cargo-safe.sh test -p xtask --test xtask` (NOTICES), and `scripts/cargo-safe.sh clippy -p slides-engine -p stagepack-studio --all-targets -- -D warnings`. Expected: they pass.
- [ ] **Step 5:** Commit.

### Task 2: Drawing the background, then the look check

**Files:**
- Create:
  - `crates/engine/src/maps/basemap.rs`;
  - `crates/engine/tests/fixtures/basemap/harbour.pmtiles` with a `README.md` giving its source, date and attribution;
  - `scripts/fetch-basemap-fixture.sh`, which the controller runs once, with the user agent, at most 60 tiles;
  - `docs/checks/plan-h4-look/`.
- Modify:
  - `crates/engine/src/maps/draw.rs` (`MapLook` gains `pub ground: Option<Ground<'a>>` with `pub struct Ground<'a> { pub basemap: Basemap, pub tiles: &'a TileSet }`; the bands fill the tiles' shapes before the data's marks; data labels then background labels share one collision set; the attribution goes last);
  - `crates/engine/src/maps/mod.rs` (`MAP_BASEMAP_LATER` and its notice go);
  - `crates/engine/src/pictures.rs` (`MapStillJob` takes the talk's `TileSet`, and its cache key includes `tiles_changed()` for a map with a background);
  - every `MapLook` literal the compiler names.
- Test: `crates/engine/tests/map_basemap.rs`, the goldens `map-streets.png`, `map-light.png` and `map-dark-basemap.png` in the existing golden setup, and `crates/app/tests/basemap_timing.rs` ("timing; run in release", added to `release_tests()` in `scripts/test-all.sh`)

**Interfaces:**
- **Produces:**
  - `pub struct BasemapStyle`;
  - `pub fn basemap_style(basemap: Basemap, theme: &Theme) -> Option<BasemapStyle>`, which gives `None` for `none`;
  - `pub const MAP_ATTRIBUTION: &str = "OpenFreeMap © OpenMapTiles Data from OpenStreetMap"`;
  - `Ground` as above.
- **Consumes:** Task 1's `TileSet`, `tiles_seen` and `VectorTile`, and H3's `fill_bands`, `placed_labels` and the label halo.

- [ ] **Step 1: The fixture.** The controller runs `scripts/fetch-basemap-fixture.sh`. It reads the TileJSON, then fetches the tiles around 60.3965 N 5.3180 E at zooms 0–14, ancestors only below 12, at most 60 tiles, through `curl` with `--user-agent stagepack-studio/<version>-fixture`. Then a small test-only binary path (`write_pmtiles`) writes them to `harbour.pmtiles`, which must be at most 4 MB. This is the only time the plan goes online, and it's done by the controller, not a test.
- [ ] **Step 2: Write the failing tests** in `map_basemap.rs`:
  - `none_draws_the_plain_ground_and_no_attribution`;
  - `each_style_draws_water_under_roads_under_data`, sampling pixels at known places in the fixture;
  - `a_missing_tile_is_drawn_from_its_ancestor_clipped_to_its_square`;
  - `with_no_tiles_at_all_the_ground_and_the_attribution_are_drawn`;
  - `zoom_above_14_draws_zoom_14_tiles_larger`;
  - `background_labels_never_overlap_data_labels_and_stop_at_200`;
  - `a_road_name_lies_along_its_line_and_reads_upright`;
  - `names_prefer_name_latin_and_are_cut_to_40`;
  - `the_attribution_is_bottom_right_in_every_still`;
  - `a_packed_files_attribution_replaces_the_default_stripped_and_cut`;
  - `the_still_is_drawn_again_when_tiles_arrive`;
  - `turned_maps_turn_the_background_with_the_data`;
  - the three goldens.

  In `basemap_timing.rs`: `a_streets_frame_at_1080p_draws_within_16_ms_at_4_threads`.
- [ ] **Step 3:** Run `scripts/cargo-safe.sh test -p slides-engine --test map_basemap`. Expected: it fails.
- [ ] **Step 4: Implement it.**
  - Shapes of each tile are clipped to the tile's square plus 1 pixel, so neighbours meet without seams.
  - Polygons fill even-odd and lines use round joins, as H3.
  - Road widths and colours by class and zoom are in one table in `basemap.rs`.
  - A test regenerates the look pictures when `STUDIO_WRITE_LOOK=1` is set. They all use the fixture tiles and the `fixtures/map`-like data over them:
    - `streets.png`, `light.png` and `dark.png`, each at zoom 14 with data on top;
    - `zoomed-out.png` at zoom 11;
    - `missing.png`, with half its tiles missing.
- [ ] **Step 5:** Run the command, the whole `scripts/cargo-safe.sh test -p slides-engine` (the H3 goldens must be unchanged, as `none` draws as before), the release timing test (`scripts/cargo-safe.sh test --release -p stagepack-studio --features test-hooks --test basemap_timing`), and clippy. Expected: they pass.
- [ ] **Step 6:** Commit, with the pictures.
- [ ] **Step 7: The owner's look check (stop here).** The controller shows the five pictures and waits for approval, or for changes to the three styles' colours, road widths, label sizes and the attribution's place. Changes are made in this task, with the goldens, before Task 3. The answer goes in the ledger and in `docs/checks/plan-h4.md`.

### Task 3: Fetching tiles: the shared careful HTTP, the source, the cache

**Files:**
- Create:
  - `crates/app/src/net.rs`: the global-addresses-only resolver, the https-only agent, the redirect and size and time caps, and the request counter, moved from `addons/fetch.rs`;
  - `crates/app/src/map_tiles/mod.rs`, `source.rs`, `cache.rs`, `fetcher.rs`.
- Modify: `crates/app/src/addons/fetch.rs` (uses `net`, its sentences unchanged), `crates/app/src/lib.rs`.
- Test: `crates/app/tests/map_fetch.rs`, plus `crates/app/tests/addon_fetch.rs` unchanged and passing

**Interfaces:**
- **Produces:**
  - `net::get_capped(url: &str, cap: u64, time: Duration, accept: &str, stop: &AtomicBool) -> Result<Vec<u8>, NetFailure>`, with `enum NetFailure { Unreachable, TooSlow, TooLarge, Status(u16), Refused, Cancelled }`;
  - `net::requests_for_test() -> usize`, which counts every request. `addons::fetch::requests_for_test` is kept as an alias.
  - `map_tiles::source::TileSource { template: String, version: String }`, with:
    - `TileSource::get(stop) -> Result<TileSource, NetFailure>`;
    - the test hook `set_tile_source_for_test(tilejson_url)`, loopback only, as the add-on's hook;
  - `map_tiles::cache::DiskCache`, with:
    - `DiskCache::app()`, under `dirs::cache_dir()/stagepack-studio/map-tiles/<version>/<z>/<x>/<y>.mvt`;
    - `DiskCache::in_folder(path, limit)` for tests;
    - `impl slides_engine::TileCache`;
    - `.put(id, bytes)`, written atomically;
  - `map_tiles::fetcher::Fetcher`, global, with:
    - `Fetcher::want(&self, tiles: &[TileId])`;
    - `.unreachable() -> bool`, true after 3 failures in a row until one works;
    - `.wait_idle_for_tests()`.
- **Consumes:** Task 1's `TileId`, `TileCache`, `set_tile_cache` and `note_tiles_arrived`.

- [ ] **Step 1: Write the failing tests** in `map_fetch.rs`. Each test uses the loopback server, serving a TileJSON and the fixture's tiles:
  - `the_tilejson_gives_the_template_and_version`;
  - `a_template_on_another_host_is_refused_and_the_kept_one_used`;
  - `wanted_tiles_arrive_in_the_cache_and_bump_the_generation`;
  - `at_most_4_requests_are_open_at_once` (the server counts concurrent connections);
  - `the_newest_requests_go_first_and_the_queue_keeps_256`;
  - `a_failed_tile_is_not_asked_again_within_60_s` (with a test clock);
  - `a_redirect_to_another_host_and_a_private_address_are_refused`;
  - `a_tile_over_2_mb_is_refused`;
  - `the_disk_cache_drops_other_versions_then_the_oldest_past_its_limit`;
  - `requests_carry_only_user_agent_and_accept`;
  - `three_failures_in_a_row_say_unreachable_until_one_works`.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test map_fetch`. Expected: it fails.
- [ ] **Step 3: Implement it.** The fetcher keeps 4 worker threads, started on first use. Each thread looks in the cache, then fetches, then puts, then calls `note_tiles_arrived()`. A tile in the cache is never fetched.
- [ ] **Step 4:** Run it, `--test addon_fetch` and `--test addon_install` if present (unchanged), and clippy. Expected: they pass.
- [ ] **Step 5:** Commit.

### Task 4: The yes, and the background live in the editor and the show

**Files:**
- Create: `crates/app/src/map_tiles/permission.rs` (`TilePermissions`, in the shape of `permissions.rs`) and `crates/app/src/map_tiles/ask.rs` (the dialog, in the look of `demo/ask.rs`)
- Modify:
  - `crates/app/src/map_view.rs` (`LoadedMap` holds the talk's `Arc<TileSet>`; the runner draws with `Ground`, and draws again when `tiles_changed()` moves while it's on screen);
  - `crates/app/src/slide_canvas.rs` (wants the tiles of each map on screen when allowed, and, while tiles are wanted, wakes every 100 ms to see if they came);
  - `crates/app/src/present_view.rs` (the show passes the window's answer and never asks);
  - `crates/app/src/workspace_view.rs` and `slide_editor/render.rs` (the answer per talk and window, the question, the editor notes and `MAP_LOAD_TILES_ID`);
  - `crates/app/src/document/inserting.rs` and `workspace_view/inserting.rs` (writes `basemap="light" online="true"`, then asks);
  - `crates/app/src/ai_tool/check.rs` and `crates/engine/src/deck.rs` (the not-packed sentence).
- Test: `crates/app/tests/ui_basemap.rs`, and `crates/app/tests/ui_map_editor.rs` updated for the insert

**Interfaces:**
- **Produces:**
  - `enum TilesAnswer { Unasked, Allowed, NotNow }`;
  - `TilePermissions::load(file)`, `.allowed(folder) -> bool` and `.allow(folder) -> io::Result<()>`;
  - the ids `MAP_TILES_ASK_ID`, `MAP_TILES_ALLOW_ID`, `MAP_TILES_NOT_NOW_ID` and `MAP_LOAD_TILES_ID`;
  - the sentence consts of Global Constraints, in `map_tiles/mod.rs`.
- **Consumes:** Tasks 1–3, H3's `MapRunner`, `MapStillJob` and editor bar, and `live_terminal`'s dialog helpers.

- [ ] **Step 1: Write the failing tests** in `ui_basemap.rs`. Each test uses the loopback source and a scratch data folder and cache folder:
  - `a_strangers_talk_with_online_maps_sends_nothing_on_opening_showing_or_exporting`;
  - `the_question_comes_when_an_online_map_is_first_on_screen_in_the_editor`;
  - `allow_fetches_and_the_background_appears_in_the_still_and_the_show`;
  - `allow_is_remembered_for_a_folder_and_not_for_a_packed_talk`;
  - `not_now_sends_nothing_and_the_note_offers_load_background_maps`;
  - `the_show_never_asks_and_without_the_yes_uses_the_pack_and_the_cache_only`;
  - `online_false_never_fetches_and_says_so_in_the_editor`;
  - `insert_map_writes_light_and_online_and_asks`;
  - `with_the_source_unreachable_panning_stays_responsive_and_the_note_says_so`;
  - `a_packed_tile_is_used_and_not_fetched`;
  - `both_windows_show_the_background_and_fetch_once`;
  - `check_says_a_map_whose_background_isnt_packed`.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_basemap`. Expected: it fails.
- [ ] **Step 3: Implement it.** The answer lives with the document's window state, never in the talk. A remembered folder is matched by its canonical path.
- [ ] **Step 4:** Run it, `--test ui_map`, `--test ui_map_editor`, `--test ui_interactive`, `--test ai_tool` and `--test export`, and clippy. Expected: they pass. The H3 tests change only where *Insert → Map* now writes a background.
- [ ] **Step 5:** Commit.

### Task 5: Pack for travel takes the background along

**Files:**
- Create: `crates/app/src/map_tiles/pack.rs`
- Modify:
  - `crates/app/src/workspace_view/demoing.rs` (the menu item is on with a recipe or a map with a background; a pack does the maps first, asking the tiles question if need be, then the demo; one progress, Cancel and a joined message);
  - `crates/app/src/demo/jobs.rs` only where the two must share the packed talk's repack.
- Test: `crates/app/tests/ui_pack_tiles.rs`

**Interfaces:**
- **Produces:**
  - `pack::tiles_for(deck: &Deck) -> Vec<TileId>`, by the rule in Global Constraints, sorted and deduplicated;
  - `pack::pack_tiles(tiles: &[TileId], into: PackPlace, meter: &Meter) -> Result<u64, String>`, giving the bytes written, with `enum PackPlace { Folder(PathBuf), Packed(PathBuf) }`.
- **Consumes:** Task 1's `write_pmtiles` and `MAP_TILES_FILE`, Task 3's `Fetcher` (up to 4 at once, tiles already cached reused), and `repack_replacing_from`.

- [ ] **Step 1: Write the failing tests** in `ui_pack_tiles.rs`:
  - `pack_writes_basemap_pmtiles_covering_each_view_and_its_ancestors`;
  - `the_show_then_draws_from_the_pack_with_the_network_gone`;
  - `a_pack_needing_3001_tiles_sends_no_request_and_changes_nothing`;
  - `crossing_50_mb_stops_and_changes_nothing`;
  - `a_failing_tile_stops_and_changes_nothing`;
  - `cancel_mid_fetch_changes_nothing`;
  - `packing_a_packed_talk_rewrites_it_and_reads_it_back`;
  - `a_talk_with_maps_and_a_recipe_packs_both_and_says_both`;
  - `a_talk_with_maps_and_no_recipe_has_pack_for_travel_on`;
  - `an_untitled_talk_is_asked_to_be_saved_first`;
  - `pack_without_the_yes_asks_first_and_not_now_packs_nothing`.

  "Changes nothing" compares every file's bytes before and after.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_pack_tiles`. Expected: it fails.
- [ ] **Step 3: Implement it.**
- [ ] **Step 4:** Run it, `--test ui_demo` (unchanged but for the menu's new rule), `--test ui_basemap`, and clippy. Expected: they pass.
- [ ] **Step 5:** Commit.

### Task 6: Exports, the guide, the example and the record

**Files:**
- Modify:
  - `crates/app/src/export.rs`: a still with its background from the pack and cache only, never fetched, with its attribution;
  - `docs/guide/writing-talks-for-ai.md`: *Maps* gains the background, `online`, the question, packing, and the attribution;
  - `docs/guide/features.md` and `README.md`;
  - `fixtures/map`: the map gains `basemap="light" online="true"`, and `assets/basemap.pmtiles` is cut from the engine fixture, so it shows offline.
- Create: `docs/checks/plan-h4.md`, in plan-h3's shape. It covers:
  - what was built;
  - the look check's answer;
  - the test counts from the commands' own output;
  - the source and its terms as checked, with the date;
  - the hand checks:
    - a real talk's maps online on the owner's laptop;
    - Pack for travel, then the show with the network off;
    - the release timing median;
    - PDF and PowerPoint opened in their apps, attribution visible;
    - Windows;
  - "## The final review", left for the controller.
- Test: `crates/app/tests/export.rs`, `crates/app/tests/ai_tool.rs`

- [ ] **Step 1: Write the failing tests** in `export.rs`:
  - `an_export_of_an_online_map_sends_nothing_and_keeps_its_attribution`;
  - `an_export_draws_the_packed_background`.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test export`. Expected: it fails.
- [ ] **Step 3:** Implement it. Write the fixture, the guide, the README line and the record. `fixtures/map` checks clean in the AI tool (*No problems found.*).
- [ ] **Step 4:** Run `--test export` and `--test ai_tool`, then `scripts/test-all.sh --quick`. Expected: clean, or only the known load flakes, each passing when rerun alone.
- [ ] **Step 5:** Commit.
