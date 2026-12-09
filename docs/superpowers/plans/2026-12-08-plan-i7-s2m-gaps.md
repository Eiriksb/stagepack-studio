# Plan I7: closing the gaps to `s2m-teknisk` — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the rest of `s2m-teknisk` possible by hand:
- see-through colours;
- a fill that fades;
- a footer with page numbers;
- `Flow` columns with several boxes and level arrows;
- a region's text size;
- shapes that keep their width in a row.

**Architecture:**
- Colours already carry an alpha channel, and the PDF and PowerPoint writers already honour it, so the first task is parsing and checking.
- The fade is a new drawing item and a new field on the toolkit's shape. The item-parts calls are new toolkit elements. Both go into component interface version 4.
- The footer is one more layer the engine adds when it lays out a slide.
- The region's size and the shape's width are small changes in the engine's layout.

**Tech Stack:** Rust. Crates:
- `toolkit` (`color.rs`, `element.rs`, `interface.rs`, `props.rs`);
- `slides-engine` (`slide.rs`, `elements.rs`, `builtins.rs`, `display.rs`, `render.rs`, `native.rs`, `deck.rs`);
- `slides-format` (`slide_ops.rs`);
- `slides-components` (`sandbox.rs`);
- `slides-pdf`, `slides-pptx`, `slidev-addon`;
- `stagepack-studio` (`ai_tool/describe.rs`).

Also `fixtures/components` and `docs/guide/*`.

**Spec:** `docs/superpowers/specs/2026-12-08-s2m-gaps-design.md`. It builds on `2026-12-03-component-library-design.md`, which set the shade and the footer aside as later projects; this is that project. The owner chose it on 2026-12-08 ("Write plan I7") after the trial rebuild of six slides.

## Global Constraints

- **Unchanged talks draw as before.** A talk with no `footer`, no `#rrggbbaa`/`#rgba`, no `fill-to` and no region `size=` draws exactly as before. The engine's golden tests (`crates/engine/tests/golden`) must not change. If one does, that's a finding to rule on, not a picture to re-bless.
- **Interface version 4.** `ABI_VERSION` goes from 3 to 4 once, in Task 2, and Task 3 adds to the same version. Everything version 4 adds is left out of the JSON when it holds its default, as version 3's is. `crates/toolkit/tests/interface_v4.rs` holds that, beside `interface_v1.rs`–`interface_v3.rs`, which must still pass.
- **Exact copy:**
  - `color.background can't be see-through; its last two digits are ignored.`
  - `fill-to needs a fill to start from.`
  - The colour-setting problem becomes `{key} "{value}" isn't a colour; use #rrggbb, or #rrggbbaa to see through it.`
