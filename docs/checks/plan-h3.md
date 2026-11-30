# Plan H3: what ran, and what to check by hand

The run was on the `plan-h3` branch, in a debug build (the timing test in a release build), on a 16-core Linux laptop (`nproc` says 16), with Rust 1.98.0, on 2026-11-30. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** Every picture was made on Linux, and no map was opened on a real second screen.

## What was built

A talk can draw maps from its own data, flat and from above, with no network.

- **The tag.** `<Map>` takes `src`, `center`, `zoom`, `tilt`, `turn`, `views`, `basemap`, `online`, `fill`, `line`, `width`, `point-size`, `label` and `height`, plus the placement attributes. Only a placed map works; in the text flow it says so. Its default size is 960×540.
- **The data.** `src` names 1 to 16 files under `assets/`: `.geojson`, `.gpx`, and `.csv` with `lat` and `lon` columns. Each is a layer named after its file stem. Properties are kept as text. Limits: 64 MB a file, 16 files, 1,000,000 vertices a map and a 32 MB fields budget a map. A file over a limit is left out with a sentence, and the files before it still show; `check` gives the first such sentence for each map. A feature keeps its first 64 fields and the rest are dropped without a sentence; the file still shows. Labels are cut to 80 characters. A panel's title is cut to 80 characters, a field's name to 40 and its value to 80, and a panel is at most 1024 units high, the lines past that dropped for a last `…`. A CSV added through the app keeps a 32 MB cap: a larger CSV has to be placed in a folder talk.
- **The look.** A layer's style comes from `<stem>.style.json`, then the tag, then the theme (accent rotated in hue by layer). Labels never overlap, and at most 300 are drawn a frame. Polygons are drawn from masks: a frame holds at most 32 MB of them (`MAP_MASK_BUDGET`), and past that polygons are laid by tiny-skia per band, which is slower. Points are held as their places, 8 bytes each: a frame holds at most 32 MB of them (`MAP_POINT_BUDGET`), and past that the rest are placed again in each band, which is slower.
- **The live map.** Dragging pans, the wheel zooms about the pointer, and a click on a shape highlights it and opens its panel. A pan closes the panel but keeps the highlight. A press on a map never advances the show. Click steps fly through the views in one second. Both windows show the same state. A pan never waits for a frame on the window's thread.
- **Buttons.** `do` on a map: `highlight`, `fly-to`, `show`, `hide`, `toggle`. `highlight` and a fly-to by `field=value` match only the layers shown, exactly and case-sensitively after trimming. Hidden layers survive a click step but not leaving the slide. A value that matches nothing says so on the status line. Each fault in a button is one sentence on the slide and in `check`.
- **The editor.** Move, Set view, Add this view, Done and Clear views; Insert → Map and a dropped map file, fitted to its data; a layer's problem on the status line.
- **Exports.** PDF and PowerPoint get a still of the starting view and say how many maps became pictures. A map with no `src` isn't counted.
- **Not in H3.** `tilt` above 0 is drawn flat, with a notice. A `basemap` other than `none` draws a plain background, with a notice. `online` does nothing. `height` is read and kept. H4 adds the background map and H5 adds 3D. H3 opens no connection of any kind: a test counts zero requests after opening, presenting, panning and exporting a map with `basemap="streets" online="true"`.
- **The guide and the example.** A section *Maps* in `docs/guide/writing-talks-for-ai.md` (its example is checked by `ai_tool`), a paragraph in `docs/guide/features.md`, a line in the README, and `fixtures/map`: two slides, a map of three polygons (one with a hole), a track and five points, with two views, a button `do="highlight" value="name=North field"` and a button `do="toggle" value="walk"`. Its names are made up, and its data is a copy of the data of the look pictures in `crates/engine/tests/fixtures/map-look/`, except that the example's fields call their area `area`, as the plan says (the look data keeps `area_ha`, so that the approved pictures stay as they are). It checks clean in the AI tool (*No problems found.*).

## The look check

The owner approved the look as it is on 2026-11-30. That covers South field's corner label, the subtle layer-0 highlight, and the panel covering Stone bridge. The pictures are in `docs/checks/plan-h3-look/`: `light.png`, `dark.png`, `panel.png` and `styled.png`. They were made from made-up data, in `crates/engine/tests/fixtures/map-look/`.

## How to try it

1. Build the app: `scripts/cargo-safe.sh build -p stagepack-studio`.
2. Copy `fixtures/map` to a scratch folder and open it. Press F5, drag the map, wheel over it, click a field, then press the two buttons.

## Tests on Linux

These are the runs after the final review's fixes (commit c1ba626), on 2026-11-30.

