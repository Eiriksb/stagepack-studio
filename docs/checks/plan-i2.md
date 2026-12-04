# Plan I2: what ran, and what to check by hand

The run was on the `plan-i2` branch, in a debug build, on a 16-core Linux laptop (`nproc` says 16), with Rust 1.98.0, on 2026-12-04. The branch hasn't been pushed or merged. **Nothing here has run on Windows.** No test reached the internet, and every library in the tests was in a scratch folder: none touched the real data folder.

## What was built

Components you write live in a library of yours and are offered on the Insert tab of every talk. Putting one on a slide copies it into the talk, which keeps that copy until you choose *Update*. A set of components can be shared as one `.spcomponents` file.

- **The library.**
  - It is `<app folder>/library/`, which is `~/.local/share/stagepack-studio/library` on Linux and `%APPDATA%\stagepack-studio\library` on Windows. It is laid out as a talk is (`components/`, `build/`, `build/index.json`), with `library.json` beside them: `{"format":1,"id":…,"imported":[…],"starters_added":[…]}`.
  - On first opening it gets the starter set: `Kicker`, `Chip`, `Card` and `Steps`. A starter never overwrites a file, and one you removed doesn't come back.
  - An unreadable `library.json` is never written over. The library then shows *Your library can't be read: <path>.*, and nothing in it is offered.
- **Building.**
  - Your own components are built when the library opens, and 100 ms after a change in its `components/`.
  - A component marked as someone else's is built only from its *Build* button, after *<Tag> came from someone else. Build its code on this computer?*. Only the source that question was about is built, and building it here takes the mark away.
  - Every read-modify-write of `library.json` takes one process-wide lock.
- **A talk's copy.**
  - The Insert tab lists your library after the talk's own components. A name the talk already has isn't listed. One that isn't built from its current source says *Build it in Components… first.*
  - Inserting copies the source and the build into the talk as pending files, saved with it. The build's index entry gains `origin: {library, name, source_hash}`, and `INDEX_FORMAT` stays 1.
- **Update.** The copy's form says *Your library has a newer <Tag>.*, with *Update* and *Show changes*, only for a copy of this library's.
  - *Update* is one edit, which Undo and Redo take back and bring again. It asks first if the talk's copy was changed.
  - *Add to my library* is on the form of a talk's own component, unless it's an unchanged copy of one the library still has, or the library's of that name has the same source.
  - Apps from before I2 drop `origin` when they rewrite a talk's `build/index.json`, as they do when they build its components: the talk still draws, but *Update* is no longer offered for it.
- **Components….** It lists the library, each row with its comment and state, and *Open file*, *Build* and *Remove*. *Open file* opens the source with the system's opener (`xdg-open`, `cmd /C start`, `open`).
- **Sharing** (Task 6).
  - *Export…* in Components… ticks every row. *Export* then asks where to save, suggesting `components.spcomponents`, and writes a zip holding `manifest.json`, each source, each build made from its source, and `build/index.json`.
  - *Open share file…*, *Open talk file…* (Ctrl+O, from the start screen or a talk) and the command line (`stagepack-studio file.spcomponents`, which is what a double-click runs) all read the file off the window's thread and show the import dialog. That dialog has a row per component with its tag, comment and *Built by version <x>* or *Not built*; *Replace* / *Keep mine* (default *Keep mine*) for names the library has; and *Add to my library* / *Cancel*.
  - Everything imported is marked as someone else's, before any of its files are written, and importing builds nothing.
  - A share file is refused, in one of four sentences, if it's not a zip with a manifest, if it's damaged (a name that isn't plain, `../` or absolute; an entry not named in the manifest; a build with no source; a tag that isn't its source's component; a hash that doesn't match), if it's too large (64 MiB a file, 64 components, 1 MiB a source, 4 MiB a build, 128 MiB unpacked; every entry's name and size is checked, after reading only the manifest of at most 1 MiB, before any component is read), or if its format is newer. A build not made from its source is left out.
  - `.spcomponents` is registered for the app in `packaging/linux` (its own MIME type, in the desktop entry, and made the default by `install.sh`) and in the Windows installer (`StagepackStudio.Components`).
- **The guides.** `docs/guide/components.md` gains *Your library*: where it is, building, putting one on a slide, *Update*, *Add to my library* and sharing. `docs/guide/features.md` gains a paragraph, and `README.md` a line.

## Tests on Linux

These are the runs of Task 6's commit on 2026-12-04. Every count is from the commands' own output.

- `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test library_share --test ui_library`: 6 and 11 passed. Before `share.rs`, `import.rs` and the window's new buttons existed, both failed to compile on the unresolved `library::share`, `library::import` and `window::{LIBRARY_EXPORT_ID, …, tick_id}`. The first run of the code then failed `export_then_open_in_another_library` twice. Steps' tick was outside the rows' scrolling area, so the tick was moved beside the name. The Insert list had to be opened before its builds count as loaded.
  - `library_share` covers a round trip, an unbuilt component, a build that doesn't match its source, *Replace* and *Keep mine*, and the four sentences. It also covers Review Focus 3, each case its own `assert_eq!` with the library unchanged: `../x.rs`, `/abs.rs`, a source of 1 MiB + 1 byte, a build of 4 MiB + 1 byte, 65 components, a build with no source, a build of no component, a tag that isn't its source's, a text file, a packed talk, format 2, `notes.txt`, an unsafe file name, two file names that differ only in case, and a file of 64 MiB + 1 byte.
  - `ui_library` adds Export to Open in a second library, *Keep mine* and *Replace*, a damaged file refused in Components…, and *Open talk file…* on a `.spcomponents` from the start screen and from a talk.
