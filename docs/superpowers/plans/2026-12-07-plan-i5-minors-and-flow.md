# Plan I5: I4's deferred minors, and a flow diagram — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the seven minor points I4's final review left (`docs/checks/plan-i4.md`), and add `Flow`, a five-column flow diagram, as an example component the guide shows, the one `s2m-teknisk` piece the spec says can be written with what exists.

**Architecture:** The minors are small fixes, each in the module that owns it, with a test written first. `Flow` is an ordinary component in the example talk `fixtures/components`: it lays the items of the list between its tags out as equal boxes in a row, with an arrow between each two. The guide gains a section quoting it, word for word. No toolkit change: `ABI_VERSION` stays 3.

**Tech Stack:** Rust. Crates: `stagepack-studio` (`working_copies.rs`, `document/files.rs`, `workspace_view/saving.rs`, `added_files.rs`), `slides-engine` (tests only), `slides-components` (tests only), `xtask` (tests only). Also `scripts/test-all.ps1`, `fixtures/components`, `docs/guide/components.md`.

**Spec:** `docs/superpowers/specs/2026-12-03-component-library-design.md`. Plans I1–I4 completed it. This plan argues from:
- `docs/checks/plan-i4.md` and the I4 final review's deferred minors (listed in Task 1–4's headers);
- the spec's Non-goals: "The five-column flow diagram can be written as a component with this project, but isn't in the starter set."

The owner chose this scope on 2026-12-07: "I4's minors + flow diagram".

## Global Constraints

- `ABI_VERSION` stays 3. No toolkit change.
- Every limit of today's components holds: ASCII names, the forbidden macros, toolkit only, at most 4 MiB a build and 16 MiB a talk.
- `Flow` is **not** added to the starter set (the spec says so): it goes in `fixtures/components` only, as an example the guide quotes.
- Each example component is at most 45 lines (`the_starters_use_the_toolkits_makers`).
- The guide may quote only code that is in the example talk, word for word (`the_guide_quotes_only_the_examples`).
- The chart slide stays the **last** slide of `fixtures/components/slides.md` (`the_example_talk_builds_its_chart_one_bar_per_click`).
- No real decks, clients or organisations in fixtures or the guide.
- Linux and Windows. No GitHub Actions; Windows is checked by hand.
- Tests never reach the internet.
- Build and test only with `scripts/cargo-safe.sh`. Never run `cargo fmt`.
- Never `pkill`, in any form. Never run docker. Never run the GUI on the real display.
- Never touch the real data folders: `~/.local/share/stagepack-studio`, `~/.cache/stagepack-studio`, `~/.local/lib`, `~/.local/bin`, `~/Documents` outside the repo.
- Stage files by name (never `git add -A`). Never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`.
- No `git stash`, `reset` or `restore`.
- Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **`<Flow>` with one item, or with more than five.** One item is one box the full width, with no arrow; eight items are eight narrower boxes and seven arrows, none past the region's right edge. Task 5's test renders 1, 5 and 8 items.
2. **`<Flow>` with words that aren't a list.** Content that isn't a list gives one item (the spec's rule for `items()`), so it's one box. Task 5's one-item case covers it.
3. **Bring-back when the talk's copy is gone.** The component was removed from the talk on disk between the sessions: the text and the other files come back, and the window says the update didn't. Task 3's test changes the entry's origin on disk; the same code path skips a missing entry.
4. **An *Update* done twice before a save.** The second must be kept too, with only a pointer comparison telling them apart. Task 2's test does two.
5. **`test-all.ps1` after a new xtask test file.** Task 1's test fails when a file in `crates/xtask/tests` isn't named in the Windows packaging step (other than `linux.rs`).

---

### Task 1: Windows runs every xtask test file but the Linux package's

I4 minor: "Windows' `test-all.ps1` no longer runs xtask's `elf` and `addon` tests". The workspace step leaves out xtask now, and the Windows packaging step names only some files.

**Files:**
- Modify: `scripts/test-all.ps1` (the `'packaging'` step's `$pk` list)
- Test: `crates/xtask/tests/test_all.rs`

**Interfaces:** none.

- [ ] **Step 1: Write the failing test** in `crates/xtask/tests/test_all.rs`, using its `part` helper:

```rust
#[test]
fn windows_packaging_step_names_every_xtask_test_file_but_linux() {
    let ps1 = std::fs::read_to_string(repo().join("scripts/test-all.ps1")).unwrap().replace("\r\n", "\n");
    let packaging = part(&ps1, "'packaging' {", "if (-not $Quick)");
    assert!(packaging.contains("'--lib'") && packaging.contains("'--bins'"), "{packaging}");
    for entry in std::fs::read_dir(repo().join("crates/xtask/tests")).unwrap() {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
        if path.extension().is_some_and(|ext| ext == "rs") && stem != "linux" {
            assert!(packaging.contains(&format!("'--test', '{stem}'")), "{stem} isn't run on Windows:\n{packaging}");
        }
    }
}
```

- [ ] **Step 2: Run it.** `scripts/cargo-safe.sh test -p xtask --test test_all -- --exact windows_packaging_step_names_every_xtask_test_file_but_linux`. Expected: FAIL, naming `addon` (or `elf`).

- [ ] **Step 3: Write the list.** In `$pk`, add `'--bins'` after `'--lib'`, and `'--test', 'addon'`, `'--test', 'elf'`, `'--test', 'old_systems'`, in the order of the files' names with the ones there. Each pair is written `'--test', '<stem>'` (one space after the comma), as the test reads it. `addon.rs`'s Unix-only tests are behind `#[cfg(unix)]` and don't build on Windows; `old_systems.rs` holds only ignored tests. Change the comment above `$pk` to say it runs every xtask test file but `linux.rs`.

