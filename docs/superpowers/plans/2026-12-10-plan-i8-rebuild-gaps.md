# Plan I8: what the rebuild found — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix the five most costly rough edges from the 24-slide rebuild of `s2m-teknisk`, plus two plan I7 leftovers:
- a placed tag can go behind the regions;
- `check` reports text that's cut off or covered;
- a placed tag inside a sentence says so;
- tables get a look you can set;
- code keeps its look inside `<Text>`;
- `<Box>` sets its words' size and colour;
- the footer numbers pages when every slide is hidden;
- a bad `size=` says so.

**Architecture:**
- **Order and notices:** all in `layout_slide_placed` (`crates/engine/src/slide.rs`). It builds `layers` and `texts`, which are kept in step by index, and collects the slide's notices. `check`, the editor and the AI tool already show those notices.
- **PDF and PowerPoint** follow the engine's layer order, so `layer="back"` needs no work there.
- **Slidev** has its own copy of the slide order, and needs matching changes.
- **The table look** is a new engine type. It's read from the talk's settings and reaches the flow through `LayoutEnv`. The toolkit's `Theme` crosses the component interface, so it stays as it is.

**Tech Stack:** Rust. Crates:
- `slides-engine` (`slide.rs`, `flow.rs`, `native.rs`, `builtins.rs`, `text_geometry.rs`, `deck.rs`, new `table_look.rs`);
- `slides-format` (`parse.rs`, `slide_ops.rs`);
- `slides-pptx` (`table.rs`);
- `slidev-addon` (`export.rs`);
- `stagepack-studio` (`ai_tool/describe.rs`).

Also `docs/guide/*` and `docs/checks/plan-i8.md`.

**Spec:** `docs/superpowers/specs/2026-12-10-s2m-rebuild-gaps-design.md`. The owner approved it on 2026-12-10 and chose `layer="back"` over drawing in the order written.

## Global Constraints

- **Talks that use none of this draw as before.** A talk with no `layer`, no `table.*` settings and no `size`/`color` on a `<Box>` draws exactly as before. The engine's goldens (`crates/engine/tests/golden`), the PowerPoint reference (`crates/pptx/tests/reference`) and the Slidev export fixtures (`crates/slidev-addon/tests/export`) must not change. If one does, that's a finding to rule on, not a picture to re-bless. Two exceptions are allowed:
  - code inside `<Text>` (Task 6);
  - a region `size=` outside 1–512, which now gives a notice and the layout's size instead of being held to the limit (Task 8).
- **Exact copy.** `{…}` is filled in, and numbers are rounded to whole units:
  - `The text in region {name} runs {n} units past its height.`
  - `Region {name}'s text is under the {Tag} at {x}, {y}.`
  - `A {Tag} written inside a sentence can't be placed. Put it on lines of its own, with a blank line before and after.`
  - `A tag's layer can be back or front, not {value}, so it's drawn in front.`
  - `Only a tag placed on the slide can go behind, so layer is ignored here.`
  - `table.lines can be grid, rows or none, not {value}, so it's grid.`
  - `size={value} isn't a text size; it needs a number from 1 to 512.`
- **Names:**
  - `layer="back"` / `layer="front"`;
  - the talk settings `table.lines` (`grid` | `rows` | `none`), `table.line` and `table.header`;
  - `size` and `color` on `<Box>`.
- **What counts as solid** (Task 4):
  - `Picture`, `Video`, `Model` and `Map` always;
  - `Box` and `Shape` when `fill` reads as a colour with alpha 255 and there is no `fill-to`.
- **Tolerance:** text up to 1 unit past a region's bottom isn't reported.
- **How to run things:**
  - Build and test only with `scripts/cargo-safe.sh`. Never run `cargo fmt`. No test reaches the internet.
  - Before a test that builds components, run `scripts/make-bundle.sh target/bundle` and set `STUDIO_BUNDLE=$PWD/target/bundle`.
