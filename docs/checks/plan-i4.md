# Plan I4: what ran, and what to check by hand

The run was on the `plan-i4` branch, in a debug build, on a 16-core Linux laptop, on 2026-12-07. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** No test reached the internet, and every library and working copy in the tests was in a scratch folder.

## What was built

Plan I4 closes the leftovers of Plans I2 and I3 (`docs/superpowers/plans/2026-12-07-plan-i4-leftovers.md`).

- **The full test run** (Task 1).
  - `scripts/test-all.sh`'s workspace step leaves out xtask, whose tests are the packaging step's.
  - With `--quick`, the packaging step leaves out `linux.rs`, whose tests stage the whole app.
  - A rerun after a failure says, test by test, which passed alone and which didn't.
  - The options can be given together: `--quick --only packaging`.
  - A staged app missing part of itself, such as its compiler bundle, is staged again.
  - `scripts/test-all.ps1` has the same changes.
- **The caret in a chip whose words wrap** (Task 2). Each of the chip's inner lines is a line for the caret: it's drawn on the row it's on, and Up and Down go through them. The parked worry that a chip's own text could be taken for its words was checked and holds: only the talk's own text is ever drawn as text that can be typed in. A test guards that now.
- **Typing and pasting next to chips** (Task 3).
  - Typing just after two chips that touch takes the look of the text before them.
  - Typing just after a chip at the start of a paragraph takes the look of the text after it.
  - Lines pasted into a chip's words are joined by one space, in the look of the words before it. An empty pasted line adds nothing.
- **A PowerPoint title holding a chip** (Task 4). The title box is still one picture. The title's words now also go in the slide's title placeholder, under the picture, with no fill and fully transparent text, so the outline view and screen readers have the title. Its links are left out there, since PowerPoint would draw them in its link colour whatever the text's own (the final review's fix).
- **An unsaved *Update*** (Task 5).
  - The working copy now keeps the files an *Update* replaced, and says which they are.
  - Bringing it back replaces the talk's copy in place, as the *Update* did, after checking it against the talk's own entry (same library, same name and file, and the source is what the entry says).
  - Save As after an *Update* now has tests, to a folder and to a `.sptx`.
- **The library** (Task 6).
  - Building it reads each component's source alone, instead of scanning the whole library once per component: building 5 now scans it once, where it scanned 6 times.
  - Opening a library file waits 2 s at most. A program still running then, such as `xdg-open` with a terminal editor, has opened it.

## Tests on Linux

- Task 1: `scripts/cargo-safe.sh test -p xtask --test test_all`: 4 passed. `scripts/test-all.sh --quick --only packaging`: `packaging: ok`, without staging (the staged app's time was unchanged).
- Task 2: `scripts/cargo-safe.sh test -p slides-engine --test text_geometry`: 61 passed. The whole `slides-engine` and `--test ui_inline` (7) passed.
- Task 3: `scripts/cargo-safe.sh test -p slides-format --test rich_edit`: 73 passed. The whole `slides-format` passed, and so did `--test ui_inline --test typing_bytes`.
- Task 4: `scripts/cargo-safe.sh test -p slides-pptx --test write`: 35 passed. The whole `slides-pptx` and `slides-pdf` passed.
- Task 5: `--test ui_library_update --test recovery`: 13 and 15 passed. `--test save_flow --test ui_untitled --test large_files --test ui_select --test templates` passed.
- Task 6: `--test library`: 26 passed (1 ignored). `--test ui_library --test library_share --test ui_library_update --test builds` passed.
- Clippy with `-D warnings`: clean.

The full run, `scripts/test-all.sh --quick`, took 4083 s and printed:

```
clippy: ok
workspace: FAILED the first time (1 tests); ok alone: draw_never_blocks_the_caller
components: FAILED the first time (2 tests); ok alone: a_big_talk_is_checked_quickly; not shown to pass alone: a_picture_of_a_model_ends_cleanly_and_soon
packaging: ok
(--quick: the release timing step and the packaging tests that stage the app were skipped)
SOME STEPS FAILED (logs in target/test-all)
```

The three failures are time bounds, and no I4 change touches their code.
- `a_picture_of_a_model_ends_cleanly_and_soon` (bound 20 s) took 63 s in the run, 153 s in the rerun, and 31 s alone just after a build.
- Run again from the same binary, it and `a_big_talk_is_checked_quickly` passed four times in a row, about 2 s for both. Under `strace` it passed in 1.1 s.
- The slow runs are the first start of a freshly built program, using little CPU (5 s of CPU in 78 s). Microsoft Defender (`mdatp`) was upgraded on this laptop the same morning and was busy throughout. Scanning a new, large debug binary before it starts would explain the wait, but that is a guess, not checked.
- The run itself took 4083 s, where earlier full runs took far less. The same cause would explain it.

## Hand checks for the owner

- [ ] **A chip that wraps.** In the starter talk, make a chip's words long enough to wrap inside it. Click on its second line: the caret is on that line. Press Up and Down: the caret goes through each of its lines, then out to the text above and below.
- [ ] **PowerPoint, on Windows.** Add a chip to a slide's title, export it, and open the file in PowerPoint:
  - the slide looks as it did;
  - the outline view shows the title's words.
- [ ] **Recovery after an Update.** Update a component from your library and don't save. Stop the app (for example, end it from the system's task list) and start it again. *Bring back* puts the library's version back in place: the component draws as the library's does, and there is no second copy of its file in the talk's `components` folder after a save.
- [ ] **Opening a library file, on Windows.** In *Components…*, open a component's file. The window doesn't wait for the editor, and an editor that is already open gets the file.
- [ ] **`scripts/test-all.ps1 -Quick`, on Windows.** It runs, its workspace step leaves out xtask, and its summary reads true.
- [ ] **`scripts/test-all.sh --quick`, after a change.** It takes minutes, not the half hour staging took. Its summary says, test by test, what passed alone after a failure.

## Left over

- ~~An *Update* undone before the app stops leaves its file in the working copy.~~ Checked in Plan I5: after the undo the talk has no unsaved change, so no working copy is kept at all, and nothing comes back. `an_update_undone_before_a_stop_comes_back_as_nothing` (`crates/app/tests/ui_library_update.rs`) guards it (`docs/checks/plan-i5.md`).
- The I3 known gap of at most 64 components in a paragraph stays, as designed.
