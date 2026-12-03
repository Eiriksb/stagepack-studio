# Plan I1: what ran, and what to check by hand

The run was on the `plan-i1` branch, in a debug build, on a 16-core Linux laptop (`nproc` says 16), with Rust 1.98.0, on 2026-12-03. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** Every picture was made on Linux by the `picture` command, off screen, and no test reached the internet.

## What was built

Components can style text as `s2m-teknisk` does, style the words written between their tags, and lay out each item of a list there. A starter set shows how.

- **The toolkit's text style.**
  - `.caps()`, `.spacing(em)` and `.weight(w)` set text's capitals, letter spacing and weight. A weight is held to 100–900, a spacing to −0.5…2 em, and a value that isn't a number is ignored.
  - On a row, a column, the tag's content or an item, those three and `.size`, `.bold` and `.fill` wrap it in an `Element::Styled`. The layout modifiers (`.gap`, `.padding`, `.child`, `.radius`, `.outline`, `.stroke`) reach through a style, so the order they're written in doesn't matter.
- **Drawn and exported.**
  - Inter is bundled at 400, 500, 600 and 700, the last two newly added as Medium and SemiBold. A weight is drawn at the nearest of those.
  - A letter is drawn in capitals only when its capital is one character, so `ß` and `ﬁ` stay as they are. The text in `slides.md`, the caret, the selection and copying keep the original characters.
  - `<Text>` takes `weight`, `caps` and `spacing`. A span's own style wins over a `Styled` wrapper, and a bold span is 700.
  - PDF and PowerPoint carry all three. PowerPoint draws capitals itself with `cap="all"`, so `ß` may show as `SS` there.
- **Items.**
  - `children.items()` gives one `Element::Item` for each item of the one list written between the tags. Content that isn't one list gives one item holding all of it, and no content gives none.
  - Each item, and the content as a whole, is placed at most once. Placing both, or one item twice, shows *A component places the tag's content more than once*. An index past the last is nothing.
  - Text laid out through a `Styled` or an `Item` keeps its paragraph's source range, so typing there edits only that paragraph's bytes.
- **Named colours.**
  - `color.<name>: #rrggbb` in the first slide's settings names a colour. A name is lower-case letters, digits and `-`, and not one of `Color::parse`'s words.
  - A name is resolved everywhere a colour is written: a tag's setting, `<Text color>`, a span, or a component's `Color` argument. A component's `Color` argument that names no colour is left out, as if it weren't written.
  - `muted`, `panel`, `ok`, `warn` and `no` fall back to set colours; `background`, `text` and `accent` are the theme's. Any other unknown name draws no colour, and `check` names it.
  - `Ctx::colour(name)` and `Color::mix(a, b, t)` are new; inside a component, an unknown name gives the accent.
  - A colour picker offers the talk's named colours and writes the name (`fill="muted"`).
  - The templates set the five names. *Dark* is `s2m-teknisk`'s palette: `#0e1114`, `#eef0f2`, `#5b93ff`, muted `#a3aab4`, panel `#161b21`, ok `#4cc38a`, warn `#ff8c1a`, no `#ff6b6b`.
- **Interface version 3.** `ABI_VERSION` is 3, and `#[component]` writes 3 for every component it builds. Builds at versions 1 and 2, including the prebuilt `crates/components/tests/fixtures/v1/score.wasm`, keep loading. An older app shows *built by a newer version of this app* for a version 3 build.
- **The starter set**, in `fixtures/components/components`:
  - `kicker.rs`: 24-unit semibold capitals spaced 0.16, in `muted`, after a 10-unit accent square with radius 2. The square is kept level with the line by a 10×30 canvas.
  - `chip.rs`: a `Rounded` pill sized to its words, radius 999, padding 6, outline 2 in the kind's colour. The words are 20, weight 600, and `kind` is `neutral`, `ok`, `warn` or `no`.
  - `card.rs`: a `panel` box, radius 20, padding 28, outline 2 in `text.mix(panel, 0.12)`.
  - `steps.rs`: each item after a 44-unit accent circle holding its number, 22, weight 700, in the background colour. The gap is 20 to the words and 16 between items.

  Each file is 14 to 35 lines.
- **The talks.**
  - `fixtures/starter/slides.md` is an invented talk, *Harbour Lights*, in the Dark palette. It has a left-aligned cover with a kicker; a `two-columns` slide with a kicker, a title, and two cards holding chips on their own lines; and a slide of four `Steps`. A kicker goes into the title's place with `<Region name="title" />`.
  - `fixtures/components/slides.md` gains one slide using all four, before the chart slide, which stays last.
- **The guides.**
  - `docs/guide/components.md` gains:
    - the new makers and modifiers;
    - `ctx.colour` and a section on the talk's colours;
    - a new section, *Styling the words between the tags*, quoting `Kicker` and `Steps`;
    - `toolkit::stack` for a list;
    - interface 3 in the version note.
  - `docs/guide/writing-talks-for-ai.md` gains `<Text>`'s settings and *Named colours*.
  - `docs/guide/features.md` gains a paragraph that includes the PowerPoint capitals line.

