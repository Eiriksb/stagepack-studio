# Plan I5: what ran, and what to check by hand

The run was on the `plan-i5` branch, in a debug build, on a 16-core Linux laptop, on 2026-12-07. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** No test reached the internet, and every library and working copy in the tests was in a scratch folder.

## What was built

Plan I5 closes the seven minor points Plan I4's final review left, and adds `Flow` to the example talk (`docs/superpowers/plans/2026-12-07-plan-i5-minors-and-flow.md`).

- **Windows runs every xtask test file** (Task 1). `scripts/test-all.ps1`'s packaging step now runs xtask's `--bins` and its `addon`, `elf` and `old_systems` tests too: every test file but `linux.rs`, whose tests need bash and zstd. A test fails if a new test file isn't named there.
- **The working copy no longer hashes on the window's thread** (Task 2). While an *Update* is unsaved, the files it replaced are told apart by their pointer, not by hashing them (build included) every few seconds. Every *Update* and undo puts new bytes in place, so a second *Update* before a save is still kept; a test does two.
- **Bringing back an *Update* that can't come back says so** (Task 3). When the talk's copy of the component isn't the one the *Update* replaced (its entry changed, or it's gone), the text and the other files still come back, and the window says: *An update from your library couldn't be brought back, as the talk's copy of that component isn't what it was. Update it again if you still want it.*
- **An *Update* undone before the app stops** (Task 3) comes back as nothing: after the undo, the talk has no unsaved change, so no working copy is kept. I4's "Left over" note is corrected.
- **The wrapped-chip test** (Task 4) checks that the text before and after a chip whose words wrap is on rows of its own.
- **`Flow`** (Task 5). `fixtures/components/components/flow.rs` puts the items of a list side by side in panel boxes of equal width, with an accent arrow between each two. The example talk has a slide with it, *From an idea to a release*, before the chart slide. It isn't in the starter set, as the spec says.
- **The guide** (Task 6) gains *A flow of steps, side by side*, quoting `flow.rs` and the slide word for word.

## Tests on Linux

- Task 1: `scripts/cargo-safe.sh test -p xtask --test test_all`: 5 passed.
- Task 2: `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_library_update --test recovery`: 14 and 51 passed. Clippy with `-D warnings`: clean.
- Task 3: `--test ui_library_update --test recovery --test save_flow`: 16, 51 and 15 passed. Clippy: clean.
- Task 4: `scripts/cargo-safe.sh test -p slides-engine --test text_geometry`: 61 passed (1 ignored).
- Task 5: `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`: 4 passed; the build-and-run test builds `Flow` and draws it with 5, 1 and 8 items. `slides-engine --test chart --test text_geometry`: 39 and 61 passed. `STUDIO_BUNDLE=… --test ai_tool -- builds_only_where_always_built`: 1 passed, building the whole example talk, `Flow` included, and checking it clean.
- Task 6: `--test examples -- the_guide_quotes_only_the_examples`: 1 passed.

The full run, `scripts/test-all.sh --quick`, took 2658 s and printed:

```
clippy: ok
workspace: ok
components: FAILED the first time (1 tests); not shown to pass alone: the_example_talk_needs_building_then_builds_and_shows
packaging: ok
(--quick: the release timing step and the packaging tests that stage the app were skipped)
SOME STEPS FAILED (logs in target/test-all)
```

The failure was real, and the plan's: `the_example_talk_needs_building_then_builds_and_shows` (`crates/app/tests/builds.rs`) counts the example talk's components, and `Flow` made them 11, where it said 10. It now says 11. Run again alone with the bundle (`STUDIO_BUNDLE=$PWD/target/bundle … --test builds -- --exact the_example_talk_needs_building_then_builds_and_shows --include-ignored`), it passed: all 11 build, and every slide of the example talk, `Flow`'s included, shows with no notices.

## The final review's fix

- `elf.rs`, now run on Windows by Task 1, had two tests that copy `/bin/true` and make a Unix link, with no `#[cfg(unix)]`: on Windows the whole packaging step wouldn't have built. They're behind `#[cfg(unix)]` now, and so is `glibc_check_names_each_program_and_the_highest_need` in `xtask.rs`, which Windows ran before this plan and which would have failed there. A test (`xtask_tests_run_on_windows_keep_unix_code_behind_cfg_unix`) fails when Unix-only code in a test file Windows runs isn't behind `#[cfg(unix)]`. `scripts/test-all.sh --quick --only packaging`: ok, 48 passed. Nothing was compiled for Windows here: the Windows target isn't installed.

## Hand checks for the owner

- [ ] **`Flow` on a slide.** Copy `fixtures/components/components/flow.rs` into a talk's `components` folder, build it, and put the guide's example on a slide: five boxes of equal width across the region, an arrow between each two, and the words typed in place on the slide. Look at whether boxes with fewer words stretch to the tallest one's height or keep their own; the guide doesn't say.
- [ ] **`scripts/test-all.ps1 -Quick`, on Windows.** Its packaging step runs `addon`, `elf` and the rest, and passes.
- [ ] **An update that can't come back.** Update a component from your library and don't save. Stop the app, open the talk's `build/index.json` in a text editor and delete that component's `"origin"`, then start the app again. *Bring back* brings the text back, and the window says the update couldn't come.

## Left over

- The I3 known gap of at most 64 components in a paragraph stays, as designed.
