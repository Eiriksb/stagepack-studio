# Plan H3: what ran, and what to check by hand

The run was on the `plan-h3` branch, in a debug build (the timing test in a release build), on a 16-core Linux laptop (`nproc` says 16), with Rust 1.98.0, on 2026-11-30. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** Every picture was made on Linux, and no map was opened on a real second screen.

## What was built

A talk can draw maps from its own data, flat and from above, with no network.

- **The tag.** `<Map>` takes `src`, `center`, `zoom`, `tilt`, `turn`, `views`, `basemap`, `online`, `fill`, `line`, `width`, `point-size`, `label` and `height`, plus the placement attributes. Only a placed map works; in the text flow it says so. Its default size is 960×540.
- **The data.** `src` names 1 to 16 files under `assets/`: `.geojson`, `.gpx`, and `.csv` with `lat` and `lon` columns. Each is a layer named after its file stem. Properties are kept as text. Limits: 64 MB a file, 16 files, 1,000,000 vertices a map, a 32 MB fields budget a map, 64 fields a feature, and labels cut to 80 characters. A file over a limit is left out with a sentence, and the files before it still show. A CSV added through the app keeps a 32 MB cap: a larger CSV has to be placed in a folder talk.
- **The look.** A layer's style comes from `<stem>.style.json`, then the tag, then the theme (accent rotated in hue by layer). Labels never overlap, and at most 300 are drawn a frame. Polygons are drawn from masks: a frame holds at most 32 MB of them (`MAP_MASK_BUDGET`), and past that polygons are laid by tiny-skia per band, which is slower.
- **The live map.** Dragging pans, the wheel zooms about the pointer, and a click on a shape highlights it and opens its panel. A pan closes the panel but keeps the highlight. A press on a map never advances the show. Click steps fly through the views in one second. Both windows show the same state. A pan never waits for a frame on the window's thread.
- **Buttons.** `do` on a map: `highlight`, `fly-to`, `show`, `hide`, `toggle`. `highlight` and a fly-to by `field=value` match only the layers shown, exactly and case-sensitively after trimming. Hidden layers survive a click step but not leaving the slide. A value that matches nothing says so on the status line. Each fault in a button is one sentence on the slide and in `check`.
- **The editor.** Move, Set view, Add this view, Done and Clear views; Insert → Map and a dropped map file, fitted to its data; a layer's problem on the status line.
- **Exports.** PDF and PowerPoint get a still of the starting view and say how many maps became pictures.
- **Not in H3.** `tilt` above 0 is drawn flat, with a notice. A `basemap` other than `none` draws a plain background, with a notice. `online` does nothing. `height` is read and kept. H4 adds the background map and H5 adds 3D. H3 opens no connection of any kind: a test counts zero requests after opening, presenting, panning and exporting a map with `basemap="streets" online="true"`.
- **The guide and the example.** A section *Maps* in `docs/guide/writing-talks-for-ai.md` (its example is checked by `ai_tool`), a paragraph in `docs/guide/features.md`, a line in the README, and `fixtures/map`: two slides, a map of three polygons (one with a hole), a track and five points, with two views, a button `do="highlight" value="name=North field"` and a button `do="toggle" value="walk"`. Its names are made up, and its data is a copy of the data of the look pictures in `crates/engine/tests/fixtures/map-look/`. It checks clean in the AI tool (*No problems found.*).

## The look check

The owner approved the look as it is on 2026-11-30. That covers South field's corner label, the subtle layer-0 highlight, and the panel covering Stone bridge. The pictures are in `docs/checks/plan-h3-look/`: `light.png`, `dark.png`, `panel.png` and `styled.png`. They were made from made-up data, in `crates/engine/tests/fixtures/map-look/`.

## How to try it

1. Build the app: `scripts/cargo-safe.sh build -p stagepack-studio`.
2. Copy `fixtures/map` to a scratch folder and open it. Press F5, drag the map, wheel over it, click a field, then press the two buttons.

## Tests on Linux

- `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool` (2026-11-30): 33 passed, 0 failed. The guide's examples, with the new *Maps* one, check clean.
- `scripts/test-all.sh --quick` (2026-11-30): clippy ok (warnings as errors), workspace ok (3,284 passed, 0 failed, 69 ignored), packaging ok (59 passed, 4 ignored). The components step had 78 passed and 1 failed, so the summary said *SOME STEPS FAILED*. The one failure was `a_big_talk_is_checked_quickly` (`ai_tool`), a timing test with a 10 s budget on `check` of a 300-slide talk, run on a machine that was also compiling:
  - in the full run it took 14.3 s and failed;
  - the script's own rerun failed too, at 123 s, while the machine was still busy;
  - run alone afterwards, it passed: 1 passed, in 2.07 s (*checked 300 slides in 2.07 s*).

  So it is a load flake and not a fault of this plan. The 300-slide talk holds no map.
- The known flakes of earlier tasks (the `ui_interactive` model-drawer timeout and component render count, and the `ui_model` drawer thread count) did not fail in this run.
- The timing test of the release step was skipped by `--quick` and **not run in this task**. Task 4's medians are above, in hand check 2.
- `fixtures/map` checks clean in the AI tool (*No problems found.*).

## Hand checks for the owner

1. **Panning the example at 1080p.** In a release build on your laptop, present `fixtures/map` at 1920×1080 and pan, zoom and fly it. It should look smooth to the eye.
2. **The release timing test.** It is gated at 4 threads, with 16 ms as the budget: a 2D frame of a 200,000-vertex map at 1920×1080, the median of 30. Task 4's medians were 38.4 / 23.5 / 13.4 ms at 1 / 2 / 4 threads, as reported by Task 4. A machine with 2 cores misses 16 ms, so while a frame is late the last frame is shown moved and scaled. Run it on your laptop in a release build and note the median.
3. **A real 50 MB GeoJSON.** Put one in a folder talk's `assets/` and open it, pan it, and highlight in it. It should open, say anything it leaves out, and pan without waiting. One over 64 MB is left out with its sentence.
4. **Two windows on two screens.** Present with the presenter window on a second screen: both show the same pan, zoom, highlight and panel, and a press acts once.
5. **PDF and PowerPoint.** Export `fixtures/map`, and open the files in a PDF viewer and in PowerPoint (or its viewer): the still of the starting view is there, and the message says *1 map was exported as a picture.*
6. **The still after Set view or Add this view.** In the editor, does the still flash for a frame before the live map takes over?
7. **Windows.** Nothing of this has run there. Open `fixtures/map`, present it and pan. Drop a map file on a slide, and use *Insert → Map* and its file dialog.

## Owner items

- `tilt`, a `basemap` and `online` do nothing yet (H4 and H5).
- A CSV over 32 MB can't be added through the app; it has to be placed in a folder talk.
- Past 32 MB of polygon masks in a frame, polygons are drawn a slower way.

## The final review