## The look check

The owner approved the starter set's pictures on 2026-12-03 with "Looks good". The pictures were `starter-1.png` to `starter-3.png` (the three slides of `fixtures/starter`, Dark palette) and `components-slide-9.png` (the new slide of `fixtures/components`, default light theme). The `starter-N.png` pictures were written by the ignored test `starter_look`; `components-slide-9.png` was drawn by hand with `stagepack-studio picture`. The choices accepted:

- The kicker sits above the title, in the title's place, and the cover is aligned left. A kicker can't be centred (see below).
- The chip's padding is 6 all round, as specified, so its words sit close to the rounded ends.
- The card's content starts at its top left, and a card is as wide as its column.
- A step's circle sits at the top of its item's first line.

## Tests on Linux

These are the runs of Task 5's commit on 2026-12-03, with `STUDIO_BUNDLE=target/bundle`. The bundle was made afresh by `scripts/make-bundle.sh target/bundle`, as the old one predated the I1 toolkit. Every count is from the commands' own output.

- `scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`: 3 passed. Before the four files existed, it failed first:
  - the source check, on the list of files;
  - `every_example_builds_and_runs`, on *left: "Clock" right: "Card"*.
- `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool`: 40 passed. The new test, `the_starter_talk_checks_clean`, first failed with *Kicker is in the middle of a line* (the fixture then wrote `<Kicker>words</Kicker>` on one line). It passed once the tags were written as blocks.
- Tests that open `fixtures/components`:
  - `builds`: 26 passed, 2 ignored.
  - `ui_inspector`: 38 passed.
  - `ui_lift`: 24 passed.
  - `ui_palette`: 20 passed.
  - `slides-engine --test chart`: 39 passed, 1 ignored.
- `STARTER_LOOK_OUT=… scripts/cargo-safe.sh test -p stagepack-studio --test starter_look -- --ignored`: 1 passed, three pictures written.
- Tasks 1 to 4 each recorded their own runs in their reports. The whole workspace and `scripts/test-all.sh` weren't run for this record.

## Hand checks for the owner

- [ ] **Type in a kicker's words on the slide.** Open a copy of `fixtures/components`, build its components, and go to *Four small pieces*. Click into *The starter set* and type: the words show in capitals, and `slides.md` keeps what you typed, in its own case, with only that paragraph's bytes changed.
- [ ] **Pick `muted` from a swatch.** Select a `<Box>` (or a component's `Color` field) and choose the *muted* swatch in the colour picker. `slides.md` says `fill="muted"`, not a `#rrggbb`.
- [ ] **Change `color.muted`.** In the first slide's settings, change `color.muted` (add one if the talk has none). Every use follows: the box, the kickers, a neutral chip.
- [ ] **A talk built by the last app.** Open a talk whose `build` folder was made by the last released app (interface 1 or 2). Its components draw as before, with no *needs building*. A version 3 build opened in that older app shows *built by a newer version of this app*.
- [ ] **PowerPoint and PDF.** Export the starter talk and open both. The kickers are in spaced capitals, the chips' and cards' outlines show, and the steps' numbers sit in their circles.
- [ ] **Windows.** Nothing of this has run there: building the starter set, the pictures, typing in a kicker, the colour picker, the exports.

## Owner items

- `fixtures/starter` holds only `slides.md`. Its tests copy the four components in from `fixtures/components`, so there is one copy of each. Opened on its own, it shows *There is no component called Kicker*.
- Every component this app builds is version 3, even one that uses nothing new, so an older app asks for it to be built again.

## Left for I2 and I3

- **An `.outline_width()` maker.** `.outline()` gives a width of 1, so `Chip` and `Card` set `outline_width` themselves in a small `thicker` function, through `if let Element::Shape { outline_width, .. }`. A modifier would make them plainer, and is what the guide should show.
- **Making `stack` public.** `Steps` builds its column from a list with `toolkit::stack(false, rows)`, which is `#[doc(hidden)]` and not in the prelude. It is stable, as `row!` and `col!` expand to it, and the guide now names it. A public maker, such as `col_of(list)`, or `stack` in the prelude, would be clearer.
- **Centring, and trailing letter spacing.**
  - A row always stretches across its column and starts at the left, so a kicker can't be centred under a centred title.
  - Letter spacing adds one spacing after the last letter too, so spaced text measures that much wider than its letters (3.8 units for a kicker). A box sized to spaced words would look lopsided by that much. Padding can't go below 0, so a component can't take it back.
  - Both want an engine change.
- **Inline components.** A component is a block on a line of its own; `Done <Chip kind="ok">on time</Chip>` within a line is a problem. A chip in a sentence, with the caret moving through its words, is the spec's inline work.
- **More side room in a chip**, if wanted, needs padding per side, or spacers.
- **The component library** (`<data>/components`, the starter set added on first run, *Update* by library id) is for a later plan of this spec.
