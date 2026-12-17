# Your own elements: a component library you write, share and carry in a talk

## Why

The owner wants to make talks like `s2m-teknisk` in Stagepack Studio, by hand, without an AI writing the text. That talk is a Slidev talk, and its look comes from elements styled in CSS:
- kickers, the small upper-case labels with an accent square above a title;
- chips, the small rounded labels in green, orange or red;
- cards and panels;
- numbered steps;
- a five-column flow diagram.

Studio can't open it, and its editor has no way to make elements like these.

The owner's answer is not a fixed set of new tags and not CSS. They want **a system for making new elements by coding them**: elements that behave like built-in ones in the editor, that you can share, and that a `.sptx` carries with it.

Talk components already do most of this. A component is a small Rust file built to WebAssembly and run in a sandbox, used on a slide by its tag, and shown on the Insert tab with a form (`docs/guide/components.md`). They fall short in three ways:
- they live in one talk only;
- they can't sit inside a line of text;
- their building blocks lack what these looks need.

This project fixes those three. It ships a starter set, so a talk with the look of `s2m-teknisk` can be made by hand.

## Who and what

- **The owner, and anyone using Studio who can write a little Rust,** writes elements. The guide's existing promise holds: you don't need to know Rust well.
- **Anyone using Studio,** coder or not, uses those elements from the Insert tab and their forms, exactly as today's components are used.
- **Someone who receives a talk** sees the elements exactly as the author made them, without the author's library.

## Goals

1. **Your library.** Components you write or import live in a library of yours. The Insert tab lists them in every talk, next to the talk's own components.
2. **A talk carries what it uses.** Putting a library component on a slide copies its source and its build into the talk's `components` and `build` folders. A packed `.sptx` therefore holds every custom element it uses, and shows them on any computer, even without a compiler.
3. **A talk keeps its own copy until you choose to update it** (owner, 2026-12-03). If your library has a different version of a component the talk uses, the editor says so and offers *Update*. Nothing changes in a talk unless you choose it. A talk can also give a component back to your library.
4. **Sharing.** A set of components can be exported from your library as one file, and opened in the app to add them to someone's library.
5. **Elements inside text.** A component can be used inside a paragraph, a heading or a list item, flowing with the words. A chip can sit in a sentence or in a box's text. A component used on its own line, as a block in a region's text, keeps working as today.
6. **Words typed on the slide** (owner, 2026-12-03). The words of a kicker, a chip, a card or each numbered step are typed in place on the slide, as any text is, never in a form field. A component styles the words between its tags (capitals, spacing, weight, colour, size), and can see each item of a list written between them, so `Steps` can put a numbered circle before each.
7. **Richer building blocks.** The toolkit gains:
   - letter spacing;
   - upper case;
   - text weight beyond bold, such as semibold;
   - a component's access to a talk's **named colours** (below).
8. **Named colours in a talk.** Next to `color.background`, `color.text` and `color.accent`, a talk can name more colours in its first slide's settings: `color.muted`, `color.panel`, `color.ok` and any name of the owner's. Components read them with `ctx.colour("muted")` and fall back to a sensible colour when a name is missing. The editor's colour pickers offer them, as they offer the theme's colours today.
9. **A starter set** ships with the app as ordinary, readable components in a fresh library:
   - `Kicker`;
   - `Chip`, with `ok`, `warn`, `no` and a neutral kind;
   - `Card`;
   - `Steps`, a numbered list with accent circles.

   The guide shows how each one is made, so a new element usually starts as a copy of one with a few lines changed.

## Non-goals

- CSS, classes or style sheets in a talk.
- A second, template-only kind of element (considered as approach B, below).
- An online store or catalogue of components. Sharing is by file.
- Talks that follow the library automatically.
- These pieces of the `s2m-teknisk` look, each a later project of its own:
  - a video behind the text with a gradient shade;
  - a footer with page numbers on every slide but the cover;
  - richer animations.

  The five-column flow diagram can be written as a component with this project, but isn't in the starter set.
- Opening Slidev talks directly. The Slidev add-on's import stays as it is.

## Anti-goals: what would make this a failure even if it works

- **A talk that looks different on someone else's computer** because it relied on its author's library.
- **A talk changed without being asked,** by an edit to the library or by importing a share file.
- **A shared component that can reach the computer.** The sandbox and the source rules in the guide's limits section hold for library and shared components exactly as for a talk's own.
- **Building a stranger's code without asking.** Today a talk you open never builds until you say so, and the same goes for an imported file.
- **An element that's hard to edit.** If making a chip rounder takes more than opening its file, changing a number and saving, it has failed the owner's "easy without AI".

## Constraints

