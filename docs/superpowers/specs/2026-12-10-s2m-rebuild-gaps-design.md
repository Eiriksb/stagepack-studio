# What the rebuild found: a short design

## Why

On 2026-12-09, all 24 slides of `s2m-teknisk` were rebuilt in a scratch talk with plan I7 merged. Ten came out faithful, ten close and four compromises. The rebuild's report lists fifteen rough edges. The owner asked to fix the five that cost the most, plus two small leftovers from plan I7:

- a heading can't be drawn over a full-screen video;
- `check` says "No problems found" when text is cut off or covered;
- a placed tag written on one line silently loses its position;
- tables have one look;
- inline code inside `<Text>` loses its code style;
- page numbers vanish when every slide is hidden;
- a bad `region.NAME: size=` gives no notice.

## Goals

1. **A placed tag can go behind the regions.** Any placed tag (one with `x`, `y`, `w` and `h`) takes `layer="back"`. It's drawn after the background and before the regions' text, in the order written among other back tags. `layer="front"` is today's place, and the default. This holds in the editor, the show, pictures, PDF, PowerPoint and Slidev. The section slide becomes:

   ```markdown
   <Video src="clip.mp4" x="0" y="0" w="1920" h="1080" layer="back" />

   # Fra en times video til 3D
   ```

