# Plan H4: what ran, and what to check by hand

The run was on the `plan-h4` branch, in a debug build (the timing test in a release build), on a 16-core Linux laptop (`nproc` says 16), with Rust 1.98.0, on 2026-12-01. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** Every picture was made on Linux, and nothing was fetched from the real source by a test.

## What was built

A map can have a background: water, parks, buildings, roads and place names under its data, from tiles that travel with the talk.

- **The tag.** `basemap` is `streets`, `light`, `dark` or `none` (the default). `online` is `false` unless it says `true`. H3's notice that a background did nothing is gone.
- **Where tiles come from, in order.** The talk's `assets/basemap.pmtiles` (one file for all its maps); the decoded tiles in memory; the disk cache of the app, for the source's current version; and the internet, only if the map says `online="true"`, the talk has the yes, and the map is on screen. A tile that isn't there is drawn from its nearest ancestor at hand, up to 6 levels up, else as plain ground.
- **Drawing.** Layers are drawn in this order: water, landcover and landuse and park, waterway, buildings from zoom 14, roads by class, admin boundaries up to level 4, the background's labels, then the data and its labels. A road's name lies along its longest straight run. At most 200 background labels a frame, and they never overlap the data's labels. Each style has a fixed palette that ignores the theme. A tile is projected once, when it's decoded.
- **The attribution.** *OpenFreeMap © OpenMapTiles Data from OpenStreetMap* sits at the map's bottom right, in the style's colours, whenever a map has a background, tiles or not: in the editor, the show and every still. A packed file's own attribution is drawn in its place, if its metadata has one, stripped of tags and cut to 120 characters.
- **Reading a packed file.** PMTiles version 3, MVT tiles only. Limits: a root directory within 16,384 bytes, a leaf directory of 1 MB, at most 4 levels, a tile of 2 MB stored and 8 MB unzipped, an MVT tile of 64 layers, 100,000 features and 200,000 vertices. A file over 512 MB, or one that can't be read, is left out with a sentence. A proptest throws random bytes at both readers.
- **Memory.** Decoded tiles in memory are held to 96 MB, least recently used out first. The disk cache is held to 512 MB, other versions out first, then the least recently used.
- **The yes.** *Load background maps from OpenFreeMap?*, with *Allow* and *Not now*, and Escape and Enter choosing *Not now*. It is asked in the editor only: when a map with a background and `online="true"` is first on screen, on *Insert → Map*, on a dropped map file, and on *Pack for travel*. *Allow* is remembered for a talk's folder in `map-permissions.json` in the app's data folder, never in the talk; for a packed or untitled talk it lasts for that talk in that window. *Not now* lasts for that talk in that window. The show never asks.
- **The network rule.** Nothing goes online but tiles: only with the yes, only for an online map on screen, and for *Pack for travel*. Opening a talk, exporting, `check`, stills of slides not on screen and the show without the yes send nothing. The requests carry `User-Agent: stagepack-studio/<version>` and nothing else of the user, at most 4 at once, a failed tile isn't asked for again for 60 s, and the queue keeps the 256 newest. A redirect to another host, or a host that resolves to a private address, is refused.
- **Notes in the editor.** On the selected map's line, as H3's layer problems are: the four sentences of the guide, one with a button *Load background maps*. `check` says *This map's background isn't packed, so the show needs the internet for it. Pack for travel to take it along.*
- **Pack for travel.** It is on for a talk with a demo recipe or a map with a background. It packs the maps first, then the demo, and says both. The tiles are those of every view of each such map (the start and each `views` item), with a margin of half the view on each side, a zoom either way, and every ancestor. It is held to OpenFreeMap's rule for one download, 3,000 tiles and 50 MB; a pack over either, a failing tile, or a Cancel leaves the talk as it was. A 3,001-tile pack sends no request at all. The file is written to scratch and moved, or the packed talk is repacked; a packed talk's readers are let go of first, so the file can be replaced.
- **Exports.** PDF and PowerPoint get a still of the starting view with its background and its attribution, read from the pack and the cache only. An export never uses the fetcher.
- **The guide and the example.** *Maps* in `docs/guide/writing-talks-for-ai.md` now has the background, `online`, the question, packing, `check` and the attribution; `docs/guide/features.md` and the README say so. `fixtures/map` gains `basemap="light" online="true"` and a starting view (`center="59.93 10.74" zoom="13.6"`), and `assets/basemap.pmtiles`, so that it shows offline; it is cut from the engine's tiles by the ignored test `cut_the_examples_background` in `crates/app/tests/export.rs` (4.9 MB, 38 tiles at zooms 0 to 14). It checks clean in the AI tool (*No problems found.*). Its start is set because a view fitted to its data at 1400 by 700 reaches past the area the fixture tiles cover.