- `--test library --test ui_start --test ui_library_update`: 23 passed (1 ignored, needing the compiler bundle), 38 and 7 passed.
- `--test ui_addons --test ui_palette --test recovery --test ui_untitled`: 19, 23, 51 and 22 passed.
- `scripts/cargo-safe.sh test -p xtask --no-fail-fast`: `windows` 18 passed, including the new `a_file_of_components_opens_in_the_app`, and `addon`, `elf`, `stage`, `test_all` and `xtask` passed. **`linux` failed 13 of 15** on all three runs. The cause is the staged app in `target/staged-app`, made on 2026-12-03 with an empty `bundle` folder, which `install.sh` refuses (*bundle/bin/rustc is missing*) before reading any file this task changed. Staging it again means a release build, which wasn't done here. Instead, by hand in a scratch folder:
  - `update-mime-database` on the new MIME file gives `application/vnd.stagepack.components:*.spcomponents`;
  - `xdg-mime query filetype` on a `.spcomponents` file there gives that type;
  - `desktop-file-validate` passes the desktop entry;
  - `sh -n paths.sh` passes.

  The Linux install test, with its new check that `.spcomponents` opens in the app, is for the owner to run once the app is staged again.
- `scripts/cargo-safe.sh clippy --workspace --all-targets`: no warnings.

Tasks 1 to 5 each recorded their own runs in their reports. The whole workspace and `scripts/test-all.sh` weren't run for this record.

## Hand checks for the owner

- [ ] **First run.** Start the app with no `library` folder in the data folder (move it away first). Open *File ▸ Components…*: `Card`, `Chip`, `Kicker` and `Steps` are listed, each with its comment, and after a moment each says *Built*.
- [ ] **A copy travels with the talk.** Insert a Kicker from the library (Insert tab ▸ component list ▸ *Your library*) into a new talk, save it, and pack it. Open the `.sptx` on a second user account, or after moving the library away: the Kicker draws.
- [ ] **Update.** In Components…, *Open file* on `Kicker`, change it (its size, say), and save. Its row goes back to *Built* after a moment. In the talk, select the Kicker: the form says *Your library has a newer Kicker.* Try *Show changes*, then *Update*: the slide shows the new one. Undo shows the old one, and Redo the new one.
- [ ] **Sharing.** In Components…, *Export…*, untick all but two, *Export*, and save the file. Move one of the two out of the library (or use a second account). Double-click the `.spcomponents` file in the file manager: the app opens with the import dialog. *Add to my library*, then in Components… *Build* the imported one: it asks first, and then builds.
- [ ] **Windows.** The four checks above, on Windows. Also:
  - *Open file* opens the `.rs` file in an editor, or says *No program opened kicker.rs. It's at <path>.*
  - *Open file* in a user folder whose name contains `&` (for example a user called `A&B`, or a data folder moved under such a folder). The opener passes the quoted path with `raw_arg`, and that code has never been compiled for Windows here.
  - Double-clicking a `.spcomponents` file opens the app with the import dialog, and uninstalling takes the association away.
- [ ] **Sentences the plan didn't give.** Each was written by the implementer. Keep or reword:
  - *That component has the name of a built-in one, so it wasn't added.* (inserting a library component named like a built-in);
  - the *Show changes* dialog's title, *Your library's <Tag>*;
  - *<Tag> couldn't be added to your library: <error>.* (*Add to my library*, and an import that fails part way);
  - *Added <Tag> to your library.* (*Add to my library*, once it's added; the owner's ruling);
  - *These are too long to show here.* (*Show changes* on very long sources);
  - the import dialog's title, *Add components to your library*;
  - *Exported <file>.* and *<file> couldn't be written: <error>.* (Export);
  - *Tick the components to export.* (*Export* with nothing ticked);
  - *Your library couldn't be opened, so nothing was added.* (*Add to my library* in the import dialog with no library);
  - *From someone else, built elsewhere* (Components…, for someone else's component that came with a build made from its source; *Build* is still offered, after the same question);
  - the button labels *Export…*, *Export*, *Open share file…*, *Keep mine*, and the row words *Built by version <x>* and *Not built*.

## Owner items

- *Open share file…* and Ctrl+O read any file the dialog gives. Export adds `.spcomponents` to a name typed without it, after the Save dialog: that dialog asked about the name as typed, so a file of the longer name is written over without asking.

## Left for I3

- Elements inside text, the PowerPoint picture of a text box holding one, and the I1 leftovers in [`plan-i1.md`](plan-i1.md) (an `.outline_width()` maker, a public `stack`, centring and trailing letter spacing).
- The minor points deferred in Plan I2's reviews: an unsaved *Update* isn't kept in the recovery copy; Save As paths with replaced files are untested; the library is rescanned more often than it needs to be; and `system_opener` waits on `xdg-open`.