- [ ] **Step 4: Run it.** Same command. Expected: PASS. Then `scripts/cargo-safe.sh test -p xtask --test test_all`: 5 passed.

- [ ] **Step 5: Commit** `scripts/test-all.ps1` and `crates/xtask/tests/test_all.rs`: "I5 task 1: Windows runs every xtask test file but the Linux package's".

### Task 2: the keep tick compares replaced files by pointer, not by hash

I4 minors: "the keep tick hashes every replaced file, build `.wasm` included, on the window's thread while an *Update* is unsaved", and "`working_copies.rs:44`: *A file added never changes* is no longer true".

**Files:**
- Modify: `crates/app/src/working_copies.rs` (`Kept`, `job`)
- Test: `crates/app/tests/ui_library_update.rs`

**Interfaces:** none outside the file.

- [ ] **Step 1: Write the guard test** `a_second_update_before_a_save_is_kept_again` in `ui_library_update.rs`, beside `an_unsaved_update_is_kept_for_recovery` and built as it is (`kicker_talk_kept` with a `Recovery`, `update_kicker`, `wait(cx, 1_500)`, `typing.settle(cx)`, `Recovery::find`). After the first *Update* (size 30) is kept, call `library_kicker_at(&setup, 36, cx)`, select `<Kicker`, click `INSPECTOR_UPDATE_ID`, assert `words(..)` is `["size 36"]`, wait and settle again. Assert the copy found holds `library_source(&setup, "Kicker")` (the size-36 source) at `components/kicker.rs`, and `found.replaced` is still `["build/kicker.wasm", "components/kicker.rs"]`.

- [ ] **Step 2: Run it.** `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_library_update -- --exact a_second_update_before_a_save_is_kept_again`. Expected: PASS. This is a refactor under a green test: the test pins the behaviour the hash gave (a file replaced again in place is kept again), and the next step changes how it's told.

- [ ] **Step 3: Compare by pointer.** In `Kept`, `replaced` becomes `Vec<(String, Held)>`, where `Held` is a private newtype over `Arc<[u8]>` whose `PartialEq` is `Arc::ptr_eq`. Every *Update* and undo puts a new `Arc` in `AddedSet`, so a pointer that's the same is the same bytes; one that differs at worst writes the copy once more. `job` no longer calls `source_hash`. Reword the comment on `files` to: "The files added to the talk that the text uses, by their path in it. A file added is only replaced as a whole, by an update from your library, and those are in `replaced`." and the one on `replaced` to say it holds the bytes, compared by pointer.