- **Setting names:** `footer` is a talk setting, in the first slide's settings. `footer.hidden: true` is a slide setting. A region's line takes `size=`.
- **Footer look:**
  - text size 20, letter spacing 0.04;
  - colour `faint` if the talk names it, else `muted`;
  - the name left-aligned and the number right-aligned, in a band `x=96 y=1024 w=1728 h=32`;
  - the number written `{n} / {total}`, with spaces either side of the slash, counted over the shown slides (`shown_slides_of`'s rule);
  - a hidden slide has the name and no number.
- **Fade directions:** `right` (the default), `left`, `down` and `up`. PowerPoint's `a:lin ang` is `0`, `10800000`, `5400000` and `16200000` for them.
- **`Flow` stays out of the starter set.** Each example component is at most 45 lines (`the_starters_use_the_toolkits_makers`). Cut comments before you cut clarity, and never raise the limit. The guide may quote only code that is in the example talk, word for word (`the_guide_quotes_only_the_examples`).
- **After any change to `crates/toolkit` or `crates/toolkit-macros`,** remake the compiler bundle before a test that builds components: `scripts/make-bundle.sh target/bundle`. Then name it by an absolute path: `STUDIO_BUNDLE=$PWD/target/bundle`.
- **Fixtures:** no real decks, clients or organisations. Use "Example talk", never the owner's project name.
- **Platforms:** Linux and Windows. No GitHub Actions; Windows is checked by hand.
- **Tests:** they never reach the internet.
- **Building and testing:** only with `scripts/cargo-safe.sh`. Never run `cargo fmt`.
- **Never** `pkill` in any form, never run docker, and never run the GUI on the real display.
- **Never touch the real data folders:** `~/.local/share/stagepack-studio`, `~/.cache/stagepack-studio`, `~/.local/lib`, `~/.local/bin`, and `~/Documents` outside the repo.
- **Staging:** stage files by name, never `git add -A`. Never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`.
- **No** `git stash`, `reset` or `restore`.
- **Commit messages** end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **A colour form or picker that drops the alpha.** The owner writes `fill="#0e1114cc"`, then changes the box's outline in its form, and the fill must still read `#0e1114cc`. Each edit changes only the bytes it sets, and Task 1's test edits a neighbouring setting.
2. **Words typed in a `Flow` box.** Typing in a sub-item's words must change that sub-item's bytes only, as typing in a `Steps` item does. Task 3's test checks that the laid-out text of a sub-item maps to its own bytes.
3. **The footer's number after an edit.** Adding, moving or hiding a slide must renumber every footer, not only the slide that changed. The deck caches laid-out slides; Task 6's deck test adds a slide and reads slide 1's footer again.
4. **A sized shape in a narrow row.** With shapes no longer shrinking, a row of fixed shapes wider than its box runs past it rather than squeezing. Task 5's test runs the engine's golden tests and the example talk's build-and-show test, and checks that `Flow` still fits five columns at 856 units.
5. **`size=` on the title region.** `region.title: size=48` sets the title's size too. Headings in a body region keep their sizes relative to the region's size, and Task 7's test writes a heading in a sized region.

---

### Task 1: see-through colours

**Files:**
- Modify: `crates/toolkit/src/color.rs` (`Color::parse`)
- Modify: `crates/engine/src/slide.rs` (`colour_problems`, `talk_theme`)
- Modify: `crates/app/src/ai_tool/describe.rs` (the `color.*` meanings)
- Test: `crates/toolkit/tests/colour.rs` (new), `crates/engine/tests/render.rs`, `crates/app/tests/ai_tool.rs`, `crates/pptx/tests/write.rs`, `crates/app/tests/ui_inspector.rs`

**Interfaces:**
- Produces: `Color::parse` reads `#rgba` (each digit doubled, as `#rgb` is) and `#rrggbbaa`, setting `a`; `#rgb` and `#rrggbb` still give `a: 255`.

- [ ] **Step 1: Write the failing tests**

`crates/toolkit/tests/colour.rs`:
```rust
#[test]
fn see_through_colours_are_read() {
    assert_eq!(Color::parse("#0e1114cc"), Some(Color { r: 14, g: 17, b: 20, a: 204 }));
    assert_eq!(Color::parse("#abcd"), Some(Color { r: 170, g: 187, b: 204, a: 221 }));
    assert_eq!(Color::parse("#0e1114"), Some(Color { r: 14, g: 17, b: 20, a: 255 }));
    for bad in ["#0e1114c", "#0e1114ccdd", "#0e1114zz", "#ab"] {
        assert_eq!(Color::parse(bad), None, "{bad}");
    }
}
```

`crates/engine/tests/render.rs`, `a_see_through_box_lets_the_slide_show_through`: a talk with `color.background: #ffffff` and `<Box x="0" y="0" w="1920" h="1080" fill="#00000080" />`. Drawn at 192 wide, the middle pixel is grey: each channel 127 ± 2.

`crates/app/tests/ai_tool.rs`, `see_through_colours_are_no_problem`, running `check`:
- `color.shade: #0e1114cc` in the first slide's settings and `<Box … fill="shade" />` print `No problems found.`
- `<Text color="#ff000080">` prints the same.
- `color.background: #0e111480` prints `color.background can't be see-through; its last two digits are ignored.`
- `color.panel: #12` prints `color.panel "#12" isn't a colour; use #rrggbb, or #rrggbbaa to see through it.`

`crates/pptx/tests/write.rs`, `a_see_through_fill_keeps_its_alpha`: a Box with `fill="#00000080"` writes `<a:alpha val="50196"/>` in its fill.

`crates/app/tests/ui_inspector.rs`, `editing_the_outline_keeps_a_see_through_fill`: a Box written with `fill="#0e1114cc"`. Its outline is set from the form. The source then still holds `fill="#0e1114cc"`, and only the outline's bytes changed.

- [ ] **Step 2: Run them to see them fail**

Run: `scripts/cargo-safe.sh test -p toolkit --test colour`, `-p slides-engine --test render -- a_see_through`, `-p stagepack-studio --test ai_tool -- see_through`, `-p slides-pptx --test write -- see_through`, and `-p stagepack-studio --features test-hooks --test ui_inspector -- see_through`.

Expected: the parse and check tests FAIL (`None` for `#0e1114cc`; `"#0e1114cc" isn't a colour…`). The pptx and palette tests may already pass, since alpha is carried once parsed. If they pass before Step 3, they're guards, not proofs: say so in the ledger.

- [ ] **Step 3: Implement**

- `Color::parse` takes lengths 4 and 8, after 3 and 6.
- In `talk_theme`, `color.background` is made solid (`a = 255`).
- In `colour_problems`, on the first slide, `color.background` with `a < 255` gives the background sentence, and the colour-setting sentence takes the new wording.
- `describe` says `as #rrggbb, or #rrggbbaa to see through it` wherever it says `as #rrggbb` for a colour.
- The Slidev export already writes the hex as given; check that its `colour()` passes `#rrggbbaa` through, and add a case to `crates/slidev-addon/tests/export.rs` if it doesn't.

- [ ] **Step 4: Run them to see them pass**

Same commands. Expected: PASS. Then run `scripts/cargo-safe.sh test -p slides-engine` (golden tests included). Expected: PASS, with no golden picture changed.

- [ ] **Step 5: Commit**

```bash
git add crates/toolkit/src/color.rs crates/toolkit/tests/colour.rs crates/engine/src/slide.rs crates/engine/tests/render.rs crates/app/src/ai_tool/describe.rs crates/app/tests/ai_tool.rs crates/pptx/tests/write.rs crates/app/tests/ui_inspector.rs
git commit -m "I7 task 1: colours you can see through"
```

### Task 2: a fill that fades (interface version 4)

**Files:**
- Modify: `crates/toolkit/src/element.rs`, `crates/toolkit/src/interface.rs` (`ABI_VERSION = 4`), `crates/toolkit/src/lib.rs` (exports)
- Modify: `crates/engine/src/builtins.rs` (`Box`, `Shape`), `crates/engine/src/elements.rs` (`ShapeLook`, `shape_items`), `crates/engine/src/display.rs`, `crates/engine/src/render.rs`, `crates/engine/src/native.rs`, `crates/engine/src/slide.rs` (`COLOUR_ATTRS`, the check)
- Modify: `crates/pdf/src/lib.rs`, `crates/pptx/src/shapes.rs`, `crates/slidev-addon/src/export.rs`
- Test: `crates/toolkit/tests/interface_v4.rs` (new), `crates/engine/tests/render.rs`, `crates/pptx/tests/write.rs`, `crates/slidev-addon/tests/export.rs`, `crates/app/tests/ai_tool.rs`

**Interfaces:**
- Produces, in `toolkit`:
  ```rust
  pub enum FadeDirection { Right, Left, Down, Up }   // serde: "right", "left", "down", "up"; Default = Right
  pub struct Fade { pub to: Color, pub direction: FadeDirection }
  // Element::Shape gains `fade: Option<Fade>`, serde default and skipped when None.
  impl Element { pub fn fill_to(self, to: Color, direction: FadeDirection) -> Element }  // on a Shape; other elements unchanged
  ```
- Produces, in `slides-engine`: `DisplayItem::Fade { path: tiny_skia::Path, from: Color, to: Color, start: (f32, f32), end: (f32, f32) }`, with item coordinates as `Fill`'s. `NativeContent::Shape` gains `fade: Option<toolkit::Fade>`.
- Built-ins: `<Box>` and `<Shape>` take `fill-to` (colour) and `fill-direction` (choice: right, left, down, up).

- [ ] **Step 1: Write the failing tests**

`crates/toolkit/tests/interface_v4.rs`:
- `a_shape_without_a_fade_is_written_as_in_version_3`: a `shape(ShapeKind::Rect, 10.0, 10.0)` serialises to JSON with no `"fade"` key, equal to what `interface_v3.rs` holds for the same shape.
- `a_fade_round_trips`: `shape(…).fill(Color::rgb(0, 0, 0)).fill_to(Color::rgb(255, 255, 255), FadeDirection::Up)` serialises with `"fade":{"to":…,"direction":"up"}` and reads back equal.
- `ABI_VERSION == 4`.

`crates/engine/tests/render.rs`:
- `a_fill_fades_to_the_right`: `<Box x="0" y="0" w="1920" h="1080" fill="#000000" fill-to="#ffffff" />` at 192 wide. Pixel (2, 54) has each channel < 20; (189, 54) has each > 235; (96, 54) is 128 ± 12.
- `a_fill_fades_up`: with `fill-direction="up"`, the bottom row is dark and the top row light.

`crates/pptx/tests/write.rs`, `a_fading_box_is_a_gradient_fill`: the shape's XML holds `<a:gradFill`, two `<a:gs` stops at `pos="0"` and `pos="100000"`, and `<a:lin ang="0"`. With `fill-direction="down"`, `ang="5400000"`.

`crates/slidev-addon/tests/export.rs`, `a_fading_box_is_a_css_gradient`: the exported box's style holds `background:linear-gradient(to right,` followed by both colours.

`crates/app/tests/ai_tool.rs`, `fill_to_without_fill_is_a_problem`: `<Box … fill-to="#ffffff" />` prints `fill-to needs a fill to start from.` A bad `fill-to` colour prints the usual `isn't a colour or one of the talk's colour names.` sentence.

- [ ] **Step 2: Run them to see them fail**

Run each file's new tests with `scripts/cargo-safe.sh test -p <crate> --test <file> -- <name>`. Expected: FAIL (no `fade` field; `fill-to` ignored).

- [ ] **Step 3: Implement**

- The toolkit types and `fill_to`, then `ABI_VERSION = 4`.
- `Box` and `Shape` read `fill_to: Option<String>` and `fill_direction: Option<FadeDirection>` as `Prop`s, and pass a `Fade` only when both `fill` and `fill-to` resolve.
- `shape_items` emits `DisplayItem::Fade` in place of `Fill` when the look has a fade. `start` and `end` are the midpoints of the two edges the direction runs between. Lines and arrows ignore a fade.
- `render.rs`: a `tiny_skia::LinearGradient` with two stops.
- `pdf`: the PDF library's linear gradient, with each stop's alpha.
- `pptx`: `a:gradFill` with `a:gsLst` (two `a:gs`, each colour with its own alpha via `color_xml_of`) and `<a:lin ang="…" scaled="0"/>`.
- Slidev export: `background:linear-gradient(to {right|left|bottom|top},{from},{to})`.
- `COLOUR_ATTRS` gains `("Box", "fill-to")` and `("Shape", "fill-to")`.
- Every other `match` on `DisplayItem` gets a `Fade` arm: the compiler lists them (`deck.rs`, `flow.rs`, `slide.rs`, `terminal_screen.rs`, `slide_canvas.rs`). Where an arm only needs a bounding box or a colour, it treats `Fade` as `Fill` with `from`.

- [ ] **Step 4: Run them to see them pass**

Same commands, plus `scripts/cargo-safe.sh test -p toolkit` (`interface_v1.rs`–`interface_v3.rs` still pass) and `-p slides-engine` (golden tests unchanged). Then remake the bundle, and run `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`. Expected: PASS; the example components still build against version 4.

- [ ] **Step 5: Commit**

```bash
git add crates/toolkit/src/element.rs crates/toolkit/src/interface.rs crates/toolkit/src/lib.rs crates/toolkit/tests/interface_v4.rs crates/engine/src/builtins.rs crates/engine/src/elements.rs crates/engine/src/display.rs crates/engine/src/render.rs crates/engine/src/native.rs crates/engine/src/slide.rs crates/engine/tests/render.rs crates/pdf/src/lib.rs crates/pptx/src/shapes.rs crates/pptx/tests/write.rs crates/slidev-addon/src/export.rs crates/slidev-addon/tests/export.rs crates/app/tests/ai_tool.rs
# plus each file the compiler sent you to for a Fade arm, by name
git commit -m "I7 task 2: a fill that fades, in component interface 4"
```

### Task 3: an item's heading and its sub-items, for components

**Files:**
- Modify: `crates/toolkit/src/element.rs` (`Children`, `Element::ItemLead`, `Element::SubItem`), `crates/toolkit/src/interface.rs` (`CtxData.sub_items`), `crates/toolkit/src/props.rs` (`children_of`)
- Modify: `crates/engine/src/elements.rs` (counting, placing, placed-twice), `crates/components/src/sandbox.rs` (placed-twice)
- Test: `crates/toolkit/tests/interface_v4.rs`, `crates/engine/tests/builtins.rs` (with new probe components beside `Countdown` and `Counted`), `crates/engine/tests/text_geometry.rs`, and the sandbox's placed-twice test (found by `grep -rn placed_twice crates/components`)

**Interfaces:**
- Consumes: `ABI_VERSION = 4` from Task 2.
- Produces:
  ```rust
  // CtxData gains: pub sub_items: Vec<u32>  — for each item, how many items its list has; serde default, skipped when empty.
  // Children becomes Clone (no longer Copy) and holds that list.
  impl Children {
      pub fn with_sub_items(self, sub_items: Vec<u32>) -> Children;
      pub fn lead(&self, item: u32) -> Element;              // Element::ItemLead { index: item }
      pub fn sub_items(&self, item: u32) -> Vec<Element>;    // Element::SubItem { index: item, sub } for each sub
  }
  ```
- **The rule:** item `i`'s list is its first `Block::List`, but only when that list is the item's last block.
  - Its lead is the item's blocks before that list, and its sub-items are the list's items.
  - An item with no such list has 0 sub-items, and its lead is the whole item, so no words are ever lost.
- **Placed twice:** placing any of `Item { i }`, `ItemLead { i }` or `SubItem { i, s }` more than once, or `Item { i }` together with a part of item `i`, or any of them with `Children`, gives the existing placed-twice notice, in the engine and in the sandbox alike.

- [ ] **Step 1: Write the failing tests**

`crates/engine/tests/builtins.rs`:
- `sub_items_follow_the_rule`: probe `SubCounted` writes each item's sub count joined by commas.
  - `- **A**\n  - one\n  - two\n- B` gives `"2,0"`.
  - `- A\n\n  - one\n\n  after` gives `"0"`: the list isn't the item's last block.
- `a_lead_and_its_sub_items_are_placed`: probe `Parts` places `lead(0)`, then `sub_items(0)` in reverse order. `lines_of` on `- A\n  - one\n  - two\n- B` gives `["A", "two", "one"]`, with no notices.
- `placing_an_item_and_its_part_is_a_problem`: probes `ItemAndLead` (places `Item{0}` and `ItemLead{0}`) and `SubTwice` (places `SubItem{0,0}` twice) each give the `PLACED_TWICE` notice.

`crates/engine/tests/text_geometry.rs`, `a_sub_items_words_are_its_own_bytes`: in a `Parts` slide, the laid-out text of `two` maps to exactly the source bytes of `two`. Find it the way this file's existing tests find a component item's text.

`crates/toolkit/tests/interface_v4.rs`, `item_parts_round_trip`: `ItemLead { index: 1 }` and `SubItem { index: 1, sub: 2 }` serialise and read back. A `CtxData` with empty `sub_items` has no `"sub_items"` key.

The sandbox test: a module placing `Item{0}` and `ItemLead{0}` is refused as placed twice.

- [ ] **Step 2: Run them to see them fail**

Run: `scripts/cargo-safe.sh test -p slides-engine --test builtins -- sub_items placing_an_item_and_its_part a_lead_and`, `--test text_geometry -- a_sub_items`, `-p toolkit --test interface_v4`, and the sandbox test. Expected: FAIL to compile (no `lead`, `sub_items`, `ItemLead`).

- [ ] **Step 3: Implement**

- The toolkit types.
- `children_of` passes `ctx.data.sub_items`.
- `elements.rs` sets `data.sub_items` beside `data.items` (`elements.rs:333`), and lays out `ItemLead` and `SubItem` with `child_blocks` over the split blocks, beside `Element::Item`.
- The placed-twice bookkeeping is extended in both places.
- Remake the bundle.

- [ ] **Step 4: Run them to see them pass**

Same commands, plus all of `scripts/cargo-safe.sh test -p toolkit` and `-p slides-engine --test builtins`. Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/toolkit/src/element.rs crates/toolkit/src/interface.rs crates/toolkit/src/props.rs crates/toolkit/tests/interface_v4.rs crates/engine/src/elements.rs crates/engine/tests/builtins.rs crates/engine/tests/text_geometry.rs crates/components/src/sandbox.rs
# plus the sandbox test file, by name
git commit -m "I7 task 3: a component can place an item's heading and its sub-items"
```

### Task 4: `Flow` columns with several boxes, and level arrows

**Files:**
- Modify: `fixtures/components/components/flow.rs`, `fixtures/components/slides.md` (the slide *From an idea to a release*), `docs/guide/components.md` (*A flow of steps, side by side*)
- Test: `crates/components/tests/examples.rs` (`check_flow`, `render_at`)

**Interfaces:**
- Consumes: `Children::lead`, `Children::sub_items` from Task 3.
- Produces: `Flow` draws, for each item:
  - **with sub-items:** a column of its lead, in 22-unit, weight-650, capitals, 0.14-spaced, `muted` words, then one panel box per sub-item, 12 units apart;
  - **without sub-items:** one panel box, as today.

  Between columns it draws a 40 × 24 canvas holding `shape(ShapeKind::Arrow, 40.0, 0.0)` at (0, 12), in the accent colour. The 120-unit floor and its sentence are unchanged.

- [ ] **Step 1: Write the failing tests**

In `examples.rs`, `render_at(component, case, width)` gains a sibling, `render_with_sub_items(component, case, width, sub_items: &[u32])`.
- `flow_arrows_are_level`: every arrow is `Canvas { width: 40, height: 24 }` holding one `Shape { kind: Arrow, width: 40, height: 0 }` placed at y 12.
- `flow_columns_hold_a_box_for_each_sub_item`: rendered at 1720 with `sub_items` `[4, 4, 2, 2, 3]`, there are 15 panel boxes, each the share's width, and the leads come in order 0 to 4.
- `check_flow` keeps its five-item, one-box case, with arrows now found inside canvases.

- [ ] **Step 2: Run them to see them fail**

Run: `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`. Expected: FAIL (the arrow is a 40 × 24 shape; one box per item).

- [ ] **Step 3: Implement**

- Rewrite `flow.rs` within 45 lines.
- Change the example slide to a nested list of five columns, with generic words (no real names), and at least one sub-item holding a `<Chip kind="ok">`.
- Update the guide's section to quote the new file and slide, and to say how a nested list makes a column.

- [ ] **Step 4: Run them to see them pass**

Same command, plus `--test builds -- --exact the_example_talk_needs_building_then_builds_and_shows --include-ignored` with the bundle: 11 components, every slide shown with no notice. Then `-- the_guide_quotes_only_the_examples`.

- [ ] **Step 5: Commit**

```bash
git add fixtures/components/components/flow.rs fixtures/components/slides.md docs/guide/components.md crates/components/tests/examples.rs
git commit -m "I7 task 4: Flow columns with several boxes, and level arrows"
```

### Task 5: a shape given a width keeps it in a row

**Files:**
- Modify: `crates/engine/src/elements.rs` (the `Element::Shape` arm's `Style`)
- Test: `crates/engine/tests/builtins.rs`

- [ ] **Step 1: Write the failing test**

`a_sized_shape_keeps_its_width_beside_long_text`: probe `Numbered` lays out `row![shape(ShapeKind::Ellipse, 44.0, 44.0), item]`, with an item of 200 words, in a 600-wide box. The ellipse's drawn fill path is 44 ± 0.5 wide and 44 ± 0.5 tall.

- [ ] **Step 2: Run it to see it fail**

Run: `scripts/cargo-safe.sh test -p slides-engine --test builtins -- a_sized_shape`. Expected: FAIL (narrower than 44).

- [ ] **Step 3: Implement**

`flex_shrink: 0.0` in the shape's `Style` when its `width > 0`.

- [ ] **Step 4: Run the tests**

Run all of `scripts/cargo-safe.sh test -p slides-engine` (golden tests unchanged) and the examples test with the bundle (`Flow` at 856 still draws five columns). Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/engine/src/elements.rs crates/engine/tests/builtins.rs
git commit -m "I7 task 5: a shape given a width keeps it in a row"
```

### Task 6: a footer with page numbers

**Files:**
- Modify: `crates/format/src/slide_ops.rs` (`TALK_SETTINGS` gains `"footer"`, so it moves with the first slide)
- Modify: `crates/engine/src/slide.rs` (a footer layer in `layout_slide_placed`), `crates/engine/src/deck.rs` (`shown_slides_of` used by both, and the cache key)
- Modify: `crates/app/src/ai_tool/describe.rs` (talk setting `footer`, slide setting `footer.hidden`)
- Test: `crates/engine/tests/text.rs`, `crates/engine/tests/deck.rs`, `crates/pptx/tests/write.rs`, `crates/format/tests/slide_ops.rs`

**Interfaces:**
- Produces: `pub(crate) fn footer_layer(talk: &Talk, index: usize, theme: &Theme, fonts: &mut Fonts) -> Option<LayerSpec>`. It returns a layer with `source: None` and native text runs, or `None` when the talk has no `footer`, or slide `index` has `footer.hidden: true`. It's drawn last, above everything else.

- [ ] **Step 1: Write the failing tests**

`crates/engine/tests/text.rs`:
- `the_footer_says_the_name_and_the_page`: a 3-slide talk with `footer: Example talk`. Slide 2's text includes `Example talk` and `2 / 3`. A first slide with `footer.hidden: true` has neither.
- `a_hidden_slide_is_not_counted`: in 4 slides with slide 2 hidden, slide 3 says `2 / 3`, and slide 2 says `Example talk` with no number.
- `the_footer_is_faint_or_muted`: its runs are size 20, in `faint` when the talk sets `color.faint`, else in the theme's `muted`.

`crates/engine/tests/deck.rs`, `adding_a_slide_renumbers_every_footer`: a deck of 2 slides with a footer is laid out, a third slide is added to the source and the deck is updated, and slide 1 then says `1 / 3`.

`crates/pptx/tests/write.rs`, `the_footer_is_text_in_powerpoint`: each slide's XML holds `Example talk` and its number as text runs.

The format test of the talk settings: `footer` is a talk setting, and moving the first slide away carries `footer` to the new first slide.

- [ ] **Step 2: Run them to see them fail**

Run: `scripts/cargo-safe.sh test -p slides-engine --test text -- footer hidden_slide_is_not`, `--test deck -- renumbers`, `-p slides-pptx --test write -- footer`, and `-p slides-format`. Expected: FAIL.

- [ ] **Step 3: Implement**

- `footer_layer` as above, in the band and look the Global Constraints give.
- The deck's cache key for a slide includes its footer's text: name, number and total.
- `describe` lists both settings.

- [ ] **Step 4: Run them to see them pass**

Same commands, plus all of `-p slides-engine` (golden tests unchanged: none has a footer) and `-p slides-format`. Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/format/src/slide_ops.rs crates/engine/src/slide.rs crates/engine/src/deck.rs crates/app/src/ai_tool/describe.rs crates/engine/tests/text.rs crates/engine/tests/deck.rs crates/pptx/tests/write.rs crates/format/tests/slide_ops.rs
git commit -m "I7 task 6: a footer with the talk's name and the page number"
```

### Task 7: a region's text size

**Files:**
- Modify: `crates/engine/src/slide.rs` (`placement` also reads `size=`; the region's `RegionDef.size` is replaced, held to `MIN_TEXT_SIZE..=MAX_TEXT_SIZE`), `crates/format/src/slide_ops.rs` (`engine_reads` knows `size`), `crates/app/src/ai_tool/describe.rs` (`region.NAME` lists `size=`)
- Test: `crates/engine/tests/flow.rs`, and the `region_words` property test's `WORDS` in `crates/engine/src/slide.rs` (gains `"size=24"`, `"size=abc"`, `"size=0"`)

- [ ] **Step 1: Write the failing tests**

`crates/engine/tests/flow.rs`:
- `a_regions_size_sets_its_table`: a `two-columns` slide with `region.left: size=24` and a table in `left`. Every native run of the table is size 24.
- `a_regions_size_sets_its_words_and_headings`: a paragraph in the same region is size 24, and a `##` heading there is larger than 24 by the same ratio as at the default 40.
- `size_is_held_to_its_limits`: `size=0` gives `MIN_TEXT_SIZE`, and `size=9999` gives `MAX_TEXT_SIZE`.

- [ ] **Step 2: Run them to see them fail**

Run: `scripts/cargo-safe.sh test -p slides-engine --test flow -- a_regions_size size_is_held` and `-p slides-engine --lib region_words`. Expected: FAIL (size 40).

- [ ] **Step 3: Implement**

As in Files. A `size=` alone doesn't count as moving the region (`moved` stays false).

- [ ] **Step 4: Run them to see them pass**

Same commands, plus all of `-p slides-engine` and `-p slides-format`. Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/engine/src/slide.rs crates/format/src/slide_ops.rs crates/app/src/ai_tool/describe.rs crates/engine/tests/flow.rs
git commit -m "I7 task 7: a region's line sets its text size"
```

### Task 8: the guides and the record

**Files:**
- Modify: `docs/guide/features.md` (a paragraph on see-through colours, fades, the footer and a region's size, ending with its record), `docs/guide/writing-talks-for-ai.md` (the same, as the AI guide states settings), `docs/guide/components.md` (`lead`, `sub_items`, `.fill_to`)
- Create: `docs/checks/plan-i7.md`, as `plan-i6.md` is laid out

- [ ] **Step 1: Write the guides**

Wherever the guides are quoted by tests, run those tests: `scripts/cargo-safe.sh test -p stagepack-studio --test ai_tool` (the `guide` command prints the AI guide) and the examples test with the bundle. Expected: PASS.

- [ ] **Step 2: The full run**

Run `scripts/test-all.sh --quick` in the background. Record its summary word for word. Rerun any failure alone, and say whether it passed.

- [ ] **Step 3: Write the record**

`docs/checks/plan-i7.md` covers what was built, the tests per task with their counts, the full run, and these hand checks:
- **The cover.** A video at full size, a `<Box>` over it with `fill="#0e1114f7" fill-to="#0e111433"`, and the title over that: the video shows through on the right. The same in a PDF and a PowerPoint export.
- **The footer.** With `footer: Example talk` and `footer.hidden: true` on the cover: every other slide shows the name and `n / total`, and hiding a slide renumbers the rest, in the editor, the show and both exports.
- **`Flow` columns.** The example talk's pipeline slide: headings over boxes, arrows level beside the headings, and a sub-item's words typed in place.
- **A sized table.** `region.left: size=24` with a table in it.
- **`Steps`.** Round circles beside a long item.
- **Windows.** `scripts/test-all.ps1 -Quick`.

- [ ] **Step 4: Commit**

```bash
git add docs/guide/features.md docs/guide/writing-talks-for-ai.md docs/guide/components.md docs/checks/plan-i7.md
git commit -m "I7 task 8: the guides and the record"
```
