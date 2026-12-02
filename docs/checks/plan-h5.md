# Plan H5: what ran, and what to check by hand

The run was on the `plan-h5` branch, in a debug build (the timing tests in a release build), on a 16-core Linux laptop (`nproc` says 16), with Rust 1.98.0, on 2026-12-02. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** Every picture was made on Linux, and nothing was fetched from the real source by a test.

## What was built

A map with a `tilt` above 0 is drawn in 3D, with polygons raised to a height.

- **When a map is 3D.** Whenever the view it is drawn at has `tilt > 0`: the starting view, a `views` item, a drag, or any point of a flight (a flight from tilt 0 to 45 turns 3D as it leaves 0). Tilt is 0 to 60. The notice that a tilt was drawn flat is gone.
- **Heights.** A layer's `height` field (from its `.style.json` or its tag) is read as metres: a polygon or multipolygon with a number more than 0 and at most 1,000 is raised, in its layer's fill colour made opaque, or the theme's `accent` while highlighted. Anything else (0, negative, over 1,000, NaN, text that isn't a number, a line, a point) is drawn flat on the ground with no notice. A shape that can't be triangulated lies flat; a shape wholly beyond the ground's skirt isn't raised. A raised shape isn't drawn on the ground picture, and neither is its label.
- **The scene.** `crates/engine/src/maps/scene.rs` builds a `slides_model::Model`: the ground picture (the 2D map, north-up and flat) as one textured quad on a square three times the box's longer side, at most 4,096 pixels a side, a plain skirt in the map ground colour round it, and the raised shapes merged into one mesh. The camera is a `slides_model::View` with yaw `-turn` and pitch `90 - tilt`, so at the middle a tilted map has the 2D map's scale. The model crate gained unlit meshes (a zero normal means "draw at its own colour"). Picking casts a ray: the nearest raised shape, else the ground point tested as in 2D.
- **Limits.** At most 3,000,000 corners in a scene; shapes are raised in layer and file order until the next would pass it, and the editor says *This map's raised shapes come to more than 3 million corners, so the rest are drawn flat.*
- **Stills and exports.** Stills of tilted maps are drawn in 3D through the deck's `DrawScene` callback, flat where 3D can't be drawn. An export says *1 tilted map was exported flat, as this computer can't draw 3D.* (or *{n} tilted maps were exported flat, ...*) only when 3D can't be drawn.
- **Packing and checking.** For a tilted view *Pack for travel* takes the tiles of the ground square, and `check` tests that square for a tilted starting view (`view_tiles_box`). H4's network rule, the yes, the 3,000-tile and 50 MB limits and the four-at-once fetcher are unchanged.
- **Live 3D.** In the show and in the editor's moving mode, a tilted map is drawn from a scene built on its own thread and kept on the app's one drawer (one scene for each window); frames are drawn from the old scene until the new one is up. A drag turns by `+dx * 0.3` degrees and tilts by `-dy * 0.3`, held within 5 and 60; Shift-drag pans; the wheel zooms about the ground under the pointer; a click picks with a ray. *Set view* and *Add this view* write `turn` and `tilt` whenever either isn't 0.
- **No 3D here.** With no adapter, a lost device that can't be made again, or the drawer closed, a tilted map is drawn flat and the selected map's line says *This computer can't draw 3D maps, so this map is drawn flat.* The show says nothing and never stalls. After a device returns, live frames try 3D again on the next scene rebuild; an editor still may stay flat until its files change.
- **The guide and the example.** *Maps* in `docs/guide/writing-talks-for-ai.md` gains `tilt`, the height field and its limits, turning, tilting and panning, the flat fallback, and how packing covers a tilted view; the "Not yet" line is gone. `docs/guide/features.md` and the README say so. `fixtures/map` gains the slide *The farm in 3D* (the same data and the new layer `assets/buildings.geojson`, at `tilt="45" turn="-35"`), twelve invented blocks (a barn, a grain store, a silo and the like, 4 to 30 m, styled by `assets/buildings.style.json` with `"height": "height"`), and `assets/basemap.pmtiles` cut again.
  - **The 3D slide's view.** Its ground square is three times its box's longer side, and the engine's Oslo fixture tiles cover only 59.915 to 59.945 N and 10.69 to 10.79 E, at zooms 12 to 14. So the 3D slide has its own view, `center="59.932 10.7445" zoom="14.4"` in a box of 840 by 700 (at 540, 200), small enough that its ground square lies on tiles the fixture holds. The 2D slide is as it was. `check` says *No problems found.* for the example.
  - **The cut.** `cut_the_examples_background` now takes each view's tiles from `view_tiles_box` (as pack and `check` do), for the tile zoom and one either side, with every ancestor. The new file is 47 tiles, 5,588,166 bytes (was 38 tiles, 4,876,381 bytes): all the fixture's tiles, within 3,000 tiles and 50 MB. 47 of the 103 tiles wanted were in the fixture; the rest (beyond the fixture's area, or finer than zoom 14) fall back on larger tiles.

## The look check

The owner approved the six 3D stills on 2026-12-02 with "Approve, continue": light flat, light turned -35 and tilted 45, the same with one block highlighted, streets at tilt 60, streets turned -35 and tilted 30, and dark at -35 and 45. The choices accepted:

- the ground picture is the 2D map, with a skirt of plain ground round it;
- the camera's yaw is minus the `turn`, so a map turned -35 looks as the 2D map turned -35 does;
- raised blocks use their layer's fill, made opaque, and the theme's `accent` when highlighted;
- a raised shape and its label aren't drawn on the ground.

## The timing

- Building the scene of 100,000 raised boxes: 150 ms median, at most 190 ms (the limit is 1.5 s).
- A 1920 by 1080 tilted frame of 100,000 blocks, the ground on the card: 6.3 ms median on a discrete adapter (the limit is 16 ms). It was 46.8 ms until the raised shapes were merged into one mesh. Not re-run for this record.

## Tests on Linux

These are the runs of the last task's commit on 2026-12-02. Every count is from the commands' own output.

- `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test export --test ai_tool`: export 30 passed, 0 failed, 1 ignored (`cut_the_examples_background`, which writes the example's tiles); ai_tool 37 passed, 0 failed. The new test, `the_map_example_checks_clean_with_its_3d_slide_packed`, failed first (*the example has its 3D slide*) and passed once the slide, the buildings and the tiles were there.
- `scripts/test-all.sh --quick` (clippy, workspace, components, packaging; the release timing step and the slow packaging tests skipped):
  - clippy: clean.
  - workspace, first pass: 3,399 passed, 15 failed, 75 ignored. 13 of the 15 are `-p xtask --test linux` (install and uninstall), all saying *bundle/bin/rustc is missing*; they fail the same way alone (2 passed, 13 failed), and nothing in this plan touches xtask, so they come from this machine's toolchain bundle (the same on `main`, as plan-h4's record says). The other two, `a_guest_that_loops_while_loading_is_stopped` (`slides-components`) and `a_component_placing_its_content_many_times_shows_a_box` (`slides-engine`), passed when rerun alone (1 passed each): load flakes.
  - components: 3 `slidev_round` tests failed the first time (*the repository folder exists*, on a loaded machine) and passed on the rerun.
  - packaging: the same 13 `xtask` failures.
  - So the summary said *SOME STEPS FAILED*.

## Hand checks for the owner

- [ ] **The example's 3D slide, on your laptop.** Open `fixtures/map` (a copy in a scratch folder) and go to *The farm in 3D*. Present it: drag to turn and tilt (dragging down should look from higher up, and the tilt should stop at 5 and 60), Shift-drag to pan, wheel to zoom, and click a block: it should highlight and open its panel. Check the drag's direction feels like a 3D model's.
- [ ] **Flying between the 3D slide's two views.** On *The farm in 3D*, press the right arrow to fly to its first view and again to fly to its second (both tilted, far apart). The map never goes plain mid-flight (no wide stretch of bare ground colour where the map should be), and it settles on landing, with no late jump.
- [ ] **Shimmer on the far ground.** At tilt 60, drag slowly and watch the far ground near the horizon for shimmer: the ground picture has no mipmaps.
- [ ] **The frame timing there.** Drag the 3D slide and watch for stalls; the release timing test `a_tilted_frame_of_100000_blocks` in `map_timing` (ignored; release; hardware only) gives the median on your adapter.
- [ ] **PDF and PowerPoint.** Export the example and open both: the tilted still of *The farm in 3D* shows in 3D with its attribution at the bottom right.
- [ ] **A computer or VM with no 3D.** The tilted map is drawn flat, the editor says *This computer can't draw 3D maps, so this map is drawn flat.*, the show doesn't stall, and an export says how many tilted maps went flat.
- [ ] **Windows.** Nothing of this has run there: the 3D slide, dragging and clicking, Pack for travel of a tilted map, an export.

## Owner items

- The 3D slide has its own view and a smaller box, as the fixture's tiles hold only a small area of Oslo; a tilted map needs about 8 times the tiles of a flat one of the same box.
- The example's `assets/basemap.pmtiles` is 5.6 MB (47 tiles); it shouldn't grow.
- A raised building has no label, as it isn't drawn on the ground.
- One scene is held on the card for each window, not each map, so a rehearsal holds two.
- `scripts/cargo-safe.sh test -p xtask --test linux` fails here with *bundle/bin/rustc is missing*, the same on `main`. Look at it before the release run.

Left for later, each small:

- Picking's slot is shared by both windows' runners and isn't cleared on drop, so a stale pick is possible and up to 3 million corners stay held.
- A panicked scene builder is restarted every frame.
- Recovery after a lost device is untested and only reachable if a still gives the drawer work.
- The editor's *more than 3 million corners* check builds a full CPU scene for each text change, and the jobs can stack.
- Canvases ask for animation frames for the whole of a build.
- A drag before the map is read pans flat.
- Raised shapes: nested holes and doubled-back spikes give odd walls; the tessellator is reused after a caught panic; the skirt and the map ground colour may show a seam.
- `view_tiles_box` has no unit test in the engine, and `check`'s single-zoom test has no comment saying it is a subset of pack's.

## The final review

### Fix wave

The final whole-branch review's six findings, fixed in commits starting *H5 final fixes:*.

- **Flights between tilted views.** A frame asked for during a flight now says where the flight is going. A tilted map's runner asks its builder for the destination's scene first, as the flight starts, and while a build is in flight it queues the destination to be asked next. A runner holds the scene it draws from and at most one more, built ahead for the destination. Each frame is drawn from the scene that does best: one whose ground fits the view, preferring the destination's, else the newest; if none fits, the nearest. Once landed, the other scene is let go of. A flight from flat to tilted builds its destination while the map is still flat. The window's thread still never builds or waits.
- **The example's 3D slide** has two tilted views, far apart: `views="59.9235 10.7180 14.6 20 50; 59.9380 10.7700 14.2 -60 40"`. `check` still says *No problems found.* The tiles weren't cut again, as the pack already holds every tile the fixture has.
- **Picking** works out each raised shape's box once, with the scene, off the window's thread (`raised_boxes`). A click tests the box before the triangles.
- **Shift-drag and the wheel by the horizon.** A ground point past the view's ground square, out on the skirt, is ignored: a Shift-drag to or from there doesn't pan, and the wheel zooms about the middle.
- **These hand checks** gained the flight between the 3D slide's views and the far-ground shimmer at tilt 60.
- **The plan** has a note at its drag line: the code turns by `+dx · 0.3` and tilts by `−dy · 0.3`, per ruling R12.

New tests:

- `ui_map_3d`:
  - `a_flight_between_far_tilted_views_builds_the_destination_first_and_lands_on_it`;
  - `shift_dragging_by_the_horizon_moves_the_map_at_most_one_ground_side`, which also covers the wheel.
- `map_scene`: `a_click_tests_each_raised_shapes_box_worked_out_once_before_its_triangles`.
- `ai_tool`: `the_map_example_checks_clean_with_its_3d_slide_packed` now checks the two tilted views.

Runs on Linux, after the fixes:

- ui_map_3d: 14 passed.
- map_scene: 16 passed, 1 ignored.
- ai_tool: 37 passed.
- ui_map 26, ui_map_editor 8, ui_basemap 14, present 35 and map_3d_stills 6 (1 ignored): all passed.
- clippy, the workspace and the app with its test hooks: no warnings.

Left for the controller.
