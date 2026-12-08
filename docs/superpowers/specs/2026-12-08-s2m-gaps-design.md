# Closing the gaps to `s2m-teknisk`: a short design

## Why

The owner wants to remake `s2m-teknisk` by hand in Stagepack Studio. On 2026-12-08, six of its 24 slides were rebuilt in a scratch talk with the app as it is. About 20 of the 24 can be made today. Four things can't, and one bug showed up:

- the cover's shade over its video, which fades from nearly solid on the left to faint on the right;
- a footer with the talk's name and the page number on every slide but the cover;
- the pipeline slide, where each column has a heading and two to four boxes of its own;
- the text size of a table, which runs to the bottom of the slide at the body's 40;
- `Flow`'s arrows, which slant down from the top of the row, and `Steps`' circles, which are squeezed into ovals beside a long item.

The component-library spec (`2026-12-03-component-library-design.md`) left the shade and the footer as later projects of their own. This is that project, kept to what the talk needs.

## Goals

1. **Colours you can see through.** A colour can be written `#rrggbbaa` or `#rgba`, wherever a colour is written: a tag's colour, `<Text color>`, a component's colour, and a `color.NAME` setting. The last two digits say how solid it is: `ff` is solid, `00` is clear.
2. **A fill that fades.** `<Box>` and `<Shape>` take `fill-to`, a second colour, and `fill-direction`: `right`, `left`, `down` or `up`, with `right` the default. The fill runs from `fill` at one edge to `fill-to` at the other. With the first goal, `fill="#0e1114f7" fill-to="#0e111433"` is the cover's shade. Components get the same as `.fill_to(colour, direction)`.
3. **A footer.** The talk setting `footer: SegmentAnything2Map` puts that text at the bottom left of every slide and the page number at the bottom right, as `3 / 24`. Numbers count the slides in the show, so hidden ones are left out. A slide with `footer.hidden: true` has none, and that's what the cover gets. The footer is small text in the talk's `faint` colour if it names one, otherwise `muted`. It's drawn in the editor, the show, pictures, PDF and PowerPoint, and isn't something you can select.
4. **Columns with several boxes.** `Flow` reads a nested list:
   - a top-level item's words are its column's heading, in small spaced capitals;
   - each item of the list inside it is a box of its own.

   An item with no list inside keeps today's look: one box. Arrows are level, beside the headings. Components get the same building block:
   - `children.lead(i)` is an item's words before its list;
   - `children.sub_items(i)` is one element for each item of that list.
5. **A region's text size.** A region's settings line takes `size=`, as `region.left: size=28`. All the text in that region, tables included, is set from that size instead of the layout's.
6. **Shapes keep their size in a row.** A shape given a width keeps it beside long text, so `Steps`' circles stay round.

## Non-goals

- Gradients with more than two colours, round (radial) gradients, or angles other than the four directions. The section slide gets a flat see-through shade.
- Line breaks inside table cells, and the bars in the timing table. They're used once, so that table stays a picture or plain rows.
- A kicker going above the title by itself; `<Region name="title" />` before it does that today.
- The "✕" sign, a seek bar on videos, and videos larger than 1920 × 1080.
- Typing a footer per slide, or a footer anywhere but the bottom.

## Anti-goals

- **A talk that changes look on its own.** A talk with no `footer`, no `#rrggbbaa` and no `fill-to` draws exactly as before, byte for byte in its exports.
- **A component built for this version that an older app half-draws.** The new building blocks raise the component interface to version 4, and an older app refuses such a component with its existing sentence.
- **A background you can see through.** `color.background` stays solid: its last two digits are ignored, and `check` says so.

## Approaches

- **Shade:** (A) see-through colours plus a two-colour fade on boxes and shapes, which the four outputs (screen, PDF, PowerPoint, Slidev) can all draw natively; (B) a picture of the shade; (C) a `Shade` component, drawn as bands. A is chosen: B isn't editable, and C would show bands and still needs see-through colours.
- **Footer:** (A) a talk setting drawn by the engine on every slide; (B) a component the owner places on each slide. A is chosen: B can't know the page number or the total, and has to be added to every slide.
- **Columns:** (A) `Flow` reads a nested list, via two new toolkit calls; (B) cards written inside each item; (C) a new `Columns` component. A is chosen: a nested list is how the owner would write it by hand, the words are typed on the slide as any list's are, and other components can use the same calls.

## Calls I made (for the owner to check)

- The setting names `footer` and `footer.hidden`, and `faint` as the footer's colour when the talk names it.
- The footer is about 20 units tall, starting 96 units in from each side, with its baseline about 24 units above the bottom: the Slidev talk's footer, scaled to 1920 wide.
- A `fill-to` with no `fill` draws nothing extra, and `check` says *fill-to needs a fill to start from.*
- An item whose list isn't its last block keeps the one-box look, so no words are lost.
- Interface version 4 holds both new building blocks.

## What's left to the builder

- How each output writes the fade: tiny-skia's linear gradient, the PDF library's, PowerPoint's `a:gradFill`, and CSS `linear-gradient`.
- How the deck's cache learns that a slide's footer number changed when a slide is added, moved or hidden.
