# Plan I3: elements inside text — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A component can sit inside a sentence, such as `Uses OpenDroneMap <Chip kind="warn">AGPL</Chip> in its own container.`, drawn on the line like a word, wrapping with the words and sized by the text around it. Its words are typed on the slide, and it is inserted at the caret. PowerPoint gets such a text box as a picture. The small leftovers of plan I1 are done too.

**Architecture:** In the editing model, an inline element is three or one characters of the paragraph's text: U+FFF9 opens it and U+FFFB closes it around its words, or U+FFFC stands for one without words. Each of those characters, and each word between them, carries the element's head (name, attributes, its opening tag as written) in `Style.element`. The caret, selection, undo and byte-exact writing therefore keep working on text, with a few rules at the markers. The engine lays each element out on its own, at its natural size, as a placed tag is laid out today. It then puts one no-break space in the paragraph's runs, as wide as the element and with a line tall enough for it, and draws the element where that space lands. The element's words are drawn inside it and keep their place in the paragraph for the caret.

**Tech Stack:** Rust; `slides-format` (`parse.rs`, `model.rs`, `rich.rs`, `rich_edit.rs`, `rich_write.rs`), `slides-engine` (`flow.rs`, `elements.rs`, `text.rs`, `text_geometry.rs`, `native.rs`, `slide.rs`), `toolkit` (`element.rs`, `interface.rs`, `props.rs`), `slides-pptx`, `slides-pdf`, `app` (GPUI: `slide_editor`, `document/typing.rs`, `inspector`, `palette.rs`, `clipboard.rs`, `added_files.rs`, `export.rs`), cosmic-text `=0.19.0`.

**Spec:** `docs/superpowers/specs/2026-12-03-component-library-design.md`. This plan covers Goal 5 and the sections "Elements inside text" and "Typing inside an element in text". It also covers the toolkit and engine leftovers listed in `docs/checks/plan-i1.md` under "Left for I2 and I3". Plans I1 and I2 are done and on main. This plan completes the spec.

## Global Constraints