- [ ] **Step 4: Run it and its neighbours.** `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_library_update --test recovery`. Expected: all pass. Then clippy: `scripts/cargo-safe.sh clippy -p stagepack-studio --all-targets --features test-hooks -- -D warnings`, clean.

- [ ] **Step 5: Commit** `crates/app/src/working_copies.rs` and `crates/app/tests/ui_library_update.rs`: "I5 task 2: the keep tick tells a replaced file by its pointer, not its hash".

### Task 3: bringing back says when an update couldn't come back

I4 minors: "bring-back drops a replaced file silently when the talk's entry no longer matches or `replace_component` fails"; "`bring_back`'s doc still says *as one edit to undo*"; "the *Update undone before a crash* leftover may be stale after Task 5".

**Files:**
- Modify: `crates/app/src/added_files.rs` (new constant), `crates/app/src/document/files.rs` (`recover_kept`, `bring_back_replaced`), `crates/app/src/workspace_view/saving.rs` (`bring_back`'s doc)
- Test: `crates/app/tests/ui_library_update.rs`

**Interfaces:**
- Produces: `pub const UPDATE_NOT_BROUGHT_BACK: &str` in `stagepack_studio::added_files`, exactly: `"An update from your library couldn't be brought back, as the talk's copy of that component isn't what it was. Update it again if you still want it."`

- [ ] **Step 1: Write the failing test** `an_update_that_cant_come_back_says_so`. As `an_unsaved_update_is_kept_for_recovery`, up to `Recovery::find`. Then rewrite the talk's `build/index.json` on disk with the Kicker entry's `origin` removed (read it with `serde_json`, set `components[i]["origin"]` to null for `tag == "Kicker"`, write it back). Open the folder with `Document::open`, call `recover_kept(&found)`, and assert:
  - `kicker_words(&mut back)` is `["size 24"]` (the talk's copy stays);
  - `back.take_message()` is `Some(UPDATE_NOT_BROUGHT_BACK.to_string())`.

- [ ] **Step 2: Run it.** `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_library_update -- --exact an_update_that_cant_come_back_says_so`. Expected: FAIL at the message (`None`).

- [ ] **Step 3: Say so.** `bring_back_replaced` returns `usize`, the count of builds in `builds` whose kept source and build are both in `replacing` but weren't brought back (no matching entry, a check failed, or `replace_component` gave `Err`). In `recover_kept`, when that's more than 0, set the document's message to `UPDATE_NOT_BROUGHT_BACK`; if a message is already set (such as `KEPT_FILE_CLASH`), put ours after it, joined by one space. Reword `bring_back`'s doc in `workspace_view/saving.rs` to: "Takes back the unsaved changes from last time: the text and its files as one edit to undo, and each update from your library as one more."

- [ ] **Step 4: Run it.** Same command. Expected: PASS.

- [ ] **Step 5: Write the check of the recorded leftover**, `an_update_undone_before_a_stop_comes_back_as_nothing`. As `an_unsaved_update_is_kept_for_recovery`, but after `update_kicker` undo it (the same undo `update_replaces_the_copy_and_undo_brings_it_back` uses), then wait and settle. Then: if `Recovery::find(&place)` finds a copy, `recover_kept` on a fresh `Document::open` leaves `kicker_words` at `["size 24"]` and adds no path starting `components/kicker-`. A copy not found passes too.

- [ ] **Step 6: Run it.** `... --exact an_update_undone_before_a_stop_comes_back_as_nothing`. Expected: PASS (the I4 reviewer's reading). If it fails, the leftover is real: debug it with superpowers:systematic-debugging, fix it in this task, and ledger a ruling.

- [ ] **Step 7: Run the neighbours.** `--test ui_library_update --test recovery --test save_flow`, all pass; clippy as in Task 2, clean.

- [ ] **Step 8: Commit** `crates/app/src/added_files.rs`, `crates/app/src/document/files.rs`, `crates/app/src/workspace_view/saving.rs` and `crates/app/tests/ui_library_update.rs`: "I5 task 3: bringing back says when an update couldn't come back, and an undone update comes back as nothing".

### Task 4: the wrapped-chip test checks the rows around the chip

I4 minor: "the wrapped-chip test's `top(0) < top(last_word)` could be sharpened to `top(0) < top(first_word)`".

**Files:**
- Test: `crates/engine/tests/text_geometry.rs` (`a_chip_whose_words_wrap_has_a_caret_on_each_of_its_lines`)

- [ ] **Step 1: Sharpen.** Replace the last two assertions with `assert!(top(0) < top(first_word), ...)` and `assert!(top(end) > top(last_word), ...)`, each printing both values: the text before is on a row above the chip's first inner line, the text after on a row below its last. Fix the comment above them to say so.

- [ ] **Step 2: Run it.** `scripts/cargo-safe.sh test -p slides-engine --test text_geometry -- --exact a_chip_whose_words_wrap_has_a_caret_on_each_of_its_lines`. Expected: PASS (the chip is as wide as its column, so it sits on a line of its own). If it fails, the text around the chip shares a row with it: that's a real bug in `place_inline`'s splice (`crates/engine/src/text_geometry.rs`); debug and fix it in this task.

- [ ] **Step 3: Commit** `crates/engine/tests/text_geometry.rs`: "I5 task 4: the wrapped-chip test checks the rows on either side of the chip".

### Task 5: `Flow`, a five-column flow, in the example talk

**Files:**
- Create: `fixtures/components/components/flow.rs`
- Modify: `fixtures/components/slides.md` (a new slide before the chart slide)
- Test: `crates/components/tests/examples.rs`

**Interfaces:**
- Produces: the component `Flow(children: Children, ctx: &Ctx) -> Element`, tag `Flow`, with no arguments; and the slide whose title is `# From an idea to a release`. Task 6 quotes both.

What it draws, under the default theme and in a box `ctx.width()` wide:
- `n` = the number of `children.items()`. With `n` = 0 it gives `problem("Write a list between the Flow tags, one item for each column.")`.
- Each item in a `ShapeKind::Rounded` box `w` wide and 0 high (as tall as its content), where `w = (ctx.width() - (n - 1) * 64.0) / n`: fill `ctx.colour("panel")`, outline `ctx.colour("text").mix(panel, 0.12)` at `.outline_width(2.0)`, `.radius(16.0)`, `.padding(20.0)`, the item inside a `col![..]` so it starts at the top left, as `Card` does.
- Between each two boxes, a `ShapeKind::Arrow` 40 wide and 24 high, filled `ctx.colour("accent")`, in a 64-wide slot (12 on either side): `row_of` with `.gap(12.0)`.
- At most 45 lines, with comments a beginner can follow, as the other examples have.

- [ ] **Step 1: Write the failing tests** in `examples.rs`:
  - Add `Case { file: "flow.rs", tag: "Flow", attrs: &[], items: 5 }` to `CASES` (after `counter.rs`, in name order; `CASES` becomes `[Case; 11]`).
  - In `check_starter`'s match, a `"Flow"` arm: the Rounded shapes with fill `panel` are 5, each `width` within 0.01 of `(1600.0 - 4.0 * 64.0) / 5.0`; the `ShapeKind::Arrow` shapes are 4; and in drawing order (`every`), boxes' items and arrows alternate: `item 0, arrow, item 1, arrow, … item 4`.
  - In `every_example_builds_and_runs`, add `"Flow"` to the `"Kicker" | "Chip" | "Card" | "Steps"` arm, and render it also with `items` = 1 and 8 (a copy of the case with `items` changed): 1 item gives one box of width 1600 and no arrow; 8 give 8 boxes and 7 arrows, `8 * w + 7 * 64` within 0.01 of 1600.

- [ ] **Step 2: Run them.** `scripts/cargo-safe.sh test -p slides-components --test examples`. Expected: FAIL in `every_example_passes_the_source_check` (the file list has no `flow.rs`).

- [ ] **Step 3: Write `fixtures/components/components/flow.rs`** as above, and the slide, before `# The same data, as a chart`:

```markdown
---

# From an idea to a release

<Flow>

- **Idea**: what it's for
- **Draft**: a first try
- **Review**: others read it
- **Build**: made for real
- **Release**: out in the world

</Flow>
```

- [ ] **Step 4: Run them, with the bundle.** `STUDIO_BUNDLE=target/bundle scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`. Expected: all pass (the build-and-run test included). Without a bundle in `target/bundle`, make one first with `scripts/make-bundle.sh`, as the I3 record did.

- [ ] **Step 5: Run the fixture's other users.** `scripts/cargo-safe.sh test -p slides-engine --test chart --test text_geometry` and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool -- builds_only_where_always_built`: all pass (the chart slide is still last; the talk checks clean once built).

- [ ] **Step 6: Commit** `fixtures/components/components/flow.rs`, `fixtures/components/slides.md` and `crates/components/tests/examples.rs`: "I5 task 5: Flow, a flow of boxes and arrows, in the example talk".

### Task 6: the guide shows `Flow`, and the record

**Files:**
- Modify: `docs/guide/components.md` (a new section after *Styling the words between the tags*, before *A component inside a sentence*), `docs/checks/plan-i4.md` (its "Left over" note on the undone *Update*, per Task 3's result)
- Create: `docs/checks/plan-i5.md`

- [ ] **Step 1: Write the guide's section**, `## A flow of steps, side by side`. A few sentences: what `Flow` draws; that its width comes from `ctx.width()`, the box the tag sits in, divided among the items; that it isn't in your library's starter set, so you copy it into a talk's `components` folder or your library to use it. Quote `flow.rs` whole in a `rust` block and the slide's `<Flow>…</Flow>` (from `<Flow>` to `</Flow>`) in a `markdown` block, both word for word.

- [ ] **Step 2: Run the guide's check.** `scripts/cargo-safe.sh test -p slides-components --test examples -- the_guide_quotes_only_the_examples`. Expected: PASS. (`ai_tool`'s `every_example_in_the_guide_checks_clean` reads `writing-talks-for-ai.md`, not this guide, so it isn't affected.)

- [ ] **Step 3: Correct `docs/checks/plan-i4.md`'s "Left over"** note on the undone *Update* to what Task 3's test showed, and point to it.

- [ ] **Step 4: Write `docs/checks/plan-i5.md`**, as `plan-i4.md` is laid out: *What was built* (one bullet per task), *Tests on Linux* (each task's command and count, from real output), the full run's summary exactly as printed and the time it took, *Hand checks for the owner*, and *Left over*. Hand checks:
  - **`Flow` on a slide.** Copy `flow.rs` into a talk, build it, and put the guide's example on a slide: five boxes of equal width across the region, an arrow between each two, the words typed in place.
  - **`scripts/test-all.ps1 -Quick`, on Windows.** Its packaging step runs `addon`, `elf` and the rest; it passes.
  - **An update that can't come back.** Update a component, don't save, stop the app, remove the component from the talk's `build/index.json` by hand, and start again: *Bring back* brings the text back, and the window says the update couldn't come.

- [ ] **Step 5: Run the full suite.** `scripts/test-all.sh --quick > <scratch>/i5-test-all.log 2>&1`, in the background (it takes a long time). Expected: `SUMMARY` lines all `ok`, or failures only in time bounds that pass alone, each recorded with its rerun.

- [ ] **Step 6: Commit** `docs/guide/components.md`, `docs/checks/plan-i4.md` and `docs/checks/plan-i5.md`: "I5 task 6: the guide shows Flow, and the record".