- **Committing:**
  - Stage files by name.
  - Never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`.
  - Fixtures say "Example talk", never a real talk or organisation.
  - Commit trailer: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **The editor with a back tag.** A click on a region's text, on a slide with a full-screen back video, should land in that text, not on the video. `texts` must be reordered with `layers` (Task 1, `a_click_on_text_over_a_back_video_is_in_the_text`).
2. **A back tag with steps.** A back tag next to a `click=each` region stays under every piece (Task 1, `a_back_tag_is_under_each_piece_of_a_click_each_region`).
3. **A `click=each` region that runs past its height.** It's reported like any other region (Task 3, `a_click_each_region_that_runs_over_is_reported`).
4. **See-through or turned covers.** A box with a see-through fill over a heading is not reported. A turned picture over it is, using the box around it as turned (Task 4).
5. **Changing `table.*` in the editor.** It redraws every slide, so the deck's cache key holds the table look (Task 5, `changing_the_table_look_redraws_the_slides`).

---

### Task 1: `layer="back"`

**Files:**
- Modify: `crates/engine/src/slide.rs` (`PLACEMENT_ATTRS`, `layout_slide_placed`, new `tag_layer`)
- Modify: `crates/slidev-addon/src/export.rs` (`slide_body`)
- Test: `crates/engine/tests/builtins.rs`, `crates/engine/tests/text_geometry.rs`, `crates/slidev-addon/tests/export.rs`

**Interfaces:**
- Produces: `pub(crate) enum TagLayer { Back, Front }` and `fn tag_layer(tag: &Tag, notices: &mut Vec<Notice>) -> TagLayer` in `slide.rs`.
- `"layer"` joins `PLACEMENT_ATTRS` (now 10 entries), so components never see it as a prop.

- [ ] **Step 1: Write the failing tests** in `crates/engine/tests/builtins.rs`, beside `positioned_tags_are_above_the_regions_in_the_order_written`:
  - **`a_back_tag_is_drawn_under_the_regions`:** `"# T\n\n<Box x=\"1\" y=\"1\" w=\"10\" h=\"10\" layer=\"back\" />\n\nBody\n\n<Icon name=\"arrow-right\" x=\"2\" y=\"2\" />\n"`. Its layer x's are `[0.0, 1.0, 100.0, 100.0, 2.0]`, and `slide.notices` is empty.
  - **`back_tags_keep_the_order_written`:** two back boxes at x 1 and 3 come out as `[0.0, 1.0, 3.0, …]`.
  - **`a_layer_that_isnt_back_or_front_is_front_and_said`:** `layer="behind"` keeps today's order, and the notices equal `["A tag's layer can be back or front, not behind, so it's drawn in front."]`.
  - **`layer_on_an_unplaced_tag_is_said`:** `"<Box layer=\"back\">\n\nHi\n\n</Box>\n"` gives the notice `Only a tag placed on the slide can go behind, so layer is ignored here.`
  - **`a_back_tag_is_under_each_piece_of_a_click_each_region`:** a slide with `region.body: click=each`, two list items and a back box. The box's layer index is lower than both pieces'.
- [ ] **Step 2: Write the failing test** `a_click_on_text_over_a_back_video_is_in_the_text` in `crates/engine/tests/text_geometry.rs`, in that file's style. On `"<Box x=\"0\" y=\"0\" w=\"1920\" h=\"1080\" fill=\"#336699\" layer=\"back\" />\n\n# Hidden title\n"`, a hit at a point inside the title's text gives a place in the title's text, not the box's source.
- [ ] **Step 3: Run them to see them fail.**
  Run: `scripts/cargo-safe.sh test -p slides-engine --test builtins -- layer back_tag; scripts/cargo-safe.sh test -p slides-engine --test text_geometry -- back_video`
  Expected: FAIL. The box is drawn above, and no notices are given.
- [ ] **Step 4: Implement the engine side.**
  - Add `"layer"` to `PLACEMENT_ATTRS`.
  - Add `tag_layer`. It reads `tag.attr("layer")`: `back` and `front` are read trimmed and in any case; anything else gives the notice through `add_notice` and is `Front`.
  - In `layout_slide_placed`, lay out the placed tags in source order as today.
    - Put each `Back` one's layer and `LayerText` in at index 1 onwards, after the background and before the first region, in source order.
    - Push the `Front` ones at the end, as today, before the footer.
    - Move each layer and its `LayerText` together.
  - Give the unplaced-tag notice for a top-level `Block::Tag` that has `layer` but `!is_positioned`.
- [ ] **Step 5: Implement the Slidev side.** In `slide_body`, write the back tags before the regions, and keep the regions above them in the page.
  - How is the builder's call: order, `z-index`, or both. Positioned elements paint over unpositioned flow, so order alone isn't enough.
  - A slide with no back tag must be written byte for byte as today.
  - Add `a_back_tag_is_written_under_the_regions` to `crates/slidev-addon/tests/export.rs`. It asserts the tag's markup comes before the heading's, and that the CSS written puts the heading above it.
- [ ] **Step 6: Run the tests and the whole engine and Slidev suites.**
  Run: `scripts/cargo-safe.sh test -p slides-engine -p slidev-addon`
  Expected: PASS, with goldens and fixtures unchanged.
- [ ] **Step 7: Commit.** Stage the files above by name, with the message `I8 task 1: a placed tag can go behind the regions`.

### Task 2: a placed tag inside a sentence says so

**Files:**
- Modify: `crates/engine/src/slide.rs` (`layout_slide_placed`)
- Test: `crates/engine/tests/builtins.rs`

**Interfaces:**
- Consumes: `"layer"` in `PLACEMENT_ATTRS` (Task 1).

- [ ] **Step 1: Write the failing tests:**
  - **`a_placed_tag_inside_a_sentence_says_so`:** `"Words <Kicker x=\"94\" y=\"410\" w=\"1700\" h=\"30\">Words</Kicker>\n"` has the notice `A Kicker written inside a sentence can't be placed. Put it on lines of its own, with a blank line before and after.`
  - **`a_placed_tag_alone_on_one_line_inside_a_paragraph_says_so`:** `"<Chip x=\"10\">maskinen</Chip>\n"`, a paragraph holding only the tag, gives the same notice with `Chip`.
  - **`layer_inside_a_sentence_says_so`:** `"Hi <Icon name=\"arrow-right\" layer=\"back\" />\n"` gives it with `Icon`.
  - **`a_tag_in_a_sentence_with_no_place_says_nothing`:** `"Hi <Icon name=\"arrow-right\" />\n"` has no notices.
