# Writing a talk, for an AI

You write a talk by writing files. The tool never edits them for you. It gives you eyes: `check` says what is wrong, and `picture` draws a slide so you can look at it. Write, check, look, fix, and repeat until both are happy.

## The talk

A talk is a folder. In it:

- `slides.md` holds every slide. This is the only file you must write.
- `assets/` holds the pictures, videos, 3D models, terminal recordings and CSV files the slides use. A slide names one as `assets/name.png`. A path can't leave the talk.
- `components/` holds the talk's own components, if it has any. See the end of this guide.
- `fonts/` holds fonts the talk carries.
- `demo/` holds a recipe for the talk's container, if a live terminal needs one. See *The talk's container*, below.

A talk can also be one `.sptx` file, a pack of the same folder. Read a pack the same way. Don't try to write one.

When the server starts on an empty folder, there is no talk yet. Write `slides.md` in that folder, and the next call finds it. The tool reads the files afresh at every call, so you can change them between calls.

A slide is 1920 units wide and 1080 high. Every position and size below is in those units. The top left corner is 0, 0. Slides are numbered from 1, in the order of the file, hidden slides included.

## The tools

- `describe` says what a talk may hold: layouts, settings, and every built-in tag with each of its settings. Call it with no talk or with one. With a talk, it adds the talk's own built components. This guide shows each tag once. `describe` is the full list, and it is always right.
- `check` says every problem, slide by slide, as the app's window would show it. No problems means the talk is sound. Run it after every change.
- `outline` gives each slide's number, layout, first words, number of clicks, whether it is hidden and whether it has notes.
- `picture` draws one slide as a PNG. Give it the slide number, and optionally a step (default the last, which is the whole slide) and a width. On the command line these are `--step N` and `--width W` (64 to 3840, default 1920). Through the server they are the arguments `slide`, `step` and `width` (64 to 1920, default 1280), and a picture over 3.5 MB is drawn again narrower, which the reply says. The picture is how you see overlap, overflow, colours and whether a thing is where you meant. Look at every slide you write, and at each step of a slide that has clicks.
- `guide` prints this guide.

On the command line the picture needs `--out FILE.png`. Through the server, the picture comes back in the reply.

In the settings lists that `describe` prints, a setting marked *needed* must be given: the tag does nothing useful without it. Every other setting takes its default, or is empty, when you leave it out. Leave out what you don't need.

## Slides

Slides are separated by a line holding only `---`. The first slide starts the file. Text in a slide is Markdown:

```markdown
# A heading

A paragraph of **bold** and *italic* words.

- A list item
- Another one

1. A numbered item
2. The next
```

A heading, paragraphs and lists go into the slide's layout, in its main region. A slide with no layout is `content`.

