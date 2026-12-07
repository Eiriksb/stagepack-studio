# Plan I4: leftovers and gaps of the component library — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close what Plans I2 and I3 left open, so the component library works without known gaps:
- the caret works in a chip whose words wrap;
- a PowerPoint title that became a picture still shows in the outline;
- typing and pasting next to chips keep the text's look;
- an unsaved *Update* is kept for recovery;
- the library is scanned once, not once per component;
- opening a library file never waits on the program it opens;
- `scripts/test-all.sh --quick` is quick, and tells the truth about a test that passes alone.

**Architecture:** Each task is a small fix in the module that owns the problem, with the failing test written first. No new file formats, no interface change: `ABI_VERSION` stays 3.

**Tech Stack:** Rust. Crates: `slides-format` (`rich_edit.rs`), `slides-engine` (`text_geometry.rs`, `flow.rs`), `slides-pptx` (`write.rs`, `shapes.rs`), `stagepack-studio` (`working_copies.rs`, `library/mod.rs`, `library/opener.rs`) and `xtask` (`tests/linux.rs`). Also `scripts/test-all.sh`.

**Spec:** `docs/superpowers/specs/2026-12-03-component-library-design.md`. Plans I1–I3 completed it. This plan argues from the leftovers those plans recorded:
- `docs/checks/plan-i2.md`, "Left for I3": the deferred minor points;
- `docs/checks/plan-i3.md`, "Known gaps" and the PowerPoint outline gap under "Hand checks";
- the four findings parked at I3's final review (in the I3 hand-off, now in this plan).

The owner chose this scope on 2026-12-07: "Leftovers and gaps".

## Global Constraints

