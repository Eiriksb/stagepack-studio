# Plan I7: what ran, and what to check by hand

The run was on the `plan-i7` branch, in a debug build, on a Linux laptop, on 2026-12-08. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** No test reached the internet, and every library and working copy in the tests was in a scratch folder.

## What was built

Plan I7 closes the gaps found in making a real talk (`docs/superpowers/specs/2026-12-08-s2m-gaps-design.md`).

- **Colours you can see through** (Task 1). `#rrggbbaa` and `#rgba` are read anywhere a colour is written. `color.background` stays solid, and `check` says so. The inspector's colour picker shows a see-through colour's RGB and leaves it alone; a pick writes a solid colour. Pasted colours and the Slidev export keep the alpha.
- **A fill that fades** (Task 2, component interface version 4). `<Box>` and `<Shape>` take `fill-to` and `fill-direction` (`right`, `left`, `down`, `up`); `fill-to` without `fill` is a problem. Components have `.fill_to(colour, FadeDirection::…)`. PowerPoint gets a gradient (`a:lin ang` 0, 10800000, 5400000, 16200000), Slidev a CSS gradient.
- **Placing an item's parts** (Task 3). `children.lead(i)` and `children.sub_items(i)`. `Children` is now `Clone`, not `Copy`.
- **`Flow` columns** (Task 4). An item with sub-items is a column: its words as a heading over a box for each sub-item; arrows are level beside the headings.
- **A shape given a width keeps it in a row** (Task 5). `Steps`' circles stay round beside long words.
- **A footer** (Task 6). `footer: …` talk setting, `footer.hidden: true` slide setting, `n / total` over the shown slides, a hidden slide shows the name and no number. Two bugs found by the deck test and fixed: the drawn-layer key ignored text, and every layer without a source was taken for the background.
- **A region's text size** (Task 7). `region.NAME: size=N` sets all text in the region, tables included; headings keep their ratio; held to the text-size limits.

## Tests on Linux

From each task's report:

- Task 1: `--test clipboard` 46 passed; `--features test-hooks --test ui_inspector` 40 passed; toolkit `colour`, engine `render`, pptx `write`, slidev `export` and `ai_tool` pass. Failed first: clipboard `the_colour_and_link_rules_are_exact`; toolkit and engine render red as well. The inspector, pptx and ai_tool tests are guards that passed before the change.
- Task 2: toolkit `interface_v4.rs` and `interface_v1`–`v3`; engine (goldens unchanged); pptx 38 passed; slidev `a_fading_box_is_a_css_gradient` (red first); `ai_tool` 44; `ui_inspector` 40; the examples against interface 4. The toolkit tests were written with the code, so not seen red.
- Task 3: toolkit, engine (goldens unchanged) and components `sandbox` 43 passed. `a_sub_items_words_are_its_own_bytes` red first.
- Task 4: examples tests `render_with_sub_items`, `flow_arrows_are_level`, `flow_columns_hold_a_box_for_each_sub_item` (the last two red first); engine `words_placed_by_a_sub_item_keep_their_own_source_range`; the builds test and the guide test pass. Once under load three examples tests hit `TookTooLong`; alone, 6 of 6 passed.
- Task 5: `a_sized_shape_keeps_its_width_beside_long_text` (red first, width 1.24); engine suite, examples 6 of 6 and the builds test pass.
- Task 6: format, engine, pptx 1280 passed with goldens unchanged; deck suite 56 passed; `ai_tool` 44 and `ai_tool_mcp` 9 passed. The implementation came before the tests.
- Task 7: engine `flow` suite 48 passed, four new tests (red first: table [40,40,40,40], words 40 beside 24, size=0, title [64] vs [48]); `region_words` property test extended.
- Task 8: guide tests, below.

- `scripts/cargo-safe.sh test -p stagepack-studio --test ai_tool`: 44 passed (the `guide` command prints the AI guide).
- `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`: 6 passed (the guide quotes only the examples).
- `scripts/cargo-safe.sh clippy --workspace --all-targets -- -D warnings`: clean after the two fixes below. `-p slides-engine --test flow`: passes.

## The full run

`scripts/test-all.sh --quick` printed:

```
clippy: FAILED
workspace: FAILED the first time (2 tests); ok alone: a_runner_that_dies_stops_asking_for_frames once_the_drawer_is_closing_nothing_starts_another
components: ok
packaging: ok
(--quick: the release timing step and the packaging tests that stage the app were skipped)
SOME STEPS FAILED (logs in target/test-all)
```

- **Clippy** was a real failure: `shape_element` in `crates/engine/src/builtins.rs` had 8 arguments (Task 2's fade) and `region_size` in `crates/engine/src/slide.rs` used `.last()` on a double-ended iterator (Task 7). Fixed in this commit with `#[allow(clippy::too_many_arguments)]` and `.next_back()`; the workspace clippy with `-D warnings` is clean afterwards. The run itself was not repeated.
- **The two test failures** are in `ui_map.rs` and the app's window tests, code no I7 change touches; the script's rerun passed both alone. No `TookTooLong` came up in the example tests.

## Hand checks for the owner

None of these has been done.

- [ ] **The cover.** A video at full size, a `<Box>` over it with `fill="#0e1114f7" fill-to="#0e111433"`, and the title over that: the video shows through on the right. The same in a PDF and a PowerPoint export.
- [ ] **The footer.** With `footer: Example talk` and `footer.hidden: true` on the cover: every other slide shows the name and `n / total`, and hiding a slide renumbers the rest, in the editor, the show and both exports.
- [ ] **`Flow` columns.** The example talk's pipeline slide: headings over boxes, arrows level beside the headings, and a sub-item's words typed in place.
- [ ] **A sized table.** `region.left: size=24` with a table in it.
- [ ] **`Steps`.** Round circles beside a long item.
- [ ] **Windows.** `scripts/test-all.ps1 -Quick`.

## Left over

- `Children` no longer being `Copy` can stop a talk's own component that used `children` twice by value from compiling; the guide says to write `children.clone()`.