## The source and its terms

As checked on 2026-12-01 against openfreemap.org, its terms and its quick start:

- The source is OpenFreeMap, in the OpenMapTiles scheme. It needs no key, and commercial use is allowed.
- Its TileJSON is `https://tiles.openfreemap.org/planet`, read at most 64 KB. The tile template it gives must start with `https://tiles.openfreemap.org/` and hold `{z}`, `{x}` and `{y}`; its path segment before `/{z}` is the source's version, which keys the disk cache. Zoom goes from 0 to 14, and above that the tiles of zoom 14 are drawn larger.
- The attribution required is *OpenFreeMap © OpenMapTiles Data from OpenStreetMap*. The data is © OpenStreetMap contributors, under the Open Database License.
- One download for offline use is held to 3,000 tiles and 50 MB, and *Pack for travel* keeps to that.

The fixture tiles are of a real public place, central Oslo, fetched once by hand on 2026-12-01; their attribution goes with them.

## The look check

The owner approved the five look pictures on 2026-12-01 with "Approve, continue". They are in `docs/checks/plan-h4-look/`: `streets.png`, `light.png`, `dark.png`, `missing.png` and `zoomed-out.png`. The choices accepted:

- water is drawn above land and parks, so ponds in parks show;
- residential landuse isn't tinted;
- small roads appear from about view zoom 14;
- each style has a fixed palette that ignores the theme;
- the attribution is in the style's colours;
- the background's labels lie under the data's shapes.

## How to try it

1. Build the app: `scripts/cargo-safe.sh build -p stagepack-studio`.
2. Copy `fixtures/map` to a scratch folder and open it. The map shows its background with no network (the tiles are in `assets/basemap.pmtiles`). Press F5, drag the map, wheel over it, and press the two buttons.

## Tests on Linux

These are the runs of the last task's commit, on 2026-12-02 for the whole suite (the export tests were first run on 2026-12-01). Every count is from the commands' own output.