- Every change touches only the bytes it must in `slides.md` (the editor's rule since D1). Nothing here writes `slides.md` text.
- `ABI_VERSION` stays 3. No toolkit change.
- Linux and Windows. No GitHub Actions; Windows is checked by hand.
- Tests never reach the internet.
- Build and test only with `scripts/cargo-safe.sh`. Never run `cargo fmt`.
- Never `pkill`, in any form. Never run docker.
- Never run the GUI on the real display.
- Never touch the real data folders:
  - `~/.local/share/stagepack-studio`;
  - `~/.cache/stagepack-studio`;
  - `~/.local/lib`, `~/.local/bin`;
  - `~/Documents` outside the repo.
- Stage files by name (never `git add -A`). Never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`.
- No `git stash`, `reset` or `restore`.
- Commit trailer: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- No real decks, clients or organisations in fixtures.
- Clippy with `-D warnings` stays clean: `scripts/cargo-safe.sh clippy --workspace --all-targets -- -D warnings`.
- New user-facing sentences: none, except those this plan gives verbatim.

## Review Focus

1. **A chip as wide as its column, with text before and after it in the same paragraph.** The caret must still reach the text before and after it, and Up and Down must pass through each of the chip's inner lines in order. Task 2's test has text on both sides.
2. **A title holding a chip, exported to PowerPoint.** The slide must look exactly as before (the picture), and the title's words must be in the title placeholder. Task 4's test checks both the picture and the placeholder text, and that the placeholder draws nothing.
3. **Recovery after an Update in a talk with no other unsaved change.** The kept copy must hold the library's source, not the talk's old one. Task 5's test makes no text edit.
4. **A file opened from the library whose program keeps running** (a terminal editor through `xdg-open`). The window must not wait. Task 6's test uses a command that sleeps.
5. **`--quick` on a machine with no staged app.** It must neither stage (about 8 minutes, 560 MB) nor fail. Task 1's check runs the script's step list.

---

### Task 1: The full test run is honest and `--quick` is quick

Today's run (2026-12-05) had two problems:
- The workspace step ran `xtask`'s Linux package tests. With an incomplete `target/staged-app` (its `bundle` folder empty), all 13 failed.
- Two timing tests failed under that load but passed alone, and the summary still said *not shown to pass alone*: the rerun took in the 13 xtask names too, and failed because of them.

**Files:**
- Modify: `scripts/test-all.sh`
- Modify: `scripts/test-all.ps1`, its Windows twin, which `crates/xtask/tests/test_all.rs` holds to the same steps. Every change below is made in both.
- Modify: `crates/xtask/tests/linux.rs` (`staged()`, about line 26)
- Test: `crates/xtask/tests/test_all.rs`

**Interfaces:** none.

- [ ] **Step 0: Write the failing test** `both_scripts_leave_xtask_out_of_the_workspace_step` in `crates/xtask/tests/test_all.rs`. It reads both scripts as text and asserts that each one's workspace step holds `--exclude xtask`, and that each one's quick packaging step names neither `--test linux` nor `--test stage`. Run it with `scripts/cargo-safe.sh test -p xtask --test test_all` and check that it fails.

- [ ] **Step 1: Keep the workspace step off xtask.** Change `step_workspace` to `$CARGO test --workspace --exclude xtask --no-fail-fast -- ${1:+--exact "$@"}`. The packaging step runs xtask's tests.

- [ ] **Step 2: Make `--quick` leave out the slow packaging tests.** In `step_packaging`, when `quick` is 1, run xtask's tests without its `linux` and `stage` test files:
  - list the files with `ls crates/xtask/tests/*.rs`;
  - pass `--lib --bins` and each other file as `--test <name>`.

  The full run stays as it is. Fix the summary line to say what is now true: `(--quick: the release timing step and the packaging tests that stage the app were skipped)`.

- [ ] **Step 3: Give the rerun a per-test verdict.**
  - After the rerun, read the rerun log's `test <name> ... ok` lines.
  - Report the names that passed alone apart from those that didn't, in this form: `<step>: FAILED the first time (<n> tests); ok alone: <names>; not shown to pass alone: <names>`. Leave out a part with no names.
  - The step still counts as FAILED.

- [ ] **Step 4: Restage an incomplete staged app.** In `staged()`, restage unless every part `install.sh` requires is there: `stagepack-studio`, `stagepack-terminal` and `bundle/bin/rustc`. Today it checks only `stagepack-studio`. Add the list as one `const STAGED_PARTS: [&str; 3]` with a comment that it mirrors `packaging/linux/install.sh`'s check.

- [ ] **Step 5: Verify.**
  - `scripts/test-all.sh --list` still prints the five steps.
  - `bash -n scripts/test-all.sh` is clean.
  - `scripts/test-all.sh --quick --only packaging` passes without staging: no `target/staged-app` change. Check that its timestamp is unchanged.
  - `scripts/cargo-safe.sh test -p xtask --test linux --no-run` compiles.
  - `scripts/cargo-safe.sh test -p xtask --test test_all` passes. The `.ps1` changes are checked only by that test and by the owner on Windows: add them to the hand checks in Task 7.
  - Record the commands and their output in the report.

- [ ] **Step 6: Commit** `scripts/test-all.sh`, `scripts/test-all.ps1`, `crates/xtask/tests/test_all.rs` and `crates/xtask/tests/linux.rs`: `I4 task 1: --quick skips staging, the workspace step leaves out xtask, and the rerun says which tests passed alone`.

Ruling (planner): the two timing bounds (`a_guest_that_loops_while_loading_is_stopped`, 5 s; `a_component_placing_its_content_many_times_shows_a_box`, 6 s) stay as they are. Each guards against a hang of 45 s to 100 s, and the script's rerun covers a loaded machine. Cost if wrong: a bound changed in two tests.

---

### Task 2: The caret in a chip whose words wrap

`place_inline` (`crates/engine/src/text_geometry.rs`, about line 562) merges every inner line's stops into the paragraph's one line that holds the chip. On a chip's second inner line, the caret is therefore drawn on the first line's row, and Up and Down skip the inner lines.

There is a second, parked problem. `Flow::inline_element` (`crates/engine/src/flow.rs`, about line 1202) takes the drawing's **first** text as the chip's words. That is wrong for a component that draws text of its own before its children.

**Files:**
- Modify: `crates/engine/src/text_geometry.rs` (`place_inline`)
- Modify: `crates/engine/src/flow.rs` (`inline_element`)
- Test: `crates/engine/tests/text_geometry.rs` (after `stops_go_around_and_through_a_chip`)

**Interfaces:** none new. `TextLayout::caret`, `line_move` and `hit` keep their signatures.

- [ ] **Step 1: Write the failing tests** in `crates/engine/tests/text_geometry.rs`, using that file's `chip_deck`, `caret`, `at`, `near` and `LineMove`:

```rust
#[test]
fn a_chip_whose_words_wrap_has_a_caret_on_each_of_its_lines() {
    // The chip's words are longer than the column, so they wrap inside it.
    let words = "word ".repeat(40);
    let words = words.trim_end();
    let source = format!("# T\n\nBefore <Chip>{words}</Chip> after.\n");
    let mut d = chip_deck(&source);
    let chip = d.inline_elements(0)[0].rect;
    let layout = d.text_layout(0);
    let open = "Before ".len();
    let first_word = open + 3;
    let last_word = first_word + words.len();
    let top = |offset: usize| caret(&layout, 1, at(1, offset)).top;
    // The first and last letters of the words are on different rows, both inside the chip.
    assert!(top(last_word) > top(first_word) + 1.0, "{} {}", top(first_word), top(last_word));
    assert!(chip.y <= top(first_word) && top(last_word) < chip.y + chip.h);
    // Down from the words' start goes one inner line down, still in the words.
    let down = layout.line_move(1, at(1, first_word), LineMove::Down, None);
    assert!(first_word < down.offset && down.offset < last_word, "{down:?}");
    assert!(top(down.offset) > top(first_word) + 1.0);
    // Up from the words' end comes back up an inner line, not out of the paragraph.
    let up = layout.line_move(1, at(1, last_word), LineMove::Up, None);
    assert!(first_word <= up.offset && up.offset < last_word, "{up:?}");
    // The text around it keeps its caret: before the chip on a row above its last inner line,
    // after it (the paragraph's end) on a row below its first.
    let end = last_word + 3 + " after.".len();
    assert!(top(0) < top(last_word));
    assert!(top(end) > top(first_word));
}

mod numbered {
    use toolkit::prelude::*;

    /// Draws a number of its own before its words, as a step would.
    #[component]
    pub fn Numbered(children: Children) -> Element {
        row_of(vec![text("1."), Element::from(children)])
    }
}

#[test]
fn a_chip_that_draws_its_own_text_first_still_types_in_its_words() {
    let mut registry = builtin_registry();
    registry.add(numbered::Numbered_component());
    let source = "# T\n\nSee <Numbered>abc</Numbered> here.\n";
    let mut d = Deck::with_registry(Box::new(NoFiles), Fonts::bundled_only(), source.to_string(), registry);
    let words = d.inline_elements(0)[0].words_rect().expect("it has words");
    let layout = d.text_layout(0);
    // "See " is 0..4, the opening marker 4..7, "abc" 7..10.
    let x = |offset: usize| caret(&layout, 1, at(1, offset)).x;
    assert!(near(x(7), words.x, 0.5) && near(x(10), words.x + words.w, 0.5), "{} {} against {words:?}", x(7), x(10));
}
```

The offsets count from the start of the paragraph's text, where each marker is 3 bytes (`MARKER_LEN`), as in `stops_go_around_and_through_a_chip`. `text("1.")` stands for the toolkit's maker of a text element. Use the prelude's real name for it, which the guide's examples show.

- [ ] **Step 2: Run them** with `scripts/cargo-safe.sh test -p slides-engine --test text_geometry chip`. Expected: both FAIL. In the first, the inner lines share one row. In the second, the words are the `1.`.

- [ ] **Step 3: Fix `place_inline`.** When `words` has more than one line, replace the paragraph's line that holds `range.start` with:
  - the words' lines, each keeping its own `top` and `height`;
  - on the first, the paragraph line's stops before `range.start` and the stop `(range.start, rect.x)`;
  - on the last, the stop `(range.end, rect.x + rect.w)` and the paragraph line's stops after `range.end`.

  With one inner line or none, keep today's behaviour. Lines stay in offset order, which `line_of`, `own_stops` and `nearest` rely on.

- [ ] **Step 4: Fix `inline_element`.** Take the words from the `DrawnText` that came from the tag's content, not the first one. Find how the flow marks content text (a component's own `text(...)` has no source range in the paragraph), and pick by that. Write a one-line comment saying how. If no text came from the content, `words` is `None`, as for a chip without words.

- [ ] **Step 5: Run the tests again.** Run the file and `scripts/cargo-safe.sh test -p slides-engine`, then `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_inline`. Expected: all pass.

- [ ] **Step 6: Commit** the three files: `I4 task 2: the caret has a row on each line of a chip's wrapped words, and a chip's words are its content's text`.

---

### Task 3: Typing and pasting next to a chip keep the text's look

These are two findings parked at I3's final review, both in `crates/format/src/rich_edit.rs`:
- **`typing_style_at`** (about line 1050). After a closing or lone marker, it takes `style_around` at the element's start, and that is the previous element's marker (default style) when two chips touch. At offset 0 it returns `Style::default()` outright.
- **`TextEdit::paste`** in words (about lines 424–440). It joins pasted paragraphs with a `Style::default()` space. An empty pasted paragraph still adds its space, which gives a double space.

**Files:**
- Modify: `crates/format/src/rich_edit.rs`
- Test: `crates/format/tests/rich_edit.rs`

**Interfaces:** none new.

- [ ] **Step 1: Write the failing tests** in `crates/format/tests/rich_edit.rs`, using that file's existing helpers for building a paragraph from markdown and reading the caret style. Name them:
  - `typing_after_two_touching_chips_takes_the_text_before_them`: in `**Bold <Chip>a</Chip><Chip>b</Chip>**`, the caret just after the second chip types bold.
  - `typing_after_a_chip_at_the_start_takes_the_text_after_it`: in `<Chip>a</Chip>**bold**`, the caret just after the chip types bold.
  - `pasted_lines_in_a_chip_are_joined_by_one_space_in_their_look`: pasting the fragment `**one**`, an empty paragraph and `**two**` into a chip's bold words gives the words `one two`, all bold, with one space.

- [ ] **Step 2: Run them** with `scripts/cargo-safe.sh test -p slides-format --test rich_edit` and check that the three fail for the reasons above.

- [ ] **Step 3: Fix `typing_style_at`.** When looking back from an element's start, skip whole earlier elements (their markers and words) to the nearest text outside any element. If there is none before, take the nearest text after the element. Fall back to `Style::default()` only when the paragraph has no such text.

- [ ] **Step 4: Fix the paste join.** Leave out empty paragraphs before joining. Give each joining space the style of the span before it, with `element` cleared, as `unmarked` does.

- [ ] **Step 5: Run the tests again.** Run `scripts/cargo-safe.sh test -p slides-format`, including the proptests in `rich_edit.rs`, and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_inline --test typing_bytes`. Expected: all pass.

- [ ] **Step 6: Commit** the two files: `I4 task 3: typing after touching chips or a chip at the start takes the text's look, and pasted lines in a chip join with one space`.

---

### Task 4: A PowerPoint title that became a picture is still the slide's title

In `crates/pptx/src/write.rs`:
- `title_of` picks the title layer's first text element.
- The export loop then swaps that element for its picture (`deck.text_pictures`).
- `element_xml(.., is_title: true)` gets a picture, so no title placeholder is written. The slide uses the `titleOnly` layout with an empty title, and PowerPoint's outline view shows no title for that slide.

Ruling (planner): when the title element became a picture, write the title placeholder too.
- It goes under the picture, at the same rectangle, holding the title's plain words with the markers and stand-ins removed.
- It has no fill, and its text is fully transparent (`<a:alpha val="0"/>` on the run fill), so the slide looks exactly as before.
- The picture keeps the alt text it has today.

Cost if wrong: one XML piece. A hidden placeholder (`hidden="1"`) was the other way, but hidden shapes may be left out of the outline.

**Files:**
- Modify: `crates/pptx/src/write.rs`, and `crates/pptx/src/shapes.rs` if the placeholder writer needs a transparent-text option
- Test: `crates/pptx/tests/write.rs`

**Interfaces:**
- Consumes: `Deck::text_pictures(index) -> Vec<(usize, usize, NativeElement)>`.

- [ ] **Step 1: Write the failing test** `a_title_with_a_chip_is_a_picture_and_still_the_title` in `crates/pptx/tests/write.rs`:
  - Export a one-slide talk whose title is `# Plan <Chip>new</Chip>`. Use the chip component the file's inline tests already register; if there is none, the `Box` built-in inline, `# Plan <Box>new</Box>`.
  - Assert that slide 1's XML holds one `<p:pic>`.
  - Assert that it holds a `<p:sp>` with `<p:ph type="title"/>` whose text is `Plan new`, with no U+FFF9, U+FFFB, U+FFFC or U+2063 in it.
  - Assert that the placeholder's runs carry `<a:alpha val="0"/>` and that it has `<a:noFill/>`.
  - Assert that the placeholder comes before the picture in the shape tree, so it is under it.

- [ ] **Step 2: Run it** with `scripts/cargo-safe.sh test -p slides-pptx --test write a_title_with_a_chip`. Expected: FAIL (no title placeholder).

- [ ] **Step 3: Implement.** In the export loop, when the element at `title_at` was swapped for a picture:
  - first write the title placeholder from the original text element, with its paragraphs' text cleaned as PDF text is (the filter Plan I3 added in `crates/pdf/src/lib.rs`; reuse it if it is public, or move it to `slides-engine` where both can use it);
  - make the fill transparent and the text alpha 0;
  - then write the picture.

  Each gets its own shape id.

- [ ] **Step 4: Run the tests again** with `scripts/cargo-safe.sh test -p slides-pptx` and `scripts/cargo-safe.sh test -p slides-pdf`. Expected: all pass.

- [ ] **Step 5: Commit** the changed files: `I4 task 4: a PowerPoint title that became a picture keeps its words in the title placeholder`.

---

### Task 5: An unsaved *Update* is kept for recovery, and Save As writes replaced files

`WorkingCopies::job` (`crates/app/src/working_copies.rs`, about line 472) skips a keep when `Kept` equals the last one. `Kept.files` holds only the added files' **paths**. An *Update* (`Document::update_from_library`) replaces the contents of files already listed, at the same paths, so a keep after it can be skipped and the recovery copy keeps the talk's old source. Save As with replaced files has no test (I2 leftover).

**Files:**
- Modify: `crates/app/src/working_copies.rs` (`Kept`, `job`)
- Test: `crates/app/tests/ui_library_update.rs`

**Interfaces:** none new.

- [ ] **Step 1: Write the failing tests** in `crates/app/tests/ui_library_update.rs`, using its `kicker_talk`, `library_kicker_at`, `library_looked_at_again`, `select`, `library_source` and `save` helpers, and the recovery folder the setup gives (read `recovery.rs` tests for how a kept copy's files are read back).
  - `an_unsaved_update_is_kept_for_recovery`:
    - Open a talk with a copy of the library's Kicker, with nothing unsaved.
    - Change the library's Kicker, look again, and press *Update*.
    - Let the working copy be kept, as `recovery.rs` tests wait for it.
    - Assert that the kept copy's `components/<kicker file>.rs` equals `library_source(&setup, "Kicker")`.
  - `save_as_after_an_update_writes_the_librarys_files`:
    - After *Update*, use Save As to a new folder, and to a new `.sptx` in a second test step.
    - Assert that the new folder's (or the packed talk's) component source and build are the library's.
    - Assert that `build/index.json`'s entry has the library's source hash.
    - Assert that the original folder still holds the old source.
  - The first test should fail before Step 3. If it passes already, report that the leftover isn't reproduced, keep the test, and skip Step 3.

- [ ] **Step 2: Run them** with `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_library_update`.

- [ ] **Step 3: Fix `Kept`.** Make `files` hold `(path, content hash)` pairs, using the crate's existing source hash function, so a file replaced in place makes a new keep.

- [ ] **Step 4: Run the tests again** with `--test ui_library_update --test recovery --test save_flow --test ui_untitled`. Expected: all pass.

- [ ] **Step 5: Commit**: `I4 task 5: an unsaved Update is kept for recovery, and Save As after one is tested`.

---

### Task 6: The library is scanned once, and opening a file doesn't wait

`Library::entries()` (`crates/app/src/library/mod.rs`, about line 171) scans the whole folder and hashes every source. `Library::entry(tag)` calls it, and `build_library` and `build_imported` call `entry` inside the check run before each component is built. A library of n components therefore costs n + 1 scans per build.

`system_opener` (`crates/app/src/library/opener.rs`) runs `xdg-open` with `.status()`. Through a terminal editor, that waits until the editor is closed.

**Files:**
- Modify: `crates/app/src/library/mod.rs`
- Modify: `crates/app/src/library/opener.rs`
- Test: `crates/app/tests/library.rs`

**Interfaces:**
- Produces: `Library::source_hash_of(&self, file: &str) -> Option<String>`. It reads only `components/<file>.rs` (after `safe_stem`) and hashes it. Used by the build checks in place of `entry(tag)`.
- Produces: `#[doc(hidden)] pub fn scans_for_test(&self) -> usize`, counting calls of `entries()`, behind no feature (a plain counter in a `Cell`).
- Produces: `pub fn opener_from(make: fn(&Path) -> Command) -> Opener` in `library/opener.rs`. `system_opener()` becomes `opener_from(opening)`. `Opener`'s type stays as it is.

- [ ] **Step 1: Write the failing tests** in `crates/app/tests/library.rs`.
  - `building_the_library_scans_it_once_or_twice`: with a scratch library of 5 components and the test compiler the file already uses, `build_library` leaves `scans_for_test()` at most 2 more than before.
  - `opening_a_file_does_not_wait_for_its_program`, for Unix only (`#[cfg(unix)]`):
    - Build the opener with `opener_from(|_| { let mut c = Command::new("sh"); c.args(["-c", "sleep 30"]); c })`.
    - Call it on a scratch file.
    - Assert that it returns `Ok(())` within 5 s.
  - `a_program_that_fails_at_once_is_an_error`, `#[cfg(unix)]`: with `sh -c "exit 3"`, the opener returns `Err`.

- [ ] **Step 2: Run them** with `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test library`. Expected: the scan and wait tests FAIL.

- [ ] **Step 3: Implement.**
  - **The build checks.** Let them use `source_hash_of(file)`. The check callbacks get the component's file stem: pass `info.file`'s stem through `build_where`.
  - **The opener.**
    - Spawn the program and wait at most 2 s (poll `try_wait` every 50 ms).
    - If it ended unsuccessfully in that time, return `Err` with the message it gives today. If it ended successfully, or is still running, return `Ok(())`.
    - If it is still running, hand the child to a detached thread that waits for it, so it isn't left as a zombie.
    - Update the doc comment. Name the 2 s as `const OPENER_WAIT: Duration`.

- [ ] **Step 4: Run the tests again** with `--test library --test ui_library --test library_share --test ui_library_update`. Expected: all pass.

- [ ] **Step 5: Commit** the three files: `I4 task 6: the library is scanned once per build, and opening a library file doesn't wait for its program`.

---

### Task 7: The record and the guides

**Files:**
- Create: `docs/checks/plan-i4.md`
- Modify: `docs/checks/plan-i3.md`. Under "Known gaps", mark the wrapped-chip caret as fixed by I4. Under the PowerPoint hand check, say the title gap is fixed, and keep the outline check as a hand check.
- Modify: `docs/guide/components.md` only if it mentions either gap. Use grep to find out; don't add new text otherwise.

- [ ] **Step 1: Write `docs/checks/plan-i4.md`** in `plan-i3.md`'s shape:
  - What ran: the branch, the build and the date.
  - What was built: one line per task.
  - Tests on Linux: the commands and their result lines, from the task reports.
  - Hand checks for the owner:
    - in the app, a chip wider than its column: click on its second line, then Up and Down;
    - in PowerPoint on Windows, the starter talk with a chip added to a title: the outline view shows the title, and the slide looks as before;
    - Windows: opening a library file in Notepad returns at once;
    - after the full run, `scripts/test-all.sh --quick` takes minutes, not tens of minutes, and its summary reads true.
  - Left over: anything a task report parked.

- [ ] **Step 2: Run the full test run** with `scripts/test-all.sh --quick`, in the background, logging to the scratchpad. Record its summary in `plan-i4.md` exactly as it printed.

- [ ] **Step 3: Commit** the docs: `I4 task 7: the record and the hand checks`.
