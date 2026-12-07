# Plan I6: I5's deferred minors — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the five minor points Plan I5's final review left:
- a dropped update's message survives a large-file clash during *Bring back*, and the window is tested to show it;
- `Flow` says so when its box is too narrow, instead of running past it;
- what `Flow`'s tests don't cover is pinned or recorded;
- one wrong comment.

**Architecture:** Two small fixes, each in the module that owns it, with the failing test written first, then the record. No new file formats, no toolkit change: `ABI_VERSION` stays 3.

**Tech Stack:** Rust. Crates: `stagepack-studio` (`document/files.rs`, `document/large.rs`, `document/reading.rs`, `working_copies.rs`), `slides-components` (tests only). Also `fixtures/components/components/flow.rs` and `docs/guide/components.md`.

**Spec:** `docs/superpowers/specs/2026-12-03-component-library-design.md`, completed by Plans I1–I4. This plan argues from I5's final review, whose deferred minors are in the I5 record (`docs/checks/plan-i5.md`) and in each task's header below. The owner chose this scope on 2026-12-07: "I5's five minors".

## Global Constraints

- `ABI_VERSION` stays 3. No toolkit change.
- `Flow` stays out of the starter set; it's an example in `fixtures/components` only.
- Each example component is at most 45 lines (`the_starters_use_the_toolkits_makers`).
- The guide may quote only code that is in the example talk, word for word (`the_guide_quotes_only_the_examples`).
- No real decks, clients or organisations in fixtures or the guide.
- Linux and Windows. No GitHub Actions; Windows is checked by hand.
- Tests never reach the internet.
- Build and test only with `scripts/cargo-safe.sh`. Never run `cargo fmt`. A compiler bundle is named by an absolute path: `STUDIO_BUNDLE=$PWD/target/bundle`.
- Never `pkill`, in any form. Never run docker. Never run the GUI on the real display.
- Never touch the real data folders: `~/.local/share/stagepack-studio`, `~/.cache/stagepack-studio`, `~/.local/lib`, `~/.local/bin`, `~/Documents` outside the repo.
- Stage files by name (never `git add -A`). Never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`.
- No `git stash`, `reset` or `restore`.
- Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **The same sentence twice.** A text file and a large file both clash on bring-back: the window says `KEPT_FILE_CLASH` once, not twice. Task 1's test brings back both kinds of clash with a dropped update.
2. **A *Bring back* that brings everything back says nothing new.** No stray sentence when the update does come back. Task 1 adds `take_message() == None` to I5's `an_unsaved_update_is_kept_for_recovery`.
3. **`Flow` exactly at the floor.** A share of exactly 120 units draws boxes; 119.9 says it hasn't room. Task 2's test renders both sides.
4. **`Flow` in a box of width 0** (a tag whose box grows with its content). It says it hasn't room, rather than drawing boxes of 0 width. Task 2's test renders it.
5. **Five items in a half-width column** (about 760 units on a 1920 slide). (760 − 4 × 64) / 5 = 100.8, under the floor: the guide must say so, since that's the layout someone will try. Task 2's guide sentence names it.

---

### Task 1: a dropped update's message survives a large-file clash, and the window shows it

I5 minors: "`bring_back_large`'s `KEPT_FILE_CLASH` replaces the message instead of appending"; "the new bring-back message is tested on `Document` only, not through the window's *Bring back*"; "`working_copies.rs`'s comment on `Kept.files` is slightly wrong".

**Files:**
- Modify: `crates/app/src/document/reading.rs` (new helper), `crates/app/src/document/files.rs` (`recover_kept`, `recover_files_and_text`), `crates/app/src/document/large.rs` (`bring_back_large`), `crates/app/src/working_copies.rs` (the comment on `Kept::files`)
- Test: `crates/app/tests/ui_library_update.rs`

**Interfaces:**
- Produces: `pub(crate) fn add_message(&mut self, said: &str)` on `Document`, in `document/reading.rs` beside `take_message`. It sets the message to `said` when there is none; when there is one that doesn't already contain `said`, it appends `said` after one space; when it already contains `said`, it changes nothing.

- [ ] **Step 1: Write the failing Document-level test** `a_dropped_update_and_a_large_file_clash_are_both_said`, beside I5's `an_update_that_cant_come_back_says_so` and built as it is, up to the edited `build/index.json`. Before `Document::open`, also write `folder.join("assets/clip.mp4")` (create `assets`) with `b"the talk's own"`, and write a scratch file `kept.path().join("clip.mp4")` with `b"last time's"`. After `back.recover_kept(&found).unwrap()`, call `back.bring_back_large(vec![("assets/clip.mp4".to_string(), kept.path().join("clip.mp4"))])`. Assert `back.take_message()` is `Some(format!("{UPDATE_NOT_BROUGHT_BACK} {KEPT_FILE_CLASH}"))`, and that a second `take_message()` is `None`. Also add `assert_eq!(back.take_message(), None, "everything came back");` to I5's `an_unsaved_update_is_kept_for_recovery`, just after its `recover_kept`.

- [ ] **Step 2: Run it.** `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_library_update -- --exact a_dropped_update_and_a_large_file_clash_are_both_said`. Expected: FAIL, the message being `KEPT_FILE_CLASH` alone.

- [ ] **Step 3: Add `add_message`** as its Interfaces line says, and use it in all three places that say what bring-back left out: `recover_kept` (in place of its own joining), `recover_files_and_text`'s `KEPT_FILE_CLASH`, and `bring_back_large`'s `KEPT_FILE_CLASH`. Other messages (`LAYOUT_FAILED`, refused edits, `CouldNotTidy`) still replace, as now.

- [ ] **Step 4: Run it.** Same command. Expected: PASS. Then `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test added_files --test large_files`: all pass (`a_recovered_use_that_cannot_be_rewritten_leaves_the_text_and_says_so` still sees one `KEPT_FILE_CLASH`).

- [ ] **Step 5: Write the window-level test** `bring_back_shows_that_an_update_couldnt_come`, in `ui_library_update.rs`. As I5's test, keep an *Update* in a `Recovery` and edit the index on disk. Then remove the first window, as `recovery.rs`'s `crash` does (`cx.update_window(typing.handle, |_, window, _| window.remove_window())`, then `cx.run_until_parked()`). Open the folder again in a new window: `open_document(cx, Document::open(&folder, Fonts::bundled_only()).unwrap(), tempfile::tempdir().unwrap(), folder.join("slides.md"), move |view, cx| view.set_recovery_for_test(recovery, cx))`, with a `Recovery::new` on the same kept folder. Assert `shown(&reopened, cx, RECOVERY_ID)`, click `RECOVER_ID` with `click_on`, settle, and assert `said(&reopened, cx, STATUS_ID).as_deref() == Some(UPDATE_NOT_BROUGHT_BACK)`. `RECOVERY_ID`, `RECOVER_ID` and `STATUS_ID` are `pub` in `stagepack_studio::workspace_view` (or its `saving` module: import them from where `recovery.rs` does).

- [ ] **Step 6: Run it.** `... --exact bring_back_shows_that_an_update_couldnt_come`. Expected: PASS, since I5 wired the message to the window and `show_slide` says it. If it fails, the window path loses the message: debug it with superpowers:systematic-debugging and fix it in this task.

- [ ] **Step 7: Correct the comment** on `Kept::files` in `working_copies.rs` to: "The files added to the talk that the text uses, by their path in it. An *Update* replaces an added file in place, under the same path; the entry it changes in `builds` tells the copy apart."

- [ ] **Step 8: Run the neighbours and clippy.** `--test ui_library_update --test recovery --test added_files --test large_files --test save_flow`, all pass; `scripts/cargo-safe.sh clippy -p stagepack-studio --all-targets --features test-hooks -- -D warnings`, clean.

- [ ] **Step 9: Commit** `crates/app/src/document/reading.rs`, `crates/app/src/document/files.rs`, `crates/app/src/document/large.rs`, `crates/app/src/working_copies.rs` and `crates/app/tests/ui_library_update.rs`: "I6 task 1: bring-back says every file it left out, and the window shows a dropped update".

### Task 2: `Flow` says when its box is too narrow

I5 minors: "`Flow` in a narrow box overflows the region instead of fitting; the guide doesn't say how wide each box needs to be"; "`check_flow` checks declared widths, not laid-out overflow; `Flow` around a plain paragraph isn't rendered by a test".

**Files:**
- Modify: `fixtures/components/components/flow.rs`, `docs/guide/components.md` (*A flow of steps, side by side*)
- Test: `crates/components/tests/examples.rs`

**Interfaces:** none.

What changes: each box needs at least **120 units** (20 of padding on each side, and 80 for its words). When the share `(ctx.width() - (n - 1) * 64) / n` is under 120, `Flow` gives, exactly, `problem("There isn't room here for these columns: each needs 120 units. Give Flow a wider box, or fewer items.")`. A `ctx.width()` of 0 is under it.

- [ ] **Step 1: Write the failing test.** In `examples.rs`, add `fn render_at(component: &WasmComponent, case: &Case, width: f32) -> RenderOutput`, as `render_in` with `CtxData::new(1, 15.0, 1920.0, 1080.0, width, 0.0, Theme::default())` and no line. In `every_example_builds_and_runs`'s `Flow` branch, with the 5-item case:
  - at width `4.0 * 64.0 + 5.0 * 120.0` (856): `check_flow(.., 5, 856.0)` passes, and `!has_problem(..)`;
  - at width `855.9`, at `760.0` (a half-width column) and at `0.0`: the element is `Element::Problem { message }` with `message` the sentence above, word for word.

- [ ] **Step 2: Run it.** `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`. Expected: FAIL at 855.9 (no problem drawn).

- [ ] **Step 3: Add the floor** to `flow.rs`, after `width` is worked out, with a one-line comment saying why 120. Stay within 45 lines.

- [ ] **Step 4: Run it.** Same command. Expected: 4 passed.

- [ ] **Step 5: Change the guide's section.** Replace the paragraph after the markdown block so it quotes the new `flow.rs` (the rust block must be the file, word for word) and says: each box needs at least 120 units, so five items need a box at least 856 wide (about half a 1920 slide is not enough), and with less room `Flow` says so in its labelled box. Drop the old sentence about `problem` and nothing between the tags only if the new one covers it; keep that case named.

- [ ] **Step 6: Run the guide's check.** `scripts/cargo-safe.sh test -p slides-components --test examples -- the_guide_quotes_only_the_examples`. Expected: PASS.

- [ ] **Step 7: Run the example talk end to end.** `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test builds -- --exact the_example_talk_needs_building_then_builds_and_shows --include-ignored`. Expected: PASS: the example talk's `Flow` slide is a full-width region, (1600 − 256) / 5 = 268.8 per box, over the floor, so it shows with no notice.

- [ ] **Step 8: Commit** `fixtures/components/components/flow.rs`, `docs/guide/components.md` and `crates/components/tests/examples.rs`: "I6 task 2: Flow says when its box is too narrow for its columns".

The second half of the minor needs no new test, and Task 3 records why:
- **Laid-out overflow.** With the floor, a box is never narrower than its 40 of padding, and `n * share + (n - 1) * 64` is the box's width by construction, which `check_flow` checks.
- **A plain paragraph.** It's one item by the engine's rule, which `items_follow_the_rule` (`crates/engine/tests/builtins.rs`) tests with `Just words`. A component sees only how many items there are, so `Flow` with one item is the same case.

### Task 3: the record

**Files:**
- Create: `docs/checks/plan-i6.md`

- [ ] **Step 1: Run the full suite.** `scripts/test-all.sh --quick > <scratch>/i6-test-all.log 2>&1`, in the background. Expected: all steps `ok`, or failures only in time bounds that pass alone, each run again and recorded.

- [ ] **Step 2: Write `docs/checks/plan-i6.md`**, laid out as `plan-i5.md`: *What was built*, *Tests on Linux* (each task's commands and counts, from real output), the full run's summary exactly as printed and how long it took, *Hand checks for the owner*, and *Left over*. Record there the two reasons Task 2 gives for not adding a test. Hand checks:
  - **A narrow `Flow`.** Put the guide's `Flow` example in a two-column layout's left column: it shows the labelled box with the sentence. In a full-width region it draws as before.

- [ ] **Step 3: Commit** `docs/checks/plan-i6.md`: "I6 task 3: the record".
