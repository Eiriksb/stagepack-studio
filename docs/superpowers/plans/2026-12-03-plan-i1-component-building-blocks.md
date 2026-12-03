# Plan I1: the building blocks of your own elements — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Components can style text as `s2m-teknisk` does (capitals, letter spacing, weight, named talk colours), style the words written between their tags and lay out each list item there, and a starter set (`Kicker`, `Chip`, `Card`, `Steps`) shows it, used as blocks on a slide.

**Architecture:** The toolkit gains text style fields, an `Element::Styled` wrapper, `Element::Item`, `Theme` named colours and `Color::mix`, and the component interface goes to version 3. The engine carries weight, capitals and spacing through `TextRun` to cosmic-text and the exports, applies a `Styled` wrapper to everything inside it (the tag's own words included), and lays out list item *i* where a component places `Item(i)`. Named colours are read from `color.<name>` talk settings and resolved by one function everywhere a colour attribute is read.

**Tech Stack:** Rust; `toolkit`, `toolkit-macros`, `components` (wasmi sandbox), `format`, `engine` (cosmic-text 0.19, taffy), `pdf`, `pptx`, `app` (GPUI).

**Spec:** `docs/superpowers/specs/2026-12-03-component-library-design.md`. This plan covers Goals 6 (words typed on the slide, as blocks), 7, 8 and 9. Plan I2 (library, copying into a talk, *Update*, sharing) and plan I3 (elements inside text, the PowerPoint picture) follow; until I2, the starter set lives in `fixtures/components` and is copied into a talk by hand.

## Global Constraints

- **Toolkit text style** (spec "The toolkit"): `.caps()` upper case, `.spacing(em)` letter spacing in em, `.weight(w)` 100–900. A weight is clamped to 100–900 and a spacing to −0.5…2.0 em; a value that isn't finite is ignored.
- **Weights drawn** (my call): Inter is bundled at 400, 500, 600 and 700 (Regular, Medium, SemiBold, Bold, and their italics only for 400 and 700 as now). A weight is drawn with the nearest bundled one: ≤450 → 400, ≤550 → 500, ≤650 → 600, else 700. JetBrains Mono stays 400 and 700.
- **Capitals** (my call): a character is drawn in upper case only when its upper case is exactly one character (`ß`, `ﬁ` stay as they are). The text in `slides.md`, the caret, the selection and copying always use the original characters.
- **Span wins:** a span's own style (bold, colour, size from Markdown or `<Text>`) wins over a `Styled` wrapper and over a component's look, as it does over `<Text>` today (flow.rs:439). A bold span is drawn at 700.
- **Named colours** (spec "Named colours"): a talk colour name is `^[a-z][a-z0-9-]{0,31}$` and not one of `Color::parse`'s names (`black`, `white`, `red`, `green`, `blue`, `yellow`, `orange`, `purple`, `gray`). Set as `color.<name>: #rrggbb` in the first slide's settings, as `color.background`, `color.text` and `color.accent` are.
- **Fallbacks** (spec, with my exact values): `muted` = text mixed 65% over background; `panel` = background lightened by 4% (each channel `c + (255 − c)·0.04`) when its luminance is below 0.5, else darkened by 4% (`c·0.96`); `ok` = `#16a34a`; `warn` = `#ea580c`; `no` = `#dc2626`; `background`, `text`, `accent` = the theme's; any other name = accent. `Color::mix(a, b, t)` = `round(b + (a − b)·t)` per channel, alpha 255.
- **Resolving a colour value** written in a tag, a `<Text>`, a span or a component's `Color` argument: `#rgb`/`#rrggbb`/a `Color::parse` name first; then a name the talk sets; then `muted`, `panel`, `ok`, `warn`, `no`, `background`, `text`, `accent` by their fallbacks; else no colour (as an unreadable colour is today, builtins.rs:25). Never black by surprise.
- **The picker writes names:** choosing a swatch of a named colour in an editor colour picker writes its name (`fill="muted"`); any other colour writes `#rrggbb` as today.
- **Interface version 3** (spec "The toolkit"): `ABI_VERSION` goes from 2 to 3, and the `#[component]` macro writes 3 for every component it builds (my call: the macro can't see what a component's helpers use). Builds at version 1 and 2 keep loading. An older app shows *built by a newer version of this app* for a version 3 build.
- **Items:** `children.items()` gives one `Element::Item` per item of the one list written between the tags; content that isn't one list gives one item holding all of it; no content gives none. Each item, and the content as a whole, is placed at most once; placing `Children` and an `Item` both, or one item twice, is the existing *it places the tag's content more than once* problem. An `Item` index past the last is nothing.
- **Starter set** (spec "The starter set", my sizes in slide units): `Kicker` 24, weight 600, spacing 0.16, capitals, `muted`, after a 10-unit accent square with radius 2, gap 12. `Chip(kind)` with `kind` `neutral` (default), `ok`, `warn`, `no`: words 20, weight 600, in a `Rounded` pill sized to its words, radius 999, padding 6, outline width 2, words and outline in the kind's colour (`muted` for neutral). `Card`: content in a `Rounded` box filled `panel`, outline width 2 in `Color::mix(text, panel, 0.12)`, radius 20, padding 28. `Steps`: each item after a 44-unit accent circle holding its number (1-based) in the background colour, size 22, weight 700, gap 20 between circle and words and 16 between items.
- **Templates' colours** (my values): Dark becomes `s2m-teknisk`'s palette: background `#0e1114`, text `#eef0f2`, accent `#5b93ff`, muted `#a3aab4`, panel `#161b21`, ok `#4cc38a`, warn `#ff8c1a`, no `#ff6b6b`. Light and Tour: muted `#64748b`, panel `#f1f5f9`, ok `#16a34a`, warn `#ea580c`, no `#dc2626`. Warm: muted `#7c6f64`, panel `#f5ecd5`, ok `#15803d`, warn `#b45309`, no `#b91c1c`. Ocean: muted `#bae6fd`, panel `#075985`, ok `#4ade80`, warn `#fb923c`, no `#f87171`.
- Every limit and rule of today's components holds (the guide's limits section); a component never fails on a bad argument.
- Each edit changes only the bytes of what was edited in `slides.md`.
- Build and test only with `scripts/cargo-safe.sh`; never `cargo fmt`; never `pkill`; never run the GUI on the real display; tests never reach the internet; no GitHub Actions; stage files by name; never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`; invented content only in fixtures; commit trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **Capitals on text whose upper case is longer** (`straße`, `ﬁle`, a Turkish `i`): the drawn text follows the one-character rule, and the caret, selection, typing and the bytes of `slides.md` are untouched. Test in Task 2.
2. **A misspelled or unknown colour name** (`fill="mutd"`, `<Text color="brand">` with no `color.brand`): no colour, as an unreadable colour is today; `check` names it; nothing panics. Test in Task 4.
3. **Talks with builds made by the last app** (interface 1 and 2, including the prebuilt `crates/components/tests/fixtures/v1/score.wasm`): they load and draw as before. Test in Task 1.
4. **What sits between a component's tags is odd:** empty, a paragraph and not a list, two lists, a nested list, a list with a picture in an item; and a component that places an item twice, mixes `Children` with `Item`, or asks for an index past the end. Items follow the rule above; the problem box shows for the double cases; nothing panics. Test in Task 3.
5. **Typing in a word a `Styled` wrapper or an `Item` placed:** the text laid out there keeps its paragraph's source range, so the editor edits only that paragraph's bytes. Test in Task 3.

---

### Task 1: The toolkit and the interface, version 3

**Files:**
- Modify: `crates/toolkit/src/element.rs` (Element, modifiers, `Children`), `crates/toolkit/src/color.rs` (`Theme`, `Color::mix`), `crates/toolkit/src/props.rs` (`Ctx::colour`), `crates/toolkit/src/interface.rs` (`ABI_VERSION`, `CtxData`), `crates/toolkit/src/lib.rs` (exports, prelude), `crates/toolkit-macros/src/lib.rs` (versions, `Children` construction)
- Test: `crates/toolkit/tests/component.rs`, new `crates/toolkit/tests/interface_v3.rs`, `crates/components/tests/sandbox.rs`

**Interfaces:**
- Produces:
  - `Element::Text { text, size, bold, color, #[serde(default)] weight: Option<u16>, #[serde(default)] caps: bool, #[serde(default)] spacing: Option<f32> }`.
  - `pub struct TextStyle { pub size: Option<f32>, pub weight: Option<u16>, pub bold: bool, pub caps: bool, pub spacing: Option<f32>, pub color: Option<Color> }` (serde, `Default`), and `Element::Styled { style: TextStyle, child: Box<Element> }`.
  - `Element::Item { index: u32 }`.
  - Modifiers `caps(self)`, `spacing(self, em: f32)`, `weight(self, w: u16)`: on `Text` they set its fields; on `Styled` they merge into its style; on anything else they wrap it in `Styled`. `size`, `bold` and `fill` keep their meaning on `Text`, `Icon`, `Shape` and `Path`, and on `Children`, `Item`, `Stack` and `Styled` they wrap or merge the same way.
  - `pub struct Children { items: u32 }` with `Children::new(items: u32)`, `From<Children> for Element` as now, and `pub fn items(&self) -> Vec<Element>` (`Item { index: 0..items }`).
  - `CtxData { …, #[serde(default)] items: u32 }`, set by the host; the macro builds `Children::new(ctx.data.items)`.
  - `Theme { …, #[serde(default)] colours: Vec<(String, Color)> }`, `Theme::colour(&self, name: &str) -> Color` (the Global Constraints' fallbacks), `Ctx::colour(&self, name: &str) -> Color`, `Color::mix(self, other: Color, t: f32) -> Color`, `pub fn is_colour_name(name: &str) -> bool` (the name rule).
  - `ABI_VERSION = 3`; the macro's `abi_version()` returns 3.

- [ ] **Step 1: Write the failing tests**

In `crates/toolkit/tests/component.rs`:
- `caps_spacing_and_weight_set_text_and_wrap_the_rest`: `text("a").caps().spacing(0.16).weight(600)` is `Text { caps: true, spacing: Some(0.16), weight: Some(600), .. }`; `Element::from(Children::new(0)).caps().size(20.0)` is `Styled { style: TextStyle { caps: true, size: Some(20.0), .. }, child: Children }`; `.weight(1200)` stores 900, `.weight(20)` 100, `.spacing(f32::NAN)` leaves `spacing` `None`, `.spacing(5.0)` stores 2.0.
- `items_are_one_element_an_item`: `Children::new(3).items()` is `[Item{index:0}, Item{index:1}, Item{index:2}]`; `Children::new(0).items()` is empty.
- `named_colours_fall_back`: with `Theme { background: #0e1114, text: #eef0f2, accent: #5b93ff, colours: vec![("ok", #4cc38a)] }`: `colour("ok")` = `#4cc38a`; `colour("muted")` = `Color::mix(text, background, 0.65)`; `colour("panel")` = background lightened 4%; with a white background `panel` is darkened 4% (`#f5f5f5`); `colour("warn")` = `#ea580c`; `colour("brand")` = accent.
- `colour_names_follow_the_rule`: `is_colour_name` is true for `muted`, `brand-2`; false for `Muted`, `2nd`, `red`, `gray`, `a`×33, ``.

New `crates/toolkit/tests/interface_v3.rs`: `a_version_3_answer_reads_back`: a JSON `RenderOutput` holding a `Styled` around `Children`, an `Item`, and a `Text` with `weight`, `caps`, `spacing` round-trips; a version 2 `Text` JSON without the new fields reads with `weight: None, caps: false, spacing: None`; a `CtxData` JSON without `items` reads `items: 0`, and a `Theme` without `colours` reads it empty. `interface_v1.rs` and `interface_v2.rs` are left as they are and must still pass.

In `crates/components/tests/sandbox.rs`: `a_version_3_module_loads_and_a_version_4_is_newer`: a WAT module whose `abi_version` returns 3 loads; one returning 4 is `ComponentError::NewerVersion(4)`.

- [ ] **Step 2: Run to see them fail**

Run: `scripts/cargo-safe.sh test -p toolkit --test component --test interface_v3` and `scripts/cargo-safe.sh test -p slides-components --test sandbox`
Expected: compile errors (no `caps`, `TextStyle`, `Item`, `Children::new`, `Theme::colour`); the v3 sandbox case fails as `NewerVersion(3)`.

- [ ] **Step 3: Implement the interfaces above**

Serde default on every new field, so versions 1 and 2 still read. The host-side checks that walk an `Element` (sandbox.rs `Measure::element`, about :404) learn `Styled` (walk the child) and `Item` (see Task 3; here, count it as content placed).

- [ ] **Step 4: Run the toolkit, components and engine tests**

Run: `scripts/cargo-safe.sh test -p toolkit && scripts/cargo-safe.sh test -p slides-components && scripts/cargo-safe.sh test -p slides-engine --test talk_components`
Expected: all pass, `interface_v1`, `interface_v2` and the v1 `score.wasm` test included.

- [ ] **Step 5: Commit** — `git add` the files above by name; message `I1 task 1: the toolkit's text style, named colours and items; interface version 3`.

### Task 2: Weight, capitals and spacing drawn, and exported

**Files:**
- Create: `crates/engine/assets/fonts/Inter-Medium.ttf`, `crates/engine/assets/fonts/Inter-SemiBold.ttf` (the same Inter release as the bundled Regular: compare the `name` table's version string; fetch it once by hand from the Inter GitHub release, never from a test)
- Modify: `crates/engine/assets/fonts/LICENSES.md`, `crates/engine/src/text.rs` (bundled list :17-26, `TextRun` :207, `run_attrs` :235), `crates/format/src/model.rs` (`Style`, `apply_text_attr`, `knows_text_attr`), `crates/engine/src/flow.rs` (`run` :440, `plain_text` :500, `code` :649), `crates/engine/src/native.rs` (`NativeRun`), `crates/pdf/src/…` and `crates/pptx/src/text.rs` (runs), the NOTICES walk if it lists font files
- Test: `crates/engine/tests/text.rs`, `crates/engine/tests/flow.rs`, `crates/pdf/tests/…`, `crates/pptx/tests/…`

**Interfaces:**
- Consumes: Task 1's `Element::Text` fields.
- Produces: `Style { …, weight: Option<u16>, caps: bool, spacing: Option<f32> }`; `<Text weight="600" caps="true" spacing="0.16">` (clamped as the toolkit clamps); `TextRun { …, weight: u16, caps: bool, spacing: f32 }` with `bold` replaced by `weight` (700 for bold); `NativeRun { …, weight: u16, caps: bool, spacing: f32 }`; `pub fn drawn_caps(text: &str) -> String` in `text.rs` (the one-character rule, one output character per input character).

- [ ] **Step 1: Write the failing tests**

`crates/engine/tests/text.rs`:
- `a_weight_is_drawn_with_the_nearest_bundled_inter`: runs at 450, 500, 600, 650, 651 shape with faces of weight 400, 500, 600, 600, 700 (read from the shaped glyphs' font ids against `Fonts::bundled_only()`).
- `spacing_widens_each_advance_by_its_em`: `"abc"` at size 40 with spacing 0.25 is wider than with 0 by `2 × 0.25 × 40` ± 0.5 (cosmic-text adds it after each glyph; pin whatever count it applies and assert it is ≥ 2 × 10).
- `capitals_keep_one_character_for_one`: `drawn_caps("straße ﬁle ıi")` is `"STRAßE ﬁLE II"` — `ß` and `ﬁ` kept, `ı`→`I`, `i`→`I` — and has the same `chars().count()` as its input.

`crates/engine/tests/flow.rs`:
- `a_text_tag_sets_weight_capitals_and_spacing`: `<Text weight="600" caps="true" spacing="0.1">ab</Text>` lays out a run of weight 600, drawn `AB`, spacing 0.1; the display item's source range still covers `ab`.
- `a_bold_span_inside_a_weighted_text_tag_is_700`: `<Text weight="500">a **b**</Text>` gives runs of 500 and 700.

`crates/pdf` and `crates/pptx` tests: a native run of weight 600, caps, spacing 0.16 at size 20 exports — PDF draws the drawn-caps text with character spacing `0.16 × 20` (`Tc`) and the SemiBold face embedded; PPTX writes `b="1"` (weight ≥ 600 is bold there), `cap="all"` and `spc="320"` (hundredths of a point: 0.16 em × 20 units, converted as the exporter converts sizes — state the conversion in the test from the existing size conversion).

- [ ] **Step 2: Run to see them fail**

Run: `scripts/cargo-safe.sh test -p slides-engine --test text --test flow`, and the pdf and pptx test files named above.
Expected: compile errors or failures on the new fields.

- [ ] **Step 3: Implement**

`run_attrs` sets `Weight(run.weight)` and `letter_spacing(run.spacing)`; text is passed through `drawn_caps` when `caps` before shaping, which keeps byte-to-glyph mapping per character for the caret. Weight comes from: span bold → 700; else span/`<Text>` weight; else the look (`TextLook.bold` → 700, else 400). `plain_text` honours `Element::Text`'s new fields. Exports follow `NativeRun`.

- [ ] **Step 4: Run**

Run: the commands of Step 2, then `scripts/cargo-safe.sh test -p slides-engine` and the golden tests.
Expected: all pass. Golden images that change only because of the new faces are updated, and the commit message says which.

- [ ] **Step 5: Commit** — files by name; `I1 task 2: weight, capitals and letter spacing in text, the <Text> tag and the exports; Inter Medium and SemiBold bundled`.

### Task 3: Styling and laying out what's between a component's tags

**Files:**
- Modify: `crates/engine/src/elements.rs` (`render_tag` ~:212, `element_node` ~:358-430, `child_blocks` :440), `crates/engine/src/flow.rs` (`in_tag`/`place_children` :388-398, a style stack beside `text_tag_style`), `crates/components/src/sandbox.rs` (`Measure::element`), wherever the host builds `CtxData` for a talk component and a built-in
- Test: `crates/engine/tests/talk_components.rs`, `crates/engine/tests/builtins.rs`

**Interfaces:**
- Consumes: Task 1's `Styled`, `Item`, `CtxData.items`; Task 2's style fields.
- Produces: `pub(crate) fn tag_items(children: &[Block]) -> Vec<&[Block]>` in `elements.rs` (the items rule: one `Block::List` alone → its items; any other content → one item of all of it; none → none); the host sets `CtxData.items = tag_items(&tag.children).len()`.

- [ ] **Step 1: Write the failing tests**

In `crates/engine/tests/builtins.rs`, with native probe components added to `mod probe` and `probe_registry()`:
- `a_styled_wrapper_styles_the_words_between_the_tags`: a probe returning `children.into().caps().weight(600).size(24.0).fill(rgb(1,2,3))` over `<Probe>\n\nhello **there**\n\n</Probe>`: `text_of` gives `HELLO THERE`; the runs are size 24, colour `#010203`, weights 600 and 700 (the bold span wins).
- `items_are_laid_out_where_the_component_places_them`: a probe returning `col(items reversed, each in row![text(format!("{n}")), item])` over a three-item list: the text reads `3`, item three, `2`, item two, `1`, item one, without bullets.
- `items_follow_the_rule` (Review Focus 4): no content → 0 items; a paragraph → 1 item; two lists → 1 item; a list with a nested list → as many items as the outer list, each holding its nested list; an item holding a picture lays out the picture.
- `placing_an_item_twice_or_with_children_is_a_problem`: a probe placing `Item{0}` twice, and one placing `Children` and `Item{0}`, each show the *places the tag's content more than once* box; `Item{9}` of three is nothing, with no notice.
- `words_placed_by_an_item_keep_their_source_range` (Review Focus 5): the text box laid out for item two carries the source range of item two's paragraph in `slides.md`.

In `crates/engine/tests/talk_components.rs`: `a_talk_component_learns_how_many_items_it_has`: a WAT module that echoes `ctx.items` as text reads `3` for a three-item list.

- [ ] **Step 2: Run to see them fail**

Run: `scripts/cargo-safe.sh test -p slides-engine --test builtins --test talk_components`
Expected: failures — `Styled` and `Item` are not laid out.

- [ ] **Step 3: Implement**

`Styled` pushes its style for the element inside it, as `with_text_style_of` does for `<Text>` (flow.rs:426), so a span still wins; it applies to `Element::Text` inside too, where the text's own fields win. `Item(i)` lays out item *i*'s blocks as `child_blocks` does, marking item *i* placed; `Children` marks every item placed. The sandbox's `Measure` applies the same place-once rule.

- [ ] **Step 4: Run**

Run: `scripts/cargo-safe.sh test -p slides-engine && scripts/cargo-safe.sh test -p slides-components`
Expected: all pass.

- [ ] **Step 5: Commit** — files by name; `I1 task 3: a component styles the words between its tags and lays out each list item`.

### Task 4: Named colours in a talk

**Files:**
- Modify: `crates/format/src/slide_ops.rs` (`TALK_SETTINGS` :29 and the first-slide moves :11-13, :585, to carry every `color.<name>`), `crates/engine/src/slide.rs` (`talk_theme` :133), new `pub fn resolve_colour(value: &str, theme: &Theme) -> Option<Color>` in `crates/engine/src/slide.rs`, used by `crates/engine/src/builtins.rs` `colour` (:25), `crates/engine/src/flow.rs` (:446, :651), `crates/engine/src/maps/mod.rs` (:307), `crates/engine/src/maps/style.rs` (:110), and where a talk component's props are built (a `Color` argument's value is replaced by its `#rrggbb` before the guest sees it); `crates/app/src/ai_tool/describe.rs` (:71-82, :196), `crates/app/src/ai_tool/check.rs`, `crates/app/src/inspector/colors.rs` (:47-70), `crates/app/src/text_tools.rs` (:228-241, :497-509), `crates/app/src/document/reading.rs` (:239-242), `crates/app/templates/*/slides.md`, `crates/slidev-addon/src/export.rs` (:422-432, keep exporting the three it knows)
- Test: `crates/engine/tests/deck.rs` (:92-110), `crates/engine/tests/builtins.rs`, `crates/app/tests/ai_tool.rs`, `crates/app/tests/ui_inspector.rs`, `crates/app/tests/templates.rs`, `crates/format/tests/…` for the first-slide moves

**Interfaces:**
- Consumes: Task 1's `Theme.colours`, `Theme::colour`, `is_colour_name`.
- Produces: `talk_theme` fills `Theme.colours` from every first-slide setting `color.<name>` whose name passes `is_colour_name` and whose value `Color::parse` reads; `resolve_colour` (the Global Constraints' order); `pub fn is_talk_setting(key: &str) -> bool` in `slide_ops.rs`, true for `TALK_SETTINGS` and any `color.<name>`.

- [ ] **Step 1: Write the failing tests**

- `deck.rs`: the test at :92-110 now also asserts that `color.muted: #a3aab4` and `color.brand: #112233` on slide 1 are read into `Theme.colours`, and that `color.Brand` and `color.red` are not.
- `builtins.rs` `a_named_colour_fills_a_box`: with `color.brand: #112233`, `<Box fill="brand">` fills `#112233`; `<Box fill="muted">` with no `color.muted` fills the fallback; `<Box fill="mutd">` has no fill (Review Focus 2); `<Text color="ok">` colours its run `#16a34a`.
- A format test: moving slide 1 elsewhere carries `color.brand` to the new first slide, as `color.accent` is carried.
- `ai_tool.rs`: `describe` lists `color.NAME — A colour of your own, as #rrggbb, named for tags, <Text> and components to use by its name; muted, panel, ok, warn and no have colours of their own until set.` (exact text); `check` on a talk with `<Box fill="mutd">` reports `Slide 1: "mutd" isn't a colour or one of the talk's colour names.`, and with `color.brand: blue-ish` reports `Slide 1: color.brand "blue-ish" isn't a colour; use #rrggbb.`
- `ui_inspector.rs` `a_named_swatch_writes_its_name`: in a talk with `color.brand`, the Box form's fill picker shows swatches text, accent, background, then the talk's named colours in settings order, then `muted`, `panel`, `ok`, `warn`, `no` not already set; choosing `brand` writes `fill="brand"`; choosing a colour from the sliders writes `#rrggbb`. The same for the Home tab's text colour, which writes `<Text color="brand">` as it writes a hex today.
- `templates.rs` `the_templates_name_their_colours`: each template sets `color.muted`, `color.panel`, `color.ok`, `color.warn`, `color.no` to the Global Constraints' values, and Dark's background, text and accent are `#0e1114`, `#eef0f2`, `#5b93ff`; the existing contrast test still passes.

- [ ] **Step 2: Run to see them fail**

Run: `scripts/cargo-safe.sh test -p slides-engine --test deck --test builtins`, the format test file, and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool --test ui_inspector --test templates`
Expected: failures on the new assertions.

- [ ] **Step 3: Implement**

One `resolve_colour` for every reader listed; the picker's swatch list carries each swatch's name, and a choice equal to a swatch picked from the swatch row writes the name (a slider colour that happens to equal a swatch writes hex).

- [ ] **Step 4: Run**

Run: the commands of Step 2, then `scripts/cargo-safe.sh test -p slides-engine` and `scripts/cargo-safe.sh test -p slidev-addon`.
Expected: all pass.

- [ ] **Step 5: Commit** — files by name; `I1 task 4: named colours in a talk, resolved everywhere, offered and written by name`.

### Task 5: The starter set, the guide, and the record

**Files:**
- Create: `fixtures/components/components/kicker.rs`, `chip.rs`, `card.rs`, `steps.rs`; `fixtures/starter/slides.md` (an invented talk in the Dark template's colours: a cover with a kicker and a title; a slide with a kicker, a title, two cards side by side in a `two-columns` layout holding chips on their own lines; a slide of `Steps` with four items); `docs/checks/plan-i1.md`
- Modify: `fixtures/components/slides.md` (one slide using the four), `crates/components/tests/examples.rs` (`CASES`), `docs/guide/components.md` (:97-128 the makers and modifiers; the `children` section; a new section "Styling the words between the tags" with `Kicker` and `Steps` quoted; `ctx.colour` beside `ctx.theme()` at :35 of the children section; the version note at :424 says interface 3 for components built by this app), `docs/guide/writing-talks-for-ai.md` (named colours, `<Text weight caps spacing>`), `docs/guide/features.md`, `README.md` if it lists the toolkit
- Test: `crates/components/tests/examples.rs`, `crates/app/tests/ai_tool.rs`, a new ignored look-check test `crates/app/tests/starter_look.rs`

**Interfaces:**
- Consumes: Tasks 1–4.

- [ ] **Step 1: Write the failing tests**

- `examples.rs`: `CASES` gains `kicker.rs`/`Kicker`, `chip.rs`/`Chip` with `kind="warn"`, `card.rs`/`Card`, `steps.rs`/`Steps`; `every_example_passes_the_source_check` covers them; `every_example_builds_and_runs` (ignored, needs the bundle) asserts: Kicker's element holds a `Styled` with `caps`, weight 600, spacing 0.16 around `Children`; Chip's pill is `Rounded`, radius 999, outline `#ea580c` under `Theme::default()`; Card's box fill is `Theme::default().colour("panel")`; Steps with `items: 4` places `Item` 0–3 each after a circle whose text is 1–4. `the_guide_quotes_only_the_examples` still passes.
- `ai_tool.rs` `the_starter_talk_checks_clean`: with the fixture talk's components built into a temp copy (skip, as the other bundle tests do, when no bundle is found), `check` says *No problems found.*
- `starter_look.rs` (ignored, `-- --ignored`): writes PNGs of each slide of `fixtures/starter` with `stagepack-studio picture` into a folder given by `STARTER_LOOK_OUT`, for the owner's look check.

- [ ] **Step 2: Run to see them fail**

Run: `scripts/cargo-safe.sh test -p slides-components --test examples` and, with the bundle, `-- --ignored`.
Expected: the new cases fail (no such files).

- [ ] **Step 3: Write the four components and the talks**

Each file under 40 lines, with `///` comments a beginner can follow, using only the toolkit and the Global Constraints' sizes. The fixture talks are invented.

- [ ] **Step 4: Run, then the owner's look check**

Run: the commands of Step 2, `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool`, then `STARTER_LOOK_OUT=<scratch> scripts/cargo-safe.sh test -p stagepack-studio --test starter_look -- --ignored`.
Expected: all pass. **Stop for the owner's look check:** send the PNGs; continue only on their approval, and record it.

- [ ] **Step 5: Write `docs/checks/plan-i1.md`** in the shape of `docs/checks/plan-h5.md`: what was built, the test runs, the look check and its answer, hand checks for the owner (type in a kicker's words on the slide; pick `muted` from a swatch and see `fill="muted"` written; change `color.muted` and see every use follow; open a talk built by the last app; Windows), and what's left for I2 and I3.

- [ ] **Step 6: Commit** — files by name; `I1 task 5: the starter set, the guide and the record`.