- **What can go inline** (spec "Elements inside text"):
  - A talk's own or library component that isn't interactive.
  - The built-ins `Box`, `Shape` and `Icon`.
  - Anything else in a line shows its words as plain text, with one notice:
    - an interactive component: the existing `INTERACTIVE_NOT_PLACED` (*An interactive component works only when it's placed on the slide itself.*);
    - `Video`, `Model`, `Map`, `Button` or `Terminal`: their existing `*_IN_TEXT` notices;
    - `Region` or `Notes`: today's *<Name> is in the middle of a line. A component goes on a line of its own*;
    - an unknown name, or one not built or failed: the notices a block tag gets for these today.
  - **Scope ruling (my call):** inline components work in paragraphs, headings and list items, including those inside a block component's content. In a table cell, the words show plain with *<Name> can't go in a table cell, so its words are shown as they are.* Such a cell stays uneditable as today.
  - **Nesting ruling (my call):** a tag inside another inline element's words is drawn as plain words, with *<Inner> can't go inside <Outer>'s words, so its words are shown as they are.*
- **The markers** (my call): U+FFF9 opens an element's words, U+FFFB closes them, and U+FFFC is an element without words (a self-closing tag). Each is one grapheme for the caret.
  - `<Chip></Chip>` is U+FFF9 U+FFFB and stays a chip with empty words.
  - Text typed or pasted as plain text never holds these four code points (U+FFF9–U+FFFC): they are removed.
  - A paragraph whose source text holds one of them literally is uneditable, with the existing MIXED reason.
- **The element's head:** `Style` gains `element: Option<Box<InlineHead>>`, `InlineHead { name: String, attrs: Vec<(String, String)>, open: String }`.
  - `attrs` holds the literal attributes in written order. `open` is the opening tag exactly as written, such as `<Chip kind="warn">` or `<Icon name="star" />`.
  - The markers and every span of the element's words carry it. Writing back emits `open`, then the words, then `</Name>`; or `open` alone for U+FFFC. An unchanged element is therefore written byte for byte.
  - A word's own style (bold, colour) stays its own.
- **Editing rules at the markers** (spec "Typing inside an element in text"; exact behaviour my call):
  - Left and Right step over a marker as one grapheme, so the caret moves into and out of the words. Word motions stop at markers.
  - Backspace just after U+FFF9 does nothing. Delete just before U+FFFB does nothing.
  - Backspace just after U+FFFB selects the whole element, opening marker to closing. Delete just before U+FFF9 selects it too.
  - Backspace just after U+FFFC deletes it, and Delete just before it deletes it.
  - Deleting or replacing a selection removes every character in it except a marker whose partner lies outside it. A selection that holds a whole element removes it, tag and words.
  - Enter inside an element's words does nothing.
  - Typing just after U+FFFB or U+FFFC types text without `element`. Typing between an element's markers types its words.
  - `copied()` drops a marker whose partner isn't copied; the words copied stay, as plain spans. `paste(&[Para])` keeps whole elements.
- **Laid out on the line** (spec; numbers my call):
  - The element is laid out at its natural width, at most the column's width, with the context's width the column's.
  - In the paragraph's runs, the element is one U+00A0 run whose advance equals the element's width. Its line height is `max(1.25 × text size, 1.1 × element height)`. It wraps as a word does.
  - **Vertical placement:** the element's middle is at `baseline − 0.3 × text size`. With `.on_baseline()`, its bottom is on the baseline.
  - Lines never overlap the element.
- **The context gains** (spec "The toolkit"):
  - `CtxData.text_size: f32` (serde default 0; `Ctx::text_size()` gives 40.0 for 0);
  - `CtxData.text_colour: Option<Color>` (`Ctx::text_colour()` falls back to `theme.text`);
  - `CtxData.inline: bool`.
  - The engine sets all three for every tag: the run's size and colour for an inline one, and the region's look and the current text colour for a block one.
  - **Version ruling (my call):** `ABI_VERSION` stays 3. The last release, v0.1.0, is at version 1, so version 3 isn't out yet, and the spec's "goes up once" is still one step. Every new field is serde-defaulted, so a version 3 build without them still loads.
- **Toolkit leftovers** (`docs/checks/plan-i1.md`):
  - `.outline_width(w)` sets an outline's width, held to 0–64; a value that isn't finite is ignored. It passes through `Styled` as `.outline` does.
  - `col_of(list)` and `row_of(list)` are public and in the prelude. `stack` stays hidden.
  - `.padding_sides(horizontal, vertical)` sets a shape's side padding apart from its top and bottom padding, through a new `Shape.padding_x: Option<f32>` (serde default). `.padding(p)` clears it.
  - A row's children are placed along it as the enclosing `align` says: start, centre or end. A row still fills its column.
  - A line's measured width leaves out the letter spacing after its last letter.
  - `.on_baseline()` wraps an element in a new `Element::OnBaseline { child }`, which has no effect outside text.
- **Insert at the caret** (spec): while the caret is in a paragraph, heading or list item, a component chosen on the Insert tab that can go inline is inserted at the caret in one step labelled *Insert component*.
  - Its form's default attributes are written without `x`, `y`, `w` and `h`.
  - **One that takes content:** a selection within one paragraph, holding no marker, becomes its words; otherwise its words are empty. The caret ends inside its words.
  - **One that doesn't take content:** it is U+FFFC, and the caret ends after it.
  - A library component brings its files first, as I2's `insert_from_library` does.
  - A component that can't go inline, and any insert made without a caret, is placed as a block as today.
- **The form** opens for an inline element on a click on its edge (anywhere on it but its words), which selects it whole. It also opens while the caret or selection lies inside its words. Attribute changes edit only that tag's bytes, and typing goes on where it was.
- **PowerPoint** (spec):
  - A text box holding a drawn inline element becomes one picture of that box, drawn at 2× from the display items in its rect, as terminal pictures are. Its alt text is the box's words without markers.
  - The export says *1 text box with a component in its text was exported as a picture.* or *<n> text boxes with a component in their text were exported as pictures.*, after the map sentences.
  - PDF draws inline elements as it draws everything, from the display list.
- **The starter `Chip`:**
  - Inline, its words are `0.75 × ctx.text_size()`, with padding `0.3 ×` that. As a block, they stay 20 with padding 6, the look the owner approved.
  - `Chip` and `Card` use `.outline_width(2.0)` in place of `thicker`, and `Steps` uses `col_of`.
  - Each file stays under 45 lines, commented for a beginner.
  - An existing library keeps its own copies: I2 never overwrites a starter.
- **Every rule of today's components holds** inline: names, the sandbox, the 1 s slide budget, the 4 MiB and 16 MiB limits.
- **Bytes:** each edit changes only the bytes of the paragraph edited in `slides.md`; an attribute change, only that attribute's bytes.
- **Project rules:**
  - Build and test only with `scripts/cargo-safe.sh`. Never `cargo fmt`, never `pkill`, never run the GUI on the real display.
  - Tests never reach the internet. No GitHub Actions.
  - Stage files by name. Never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`.
  - Invented content only in fixtures.
  - Commit trailer: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **Typing at a chip's edges:** typing right after a chip, at the start or end of its words, or pressing Backspace or Delete there. The letter lands where the caret is drawn, the chip survives unless it was selected whole, and `slides.md` changes only in that paragraph. Tests in Tasks 3 and 5.
2. **An inline tag that can't be drawn:** unknown, not built, failed, interactive, `Video`, in a table cell, or inside another's words. Its words show as plain text, with one notice. The paragraph stays editable (except in a cell), and nothing panics. Test in Task 4.
3. **A chip that doesn't fit the line:** at the end of a full line, wider than the column, or taller than the line. It moves whole to the next line or shrinks to the column, and no line overlaps it. Test in Task 4.
4. **Copying and pasting across a chip's edge, and into another talk:** a partial copy gives plain words, and a whole chip pastes as a chip. The other talk gets the component's files at save. Tests in Tasks 3 and 5.
5. **Words in a chip that need escaping** (`<`, `*`, `{`, `\`, a leading `#`), and a chip with no words or one emptied by typing. Each is written back so it reads the same, and `<Chip></Chip>` stays a chip. Test in Task 2.

---

### Task 1: Toolkit leftovers, the context's text, and `.on_baseline()`

**Files:**
- Modify: `crates/toolkit/src/element.rs`, `crates/toolkit/src/lib.rs` (prelude), `crates/toolkit/src/interface.rs` (`CtxData`), `crates/toolkit/src/props.rs` (`Ctx`), `crates/engine/src/elements.rs` (row justify, `padding_x`, `OnBaseline` passes its child, ctx text for block tags), `crates/engine/src/text.rs` (trailing spacing), `fixtures/components/components/{chip,card,steps}.rs`, `docs/guide/components.md` (the makers)
- Test: `crates/toolkit/tests/interface_v3.rs`, `crates/toolkit/tests/component.rs`, `crates/engine/tests/flow.rs`, `crates/engine/tests/text.rs`, `crates/components/tests/examples.rs`

**Interfaces:**
- Produces:
  - `Element::outline_width(self, f32) -> Element`.
  - `pub fn col_of(Vec<Element>) -> Element` and `pub fn row_of(Vec<Element>) -> Element`.
  - `Element::padding_sides(self, horizontal: f32, vertical: f32) -> Element`.
  - `Element::on_baseline(self) -> Element` and `Element::OnBaseline { child: Box<Element> }`.
  - `CtxData { text_size, text_colour, inline, .. }` and `CtxData::with_text(self, size: f32, colour: Color, inline: bool) -> CtxData`.
  - `Ctx::text_size() -> f32`, `Ctx::text_colour() -> Color` and `Ctx::inline() -> bool`.

- [ ] **Step 1: Write the failing tests**
  - `interface_v3.rs` `a_context_without_text_fields_reads`: the v3 ctx JSON of today reads, with `text_size == 0.0`, `text_colour == None` and `!inline`. `Ctx::text_size()` is 40.0 and `text_colour()` is `theme.text`.
  - `interface_v3.rs` `a_shape_without_side_padding_reads`: a Shape JSON without `padding_x` reads with `None`.
  - `component.rs` `outline_width_is_held_and_passes_through_style`:
    - `shape(..).outline(c).outline_width(2.0)` gives width 2.
    - `.outline_width(100.0)` gives 64, and `.outline_width(f32::NAN)` keeps 1.
    - On `shape(..).caps()`, the inner shape gets it.
  - `component.rs` `col_of_and_row_of_are_stacks`: they give `Stack { horizontal: false/true, gap: 0, children }`.
  - `component.rs` `padding_sides_then_padding_clears_it`.
  - `flow.rs` `a_row_follows_the_align_of_its_column`: a component `row_of([text("Hi")])` in a centred region has its text's middle within 1 unit of the region's middle. In a left region, it starts at the region's left.
  - `flow.rs` `side_padding_widens_a_shape`: `padding_sides(14, 6)` around a 100-wide text gives a 128-wide shape and 12 units of height above the text.
  - `text.rs` `the_last_letters_spacing_is_not_measured`: `"AB"` at size 20, spacing 0.5, measures exactly the width at spacing 0, plus 10.
  - `flow.rs` `a_block_component_sees_the_regions_text`: a test component that draws `ctx.text_size()` as text, in the body region of the default layout, shows `40`, and `ctx.inline()` is false.
  - The `examples` test still builds and runs every starter. `chip.rs` holds no `thicker`, and `steps.rs` holds `col_of`.
- [ ] **Step 2: Run to see them fail.** Run `scripts/cargo-safe.sh test -p toolkit` and `scripts/cargo-safe.sh test -p slides-engine --test flow --test text`.
- [ ] **Step 3: Implement.**
  - The engine sets `with_text(region size, current text colour, false)` for block tags, wherever `CtxData::new` is called in `render_tag`.
  - `Element::OnBaseline` is laid out as its child everywhere in this task.
  - Update the three starters as Global Constraints says. The guide's toolkit lines gain the four makers, and the `thicker` paragraph goes.
- [ ] **Step 4: Run** the Step 2 commands, then `scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored` (with `STUDIO_BUNDLE=target/bundle`, as `docs/checks/plan-i1.md` describes) and `scripts/cargo-safe.sh test -p slides-engine`. Expected: all pass.
- [ ] **Step 5: Commit:** `I3 task 1: outline width, rows and columns of a list, side padding, and the text a component sits in`.

### Task 2: Inline elements in the model, read and written back

**Files:**
- Modify: `crates/format/src/model.rs` (`Style.element`, `InlineHead`, `Slide.inline_elements`), `crates/format/src/parse.rs` (`Ctx::inline`, `only_text`), `crates/format/src/rich.rs` (table cells, the MIXED rule), `crates/format/src/rich_write.rs` (`render`, `inline_for`), `crates/format/src/reparse.rs`, `crates/format/src/element_ops.rs` (`find_tag` finds inline tags)
- Test: `crates/format/tests/parse.rs`, `crates/format/tests/rich_read.rs`, `crates/format/tests/rich_write.rs`

**Interfaces:**
- Produces:
  - `pub struct InlineHead { pub name: String, pub attrs: Vec<(String, String)>, pub open: String }` (Clone, Debug, PartialEq), with `InlineHead::attr(&self, &str) -> Option<&str>`.
  - `Style.element: Option<Box<InlineHead>>`.
  - `pub const OPEN: char = '\u{FFF9}'`, `CLOSE: char = '\u{FFFB}'` and `ALONE: char = '\u{FFFC}'` in `model.rs`.
  - `Slide.inline_elements: Vec<Tag>`: each inline tag other than `Text`, in source order and at any depth. It has its attributes and `range`, `open_end` and empty `children`.
  - `Slide.inline_tags` stays, as the names of those tags, each once.
  - `find_tag(talk, slide, range)` finds an inline tag by its exact range.

- [ ] **Step 1: Write the failing tests**
  - `parse.rs` `an_inline_component_is_read_with_its_head`: `Uses <Chip kind="warn">AGPL</Chip> here.\n` is one `only_text` paragraph.
    - Its spans are `"Uses "`, then `"\u{FFF9}AGPL\u{FFFB}"` (markers and words may be separate spans, all with `element` = head `{name "Chip", attrs [("kind","warn")], open "<Chip kind=\"warn\">"}`), then `" here."`.
    - `slide.inline_elements[0].range` covers `<Chip kind="warn">AGPL</Chip>`.
    - `inline_tags == ["Chip"]`.
  - `parse.rs` `self_closing_and_empty_and_styled_words`:
    - `a <Icon name="star" /> b` gives one `\u{FFFC}`.
    - `<Chip></Chip>` gives `\u{FFF9}\u{FFFB}`.
    - `<Chip>**AG**PL</Chip>` gives a bold span `AG` with the element set.
    - `<Text bold>x</Text>` is unchanged (no element).
  - `parse.rs` `inline_elements_in_headings_lists_and_a_components_content`: each is found, in source order.
  - `rich_read.rs` `a_table_cell_with_an_inline_component_stays_uneditable` and `a_literal_marker_makes_a_paragraph_uneditable` (the source holds U+FFFC typed by hand): both give the MIXED reason.
  - `rich_write.rs` `an_unchanged_element_writes_back_as_written`: proptest-free table of lines, each written from its own spans and giving the same bytes:
    - `<Chip   kind='warn' >AGPL</Chip>`;
    - `<Icon name="star"/>`;
    - `<Chip></Chip>`;
    - `a <Chip>b</Chip><Chip>c</Chip> d`.
  - `rich_write.rs` `words_that_need_escaping_read_back` (Review Focus 5): words `a<b`, `*x*` as plain, `{y}`, `back\slash` and `# not a heading` at the start of the words. Typing them into a chip's words and writing gives a paragraph that reads back to the same spans. Emptying the words gives `<Chip ...></Chip>`.
  - `rich_write.rs` `typing_in_a_chip_changes_only_its_paragraph`: in `"One.\n\nTwo <Chip>x</Chip>.\n\nThree.\n"`, appending `y` to the chip's words changes only the second paragraph's bytes, to `Two <Chip>xy</Chip>.`.
- [ ] **Step 2: Run to see them fail.** Run `scripts/cargo-safe.sh test -p slides-format --test parse --test rich_read --test rich_write`.
- [ ] **Step 3: Implement.**
  - `Ctx::inline` emits the markers and sets `element`.
  - `only_text` accepts an inline tag other than `Text` when all its attributes are literal and its words are text. A non-literal attribute keeps today's `false`.
  - `rich_write` emits `open` and `</Name>` at the markers.
  - Every `Style { .. }` literal gains `element: None`.
- [ ] **Step 4: Run** the Step 2 command, then `scripts/cargo-safe.sh test -p slides-format` and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test typing_bytes --test typing_random`. Expected: all pass.
- [ ] **Step 5: Commit:** `I3 task 2: a component in a line is part of its paragraph, read and written byte for byte`.

### Task 3: Editing rules at an element's edges, and copying it

**Files:**
- Modify: `crates/format/src/rich_edit.rs` (`insert`, `backspace`, `delete`, `enter`, `replace`, `move_by`, `copied`, `paste`, `typing_style`; new `insert_element`)
- Test: `crates/format/tests/rich_edit.rs`

**Interfaces:**
- Consumes: Task 2's markers and `InlineHead`.
- Produces:
  - `TextEdit::insert_element(&self, head: InlineHead, takes_words: bool) -> TextEdit`, which follows the insert-at-caret rule of Global Constraints.
  - `TextEdit::element_at(&self) -> Option<(usize, Range<usize>)>`: the paragraph, and the byte range from the opening marker to past the closing one (or the U+FFFC), of the element whose words hold the caret or selection, or that the selection covers exactly.

- [ ] **Step 1: Write the failing tests.** All are in `rich_edit.rs`, on the paragraph `a ⟨Chip⟩xy⟨/Chip⟩ b` (markers U+FFF9 and U+FFFB), and on `a ⟨Icon⟩ b` (U+FFFC).
  - `the_caret_steps_into_and_out_of_the_words`: `Right` from before U+FFF9 lands after it; from after `y`, it lands after U+FFFB.
  - `backspace_and_delete_at_the_edges` (Review Focus 1). Each edge rule in Global Constraints is asserted on the resulting paragraph text and selection:
    - after U+FFF9 → unchanged;
    - before U+FFFB → unchanged;
    - after U+FFFB → the whole chip selected, then a second Backspace leaves `a  b`;
    - after U+FFFC → `a  b`.
  - `a_selection_across_an_edge_keeps_the_chip`: selecting from `a` to after `x` and pressing Delete leaves `⟨Chip⟩y⟨/Chip⟩ b`.
  - `enter_in_the_words_does_nothing`.
  - `typing_after_the_chip_is_outside_it`: after U+FFFB, typing `z` gives a span `z` with `element == None`. Between the markers, typing gives the chip's element.
  - `plain_text_never_carries_markers`: inserting `"p\u{FFFC}q"` gives `pq`.
  - `copying_half_a_chip_gives_plain_words` (Review Focus 4): selecting from `a` to after `x` and calling `copied()` gives `a x` with no markers and no element. A whole chip copied and pasted elsewhere is a chip.
  - `insert_element_wraps_a_selection`:
    - with `b` selected, `insert_element(head Chip, true)` gives `a ⟨Chip⟩xy⟨/Chip⟩ ⟨Chip⟩b⟨/Chip⟩`, with the caret inside the new words;
    - with a caret, the words are empty and the caret is between the markers;
    - `takes_words == false` gives U+FFFC, with the caret after it.
  - `element_at_finds_the_chip`: a caret in `xy` gives the chip's range. A caret in `a` gives None.
  - A proptest, `edits_never_leave_an_unpaired_marker`, extends the existing random-edit test: after any sequence of the ops, every U+FFF9 in a paragraph has its U+FFFB, and the spans between them carry the same element.
- [ ] **Step 2: Run to see them fail.** Run `scripts/cargo-safe.sh test -p slides-format --test rich_edit`.
- [ ] **Step 3: Implement** as Global Constraints' editing rules say.
- [ ] **Step 4: Run** `scripts/cargo-safe.sh test -p slides-format`. Expected: all pass.
- [ ] **Step 5: Commit:** `I3 task 3: the caret moves through a component's words, and its edges hold`.

### Task 4: Drawing an element on its line

**Files:**
- Modify: `crates/engine/src/flow.rs` (`Flow::text`, `Leaf`, `draw`), `crates/engine/src/elements.rs` (`render_tag` for an inline tag, the refusals, `OnBaseline`), `crates/engine/src/text.rs` (a placeholder run's width and line height), `crates/engine/src/slide.rs` (the middle-of-a-line notice only for `Region` and `Notes`)
- Test: `crates/engine/tests/talk_components.rs`, `crates/engine/tests/flow.rs`, `crates/engine/tests/builtins.rs`, `crates/pdf/tests/` (or where `write_pdf` is tested)

**Interfaces:**
- Consumes: Task 1's `CtxData::with_text` and `OnBaseline`, and Task 2's `Style.element` and `Slide.inline_elements`.
- Produces:
  - `DrawnInline { source: Range<usize>, para_range: Range<usize> (paragraph text offsets, opening marker to past closing), rect: Rect, words: Option<DrawnText> }`, pushed per drawn element next to the paragraph's `DrawnText`. `words` is the element's words, with offsets in the same paragraph's text.
  - `Deck::inline_elements(slide) -> Vec<DrawnInline>` for Task 5's geometry and Task 6's count.

- [ ] **Step 1: Write the failing tests** (`talk_components.rs` uses the existing fixture modules, and a test `Chip` module built in `support`).
  - `a_chip_in_a_sentence_is_drawn_on_its_line`: `Uses <Chip kind="warn">AGPL</Chip> here.` in the body region.
    - No notice.
    - One `DrawnInline`, whose rect starts within 2 units of the end of `Uses ` (measured alone) and whose middle is within 1 unit of `baseline − 0.3 × 40`.
    - `here.` starts within 2 units of the rect's right.
  - `a_chip_takes_the_texts_size`: the same chip in a `# heading` (64) is wider and taller than in body text (40), and `ctx.inline()` is true.
  - `on_baseline_puts_the_bottom_on_the_baseline`: a test component returning `shape(..).on_baseline()`.
  - `a_chip_that_doesnt_fit_wraps_whole` (Review Focus 3):
    - in a narrow column, the chip is on the second line, never split;
    - a chip wider than the column is the column's width, with its words wrapped inside;
    - a 120-unit-tall component inline makes its line taller, so the next line's top is below the element's bottom.
  - `what_cant_go_inline_shows_its_words` (Review Focus 2). For each of the following, the words are drawn as text and the notice is exactly Global Constraints' sentence:
    - an unknown name;
    - a not-built component;
    - a failing one;
    - the interactive fixture;
    - `Video`;
    - `<Region>`;
    - a chip in a table cell;
    - an `Icon` inside a chip's words.

    The paragraph is still a flow in `text_flows`, except in the cell.
  - `builtins.rs` `an_icon_and_a_box_go_inline`.
  - `a_component_in_the_middle_of_a_line_is_noticed` (`talk_components.rs:537`) changes: the talk `Some text <Hello /> and more` now draws `Hello` inline with no notice. The `<Region>` case keeps the old sentence.
  - PDF: `an_inline_chip_is_in_the_pdf`. The talk above writes a PDF whose page has the chip's outline as a path, and `AGPL` among its text.
- [ ] **Step 2: Run to see them fail.** Run `scripts/cargo-safe.sh test -p slides-engine --test talk_components --test flow --test builtins` and the PDF test.
- [ ] **Step 3: Implement.**
  - For each element in a paragraph, build a `Tag` from its head and give it the words as one `Block::Paragraph`.
  - Render it through `render_tag` with `with_text(run size, run colour, true)`.
  - Lay it out at its natural size, as `lay_out_positioned_tag` does, held to the column's width.
  - Give the paragraph's runs the U+00A0 placeholder (its `metadata` names the element).
  - After shaping, draw the element's display items at the placeholder glyph's place.
  - The placeholder's width and line height are as Global Constraints says. Measure U+00A0's own advance in the run's font and give the rest as letter spacing.
  - The markers themselves are never drawn or measured. An element shown as plain words is its words alone.
- [ ] **Step 4: Run** the Step 2 commands, then `scripts/cargo-safe.sh test -p slides-engine` and `scripts/cargo-safe.sh test -p slides-pdf`. Expected: all pass.
- [ ] **Step 5: Commit:** `I3 task 4: a component in a sentence is drawn on the line, at the text's size`.

### Task 5: The caret, clicks, the form and Insert at the caret in the editor

**Files:**
- Modify:
  - `crates/engine/src/text_geometry.rs` (`para_lines` stops through `DrawnInline`, new `Hit::Inline`);
  - `crates/app/src/slide_editor/mouse.rs`;
  - `crates/app/src/document/typing.rs` (`inline_element_at_caret`);
  - `crates/app/src/inspector/form.rs` (`subject`);
  - `crates/app/src/document/components.rs` (`insert_component`, `insert_from_library` at the caret);
  - `crates/app/src/workspace_view.rs` (the Insert subscription keeps typing);
  - `crates/app/src/clipboard.rs` and `crates/app/src/added_files.rs` (names from inline elements).
- Test: `crates/engine/tests/text_geometry.rs`, new `crates/app/tests/ui_inline.rs`, `crates/app/tests/clipboard.rs`

**Interfaces:**
- Consumes: Task 3's `insert_element` and `element_at`, and Task 4's `DrawnInline`.
- Produces:
  - `Hit::Inline { flow: usize, para: usize, range: Range<usize>, source: Range<usize> }`.
  - `Document::inline_element_at_caret(&self) -> Option<Range<usize>>`, the source range of the inline tag for the form.

- [ ] **Step 1: Write the failing tests**
  - `text_geometry.rs` `stops_go_around_and_through_a_chip`:
    - the caret before U+FFF9 is at the chip's left edge, and after U+FFFB at its right;
    - inside, it is at the words' glyphs;
    - a hit on a chip's word gives `Hit::Text` at that offset, and a hit on its padding gives `Hit::Inline`;
    - `line_move` down from above the chip lands in the line holding it.
  - `ui_inline.rs` (built on `support/typing.rs` and `support/components.rs`, with the test `Chip`):
    - `clicking_a_chips_word_puts_the_caret_there_and_shows_its_form`: the inspector shows the `kind` field. Choosing `ok` changes only `kind`'s bytes, and typing `z` goes on into the words.
    - `clicking_its_edge_selects_it_whole_and_delete_removes_it`: `slides.md` loses exactly `<Chip kind="warn">AGPL</Chip>`, and Undo brings those bytes back.
    - `arrows_and_backspace_at_the_edges` (Review Focus 1): this is the Task 3 edge table driven by keys. Each step's `slides.md` is checked, and each changes only that paragraph.
    - `insert_at_the_caret`:
      - With a caret after `Uses `, pick `Chip` on the Insert tab: `slides.md` reads `Uses <Chip kind="neutral"></Chip>here.`, with only that paragraph changed. Typing `AGPL` fills the words, and one Undo removes the typing, another the chip.
      - With `here` selected, the chip wraps it.
      - With no caret, `Chip` is placed as a block as today.
    - `an_interactive_component_is_placed_as_a_block_even_with_a_caret`.
    - `a_library_chip_is_brought_and_inserted_at_the_caret`: a folder talk without `Chip`, with I2's library holding it. At save, `components/chip.rs` and its build are in the talk, and the index has `origin`.
  - `clipboard.rs` `a_sentence_with_a_chip_brings_its_component` (Review Focus 4): copy `Uses <Chip>AGPL</Chip>.` from talk A, paste it into talk B's text, then save B. B holds `components/chip.rs`, and its `slides.md` has the chip in the sentence.
- [ ] **Step 2: Run to see them fail.** Run `scripts/cargo-safe.sh test -p slides-engine --test text_geometry` and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_inline --test clipboard`.
- [ ] **Step 3: Implement.**
  - A click on `Hit::Inline` begins text in its flow with the element selected whole.
  - `subject()` prefers `inline_element_at_caret()` while typing.
  - After the form changes an attribute, typing resumes at the same `Pos`, re-read from the new flows.
  - Insert while typing goes through `apply_text(|e| e.insert_element(..))` with the label `INSERT_COMPONENT`.
- [ ] **Step 4: Run** the Step 2 commands, then `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_typing --test ui_select --test ui_inspector --test ui_insert --test ui_palette --test ui_library --test typing_bytes`. Expected: all pass.
- [ ] **Step 5: Commit:** `I3 task 5: type in a chip's words, click it to see its form, and insert one at the caret`.

### Task 6: PowerPoint gets a picture for a text box with a component in it

**Files:**
- Modify: `crates/engine/src/native.rs` (`Walk`: a text box holding a drawn inline element becomes `NativeContent::Picture`), `crates/engine/src/render.rs` (render a rect's display items at 2×, shared with terminal pictures if it fits), `crates/app/src/export.rs` (`texts_as_pictures` and its sentence)
- Test: `crates/engine/tests/native.rs`, `crates/app/tests/export.rs`

**Interfaces:**
- Consumes: Task 4's `Deck::inline_elements`.
- Produces: `fn texts_as_pictures(deck: &mut Deck, slide: usize) -> usize` in `export.rs`, counting the text boxes Task 4's elements turned into pictures.

- [ ] **Step 1: Write the failing tests**
  - `native.rs` `a_text_box_with_a_chip_is_one_picture`:
    - The body text `Uses <Chip>AGPL</Chip> here.\n\nSecond line.` gives one `NativeContent::Picture` covering both paragraphs' rect, with alt `Uses AGPL here. Second line.`.
    - A text box without an element stays `NativeContent::Text`.
  - `export.rs` `the_export_message_counts_text_boxes_as_pictures`:
    - Three slides with one such box each give *3 text boxes with a component in their text were exported as pictures.*; one gives *1 text box with a component in its text was exported as a picture.*
    - The PDF message has neither.
- [ ] **Step 2: Run to see them fail.** Run `scripts/cargo-safe.sh test -p slides-engine --test native` and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test export`.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the Step 2 commands, then `scripts/cargo-safe.sh test -p slides-pptx`. Expected: all pass.
- [ ] **Step 5: Commit:** `I3 task 6: PowerPoint gets a text box with a component in it as a picture, and says how many`.

### Task 7: The starter talk, the guides, and the record

**Files:**
- Modify:
  - `fixtures/starter/slides.md`: the chips go into sentences in the cards.
  - `fixtures/components/slides.md`: one sentence with an inline chip, on the *Four small pieces* slide.
  - `docs/guide/components.md`: a new section, *A component inside a sentence*, after *Styling the words between the tags*. It covers `ctx.text_size`, `ctx.text_colour`, `ctx.inline` and `.on_baseline()`, and what can't go inline.
  - `docs/guide/writing-talks-for-ai.md`: inline components.
  - `docs/guide/features.md`.
  - `crates/app/tests/ai_tool.rs`: `the_starter_talk_checks_clean` stays clean.
- Create: `docs/checks/plan-i3.md`
- Test: `crates/app/tests/starter_look.rs` (ignored; writes the pictures)

- [ ] **Step 1:** Change the fixtures and run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool`. Expected: pass, and the starter talk checks with no notice.
- [ ] **Step 2:** Run `STARTER_LOOK_OUT=<scratch> scripts/cargo-safe.sh test -p stagepack-studio --test starter_look -- --ignored`. Also draw the *Four small pieces* slide with `stagepack-studio picture`. Look at every picture:
  - each chip sits level in its sentence;
  - the lines don't touch it;
  - a kicker under a centred title is centred.

  Copy the pictures to `<scratch>/look/` and name them in the record, for the owner's look check.
- [ ] **Step 3:** Write the guide sections and `docs/checks/plan-i3.md`, following `docs/checks/plan-i2.md`'s form: what was built, the tests that ran, and the hand checks for the owner. The hand checks are:
  - type in a chip in a sentence;
  - Backspace at its edges;
  - insert one at the caret;
  - export to PowerPoint and see the picture and the sentence;
  - the same on Windows.
- [ ] **Step 4:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool --test ui_inline` and `scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`. Expected: all pass.
- [ ] **Step 5: Commit:** `I3 task 7: the starter talk has chips in its sentences; the guides and the record`.