- `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test export --test ai_tool`: export 28 passed, 0 failed, 1 ignored (`cut_the_examples_background`, which writes the example's tiles); ai_tool 34 passed, 0 failed. The two new export tests, `an_export_of_an_online_map_sends_nothing_and_keeps_its_attribution` and `an_export_draws_the_packed_background`, passed the first time they ran: the engine already drew the background and the attribution into a still, and the export never used the fetcher. To show that they can fail, they were run once with the pack taken away and the attribution check turned round, and both failed. The guide's *Maps* example, and `fixtures/map` with its tiles (`the_map_example_checks_clean_with_its_background_packed`), check clean, and say the background isn't packed once the tiles are taken away.
- `scripts/test-all.sh --quick` (clippy, workspace, components, packaging; the release timing step and the slow packaging tests skipped):
  - clippy: it failed on a duplicated `allow(dead_code)` in the new export test, which was fixed; `scripts/cargo-safe.sh clippy --workspace --all-targets -- -D warnings` then finished clean.
  - workspace, first pass: 3,354 passed, 14 failed, 72 ignored. 13 of the 14 are `-p xtask --test linux` (install and uninstall), all saying *bundle/bin/rustc is missing* in the package they build; they fail the same way when run alone (2 passed, 13 failed), and nothing in this plan touches xtask (`git diff --stat d7a5630..HEAD -- crates/xtask` is empty), so they come from this machine's toolchain bundle and not from this branch. It stays an item to look at before the release run. The 14th, `a_session_shows_what_the_program_prints` (`live_terminal`), took 30 s under load, and passed when rerun alone (1 passed, 43 s).
  - components: 3 `slidev_round` tests failed the first time and passed on the rerun alone (load flakes).
  - packaging: the same 13 `xtask` failures.
  - So the summary said *SOME STEPS FAILED*.

## Hand checks for the owner

1. **A real talk's maps online, on your laptop.** Open a talk of your own with a map that says `basemap="light" online="true"`. The question *Load background maps from OpenFreeMap?* should come when the map is first on screen. Say *Allow*: tiles should arrive without the editor stalling, and the attribution should be at the map's bottom right. Reopen the talk: no question (a folder talk remembers it). Try *Not now* on another talk: nothing is fetched.
2. **Pack for travel, then the show with the network off.** On a talk with a background map, use *Pack for travel* and note the size it says. Turn the network off, and present: the map shows its background from `assets/basemap.pmtiles`, with its attribution, and nothing waits. Pan past the packed area: the ground shows, and panning stays smooth.
3. **The release timing test.** `a_streets_frame_at_1080p_draws_within_16_ms_at_4_threads` is gated at 16 ms at 4 threads. The run on the laptop measured a median of about 14 to 15 ms, so the margin is thin, and it may flake on a busy machine or on your PC. Run it in a release build on its own, and note the median.
4. **PDF and PowerPoint.** Export a talk with a background map, and open the files in a PDF viewer and in PowerPoint (or its viewer): the still shows the background, and the attribution is visible and readable at the bottom right.
5. **Windows.** Nothing of this has run there.
   - Open `fixtures/map`, present it and pan; drop a `.pmtiles` file on a slide; use *Insert → Map*.
   - *Pack for travel* and *Save* of a packed talk rename over the `.sptx` while the app holds a shared handle of it (Rust's default share mode should allow it). Check by hand: open a packed talk with a background map and a demo recipe, *Pack for travel*, then *Save*. Both should finish with no error, and the talk should open again.
   - *Pack for travel* of a **folder** talk while the show is open, or while a map is being moved in the editor (*Move*): a map read before may still hold a handle on `assets/basemap.pmtiles` as the new file is renamed over it. Check by hand that the pack finishes with no error, and that the show and the moved map draw the new tiles afterwards.

## Owner items

- One `assets/basemap.pmtiles` is made for all of a talk's maps, where the spec names a file for each map. It is the owner's to overrule at review.
- `tilt` above 0 is still drawn flat, with a notice. H5 adds 3D.
- The example's `assets/basemap.pmtiles` (4.9 MB, 38 tiles) shouldn't grow.
- The example's tiles are at zooms 0 to 14 over a small area, so the example's farther views fall back on larger tiles, blurrier, until a real *Pack for travel*.
- `scripts/cargo-safe.sh test -p xtask --test linux` fails here with *bundle/bin/rustc is missing*. It fails the same way on `main` (checked on 2026-12-02), so it is this machine's toolchain bundle, not this branch. Look at it before the release run.

## The final review

The final review of the whole branch (b819fc1..64e7cf5) found nothing Critical, two Important problems and seven smaller ones. Five were fixed in one wave (commit 895e6ac), and a scoped re-review found them all addressed and nothing new above a minor:

- **The map's note kept saying "Pack for travel" after a pack.** The note was kept by the talk's text, and packing changes no text. Now it is also kept by how often the talk's files changed, and it is found again when a pack ends or the question is answered.
- **Every background still was drawn again whenever any tile arrived.** Now a still drawn with all its tiles is kept as it is; only a still that lacked a tile is drawn again when tiles come. A new pack still redraws it, by the file's version.
- **A live map's packed tiles stopped after a Save in place of a packed talk.** A save now lets go of the live maps' packs and opens them again after it, on every outcome.
- **A failing TileJSON was asked again for every tile.** Now it waits 60 s and uses the kept source meanwhile.
- **Dead code**, `TileSource::get`, which would have used the real cache folder, is gone.

Left for later, each small:

- A connection per tile request, with no keep-alive: a 3,000-tile pack makes 3,000 TLS starts.
- A talk that mentions `basemap` looks at its tiles 10 times a second while it's open, even with nothing to fetch.
- A complete still could stay stale if a packed talk's `basemap.pmtiles` were rewritten to exactly the same length with other tiles.
- A show's map read before a *Pack for travel* of a packed talk, then a *Save*, can keep the old pack open (the Windows hand check covers it).
- The editor's own stills-only tile set isn't let go of during a save in place; it holds the old pack until the new files replace it.