Words in a paragraph can be given a look of their own with `<Text>`, as in `Done <Text color="ok" weight="600">on time</Text>.` Its settings are `color` (a colour, or one of the talk's colour names below), `size` (a whole number), `bold`, `italic`, `underline` and `caps` (`true` or `false`; `caps` draws the words in capitals and leaves them as written), `weight` (a whole number from 100 to 900: 400 is the usual weight, 600 semibold and 700 bold) and `spacing` (room after each letter as a share of the size, from -0.5 to 2, such as `0.16`).

### The settings block

A slide may begin with a block of settings, one `key: value` per line between two `---` lines. A line of the form `key: value` between two `---` lines is read as settings, whatever its words, and is not drawn. Don't start a slide with a `---` line and then a line like `Note: x`. The first block opens the file, and the slide's text follows the second `---`. Later, the `---` that ends the last slide opens the next slide's block. The first slide's block also sets the talk:

```markdown
---
title: A short talk
layout: title
color.background: #0f172a
color.text: #f8fafc
color.accent: #38bdf8
---

# A short talk

Said in a few minutes

---
layout: section
transition: fade
---

# A new part
```

The talk's settings, in the first slide's block: `title`, `color.background`, `color.text`, `color.accent` (a colour is `#rrggbb`, or `#rrggbbaa` or `#rgba` to see through it; `color.background` stays solid, and `check` says so if you give it an alpha), `color.NAME` (a colour of the talk's own, below), `font` and `font.mono` (a font the talk carries in `fonts/`). `footer` is a line of text drawn at the foot of every slide, with the number `n / total` at the right, counted over the slides that are shown; its colour is `faint` if the talk names it, else `muted`. The slide's settings: `layout`, `transition` (`none`, `fade` or `push`) and `hidden: true` (the slide stays in the text, but is left out of the show and the exports). `footer.hidden: true` leaves the footer's name and number off one slide; a slide that is `hidden` still shows the name, but no number, and the rest are numbered without it. `describe` lists them all.

### Named colours

The first slide's block can name colours, one per line, as `color.muted: #a3aab4`. A name is lower-case letters, digits and `-`, starting with a letter, and not one of the colour words always read (`black`, `white`, `red`, `green`, `blue`, `yellow`, `orange`, `purple`, `gray`). Anywhere a colour is written (a tag's colour setting, `<Text color>`, a component's colour setting) the name can be written instead, as `fill="muted"`, and changing the one line changes every use. `muted`, `panel`, `ok`, `warn` and `no` have colours of their own until the talk sets them: the text faded towards the background, the background a little lighter or darker, green, orange and red. `background`, `text` and `accent` name the theme's colours. A name that is neither set nor one of these is a problem `check` reports, and it draws no colour. Prefer names to fixed colours, so the talk keeps to its palette.

### Layouts and regions

A layout is a set of regions that hold the slide's text. The layouts are `title`, `content`, `two-columns`, `section` and `blank`. `describe` gives each one's regions. Text goes to the layout's main region, the one that `describe` says content goes in: `body` for most, `left` for `two-columns`. The first heading goes in `title` when the layout has one, unless a `<Region>` line comes before it. Any later heading is ordinary text in the region it is in.

To put text in another region, write `<Region name="right" />` on a line of its own. What follows it, up to the next such line, goes in that region:

```markdown
---
layout: two-columns
---

# Two sides

The left side's words.

<Region name="right" />

The right side's words.
```

A region's text can be placed and animated as a placed thing is. In the settings block write `region.NAME: x=… y=… w=… h=… rotate=… click=… enter=… align=…` with the words you need. For example, `region.body: click=each enter=fly-up` shows a list one line at a time. `size=N` sets the text size of everything in the region, tables included; headings keep their ratio to it, and it is held to the text-size limits, as `region.left: size=24`.

### Tables, code, notes

A table is a header row, a line of dashes, then rows:

```markdown
# A table

| Day | Talks |
| --- | --- |
| Monday | 3 |
| Tuesday | 4 |
```

A table's look is set for the whole talk, in the first slide's settings: `table.lines` is `grid` (every cell outlined, the default), `rows` (a line under the header and between rows, none down the sides or between columns) or `none`; `table.line` is the lines' colour, and `table.header` the header row's colour (the header stays bold). Both take a colour as anywhere else, a name (`muted`, or one the talk sets, such as `faint` below), or `#rrggbb[aa]`. With none of them set, a table is drawn as before. A `table.lines` that isn't `grid`, `rows` or `none` is a problem `check` reports, and the table is drawn as a grid.

```markdown
---
color.faint: #64748b
table.lines: rows
table.line: faint
table.header: muted
---

# A table

| Day | Talks |
| --- | --- |
| Monday | 3 |
| Tuesday | 4 |
```

Code is a fenced block with the language after the opening fence. Nothing in it is read as a slide or a tag. A fence of tildes is as good as one of backticks:

~~~markdown
# Some code

```rust
fn main() {
    println!("hello");
}
```
~~~

Speaker notes go in `<Notes>`, at the end of the slide. They are not drawn:

```markdown
# With notes

Words on the slide.

<Notes>
What to say. Pause here.
</Notes>
```

## Placing a tag

Anything that is not text is a tag. Write it on its own, with its settings as `name="value"`. Give it a place on the slide with `x`, `y`, `w` and `h`, and turn it with `rotate` in degrees clockwise. Give every tag at least one of `x`, `y`, `w` and `h`: a tag with none is not placed, so its `click`, `enter`, `rotate` and `align` are ignored, and `check` does not complain. Give all four:

```markdown
# A shape

<Shape kind="ellipse" fill="#2563eb" x="1240" y="300" w="480" h="320" />
```

The text of a tag that holds content, such as `<Box>`, goes between its opening and closing tags, with a blank line after the opening and before the closing one:

```markdown
# A box with words

<Box x="400" y="400" w="1120" h="260" fill="#fef3c7" outline="#d97706" outline-width="4" radius="24" padding="24" align="center">

A note, in a box.

</Box>
```

### Behind the text

A placed tag is drawn in front of the slide's text by default. Give it `layer="back"` and it is drawn after the background and before the text of the regions, in the order written among other back tags; `layer="front"` is the default. Any placed tag can go behind: a `Picture`, `Video`, `Model`, `Map`, `Box`, `Shape`, `Text`, `Kicker` or a component. This puts a heading over a picture that fills the slide:

```markdown
# A section

<Picture src="assets/photo.png" x="0" y="0" w="1920" h="1080" layer="back" />
```

A `layer` that is neither `back` nor `front` is a `check` notice, and the tag is drawn in front. A tag with no place can't go behind, and `check` says so. Boxes and Cards written inside a region's text belong to the region, so they are drawn above back tags.

### See-through colours and fades

A colour with two more digits, as `fill="#0e1114f7"`, is see-through: the last two say how much shows, `ff` all and `00` none. A `<Box>` or `<Shape>` can fade its fill into a second colour with `fill-to` and `fill-direction` (`right`, the default, `left`, `down` or `up`), as `fill="#0e1114f7" fill-to="#0e111433"`: put one over a picture and the picture shows through where the fill is faint. `fill-to` with no `fill` is a problem: *fill-to needs a fill to start from.* The editor's colour picker shows a see-through colour's RGB and leaves it alone unless you pick; a colour picked from it is solid.

A `<Box>` takes `size` and `color` for the words inside it, as `region.NAME: size=` does for a region: `<Box size="24" color="muted">`. A `<Text>` inside the box wins over the box, and a box inside a box takes the outer one's size and colour unless it sets its own. `color` is a colour as anywhere else, and `check` reports one it can't read.

```markdown
# A caption

<Box x="400" y="400" w="1120" h="160" fill="#fef3c7" padding="24" size="24" color="#1e293b">

A note, smaller than the slide's text.

</Box>
```

### What check says about the layout

Beyond missing files and bad values, `check` reports what the layout shows, so you don't have to find it in a picture:

- *The text in region left runs 64 units past its height.* A region's text goes past the room it has (by more than 1 unit). That room runs from the top of the region down to the top of the next region below it that shares its columns, or else to the footer's top, or else to the bottom of the slide. A title of two lines on a content slide fits; one of three runs into the body. Cut words, lower `size`, or move or shorten the region below it.
- *Region title's text is under the Video at 0, 0.* A placed tag in front, that paints a solid area, lies over a line of a region's text. A `Picture`, `Video`, `Model` or `Map` does; so does a `Box` or `Shape` whose `fill` is solid and has no `fill-to`. A see-through fill, placed words and a `layer="back"` tag are never reported. Move the tag, or put it behind.
- *A Kicker written inside a sentence can't be placed. Put it on lines of its own, with a blank line before and after.* A tag with `x`, `y`, `w`, `h` or `layer` written in the middle of a paragraph, list item or table cell. It is still drawn in the line.
- *size=abc isn't a text size; it needs a number from 1 to 512.* A bad `region.NAME: size=`. The layout's size is used.

### Clicks

Without `click`, a thing is there from the start. On a placed tag, `click` is a whole number: `click="1"` shows it on the first click, `click="2"` on the second, up to 999. `click="each"` on a tag is a problem. `enter` says how it arrives: `appear` (the default), `fade` or `fly-up`. A slide's steps are 0 up to the highest click it uses, so use clicks 1, 2, 3 with none left out. The picture's `--step` takes any of them. To show the text of a region a line at a time, write `click=each` in a `region.NAME:` line of the settings block, as `region.body: click=each enter=fly-up`. For a chart, `build="true"` steps through its series (see below) and takes clicks of its own.

```markdown
# Step by step

<Box x="400" y="300" w="500" h="200" fill="#dbeafe" click="1" enter="fade" />

<Box x="1020" y="300" w="500" h="200" fill="#dcfce7" click="2" enter="fly-up" />
```

```markdown
---
region.body: click=each enter=fly-up
---

# One line at a time

- First
- Second
- Third
```

## The built-in tags

One example each. Settings you leave out take their defaults. For every setting's meaning and choices, call `describe`.

`<Box>` is a rectangle with content between its tags, shown above. `<Shape>` draws `rect`, `rounded`, `ellipse`, `line`, `arrow` or `callout`, and may hold content:

```markdown
# Shapes

<Shape kind="arrow" fill="#dc2626" x="300" y="400" w="600" h="200" />

<Shape kind="callout" fill="#fef9c3" outline="#ca8a04" outline-width="3" x="1000" y="360" w="560" h="280">

Look here.

</Shape>
```

`<Icon>` draws a named icon from the Carbon set:

```markdown
# An icon

<Icon name="idea" size="160" color="#ca8a04" x="900" y="400" w="160" h="160" />
```

`<Picture>` shows a picture from the talk. `src` is needed:

```markdown
# A picture

<Picture src="assets/photo.png" x="460" y="300" w="1000" h="560" />
```

`<Video>` plays an MP4 from the talk. `src` is needed. Give it a `poster` to show a still, and `loop="true"` to play again from the start:

```markdown
# A video

<Video src="assets/clip.mp4" poster="assets/photo.png" x="460" y="300" w="1000" h="560" />
```

`<Model>` shows a 3D model, a `.glb` or `.ply` file. `src` is needed. `view` is six numbers, set apart by spaces: yaw and pitch in degrees, the distance, then x, y and z of the point looked at. `views` is several views, set apart by semicolons, one for each click. `turn="auto"` turns it slowly:

```markdown
# A model

<Model src="assets/box.glb" turn="auto" x="460" y="300" w="1000" h="560" />
```

`<Map>` shows a map drawn from the talk's own data, described in [Maps](#maps) below. It must be placed on the slide. `describe` lists its settings.

`<Terminal>` plays an asciinema `.cast` recording. Give it a `src`, or a `run` (below), or both:

```markdown
# A recording

<Terminal src="assets/run.cast" x="460" y="300" w="1000" h="560" />
```

### Live terminals

`run` is a command for the terminal to run live while the owner presents, such as `run="bash"`. Spaces set its words apart, double quotes group words, and no shell is added. `cols` and `rows` are the size of the live screen, 100 by 30 if you leave them out. You can only write the tag. This tool never runs a command: not `check`, `outline`, `describe`, `picture`, or anything else it does. Only the owner's app runs it, and only after the owner has said yes to that exact command, so tell the owner that the slide has one. Always give a `src` recording beside a `run`: it is what shows when the owner says no, in exports, in thumbnails and when the add-on isn't there. If you can't make one, say so: the owner can run the command and choose *Keep as recording* in the app, which saves what it showed and fills in `src`. Never write a command that deletes, sends or changes anything. If a command starts a container, give it `--rm` and `-it`, as in `docker run --rm -it alpine sh`, so that nothing is left running when the talk ends. The program is found only in the system's own folders (never in the talk), and a program written as a path, like `./demo`, is one the talk brings, which the owner is told. On Windows only a program (`.exe` or `.com`) runs: name the `.exe` (for example `node.exe`), or run a script through `cmd.exe /c …` written in full (an argument can't hold a double quote on Windows, and a program on a network folder isn't run). Leave out invisible or unusual spacing characters: a command that has them isn't run.

```markdown
# A live terminal

<Terminal run="bash" src="assets/run.cast" cols="100" rows="30" x="460" y="300" w="1000" h="560" />
```

### Live web pages

`<Web>` shows a web page live in the show, over its box: the owner can click, scroll and type in it as in a browser. It must be placed on the slide, with `x`, `y`, `w` and `h`. Its attributes:

- `src="…"` is the page's address. It must be an `http` or `https` address on the owner's own computer: the host exactly `localhost`, `127.0.0.1` or `[::1]`, with any port, path, query or fragment, and no `user@`. Pages on the internet are left out on purpose: anything else is refused, the box shows the address instead, and `check` says so. A `<Web>` with no `src` shows nothing.
- `run="…"` is a command that starts what serves the page, such as `make up`. It is written and checked as a live terminal's `run` is: spaces set its words apart, double quotes group them, no shell is added, and the program is found only in the system's own folders. `check` says when one can't be run, as it does for a terminal's, for example when a quote isn't closed. It runs in the talk's folder; a packed talk (`.sptx`) or one not yet saved runs it in a new empty folder instead. To start something in another folder, say so in the command itself, for example `run="make -C /path/to/project up"`. Every `<Web>` `run` in the talk is started when the show starts, not when its slide is reached, so a slow server has time to come up. A page that already answers isn't started again. Only a `run` that ends with an error counts as failing: one that ends at once and leaves a server behind, as `make up` does, is fine.
- `stop="…"` is a command, written the same way, that stops what `run` started when the show ends, for example `stop="make -C /path/to/project down"`. A `run` still going then is ended first. It runs only if the show started that `run`. If the app itself ends suddenly (it crashes, or is killed), what `run` started is ended with it, but `stop` can't run then.
- `wait="N"` is how many seconds to wait for the page to answer, from 1 to 600. It is 90 if left out.
- Tags that share a `src` share one start: the page is started once, with the `run`, `stop` and `wait` of the first of those tags in the talk, and the others' are not used. Write them on the first tag, or the same on each.
- `poster="assets/…png"` is a picture of the page. Always give one, and always beside a `run`: it shows while the page starts (with *Starting…*), in the editor, in thumbnails, in `picture` and in the PDF and PowerPoint exports. `check` says when a `run` has none. Without one, those places show a card that says *Web page* above the address.

This tool never runs `run` or `stop`: not `check`, `outline`, `describe`, `picture`, or anything else it does. Only the owner's app runs them, and only after the owner has said yes: one question when the show starts lists every `run` and `stop` in the talk, with the exact commands, and a changed command asks again. So tell the owner that the talk has them. Never write a command that deletes, sends or changes anything beyond starting and stopping the page's own server.

A page that doesn't answer in time shows *The page at {src} didn't answer within {n} seconds.* in its box, and a `run` that ends with an error shows *{command} stopped with an error.*; the show goes on either way. A click in the page gives it the keys, and a click on the slide outside the box gives them back to the show. The Slidev export writes a page whose address is allowed as an `iframe`, with no `run` and no `stop`.

```markdown
# The studio

<Web src="http://127.0.0.1:8765/studio.html" run="make -C /path/to/project up" stop="make -C /path/to/project down" poster="assets/studio.png" x="160" y="140" w="1600" h="860" />
```

### Buttons

`<Button>` is a button the owner presses in the show. Give it a `label` and exactly one action. A button with none shows *This button has no action.*, and one with more than one shows *This button has more than one action: run, do or step.* Pressing it does nothing then. `look` is `primary` (the default), `secondary` or `quiet`. Any placed tag can take an `id`, which is how a button names it; no two things on a slide may share one. A button whose `in` or `on` names an `id` that two things share acts on neither, and shows *Two things on this slide have the id "…".* A button is pressed with a left click only. It looks pressed while the pointer is down on it, and acts when the pointer is let go over it. A click on a button never advances the show, and the keys still do.

- `step="N"` goes straight to click N of its slide, from 0 to the slide's last click. Anything else shows *This button's step is past the slide's last click.*
- `run="…"` with `in="<id>"` types that text, then Enter, into the live terminal on the same slide whose `id` it names, starting that terminal first if it isn't running. The terminal's own command has the owner's yes, as always. The typed text has a yes of its own: the owner is asked on the first press, with the whole text shown, once for each exact text (*Always for this folder* is offered for a talk in a folder only), and asked again if the text changes. A text that is empty, holds a control character (a tab too, since a shell completes at a tab), is over 4,096 bytes, or holds the invisible or unusual characters a live terminal's command can't hold, is refused and never typed. Don't write a text that deletes, sends or changes anything. As with a live terminal, this tool never types anything. The terminal must be on the slide by the time the button is pressed: one whose `click` is still to come isn't started or typed into, and the status line says *This button's terminal isn't on the slide yet.*
- `do="<action>"` with `on="<id>"`, and an optional `value`, sends the named action, with the value (or an empty one), to the interactive component with that `id` on the same slide. An `on` that names nothing, or something that isn't interactive, shows *This button's `on` names nothing it can act on.*

Pressing a button takes the keys back from a live terminal that had them; a click on the terminal gives them back.

`check` reports every one of these notices, and every `in`, `on` and `step` is checked. In the editor, `run` and `step` do nothing, and the button's form says *Runs in the show.* A `do` works there while its target is being tried: the owner selects the component, presses *Try*, and then the button.

```markdown
# Press to go on

<Box x="360" y="300" w="1200" h="200" click="1">

The second half

</Box>

<Button label="Show the rest" step="1" x="810" y="700" w="300" h="96" />
```

```markdown
# A button for the terminal

<Terminal id="shell" run="bash" src="assets/run.cast" x="460" y="200" w="1000" h="560" />

<Button label="List the files" run="ls" in="shell" look="secondary" x="810" y="820" w="300" h="96" />
```

### The talk's container

A talk can run its live terminals and its buttons' typed text in a container of its own, so that a demo needs nothing installed on the owner's computer but Docker or Podman. Write the recipe in `demo/Containerfile` (or `demo/Dockerfile`, which is used only if there is no `Containerfile`), for example the one line `FROM alpine:3.20`. A talk has a container when it has one, and only a talk in a folder or a `.sptx` can; an untitled talk can't. You can only write the files. This tool never builds, loads or starts anything: `check` and the rest only read them.

- **The owner prepares it.** The File menu has *Prepare demo*, which builds the image (this is the one time the engine goes online, to fetch what the recipe names, and the app itself opens no connection), *Pack for travel*, which saves the image into the talk as `demo/image.tar.zst` with a small `demo/image.json` beside it, so that the talk runs on a computer with no network, and *Reset demo*, which removes the editor's container and starts a clean one. Each is off, saying *This talk has no demo/Containerfile.*, for a talk without a recipe. Opening a talk, presenting, *Try* and *Start* never build or pull anything.
- **One question.** Before anything of the talk's reaches Docker or Podman, the owner is asked *Run this talk's demo?*, once for each recipe: it shows the `FROM` lines, the whole recipe before a build, *It can use the network.* and *It sees this talk's folder as /talk.*, and offers *Run*, *Always for this folder* (a talk in a folder only) and *Don't run*, which is the default. A changed recipe asks again. A yes for a packed image is a yes for that exact image, which says *This image was built on another computer, and can't be checked against its recipe.* A packed image loads under a tag of its own, `stagepack-demo:<recipe>-<archive>` (the first 16 hex digits of the recipe's hash, then of the archive's sha256), never under the tag *Prepare demo* builds, `stagepack-demo:<recipe>`: so an image brought in by one talk is never run by another talk with the same recipe, which is asked its own question, and *Prepare demo* after it still builds. A command or a button's typed text inside an allowed container isn't asked about one by one.
- **What runs where.** With a recipe, every live terminal, and the text a button types into one, runs inside the container, with the talk's folder as `/talk` (a folder talk's own folder, read-write; a packed talk's is a scratch copy removed with the container). The terminal's `run` words are looked up inside the container, not on the owner's computer, so write a program the image has, such as `run="sh"`. The container has the engine's default network and no other mounts, ports or privileges. Starting the show starts a fresh container, and ending the show removes it; the editor keeps one while the talk is open. Without a recipe, live terminals run on the owner's computer after the owner's yes to the exact command, as described above.
- **When it can't run.** With no Docker or Podman (*This demo needs Docker or Podman.*), a stopped engine, a demo that isn't prepared (*This talk's demo isn't prepared yet. Choose File → Prepare demo.*) or a refusal, a terminal with a `src` recording plays it, so always give one, and a terminal without one shows a plain panel with the sentence. The image must keep `cat` running: base it on an image that has a shell and `cat`, not on `scratch`.
- **The limits.** `demo/` is at most 256 MB and 1,000 files, not counting the packed image, and holds no links of any kind (copy the file in instead). A packed image is at most 4 GB. A packed image made from an older recipe is never loaded, and `check` says *The packed demo image was made from an older recipe. Prepare demo and Pack for travel again.* Don't write `demo/image.tar.zst` or `demo/image.json` yourself: the owner's *Pack for travel* makes them.

### Maps

`<Map>` draws the talk's own map data, flat and from above or tilted in 3D, over a background map if you ask for one. It must be placed on the slide (`x y w h`; a map in the text flow shows *A map works only when it's placed on the slide. Drag it out of the text to place it.*). Its default size is 960×540.

```markdown
# The farm

<Map id="farm" basemap="light" online="true" src="assets/fields.geojson;assets/walk.gpx;assets/stops.csv" center="59.93 10.74" zoom="13.6" views="59.9205 10.75 13.2; 59.93 10.74 14.5" x="260" y="200" w="1400" h="700" />

<Button label="Show North field" do="highlight" on="farm" value="name=North field" x="260" y="920" w="320" h="96" />

<Button label="Walk on or off" do="toggle" on="farm" value="walk" look="secondary" x="620" y="920" w="320" h="96" />
```

- **The data.** `src` names 1 to 16 files under `assets/`, set apart by `;` or `,`. Each is a layer, named after its file stem (`assets/walk.gpx` is the layer `walk`; two files with one stem make the layers hard to tell apart, and `check` says so). A `.geojson` file (not `.json`) holds points, lines and polygons, and a feature's properties are its fields, kept as text. A `.gpx` file gives a line for each track and route, and a point for each waypoint, with `name`, `desc` and `type` as fields. A `.csv` file gives a point for each row and needs `lat` and `lon` columns (`latitude`, `longitude` and `lng` are read too); every other column is a field. A file outside the talk, a link, one that isn't the kind its name says, or one over a limit is left out, and the files before it still show; `check` gives the first such sentence for each map. The limits: 64 MB a file, 16 files, 1,000,000 points in all a map's shapes, and a 32 MB budget of fields for a map. A feature keeps its first 64 fields, and the rest are dropped without a sentence; the file still shows. On a panel, the title is cut at 80 characters, a field's name at 40 and its value at 80, and a panel is at most 1024 units high: the lines past that are dropped for a last line of `…`. A CSV added through the app's own dialogs is held to 32 MB: for a larger one, put the file into the talk's folder yourself. Use made-up names in examples; never a real organisation's or client's data.
- **The view.** `center="<lat> <lon>"` is latitude then longitude in degrees, `zoom` is 0 to 20 (at zoom *z* the world is 512 times 2 to the power *z* slide units wide), `turn` is a heading in degrees clockwise from north, -180 to 180, and `tilt` is how far the view leans from straight down, 0 to 60 degrees (0 is flat, from above, and the default). Without `center` and `zoom` the map starts by fitting all its data, with a 5 % margin, turned to north. `views` are further views, set apart by semicolons, at most 256, each `<lat> <lon> <zoom> [<turn> [<tilt>]]`. Clicking to step `click + n` flies to view *n* in one second; going back before the first view flies to the starting view.
- **Styles.** A layer's look comes from `<stem>.style.json` beside its file, then from the tag, then from the theme. The keys are `fill` and `line` (colours), `width` (0.5 to 24, default 3), `point-size` (2 to 64, default 10), `label` (a field name, none by default) and `height` (a field name: a polygon is raised to that many metres, see *3D* below). A style file is a JSON object such as `{"label": "name"}`; an unknown key, or a value of the wrong kind, makes it unreadable, with a sentence, and the layer then takes its style from the tag's attributes and then the theme.
- **In the show.** Dragging pans, the wheel zooms about the pointer, and a click on a shape highlights it and opens a panel of its fields. A press on a map never advances the show, and the keys and a clicker still do. A pan or zoom stays until the next click step or a button that flies the map; leaving the slide puts everything back. A frame holds at most 32 MB of polygon masks and 32 MB of points; past either, the rest are drawn a slower way.
- **Buttons.** `do` with `on="<map id>"` takes `highlight` with `value="<field>=<value>"` (highlights every matching feature, opens the panel of the first and flies so they fit), `fly-to` with `value="<n>"` (view *n*, from 1) or `value="<field>=<value>"`, and `show`, `hide` and `toggle` with `value="<layer>"`. A `field=value` matches only the layers that are shown, exactly, case counting, after trimming. A pan closes the panel but keeps the highlight. Hidden layers survive a click step but not leaving the slide. `check` reports a button whose action a map doesn't take, or that names no layer, no view, or a value it can't read.
- **The background.** `basemap` is `streets`, `light`, `dark` or `none`, and `none` is the default. A background is drawn under the data: water, parks, buildings, roads and place names, in fixed colours for the style that ignore the theme. `light` is the quietest under data. The tiles come from the talk's own `assets/basemap.pmtiles`, one file for all its maps, and then from tiles the app fetched before. A part with no tile is drawn from a larger tile, if one is there, and else as plain ground. A map's own labels are never covered by the background's. Don't write `assets/basemap.pmtiles` yourself: *Pack for travel* makes it, and a `.pmtiles` file the owner drops on a slide is added to `assets/` under its own name, where nothing reads it: only `assets/basemap.pmtiles` is used. It is at most 512 MB, and one that can't be read is left out with a sentence. Its tiles are of OpenFreeMap's, in the OpenMapTiles scheme, as vector tiles of type MVT.
- **Online.** `online` is `false` unless you write `online="true"`. A map with `online="true"` fetches the tiles it lacks from OpenFreeMap while it is on screen, and only when the owner has said *Allow* to the question *Load background maps from OpenFreeMap?*, with the line *While this talk's maps are on screen, the app fetches map tiles from tiles.openfreemap.org. Nothing of the talk is sent.* The buttons are *Allow* and *Not now*, and *Not now* is the default. The question is asked in the editor only: when such a map is first on screen, on *Insert → Map*, on a dropped map file, and on *Pack for travel*. The show never asks, and a show without the yes uses the packed tiles and those fetched before. *Allow* is remembered for a talk's folder, in the app's own data folder and never in the talk, and for a packed or new talk it lasts for that talk in that window. *Not now* lasts for that talk in that window. Opening a talk, exporting, `check` and the show without the yes send nothing. A map you write for a talk should say `online="true"` only if the owner wants it fetched; *Insert → Map* writes `basemap="light" online="true"`.
- **Packing.** *Pack for travel* in the File menu is on for a talk with a demo recipe or a map with a background. It packs the maps first, then the demo, and says both. It fetches, once, the tiles of each such map's views (the start and every `views` item, with a margin of half the view on each side, a zoom closer and a zoom farther, and every tile above them) into `assets/basemap.pmtiles`. It is held to OpenFreeMap's rule for one download: at most 3,000 tiles and 50 MB. A pack over either, or with a tile that fails, or one the owner cancels, packs nothing and leaves the talk as it was. Give a map fewer views, or views less far in, to fit. A new talk must be saved first. In the editor a map's line says what's wrong: *Background maps aren't loaded for this talk, so this map is blank where its background isn't packed.* (with a button, *Load background maps*), *This map doesn't load its background online, so it's blank where it isn't packed. Set online to true to load it.*, *Background maps can't be reached right now, so parts of this map are blank.* or *This map's background comes from the internet. Pack for travel to take it along.*
- **Checking.** `check` says *This map's background isn't packed, so the show needs the internet for it. Pack for travel to take it along.* for a map with a background whose starting view has a tile that isn't in `assets/basemap.pmtiles`.
- **The attribution.** A map with a background always draws *OpenFreeMap © OpenMapTiles Data from OpenStreetMap* at its bottom right, in the style's colours, with tiles or without, in the editor, the show and every still. Keep it: it is the source's term for using the tiles. A packed file's own attribution, if its metadata has one, is drawn in its place. The data is © OpenStreetMap contributors, under the Open Database License.
- **3D.** A map is drawn in 3D whenever the view it is drawn at has a `tilt` above 0: its starting view, a `views` item, a view the owner drags to, or any point of a flight (a flight from tilt 0 to 45 turns 3D as it leaves 0). The ground is the map, flat, on a square round the view's middle three times as long as the box's longer side, with plain ground colour beyond it and under any sky the box shows. The data's labels and the background's stay on that ground. The attribution is drawn upright over the finished frame, in the same place as in a flat map.
- **Heights.** A layer's `height` is the name of a field (in its `.style.json`, or in the tag), and a polygon or multipolygon whose field reads as a number of metres, more than 0 and at most 1,000, is raised to that height: walls and a top, in the layer's fill colour made opaque, and in the theme's `accent` while highlighted. A raised shape is not drawn on the ground, and neither is its label. A height that is 0, negative, over 1,000, not a number or missing, and any height on a line or a point, is drawn flat, on the ground, with no notice. A shape that can't be raised (it crosses itself, or all its points are on a line) is drawn flat too. A map holds at most 3,000,000 raised corners: shapes are raised in layer and file order until the next would pass it, and the editor says *This map's raised shapes come to more than 3 million corners, so the rest are drawn flat.* A shape wholly beyond the ground square is not raised. Example: `assets/buildings.style.json` is `{"height": "height", "fill": "#c9a27e"}`, with a `height` property in metres on each feature of `assets/buildings.geojson`.
- **Turning, tilting and panning.** In a tilted map, dragging turns it sideways and tilts it up and down, as a 3D model is turned, and the tilt is held within 5 and 60 degrees, so a drag never flattens a 3D map. Shift-drag pans, the wheel zooms about the point of the ground under the pointer, and a click on a raised shape, or on the ground, highlights it and opens its panel as in a flat map. A flat map is still panned by dragging. *Set view* and *Add this view* write `turn` and `tilt` whenever either isn't 0.
- **Where 3D can't be drawn.** A computer that can't draw 3D draws a tilted map flat, as if `tilt` were 0, and never stalls. The editor says on the selected map's line *This computer can't draw 3D maps, so this map is drawn flat.* The show says nothing. An export draws the starting view flat, and says *1 tilted map was exported flat, as this computer can't draw 3D.* (or *{n} tilted maps were exported flat, as this computer can't draw 3D.*).
- **3D, packing and checking.** For a tilted view *Pack for travel* takes the tiles of the ground square, not the box grown by half, and `check` tests that square for a tilted starting view. A tilted map needs more tiles than a flat one of the same box: keep a tilted map's box small, or its zoom high, so that it fits 3,000 tiles and 50 MB.
- **Exports.** PDF and PowerPoint get a still of the starting view, with its background and its attribution, and say how many maps became pictures. A map with no `src` isn't counted among them. An export draws a background from the packed tiles and those fetched before, and never fetches.