2. **`check` reports text that's cut off.** When a region's text runs past the bottom of its box, the slide gets the notice *"The text in region left runs 64 units past its height."* (region name and units filled in, rounded to whole units).
3. **`check` reports text that's covered.** When a front placed tag that paints a solid area lies over a line of a region's text, the slide gets the notice *"Region title's text is under the Video at 0, 0."* A tag paints a solid area if it is a `Picture`, `Video`, `Model` or `Map`, or a `Box` or `Shape` whose `fill` is fully solid. One notice per region and tag. A `layer="back"` tag is never reported.
4. **A placed tag inside a sentence says so.** A tag with any of `x`, `y`, `w`, `h` or `layer` written inside a paragraph gets the notice *"A Kicker written inside a sentence can't be placed. Put it on lines of its own, with a blank line before and after."* The tag still draws in the line, as today.
5. **Tables have a look you can set.** Three talk settings, read by every output:
   - `table.lines`: `grid` (every cell outlined, today's look and the default), `rows` (a line under the header and between rows, none down the sides or between columns), or `none`.
   - `table.line`: the lines' colour, written like any colour, named (`faint`) or `#rrggbb[aa]`. The default is the text colour.
   - `table.header`: the header row's colour. The default is the text colour. The header stays bold.

   The s2m look is `table.lines: rows`, `table.line: faint`, `table.header: muted`.
6. **Inline code keeps its look inside `<Text>`.** `` <Text size="24" color="muted">from `visual.json`</Text> `` shows `visual.json` in the mono font, as it does in a list. The cause isn't known yet. The first step is to reproduce it in a test and find it.
7. **A `<Box>` sets its words' size and colour.** `<Box size="24" color="muted">` sets the size and colour of the words inside it, as `region.NAME: size=` does for a region. A `<Text>` inside still wins. `color` is checked like every other colour attribute.
8. **Page numbers when every slide is hidden.** The show falls back to all slides then, so the footer numbers all of them, `1 / 24` and so on.
9. **A bad `size=` says so.** `region.left: size=0`, a negative size, or `size=abc` gives the notice *"size=abc isn't a text size; it needs a number from 1 to 512."* The layout's size is used instead. Today `0` silently becomes 1 and `abc` is silently ignored.

## Non-goals

These are the other rough edges in the report. They stay for a later plan:

- dashed lines;
- rounded corners and outlines on pictures and videos;
- a Box's vertical alignment, and a Card spreading its content over its height;
- list spacing;
- fades with more than two colours, or radial fades;
- a video's fallback source;
- `outline` leaving out placed tags' words;
- the title region's line height around a kicker.

Also out:

- a general z-order number;
- a per-table look (the look is set for the whole talk).

## Anti-goals

- **A talk that changes on its own.** A talk with no `layer`, no `table.*` settings and no `size`/`color` on a Box draws exactly as before, byte for byte in its exports. The new notices are the only difference.
- **Noise from `check`.** A talk that draws fine gets no new notices. In particular, the starter talk and the examples still check clean, and a placed `<Text>` or `<Kicker>` over a region is never "covered", because it paints no solid area.

## Approaches

- **Heading over a video:** (A) `layer="back"` on the tag; (B) draw everything in the order written, the way a web page does; (C) only warn. The owner chose A on 2026-12-10, because talks that already exist don't change. B would move any placed picture written above overlapping text. C leaves the section slide impossible.
- **Table look:** (A) talk settings; (B) attributes on each table, which a markdown table has nowhere to put; (C) a `Table` component. A is chosen because one talk uses one look, and the settings sit beside `color.*` and `footer`.
- **Cut-off and covered text:** (A) notices from the layout, which `check`, the editor and the AI tool already show; (B) a separate pass in `check` only. A is chosen, so the editor shows the same thing.

## Calls I made (for the owner to check)

- The names `layer="back"` / `"front"`, `table.lines` / `table.line` / `table.header`, and `size` / `color` on `<Box>`.
- Which tags count as painting a solid area (goal 3).
- A `layer` other than `back` or `front` gives a notice and draws in front.
- An unknown `table.lines` value gives a notice and draws `grid`.
- In PowerPoint, `rows` is written as cell borders: a bottom border on each row but the last, and no left, right or top borders.

## Settled details (my calls, from the builder check)

- **Cut-off (goal 2):**
  - It covers regions only, not text inside a placed Box, Card or Text.
  - It is measured against the region's own box.
  - Text up to 1 unit past the bottom isn't reported, so rounding can't cause noise.
  - If an example or the starter talk overflows, the example is fixed, not the rule.
- **Covered (goal 3):**
  - It compares the tag's box with the box of each drawn line of the region's text.
  - Any overlap with an area above zero counts.
  - A turned tag uses the box around it as turned.
  - A `fill` with see-through digits below `ff`, or any `fill-to`, isn't solid.
- **Back tags (goal 1):**
  - Any placed tag may take `layer="back"`: Box, Shape, Text, Kicker, Picture, Video, Model, Map or a component.
  - Back tags go after the slide's background colour and background picture, and before every region.
  - Boxes and Cards written inside a region's text belong to the region, so they're drawn above back tags.
- **Inside a sentence (goal 4):**
  - It is found at layout time. It covers every tag in a paragraph, list item or table cell that has `x`, `y`, `w`, `h` or `layer`.
  - The notice names the tag it's about: Kicker, Chip, Box and so on.
  - `<Text align>` keeps its own notice.
- **Table look (goal 5):**
  - `table.line` and `table.header` take what `color.*` and a tag's `color` take: a talk colour's name, a built-in name such as `muted`, or `#rgb[a]` / `#rrggbb[aa]`.
  - A colour that can't be read gives the existing colour notice, and the default is used.
  - Lines are 1 unit thick in every output, as today.
  - `rows` draws a line under every row but the last. `none` draws no lines at all, under the header included.
  - With no `table.*` settings, every output writes exactly what it writes today.
- **Code in `<Text>` (goal 6):** this is a bug fix, so it wins over the anti-goal. A talk that already has code inside `<Text>` will start showing it as code. The record says so.
- **Box words (goal 7):**
  - A `<Text>` inside the Box wins over the Box, and the Box wins over the region.
  - A Box inside a Box takes the outer one's size and colour unless it sets its own.
- **Bad size (goal 9):**
  - There is one notice for each bad `size=`.
  - Any number from 1 to 512 is fine, fractions included.

## What's left to the builder

- **Back tags in the engine:** where they go among `layers` and `texts`, which are kept in step by index.
- **Back tags in Slidev:** how the Slidev export puts them behind, by order or by `z-index`.
- **Region height:** how `Flow::finish` hands back the height the region's text actually takes.