- The map tests of the engine, `scripts/cargo-safe.sh test -p slides-engine --test map_draw --test map_tag --test map_data` and `--lib maps::`: map_draw 24, map_tag 17, map_data 28 and the lib's maps tests 4, all passed. The goldens are unchanged. `a_million_points_stay_within_the_point_budget` held 8,000,000 bytes of points' places at most for a million points, against 32 MB. Past a budget, points are drawn to the same pixels.
- `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks` with `--test ui_map --test ui_map_editor --test ui_insert --test export --test ai_tool --test ui_model --test ui_video --test ui_terminal`: 26, 8, 64, 26, 33, 33, 54 (1 ignored) and 27 (1 ignored) passed, 0 failed. The guide's examples, with the *Maps* one, check clean.
- The release timing test, `map_timing`: medians of 36.5 / 22.1 / 13.6 / 9.9 ms at 1 / 2 / 4 / 8 threads. It passed against 16 ms at 4 threads. Before the fixes it measured 36.3 / 22.3 / 14.0 / 13.2 ms on the same machine.
- `scripts/test-all.sh --quick`:
  - clippy ok (warnings as errors);
  - workspace 3,285 passed, 3 failed, 69 ignored;
  - components ok (79 passed);
  - packaging ok (59 passed, 4 ignored).

  The 3 failures were timing tests outside the maps, on a machine with a load average near 10:
  - `a_component_placing_its_content_many_times_shows_a_box` (`talk_components`), which took 57.8 s against 6 s;
  - `version_one_and_three_are_kinds_not_played` and `any_bytes_read_or_say_why_named_cases` (`slides-terminal` `cast`), where "facts" took 30.0 s.

  The script's own rerun of those 3 alone passed (1 + 2 passed). So the summary said *SOME STEPS FAILED*, with workspace "FAILED the first time (3 tests), ok on the rerun alone". These are load flakes and not a fault of this plan.
- `fixtures/map` checks clean in the AI tool (*No problems found.*).

## Hand checks for the owner

1. **Panning the example at 1080p.** In a release build on your laptop, present `fixtures/map` at 1920×1080 and pan, zoom and fly it. It should look smooth to the eye.
2. **The release timing test.** It is gated at 4 threads, with 16 ms as the budget: a 2D frame of a 200,000-vertex map at 1920×1080, the median of 30. Task 4's medians were 38.4 / 23.5 / 13.4 ms at 1 / 2 / 4 threads, as reported by Task 4; after the final review's fixes they were 36.5 / 22.1 / 13.6 ms (and 9.9 ms at 8). A machine with 2 cores misses 16 ms, so while a frame is late the last frame is shown moved and scaled. Run it on your laptop in a release build and note the median.
3. **A real 50 MB GeoJSON.** Put one in a folder talk's `assets/` and open it, pan it, and highlight in it. It should open, say anything it leaves out, and pan without waiting. One over 64 MB is left out with its sentence.
4. **Two windows on two screens.** Present with the presenter window on a second screen: both show the same pan, zoom, highlight and panel, and a press acts once.
5. **PDF and PowerPoint.** Export `fixtures/map`, and open the files in a PDF viewer and in PowerPoint (or its viewer): the still of the starting view is there, and the message says *1 map was exported as a picture.*
6. **The still after Set view or Add this view.** In the editor, does the still flash for a frame before the live map takes over?
7. **Windows.** Nothing of this has run there. Open `fixtures/map`, present it and pan. Drop a map file on a slide, and use *Insert → Map* and its file dialog.

## Owner items

- `tilt`, a `basemap` and `online` do nothing yet (H4 and H5).
- A CSV over 32 MB can't be added through the app; it has to be placed in a folder talk.
- Past 32 MB of polygon masks, or of points' places, in a frame, the rest are drawn a slower way.

## The final review


The final review of the whole branch found two Important problems and ten smaller ones. All were fixed in one wave (commits c1ba626 and b1b5869), and a scoped re-review found all twelve addressed and nothing new above a minor:

- **A panel could grow without bound.** Its title was the label field's whole value, and field names were not cut. One click on a feature with a huge field could ask for gigabytes. Now the title is one line cut to 80 characters, field names are cut to 40, and a panel is at most 1024 units tall × scale. A last `…` line stands for the lines it drops.
- **Points had no per-frame bound.** A million points held about 232 MB of marks in each frame of each window. Now a point's place is 8 bytes, held within `MAP_POINT_BUDGET` (32 MB). Past it, each band works the places out again. A million points peak at 8 MB.
- **Smaller fixes:**
  - The drop sentence names map files.
  - The guide, `features.md` and this record now match the code on fields past 64, unreadable style files, *Set view*, and what `check` says.
  - The example's field is `area`.
  - An export no longer counts a map with no `src` as a picture.
  - The draw pool counts only the threads that started.

Left as they are, and recorded:

- Polygon and line marks are about 232 bytes each. They are bounded only by the 1M-vertex cap, so about 116 MB in a frame for a map of 250,000 tiny polygons. This is real, but nothing in H3 builds on it. Making the marks smaller is a follow-up.
- A value that is mostly newlines can fill a panel by itself, leaving only the title and `…`. The panel stays bounded.
- Some test-only engine functions are public: `draw_map_within`, `draw_map_holding`, `set_map_draw_threads`, `unwrapped_lon` and `label_boxes`.
- About fifty other minors from the tasks' reviews. The final review judged that they can wait.