- [ ] **Step 2: Run them to see them fail.**
  Run: `scripts/cargo-safe.sh test -p slides-engine --test builtins -- inside_a_sentence`
  Expected: FAIL. There is no notice.
- [ ] **Step 3: Implement.** In `layout_slide_placed`, for each tag in `slide.inline_elements` that has any of `x`, `y`, `w`, `h` or `layer`, give the copy through `add_notice`. The tag still draws in its line as today.
- [ ] **Step 4: Run the engine suite.**
  Run: `scripts/cargo-safe.sh test -p slides-engine`
  Expected: PASS.
- [ ] **Step 5: Commit** with the message `I8 task 2: a placed tag inside a sentence says so`.

### Task 3: text that runs past its region

**Files:**
- Modify: `crates/engine/src/flow.rs` (`Drawing`, `Flow::finish`)
- Modify: `crates/engine/src/slide.rs` (`layout_slide_placed`)
- Test: `crates/engine/tests/flow.rs`, `crates/app/tests/ai_tool.rs`

**Interfaces:**
- Produces: `Drawing.height: f32`, the root's laid-out height, set in `finish`. The other callers of `finish` ignore it.

- [ ] **Step 1: Write the failing tests** in `crates/engine/tests/flow.rs`:
  - **`a_region_that_runs_over_is_reported`:** a two-columns slide with `region.left: h=100` and five paragraphs has exactly one notice. It matches `The text in region left runs {n} units past its height.`, and `n` is the drawn height minus 100, rounded.
  - **`a_region_that_fits_says_nothing`:** the same slide with one short paragraph has no notice.
  - **`a_region_within_a_unit_says_nothing`:** text 0.5 units over gives no notice. Build it by setting `h` to the drawn height minus 0.5, where the drawn height comes from a first layout.
  - **`a_click_each_region_that_runs_over_is_reported`:** as the first, with `click=each`. The overflow is measured from the bottom of the last piece.