- Every limit of today's components holds: ASCII names, the forbidden macros, toolkit only, at most 4 MiB a build and 16 MiB a talk, and the reserved argument names.
- Linux and Windows. No GitHub Actions; Windows is checked by hand.
- Nothing goes online. Tests never reach the internet.
- Each edit changes only the bytes it must in `slides.md` (the editor's rule since plan D1). Copying a component into a talk writes files, not `slides.md` text beyond the tag.
- A talk's file layout stays as it is: `components/<Name>.rs`, `build/<file>.wasm`, `build/index.json`. Packed talks already carry `components` and `build`.
- Copying slides between talks already brings their component files (`document/clipboard.rs`). Library copies go through the same path.

## Approaches considered

- **A. Extend the Rust components that exist** (chosen by the owner, 2026-12-03). One system covers everything from a chip to a chart. The compiler, sandbox, forms and Insert tab already exist and are tested. The cost is a few seconds of building after each change, and writing Rust.
- **B. A second, lighter kind of element:** templates of existing tags with blanks for settings, such as `<Box radius="999" …>{text}</Box>`. Nothing to compile, but it's a second system to share and copy, and it can't do what the tags can't. Not chosen.
- **C. CSS in a talk, as Slidev does.** Most powerful, but it means writing CSS again, against "easy without AI", and it needs a web-style layout engine Studio deliberately doesn't have. Not chosen.
- Ready-made `Kicker`, `Chip` and similar tags built into the engine were also not chosen: the set would be fixed. The starter set gives the same elements as ordinary components instead.

## How it works

### The library

- The library is a folder in the app's data folder (`<data>/components`, laid out as a talk's: `<Name>.rs` and a `build` folder with `index.json`). It is created with the starter set the first time the app runs with this version. A later version of the app adds the starter components the library was never given, and (decided 2026-12-17) replaces one that is still, word for word, an earlier version of it. One that was edited, came from someone else or was removed is left as it is.
- *Components…* in the File menu opens a window listing the library: each component's name, its one-line comment, and whether it's built. From there you can:
  - **open its file** in the computer's editor for `.rs` files;
  - **build it** again;
  - **remove it**;
  - **export some or all of it**;
  - **open a share file**.
- **Building in the library** works as a talk folder with *Always build this folder* on does: what you save there is your own code, so it builds as soon as it changes. Components that came from a share file are built only when you say so (see Sharing).
- **The Insert tab's *Component* list** shows the talk's own components first, then the library's, marked as such. A library component with the same tag as one of the talk's isn't listed: the talk's own wins in that talk.

### A talk's copy

- Putting a library component on a slide copies its source into `components/` and its build into `build/` (with its `index.json` entry), then writes the tag. It is one undo step with the tag.
- Each library has an identity of its own, a random id made when it's created. A talk records, in `build/index.json`, where each copied component came from: that library's id, the component's name, and the hash of the source it copied. That keeps it in the folder packed talks already carry. A component written in the talk has no origin.
- *Update* is offered only when the talk's copy came from **this** library. Someone who receives a talk is never offered their own library's version of a component in its place.
- **The talk's copy is used from then on.** Editing the talk's `components/Chip.rs` in the talk changes only that talk.
- **When the library's version differs** from the version the talk copied, the component's form in the editor says *Your library has a newer Chip*, with *Update* and *Show changes*:
  - *Update* copies the library's source and build over the talk's. It is one undo step.
  - If the talk's copy was itself changed since it was copied, the message says so, and *Update* replaces those changes after asking.
  - Nothing is offered in the show.
- *Add to my library* on a talk's own component, in its form, copies it into the library. If the library already has that name, it asks whether to replace it or keep the library's. A component from a talk you didn't make, or one with another library's origin, is treated as imported: built only when you say so.

### Sharing

- *Export…* in the library window writes the chosen components into one file, `<name>.spcomponents`: a zip holding each source, its build, the build index and a small manifest saying which app version built them.
- Opening a `.spcomponents` file shows:
  - what's in it: names, comments, and whether each is built and by which version;
  - for each name the library already has: *Replace*, or *Keep mine*.

  Nothing is added until you confirm.
- **Builds in a share file run in the sandbox as they are.** A build is only WebAssembly that the sandbox already guards. Its source is kept, so it can be read and rebuilt.
- An imported component is never built automatically. Its source is a stranger's code until you build it yourself with *Build*, which says so.
- Damaged or wrong-kind files are refused in one plain sentence, as other files are. The limits for a share file are left to the builder (below), in the spirit of the talk limits.

### Elements inside text

