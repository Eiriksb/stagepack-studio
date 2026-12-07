# Plan I6: what ran, and what to check by hand

The run was on the `plan-i6` branch, in a debug build, on a 16-core Linux laptop, on 2026-12-07. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** No test reached the internet, and every library and working copy in the tests was in a scratch folder.

## What was built

Plan I6 closes the five minor points Plan I5's final review left (`docs/superpowers/plans/2026-12-07-plan-i6-i5-minors.md`).

- **Bringing back says everything it left out** (Task 1).
  - An update that couldn't come back and a large file whose name the talk now gives another file are both said, one after the other, and a test brings back both. A sentence already being said isn't added again; that branch has no test of its own (a text file and a large file clashing together), so it rests on reading the code.
  - A *Bring back* where everything comes back says nothing more.
  - A test now clicks *Bring back* in a window and reads the status line under the slide, where the sentence shows.
  - The comment on the working copy's list of added files says how an *Update* of one is told apart.
- **`Flow` says when its box is too narrow** (Task 2). Each box needs at least 120 units (20 of padding on each side, and 80 for its words). With less, `Flow` shows its labelled box: *There isn't room here for these columns: each needs 120 units. Give Flow a wider box, or fewer items.* Five items need a box at least 856 units wide: a full-width region is, half a 1920 slide isn't. The guide says so.

Two parts of I5's minors needed no new test:
- **The laid-out row.** With the floor, a box is never narrower than its 40 units of padding, so the row is exactly as wide as the boxes and arrows add up to: `n` shares and `n − 1` arrows of 64 make the box's width by construction, and `check_flow` checks those numbers.
- **`Flow` around a plain paragraph.** That's one item by the engine's rule, which `items_follow_the_rule` (`crates/engine/tests/builtins.rs`) tests with `Just words`. A component sees only how many items there are, so `Flow` with one item, which the tests draw, is the same case.

## Tests on Linux

- Task 1: `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_library_update --test recovery --test added_files --test large_files --test save_flow`: 18, 51, 28, 46 (3 ignored) and 15 passed. The new tests are `a_dropped_update_and_a_large_file_clash_are_both_said` (failed first: the clash sentence alone) and `bring_back_shows_that_an_update_couldnt_come`. Clippy with `-D warnings`: clean.
- Task 2: `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`: 4 passed. It failed first at 855.9 units, where `Flow` drew five boxes 119.98 wide. `--test builds -- --exact the_example_talk_needs_building_then_builds_and_shows --include-ignored`, with the bundle: 1 passed. All 11 example components build, and every slide, `Flow`'s full-width one included, shows with no notice.

The full run, `scripts/test-all.sh --quick`, took 6433 s and printed:

```
clippy: ok
workspace: FAILED the first time (1 tests); ok alone: a_component_placing_its_content_many_times_shows_a_box
components: ok
packaging: ok
(--quick: the release timing step and the packaging tests that stage the app were skipped)
SOME STEPS FAILED (logs in target/test-all)
```

The one failure is a time bound, in code no I6 change touches: `a_component_placing_its_content_many_times_shows_a_box` (`crates/engine/tests/talk_components.rs`) allows 6 s and took 6.6 s in the run, then passed alone in the script's rerun. The run took 6433 s, more than twice I5's 2658 s, which suggests the laptop was heavily loaded; that wasn't checked.

## Hand checks for the owner

- [ ] **A narrow `Flow`.** Put the guide's `Flow` example in a two-column layout's left column: it shows the labelled box with the sentence above. In a full-width region it draws five boxes, as before.
- [ ] **`Flow`'s boxes' heights.** From Plan I5, still open: in a full-width region, see whether boxes with fewer words stretch to the tallest one's height or keep their own.

## Left over

- The I3 known gap of at most 64 components in a paragraph stays, as designed.
