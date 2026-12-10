# Plan I8: what ran, and what to check by hand

The run was on the `plan-i8` branch, in a debug build, on a Linux laptop, on 2026-12-10. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** No test reached the internet, and every library and working copy in the tests was in a scratch folder.

## What was built

Plan I8 closes the gaps found in rebuilding a real talk (`docs/superpowers/specs/2026-12-10-s2m-rebuild-gaps-design.md`).

- **A tag behind the text** (Task 1). A placed tag takes `layer="back"` (or `front`, the default). Back tags are drawn after the background and before the regions, in the order written. A `layer` that is neither gives a notice and draws in front; `layer` on a tag with no place gives a notice. The Slidev export writes back tags before the regions and puts the regions in `position:relative`, only on a slide that has a back tag. `"layer"` is now a reserved name.
- **A tag inside a sentence says so** (Task 2). A tag with `x`, `y`, `w`, `h` or `layer` written inside a paragraph, list item or table cell gets a notice naming the tag. It still draws in the line.
- **Text that runs past its region** (Task 3). `check` says *The text in region {name} runs {n} units past its height.* More than 1 unit over is reported; regions only, including `click=each` ones.
- **Text that a tag covers** (Task 4). `check` says *Region {name}'s text is under the {Tag} at {x}, {y}.* when a solid front tag lies over a drawn line of the region's text. Solid is a `Picture`, `Video`, `Model` or `Map`, or a `Box` or `Shape` with an opaque `fill` and no `fill-to`. Back tags, placed words, arrows and lines are never reported. The notice names the corner as written; the overlap uses the turned box.
- **The table look** (Task 5). Talk settings `table.lines` (`grid`, `rows`, `none`), `table.line` and `table.header`, read by the editor, the show, pictures, PDF, PowerPoint (`rows` as a bottom border on each row but the last) and Slidev (CSS). An unknown `table.lines` gives a notice and draws `grid`; an unreadable colour is reported by `check`. With none set, every output is as before.
- **Code inside `<Text>`** (Task 6). **No bug was found.** Code inside `<Text>` was already drawn in the mono font in the engine, PowerPoint, Slidev and pictures. The rebuilt talk's captions (slides 16, 19, 23 and 24) had no backticks, so they were plain text. Spec goal 6 rested on a misreading. Only regression tests were added. The owner's talk needs backticks on those four slides. Inline code has no background anywhere; that could be a later feature.
- **A Box sets its words** (Task 7). `<Box size color>` sets the size and colour of the words inside; a `<Text>` inside wins, and a Box inside a Box takes the outer one's. `color` is checked like any colour attribute. The Box's form in the inspector has two new fields, *Text size* and *Text colour*.
- **Page numbers with every slide hidden** (Task 8). The footer numbers every slide then. A bad `region.NAME: size=` (0, negative, `abc`, over 512) gives *size={value} isn't a text size; it needs a number from 1 to 512.* and the layout's size is used.
- **The guides** (Task 9): `docs/guide/features.md` and `docs/guide/writing-talks-for-ai.md`, each item with an example that `check` passes.

## Behaviour changes for existing talks

- A region `size=` outside 1 to 512 now gives a notice and the layout's size. Before, it was held to the limit (`0` became 1, `abc` was ignored).
- `"layer"` is a reserved name: a component with a prop called `layer` is refused at build. No component in the repo has one.
- Code inside `<Text>` did **not** change (Task 6).
- A talk that draws cleanly gets no new notice, and a talk with no `layer`, `table.*` or Box `size`/`color` draws as before. The engine goldens, the PowerPoint reference and the Slidev export fixtures are unchanged.

## Tests on Linux

From each task's report and the review notes:

- Task 1: engine `builtins` (five new: a back tag under the regions, the order written, a bad layer, an unplaced layer, under each piece of a `click=each` region), Slidev export, toolkit and the reserved-names tests; goldens unchanged.
- Task 2: four new `builtins` tests; red first (two seen red; the one-line case was not seen red alone). Engine suite passes.
- Task 3: engine `flow` tests (runs over, within a unit, fits, `click=each`) and `ai_tool` `check_says_when_text_runs_past_its_region`, red first. Two fixtures changed: the 32 KiB one-paragraph test now sets `region.body: h=10000`, and the list in `describe_without_a_talk_lists_every_built_in` gained `layer`.
- Task 4: seven `builtins` tests and `ai_tool` `check_says_when_text_is_covered`; four were red first, and the three no-notice ones were guards. A positive control in two of them proves the placing. A review round fixed arrows and lines counting as solid, and the notice's corner.
- Task 5: four `flow` tests, native, deck (`changing_the_table_look_redraws_the_slides`), pptx (`a_rows_table_has_only_bottom_borders`) and Slidev (`the_table_look_is_written_as_css`); `a_table_outlines_each_cell` and `tables_match_the_reference` unchanged.
- Task 6: `code_inside_inline_text_is_code` (format) and three engine tests that check the mono font; all passed from the start, so they are regression guards.
- Task 7: `a_box_sets_its_words_size_and_colour`, `a_text_inside_a_box_wins`, `a_box_inside_a_box_takes_the_outer_words_look` (red first), and `ai_tool` `a_box_colour_that_names_none_is_a_problem`.
- Task 8: `every_slide_hidden_still_numbers_the_pages`, `a_bad_region_size_is_said`, `a_fractional_region_size_is_fine`, and the `region_value_is_the_word_the_engine_reads` property test brought into line; red first.
- Task 9: `--test ai_tool` 48 passed (the guide's examples all check clean) and the full quick run, below.

## The full run

`scripts/test-all.sh --quick` did **not** end with `all steps ok`. It printed:

```
clippy: FAILED
workspace: FAILED the first time (6 tests); ok alone: a_closed_drawer_says_so a_guest_that_loops_while_loading_is_stopped; not shown to pass alone: a_first_pack_that_cannot_be_read_back_is_saved_and_says_so a_shape_shows_its_fields_with_its_values any_edits_then_a_first_save_reopen_alike the_first_save_writes_all_the_talk_uses
components: FAILED the first time (1 tests); ok alone: a_big_talk_is_checked_quickly
packaging: ok
(--quick: the release timing step and the packaging tests that stage the app were skipped)
SOME STEPS FAILED (logs in target/test-all)
```

Real failures, from I8 code, found by this run and open when this record was written:

- **Clippy**: `crates/engine/src/slide.rs:1288` (Task 8's property test) uses `.filter(..).next_back()`; clippy wants `.rfind(..)`.
- **`ui_inspector` `a_shape_shows_its_fields_with_its_values`**: a Shape's form now lists *Text size* and *Text colour* after *Padding* (Task 7's labels); the test expects the old list.
- **`untitled.rs`, three tests** (`the_first_save_writes_all_the_talk_uses`, `a_first_pack_that_cannot_be_read_back_is_saved_and_says_so`, `any_edits_then_a_first_save_reopen_alike`): the Tour template, and a title with two new Shapes, now check with *Region title's text is under the Picture at 640, 360.* (Task 4's covered-text notice). The spec says the starter and the examples check clean, so the tour or the rule needs a ruling.

Known flaky under load, seen during the plan and passing alone: builtins `a_models_still_is_drawn_at_its_view` (a 60 s wait on the 3D drawer), `a_big_talk_is_checked_quickly` and `a_picture_of_a_model_ends_cleanly_and_soon` (timing limits). In Task 3's run, `ui_slides` `no_compiler_says_so` failed only because `STUDIO_BUNDLE` was set, and an xtask Linux packaging test clashed on `target/staged-app`; neither is I8 code.

## Hand checks for the owner

None of these has been done.

- [ ] **A heading over a back video.** The section slide of the spec: `<Video … layer="back" />` and a heading, in the editor, the show, a PDF, a PowerPoint export and the Slidev export. The Slidev paint order was only string-tested; check it in a browser.
- [ ] **A `rows` table.** `table.lines: rows`, `table.line: faint`, `table.header: muted`, in the editor, the show, a PDF, and above all PowerPoint (bottom borders) and Slidev (CSS), which were only string-tested.
- [ ] **A Box caption.** `<Box size="24" color="muted">` with words, and with `<Text>` inside, in the editor, the show and both exports, and the *Text size* and *Text colour* fields in the Box's form.
- [ ] **The new notices in the editor.** Text past its region, a solid tag over text, a tag inside a sentence, a bad `layer`, a bad `table.lines`, a bad `size=`.
- [ ] **Backticks in the talk.** Put backticks on slides 16, 19, 23 and 24 of the rebuilt talk, and see the code in the mono font.
- [ ] **Windows.** `scripts/test-all.ps1 -Quick` on the owner's PC. It has not been run.

## Left over

- The Slidev export ignores `<Box size color>`, with no notice. Open for the final review.
- The editor's `region_value` (format crate) still reads the last finite `size=`, which can differ from the engine when the last one is out of range.
- A `<Box size="0">` hides its words; Box `size` has no range check.
- Slidev gives no notice for a bad `layer` or an unreadable `table.*` colour.
- The minor findings of each task's review are in the ledger.