- [ ] **Step 2: Add `check_says_when_text_runs_past_its_region`** to `crates/app/tests/ai_tool.rs`, in the style of `check_says_each_problem_by_slide`. `check` on that talk prints the notice under slide 1.
- [ ] **Step 3: Run them to see them fail.**
  Run: `scripts/cargo-safe.sh test -p slides-engine --test flow -- runs_over within_a_unit fits_says; scripts/cargo-safe.sh test -p stagepack-studio --test ai_tool -- runs_past`
  Expected: FAIL.
- [ ] **Step 4: Implement.**
  - Add `height` to `Drawing`, set from `self.tree.layout(root)` in `finish`.
  - In `layout_slide_placed`, push the notice when `height > rect.h + 1.0`, or the last piece's bottom for `click=each`. Use the region's name.
- [ ] **Step 5: Run the engine suite and `ai_tool`, with the bundle set.**
  - If `the_starter_talk_checks_clean` or an example now reports an overflow, fix that talk's text or region, not the rule.
  - Ledger which talk it was.
  Run: `scripts/make-bundle.sh target/bundle && STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p slides-engine -p stagepack-studio --test ai_tool --test builds`
  Expected: PASS.
- [ ] **Step 6: Commit** with the message `I8 task 3: check says when text runs past its region`.

### Task 4: text that a placed tag covers

**Files:**
- Modify: `crates/engine/src/slide.rs` (new `covered_notices`)
- Modify: `crates/engine/src/text_geometry.rs` (new `line_boxes`)
- Test: `crates/engine/tests/builtins.rs`, `crates/app/tests/ai_tool.rs`

**Interfaces:**
- Consumes: the back/front split from Task 1. Back tags are never reported.
- Produces:
  - `pub(crate) fn line_boxes(text: &LayerText) -> Vec<Rect>`: one rect per drawn line of each `DrawnText`, in slide coordinates. It runs from the line's first glyph to its width, over its line top and height, using the shaped buffer's layout runs and the layer's region rect.
  - `fn covered_notices(covers: &[(String, Rect)], layers: &[LayerSpec], texts: &[LayerText], notices: &mut Vec<Notice>)`. `covers` holds each solid front tag's name and its box as drawn. A turned tag uses the box around it as turned.

