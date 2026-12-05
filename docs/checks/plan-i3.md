# Plan I3: what ran, and what to check by hand

The run was on the `plan-i3` branch, in a debug build, on a 16-core Linux laptop, on 2026-12-05. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** No test reached the internet, and every library in the tests was in a scratch folder.

## What was built

A component can sit inside a sentence, as a word does: `The work is <Chip kind="ok">On track</Chip>.`

- **The toolkit** (Task 1). `ctx.text_size()` (the size of the text the component sits in, 40 for a body region), `ctx.text_colour()` and `ctx.inline()`; `.on_baseline()` (put it last: modifiers after it don't reach the child); `.outline_width` (0 to 64), `col_of` and `row_of`, `.padding_sides`. `ABI_VERSION` stays 3.
- **The format and editing** (Tasks 2 and 3). An inline component with literal attributes is part of its paragraph and is written back byte for byte. A component with a computed attribute, one inside another's words, or one in a table cell leaves the paragraph uneditable as text. The caret steps into and out of the words. Backspace after the opening edge and Delete before the closing edge do nothing; Backspace after the closing edge selects the chip whole, and again deletes it. Enter and Shift+Enter inside the words do nothing. Copying half a chip gives plain words.
- **Drawing** (Task 4). The component is drawn on the line at the text's size, its middle at the baseline less 0.3 times the size (or its bottom on the baseline with `.on_baseline()`), held to its column's width, and wrapping whole. What can't go inline shows its words with a notice; a picture or chart in a line keeps the old middle-of-line notice.
- **The editor** (Task 5). Click a word to type in it and see its form; click the edge to select it whole. Insert puts a component at the caret (an interactive one still goes in as a block). Library insert and copy-paste bring the component's files.
- **PowerPoint** (Task 6). A text box holding a drawn inline component is exported as one picture, made only at export. The export says *1 text box with a component in its text was exported as a picture.* or *<n> text boxes with a component in their text were exported as pictures.* PDF keeps real text.
- **The starter talk, the guides and this record** (Task 7). The starter talk's cards (`fixtures/starter/slides.md`) now hold chips inside sentences instead of on lines of their own, and the *Four small pieces* slide of `fixtures/components` has a sentence with an inline chip. `docs/guide/components.md` gains *A component inside a sentence*; `writing-talks-for-ai.md` gains *A tag inside a sentence*; `features.md` gains a paragraph.

## Tests on Linux

Task 7's runs, from the commands' own output:

- `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool`: 42 passed, with the changed fixtures (`the_starter_talk_checks_clean` and `every_example_in_the_guide_checks_clean` among them).
- `STUDIO_BUNDLE=target/bundle STARTER_LOOK_OUT=target/i3-look scripts/cargo-safe.sh test -p stagepack-studio --test starter_look -- --ignored`: 1 passed. It wrote the pictures below.
- `stagepack-studio picture` on a scratch copy of `fixtures/components`, slide 8: written (it checked with no problems after its components were built).
- `--features test-hooks --test ai_tool --test ui_inline`: 42 and 7 passed. The first run of the guide's new examples failed twice, because the guide may quote only code that is in the example talk (the components guide) and every markdown example in the AI guide must check clean as a talk by itself; the examples were changed to fit.
- `STUDIO_BUNDLE=target/bundle scripts/cargo-safe.sh test -p slides-components --test examples -- --include-ignored`: 4 passed.

Tasks 1 to 6 recorded their own runs in their reports.

## The look pictures

They are in `target/i3-look/` (git-ignored; open them from there). The implementer looked at each: every chip sat level with its sentence, no line touched a chip, and a chip that wrapped went to the next line whole.

- `starter-1.png`: the title slide (kicker, title, subtitle, all at the left).
- `starter-2.png`: *Two crews, one quay*. Four chips in four sentences, in the two cards.
- `starter-3.png`: *Four steps*.
- `components-8.png`: *Four small pieces* from the components fixture, on the light theme; one chip in a sentence.

- `centred-scratch.png`: no fixture has a centred title with a kicker, so this is a scratch talk (the starter `Kicker`, `region.title: align=center`, a `title` layout; not kept in the repo). The kicker, small square and capitals together, is centred on the slide (its ends are at about 831 and 1090 of 1920, so its middle is at 960), under the centred title. To see it yourself, write that setting in the first slide's settings of a talk with a `<Kicker>` before the title, as the starter's first slide has, and change `align=left` to `align=center`.

## Hand checks for the owner

- [ ] **Look.** Open the five pictures above. Each chip should sit level with the words around it, the lines above and below shouldn't touch it, and the sentence should read as one.
- [ ] **Type in a chip in a sentence.** Open the starter talk (or a new talk) and go to *Two crews, one quay*. Click a word inside *On track*: a caret is there, and the chip's form is shown. Type a few letters: they go in the chip, and the pill grows. Click the pill's edge: it is selected whole and the form opens. Check `slides.md`: only that paragraph changed, and the tag is as it was written.
- [ ] **Backspace at the edges.** Put the caret just inside the chip's start and press Backspace: nothing happens. Just inside its end, press Delete: nothing. Just after the chip, press Backspace: the chip is selected whole; Backspace again deletes it. Undo brings it back.
- [ ] **Insert one at the caret.** Put the caret in a sentence, then choose *Chip* on the Insert tab: it appears at the caret, with the caret inside its words. With some words selected, the same puts them in the chip. One undo step takes it away (*Insert component*).
- [ ] **PowerPoint.** Export the starter talk. The export says *2 text boxes with a component in their text were exported as pictures.*: that is what an export of the unchanged starter talk said on Linux, in `starter_export_says_how_many_text_boxes_are_pictures` (`crates/app/tests/starter_look.rs`, run with `-- --ignored` and the compiler bundle). A talk you've changed may say another number. Open the file in PowerPoint: each such box is one picture showing the sentence and its chip, and its alt text is the sentence.
  - Also export a slide with a chip in its *title* and see whether the title still shows in PowerPoint's outline view. This is a known gap: a title box that became a picture may leave the title placeholder empty.
- [ ] **Windows.** The four checks above, on Windows. Also:
  - a sentence with a chip shows no stray box or missing-character shape around or inside the chip. The engine draws invisible stand-ins (U+2063) that the Linux test fonts draw as nothing, and Windows' fallback fonts need checking by eye;
  - a chip's words and its pill look the same size and level as in the pictures.
- [ ] **Sentences the plan gave or that the implementer wrote.** Keep or reword the notices in the guide, which are the engine's own words: *<Inner> can't go inside <Outer>'s words, so its words are shown as they are.*, *<Name> can't go in a table cell, so its words are shown as they are.*, and the export sentence above.

## The final review's fixes

- Bold, a colour or a size over a sentence holding a chip, and Insert at the caret in bold or coloured text, used to be refused. They now work: a component's edges never take the text's look, and its words keep their own. Typing just after a chip in bold text goes on in bold.
- Pasting several lines into a chip's words joins them with spaces, and keeps the chip.
- A PDF's text, copied or searched, no longer holds the invisible characters drawn for a component in a line.

## Known gaps

- **A chip whose words wrap inside it.** When a chip is wider than its column, its words wrap onto lines of their own inside it, but the caret treats them as one line: on its second inner line the caret is drawn on the first line's row, and Up and Down skip the inner lines. Letters typed there still go in the right place.
- **At most 64 components in a paragraph.** A paragraph draws its first 64 components in its lines; the rest show their words, with *Only the first 64 components in a paragraph are drawn, so the rest show their words.* This keeps a slide's layout quick whatever a talk holds: a slide's 32 KiB filled with boxes in a line lays out in about 0.12 s in a release build.

## Left over

- The deferred minor points of Plan I2's reviews: an unsaved *Update* isn't kept in the recovery copy; Save As paths with replaced files are untested; the library is rescanned more often than it needs to be; and `system_opener` waits on `xdg-open`.