- A component tag may appear inside the text of a paragraph, a heading or a list item, such as `Uses OpenDroneMap <Chip kind="warn">AGPL</Chip> in its own container.` It is drawn on the line, as a word would be: its width is its element's width, it sits on the line's baseline (centred on the text's middle unless the component asks otherwise), and it wraps with the words.
- A component used inline gets the text's size and colour through its context, so a chip in small text is small.
- The editor treats an inline component as one character for the caret and Delete. Its form opens on a click, as a placed component's does, and it is inserted from the Insert tab at the caret.
- An interactive component is refused inline, as it is inside another component today.
- PDF exports draw an inline component as they draw a placed one. In a PowerPoint export, a text box with an element inside its text becomes a picture, since PowerPoint wraps lines its own way, and the export says how many did, as it does for maps and models.

### Styling what's between the tags

Today `Children` is a placeholder the engine fills in later: a component can place it once, but can't read or restyle it. This project opens it up:
- `children.into()` can be styled like text: `.caps()`, `.spacing(em)`, `.weight(w)`, `.size(s)` and `.fill(colour)` set the look of every word in it. A span's own style, such as a word the owner made bold, still wins.
- `children.items()` gives the items of a list written between the tags, each as children of its own, so a component can lay each one out with something before it. Content that isn't a list gives one item.
- The words stay the talk's text: typing, undo, copy and paste, and the byte-exact rewriting of `slides.md` work on them as on any text. The engine lays them out in the places the component gives them.

### Typing inside an element in text

- An inline component with words between its tags, such as `<Chip kind="warn">AGPL</Chip>`, has its words written as inline text, with no blank lines needed.
- The caret moves into and out of its words with the arrow keys and a click. Typing there edits the chip's words, Backspace at their start doesn't delete the chip, and Delete with the whole chip selected removes it, tag and words. Its form opens on a click on the chip's edge or with the caret in it.
- An inline component without words (no `children`) is one character for the caret.

### The toolkit

- Text gains `.caps()` for upper case, `.spacing(em)` for letter spacing, and `.weight(w)` (100–900).
- The new building blocks change what passes between the app and a component, so the component interface's version goes up once. A talk whose components use them shows *built by a newer version of this app* in an older copy of the app, as any newer build does.
- `ctx.colour(name)` gives a named colour of the talk. With no such name it gives a fallback:
  - `muted` falls back to the text colour at 65%;
  - `panel` falls back to the background lightened or darkened by 4%;
  - `ok` falls back to green, `warn` to orange and `no` to red;
  - any other name falls back to the accent.
- A component used inline can read the size and colour of the text around it through its context.

### Named colours

- The first slide's settings take `color.<name>` for any name of lower-case letters, digits and `-` that isn't a standard colour name (such as `red`). `describe` lists them, and `check` warns of an unknown colour value.
- A colour argument or setting can be written as a talk's colour name, such as `fill="muted"`. Choosing a named colour in an editor colour picker writes its name, so changing the talk's colour changes every use. `<Text color>`, the tags' colour settings and components' `Color` arguments all take these names.
- The templates set `muted`, `panel`, `ok`, `warn` and `no` to colours that suit them. The *Dark* template gets the colours of `s2m-teknisk`'s palette, as one good example.

### The starter set

- `Kicker`: its words in small, semibold, spaced capitals in the `muted` colour, after a small accent square.
- `Chip(kind)`: its words small, in a rounded pill with a 1-unit outline, coloured `ok`, `warn`, `no` or `muted`.
- `Card`: its content in a `panel` box with a faint outline and rounded corners.
- `Steps`: its list items, each after an accent circle holding its number.

Each is one file of a few dozen lines at most, with comments a beginner can follow.

## The parts the owner decided

- Design tools come before animations.
- New elements are made by coding them in, not as fixed built-in tags or CSS.
- You can make and share your own components, and a `.sptx` carries the custom components it uses.
- A talk keeps its own copy of a component until you choose to update it.
- The elements are Rust components, extended (approach A).
- The words of an element are typed on the slide, not in its form.

## Calls I made (for the owner to check)

- The library is a folder in the app's data folder, built automatically as your own code, except for imported components.
- The share file is a zip named `.spcomponents`, carrying source and build, imported only after you confirm.
- A talk records a component's origin and source hash in `build/index.json`.
- Named colours are `color.<name>` in the first slide's settings, with the fallbacks above.
- The starter set is `Kicker`, `Chip`, `Card` and `Steps`. The flow diagram is left out.
- A component inside text sits on the line and wraps with the words, taking the text's size.
- A library has its own id, and *Update* is offered only for copies from that library. The starter set is added once; later versions add missing names and bring unedited ones up to date.
- PowerPoint gets a picture for a text box with an element in its text.
- The component interface's version goes up once for the new building blocks.
- Choosing a named colour writes its name; names can't be standard colour names.
- A component added to the library from someone else's talk is built only when asked.

## What's left to the builder

- The exact JSON of the origin record and the share file's manifest, and its format version.
- Limits for a share file: its size, the count of components, and the size of each file in it.
- How *Show changes* shows the difference: a side-by-side text view, or opening both files.
- How an inline component's baseline is chosen when it's taller than the line, and how lines grow to hold it.
- How the library window looks, within the app's existing dialogs and forms.
- How the computer's editor for `.rs` files is found on Linux and Windows, and what happens when there is none.