- [ ] **Step 1: Write the failing tests:**
  - **`a_solid_box_over_a_heading_is_reported`:** `"# Hidden title\n\n<Box fill=\"#336699\" x=\"0\" y=\"0\" w=\"1920\" h=\"1080\" />\n"` gives `Region title's text is under the Box at 0, 0.`
  - **`a_video_over_body_text_is_reported`:** a `<Video src="clip.mp4" …>` given as a file in `lay_out`'s files, over a body paragraph, gives `Region body's text is under the Video at {x}, {y}.`
  - **`a_back_tag_over_text_is_not_reported`:** the first case with `layer="back"`. No notice.
  - **`a_see_through_box_over_text_is_not_reported`:** `fill="#33669980"`. No notice. A `fill-to` box gives no notice either.
  - **`placed_words_over_text_are_not_reported`:** a placed `<Text>` and a placed `<Kicker>` over the heading. No notice.
  - **`a_box_beside_a_short_last_line_is_not_reported`:** a two-line paragraph whose last line is short, with a solid box to the right of that line inside the paragraph's box. No notice.
  - **`a_turned_picture_over_text_is_reported`:** a picture with `rotate="30"` whose turned box reaches a heading line is reported.
- [ ] **Step 2: Add `check_says_when_text_is_covered`** to `crates/app/tests/ai_tool.rs`.
- [ ] **Step 3: Run them to see them fail.**
  Run: `scripts/cargo-safe.sh test -p slides-engine --test builtins -- reported; scripts/cargo-safe.sh test -p stagepack-studio --test ai_tool -- covered`
  Expected: the "is reported" tests FAIL.
- [ ] **Step 4: Implement.**
  - The solid rule is in Global Constraints.
  - Give one notice per region and tag. An overlap counts only if its area is above zero.
  - `{x}, {y}` is the tag's rect corner, rounded.
- [ ] **Step 5: Run the engine suite, `ai_tool` and `builds` with the bundle,** as in Task 3 step 5. A talk that is now reported gets fixed, and the fix is ledgered.
  Expected: PASS.
- [ ] **Step 6: Commit** with the message `I8 task 4: check says when a placed tag covers text`.

### Task 5: the table look

**Files:**
- Create: `crates/engine/src/table_look.rs`
- Modify:
  - `crates/engine/src/lib.rs` (the module and its exports);
  - `crates/engine/src/slide.rs` (`LayoutEnv`, `layout_slide_placed`, `colour_problems`);
  - every `LayoutEnv { … }` literal (about 10 of them; add `table: TableLook::default()`);
  - `crates/engine/src/flow.rs` (`table`, `frame`, `Frame`);
  - `crates/engine/src/native.rs` (`table`, `NativeContent::Table`);
  - `crates/engine/src/deck.rs` (the look key at about line 432);
  - `crates/pptx/src/table.rs` (`cell_xml`);
  - `crates/slidev-addon/src/export.rs` (the style block);
  - `crates/format/src/slide_ops.rs` (`TALK_SETTINGS`);
  - `crates/app/src/ai_tool/describe.rs` (`talk_setting`).
- Test: `crates/engine/tests/flow.rs`, `crates/engine/tests/native.rs`, `crates/engine/tests/deck.rs`, `crates/pptx/tests/elements.rs`, `crates/slidev-addon/tests/export.rs`, `crates/app/tests/ai_tool.rs`

**Interfaces:**
- Produces, in `table_look.rs`:
  ```rust
  pub enum TableLines { Grid, Rows, None }                  // Default: Grid
  pub struct TableLook { pub lines: TableLines, pub line: Option<Color>, pub header: Option<Color> }  // Default: Grid, None, None
  pub fn talk_table_look(talk: &Talk, theme: &Theme, notices: &mut Vec<Notice>) -> TableLook
  ```
  - `None` colours mean today's: the line in the text colour, and the header in the cell text's colour.
  - Colours are read with `crate::resolve_colour(value, theme)`, so talk colour names, built-in names and every hex form work.
- `LayoutEnv` gains `pub table: TableLook`, which `layout_slide_placed` sets from `talk_table_look` at its start.
- `NativeContent::Table` gains `lines: TableLines`. Its `line` becomes the look's line colour, or the text colour.
- `TALK_SETTINGS` becomes 10 keys: it adds `"table.lines"`, `"table.line"` and `"table.header"`.

- [ ] **Step 1: Write the failing tests:**
  - In `crates/engine/tests/flow.rs`:
    - **`rows_draws_a_line_under_each_row_but_the_last`:** a 3-row, 2-column table with `table.lines: rows`. The table's stroke paths are three level lines: two under rows 1 and 2, spanning the table, and none down the sides.
    - **`none_draws_no_lines`:** no `DisplayItem::Stroke` for the table.
    - **`the_lines_and_header_take_their_colours`:** `table.line: "#ff0000"`, `table.header: muted`. The strokes are red, the header glyphs are `Theme::default().colour("muted")`, and the body glyphs are the text colour.
    - **`an_unknown_table_lines_is_grid_and_said`:** `table.lines: dotted` draws the grid, and slide 1 has `table.lines can be grid, rows or none, not dotted, so it's grid.`
    - **`a_talk_with_no_table_settings_draws_tables_as_before`:** the existing `a_table_outlines_each_cell` must still pass unchanged. Name it in the run.
  - In `crates/engine/tests/native.rs`, **`a_native_table_carries_its_lines`:** `lines` is `Rows` and `line` is red.
  - In `crates/engine/tests/deck.rs`:
    - **`changing_the_table_look_redraws_the_slides`:** in the style of the deck's edit tests, a slide's drawing changes when `table.lines` is edited on slide 1.
    - Extend the `TALK_SETTINGS` list test at `deck.rs:99-105`.
  - In `crates/pptx/tests/elements.rs`, **`a_rows_table_has_only_bottom_borders`:**
    - every row but the last has a bottom border in the line colour;
    - there are no left, right or top borders;
    - the last row has none;
    - `tables_match_the_reference` still passes.
  - In `crates/slidev-addon/tests/export.rs`, **`the_table_look_is_written_as_css`:** with all three settings, the style block holds the line and header colours and no vertical borders. With none of them, the output is unchanged.
  - In `crates/app/tests/ai_tool.rs`:
    - `describe` lists the three keys;
    - `check` names an unreadable `table.line: nope` as a colour problem, like `check_names_a_colour_it_cant_read`.