### Charts

`<Chart>` draws `kind` `bar`, `line` or `pie`. Give `labels` and `values` set apart by commas, with one value for each label, or `data` naming a CSV file in the talk whose first column holds labels and whose other columns are series:

```markdown
# A chart

<Chart kind="bar" title="Visitors" labels="Spring, Summer, Autumn, Winter" values="4, 7, 5, 2" x="360" y="260" w="1200" h="640" />
```

```markdown
# A chart from a file

<Chart kind="line" data="assets/sales.csv" x="360" y="260" w="1200" h="640" />
```

### A tag inside a sentence

A talk's own component that isn't interactive (such as `<Chip kind="ok">Done</Chip>`), and `<Box>`, `<Shape>` and `<Icon>`, can be written in the middle of a paragraph, a heading or a list item, with no blank lines around them and no `x`, `y`, `w` or `h`:

```markdown
The rating is <Icon name="star" /> out of five.

- Done <Icon name="idea" />
```

It is drawn on the line, at the size of the text. Keep its attributes literal (`kind="ok"`, not a computed value) so the owner can still type in the sentence. Other tags in a sentence show their words as plain text with a notice, which `check` reports: an interactive component, `Video`, `Model`, `Map`, `Button`, `Terminal`, `Web`, `Region` and `Notes` all go on a line of their own. A tag can't go inside another tag's words in a sentence, nor in a table cell. A talk's own component may ask whether it sits in a sentence with `ctx.inline()`, and for the text's size with `ctx.text_size()`.

## Pictures, videos and the files they use

`check` says when a file a tag names is missing or can't be read. You can't make a binary file by writing text, but an SVG picture is text, so you can write one into `assets/`. If you need a picture, a video or a model, use one the owner put in `assets/`, or use a shape, an icon or a chart. Say so in your reply when a file is missing.

## The talk's own components

A talk may have its own tags, written in Rust in `components/`, and built into `build/`. `describe` with the talk lists the ones that are built, with their settings. Use them as you use a built-in tag.

The tool builds a component only for a folder the owner has set to *Always build this folder* in the app, and only when the app has its compiler. It never builds in any other folder, and never a packed talk. Otherwise a component that is not built, or built from an older file, is reported by `check` as a problem. Tell the owner to open the talk in the app and build it. Don't try to work around it.

## The loop

1. Call `describe` to see what is allowed.
2. Write `slides.md`, and the `assets` the slides need.
3. Call `check`. Fix every problem it names, by slide.
4. Call `picture` for every slide, and for each step of a slide with clicks. Look at them. Fix what is off: text that runs out of its box, things on top of each other, a colour too faint to read.
5. Call `check` again, then stop when nothing is wrong and every picture is right.

Keep to a few words a slide. A slide is read from a distance.