- [ ] **Step 2: Run them to see them fail.**
  Run: `scripts/cargo-safe.sh test -p slides-engine -p slides-pptx -p slidev-addon -- table`
  Expected: FAIL. The settings are not read.
- [ ] **Step 3: Implement.**
  - `talk_table_look` gives its notice only when laying out slide index 0, as the colour settings do.
  - `flow.rs`:
    - Cells take a frame that knows the look and whether they are in the last row.
    - `Grid` keeps today's exact stroke.
    - `Rows` draws one level stroke along the bottom edge of each cell not in the last row, at `OUTLINE` width.
    - `None` draws nothing.
    - Row 0's look takes `header` as its colour when it is set.
  - PowerPoint: `Rows` writes only bottom borders as described; `None` writes no borders; `Grid` writes exactly today's XML.
  - Slidev: write the CSS only when a `table.*` setting is present.
  - Add the three keys to `TALK_SETTINGS`, to `describe` (with one meaning line each, from the spec's goal 5), and to `colour_problems` for the two colour keys.
- [ ] **Step 4: Run the suites.**
  Run: `scripts/cargo-safe.sh test -p slides-engine -p slides-pptx -p slidev-addon -p slides-format -p slides-pdf && scripts/cargo-safe.sh test -p stagepack-studio --test ai_tool --test ui_tables`
  Expected: PASS, with goldens, the PowerPoint reference and the export fixtures unchanged.
- [ ] **Step 5: Commit** with the message `I8 task 5: tables take a look from the talk`.

### Task 6: code inside `<Text>`

**Files:** found in step 3. Likely `crates/format/src/parse.rs` or `crates/engine/src/flow.rs`.
**Test:** `crates/format/tests/parse.rs`, `crates/engine/tests/builtins.rs`

- [ ] **Step 1: Write the failing tests:**
  - **`code_inside_inline_text_is_code`**, in `crates/format/tests/parse.rs`. Parse ``"<Text size=\"24\" color=\"muted\">from `visual.json`</Text>\n"``. The span whose text is `visual.json` has `style.code == true`, size 24 and colour `muted`.
  - **`code_inside_inline_text_is_drawn_in_the_mono_font`**, in `crates/engine/tests/builtins.rs`. Lay out the same source. The glyph run for `visual.json` is shaped in `Theme::default().mono_font`, and the run for `from` is not. Use the shaped runs' families, as the flow tests that check `mono_font` do; grep `mono_font` in `crates/engine/tests`.
  - **`code_inside_text_inside_a_box_is_drawn_in_the_mono_font`:** the same inside ``"<Box x=\"10\" y=\"10\" w=\"800\" h=\"100\">\n\n<Text size=\"24\">from `visual.json`</Text>\n\n</Box>\n"``.
  - **`code_in_a_caption_is_drawn_in_the_mono_font`:** the rebuild's slide 16 caption. This is a `<Box>` whose paragraph is a `<Text>` with code, and the Box holds a picture too. Use the scratch talk at `/tmp/claude-71919/s/430015166872/scratchpad/talk/slides.md`, slide 16, cut down to that Box, with "Example talk" words.
- [ ] **Step 2: Run them.**
  Run: `scripts/cargo-safe.sh test -p slides-format --test parse -- code_inside; scripts/cargo-safe.sh test -p slides-engine --test builtins -- mono_font`
  Expected: at least one FAIL. If all pass, the case isn't reproduced yet. Cut the caption down from the scratch talk until one fails, then keep that as the test.
- [ ] **Step 3: Find the cause with superpowers:systematic-debugging.** Ledger it as `Task 6: cause: …`.
- [ ] **Step 4: Fix the cause.** Run the step 1 tests and the format and engine suites.
  Run: `scripts/cargo-safe.sh test -p slides-format -p slides-engine`
  Expected: PASS. A golden may change only where it holds code inside `<Text>`; ledger it if so.
- [ ] **Step 5: Commit** with the message `I8 task 6: code keeps its look inside <Text>`.

### Task 7: a `<Box>` sets its words' size and colour

**Files:**
- Modify: `crates/engine/src/builtins.rs` (`boxed::Box`)
- Modify: `crates/engine/src/slide.rs` (`COLOUR_ATTRS`, 11 entries, adding `("Box", "color")`)
- Modify: the built-in tags' attribute descriptions in `crates/app/src/ai_tool/describe.rs`, if `Box` is described there.
- Test: `crates/engine/tests/builtins.rs`, `crates/app/tests/ai_tool.rs`

**Interfaces:**
- `Box` gains the props `size: Option<f32>` and `color: Option<String>`.
- Its content becomes `col![children.into()]`, then `.size(size)` when set, then `.fill(colour)` when it reads.
- That is the toolkit's `Element::Styled`, where text that sets its own style wins.

- [ ] **Step 1: Write the failing tests:**
  - **`a_box_sets_its_words_size_and_colour`:** `"<Box x=\"10\" y=\"10\" w=\"800\" h=\"200\" size=\"24\" color=\"#ff0000\">\n\nCaption\n\n</Box>\n"`. The glyphs are red and the text is 24 high. Use the size check the region `size=` tests use in `flow.rs:591-616`.
  - **`a_text_inside_a_box_wins`:** an inner `<Text color="#00ff00">` keeps green. The rest of the words stay red.
  - **`a_box_inside_a_box_takes_the_outer_words_look`:** the inner Box sets nothing, and its words are red at 24.
  - **`a_box_colour_that_names_none_is_a_problem`:** `color="nope"` is reported by `check`, like the other colour attributes (`crates/app/tests/ai_tool.rs`).
  - **`a_box_with_no_size_or_colour_draws_as_before`:** the existing Box tests and the goldens still pass. Name them in the run.
- [ ] **Step 2: Run them to see them fail.**
  Run: `scripts/cargo-safe.sh test -p slides-engine --test builtins -- a_box`
  Expected: FAIL. The words take the region's look.
- [ ] **Step 3: Implement** as in Interfaces.
- [ ] **Step 4: Run the suites.**
  Run: `scripts/cargo-safe.sh test -p slides-engine && scripts/cargo-safe.sh test -p stagepack-studio --test ai_tool`
  Expected: PASS, with goldens unchanged.
- [ ] **Step 5: Commit** with the message `I8 task 7: a Box sets its words' size and colour`.

### Task 8: the two leftovers

**Files:**
- Modify: `crates/engine/src/slide.rs` (`footer_words`, `region_size`)
- Test: `crates/engine/tests/text.rs`, `crates/engine/tests/flow.rs`, `crates/pptx/tests/write.rs`

**Interfaces:**
- `fn region_size(slide: &Slide, region: &RegionDef, notices: &mut Vec<Notice>) -> f32`.
  - It accepts finite numbers from 1 to 512, fractions included.
  - Anything else gives one notice per bad `size=`, through `add_notice`, and is skipped.
  - The last good value wins, or the layout's size when there is none.

- [ ] **Step 1: Write the failing tests:**
  - In `crates/engine/tests/text.rs`, **`every_slide_hidden_still_numbers_the_pages`:** `"---\nfooter: Example talk\nhidden: true\n---\n# One\n\n---\nhidden: true\n---\n\n# Two\n"`. Slide 0's footer is `["Example talk", "1 / 2"]` and slide 1's is `["Example talk", "2 / 2"]`. `a_hidden_slide_is_not_counted` still passes.
  - In `crates/engine/tests/flow.rs`:
    - **`a_bad_region_size_is_said`:** `size=0`, `size=-3`, `size=abc` and `size=600` each give `size={value} isn't a text size; it needs a number from 1 to 512.`, and the layout's size is used. Replace the old `size=0` expectation of 1 in `flow.rs:591-616` with this.
    - **`a_fractional_region_size_is_fine`:** `size=12.5` gives no notice, and the text is 12.5.
- [ ] **Step 2: Run them to see them fail.**
  Run: `scripts/cargo-safe.sh test -p slides-engine --test text --test flow -- hidden_still bad_region fractional`
  Expected: FAIL.
- [ ] **Step 3: Implement.**
  - `footer_words` keeps the hidden filter only when the talk has a shown slide.
  - `region_size` as in Interfaces. Its call site passes `&mut notices`.
- [ ] **Step 4: Run the engine and PowerPoint suites.**
  Run: `scripts/cargo-safe.sh test -p slides-engine -p slides-pptx`
  Expected: PASS.
- [ ] **Step 5: Commit** with the message `I8 task 8: page numbers with every slide hidden, and a bad size says so`.

### Task 9: the guides and the record

**Files:**
- Modify: `docs/guide/features.md`, `docs/guide/writing-talks-for-ai.md`
- Create: `docs/checks/plan-i8.md`
- Test: the guide tests (`scripts/cargo-safe.sh test -p stagepack-studio --test ai_tool`, which prints the AI guide), plus any test that quotes the guides.

- [ ] **Step 1: Update the guides.** Describe each item from the spec's goals with one short example each:
  - `layer="back"`, with the section-slide example from the spec's goal 1;
  - the table settings, with the s2m look;
  - `size`/`color` on `<Box>`;
  - the new notices `check` gives.
- [ ] **Step 2: Write `docs/checks/plan-i8.md`** in `docs/checks/plan-i7.md`'s shape:
  - what was built;
  - the tests run on Linux, from each task's ledger line;
  - what the owner checks by hand in the editor, the show, PDF, PowerPoint and Slidev: a heading over a back video, a `rows` table, a Box caption with code, the new notices in the editor;
  - the Windows run, `scripts/test-all.ps1 -Quick`;
  - the one behaviour change for existing talks: code inside `<Text>`, and `size=` outside 1–512.
- [ ] **Step 3: Run the full quick run.**
  Run: `scripts/test-all.sh --quick`
  Expected: `all steps ok`.
- [ ] **Step 4: Commit** with the message `I8 task 9: the guides and the record`.
