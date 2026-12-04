# Plan I2: your component library, a talk's copy, and sharing — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Components you write live in a library of yours and are offered on the Insert tab of every talk. Putting one on a slide copies it into the talk, which keeps that copy until you choose *Update*. A set of components can be shared as one `.spcomponents` file.

**Architecture:** The library is a talk-shaped folder in the app's data folder (`components/`, `build/`, `build/index.json`) plus a `library.json` holding its id and marks. It is built with the same `build_components` machinery as a talk, and watched the same way. Inserting from it reuses the clipboard's path: source and build become pending files of the talk, the build's index entry gains an `origin`, and the tag is written in one history step. *Update* needs the one new mechanism: pending files that **replace** a talk's own, undone with the text. Sharing is a zip read with fixed limits.

**Tech Stack:** Rust; `components` (`BuildIndex`, `source_hash`, `check_source`, `component_tag`), `engine` (`AddedSet`, `TalkComponents`), `app` (GPUI, `gpui_kit` dialogs, `builds.rs`, `watcher.rs`, `palette.rs`, `inspector`, `history.rs`, `saving.rs`), `zip =9.5.0`, `uuid` v4, `notify`, `dirs`.

**Spec:** `docs/superpowers/specs/2026-12-03-component-library-design.md`. This plan covers Goals 1–4 and the sections "The library", "A talk's copy" and "Sharing". Plan I3 (elements inside text, the PowerPoint picture, and the I1 leftovers in `docs/checks/plan-i1.md`) follows.

## Global Constraints

- **Where the library is** (my call; spec says `<data>/components`, "laid out as a talk's"): `<app folder>/library/`, where `<app folder>` is `BuildPermissions::app_folder()` (`~/.local/share/stagepack-studio` on Linux). It holds `components/<Name>.rs`, `build/<file>.wasm`, `build/index.json` exactly as a talk does, and `library.json`. A talk's own layout puts sources in `components/`, so a root named `components` would read `components/components/Chip.rs`.
- **`library.json`**: `{"format":1,"id":"<uuid v4, simple form>","imported":[tags],"starters_added":[tags]}`. Made when the library is first opened. An unreadable `library.json` is never overwritten: the library is then shown as *Your library can't be read: <path>.* and nothing in it is offered.
- **The starter set** (spec): `Kicker`, `Chip`, `Card`, `Steps`, from `fixtures/components/components/{kicker,chip,card,steps}.rs` (`include_str!`). On opening the library, each starter whose tag is in neither the library nor `starters_added` is written and its tag added to `starters_added`. A starter is never written over a file, and one you removed doesn't come back (my call: "adds only starter components the library doesn't have" read with removal in mind).
- **Building** (spec "Building in the library"): components in the library that aren't `imported` are built whenever they aren't up to date: when the library is opened, and 100 ms after a change in its `components/` (the existing `watcher::watch` and `RELOAD_DELAY`). An `imported` one is built only from its *Build* button, after the question *<Tag> came from someone else. Build its code on this computer?* (*Build* / *Cancel*); building it takes it out of `imported`. With no compiler, nothing builds and nothing complains beyond each entry's state.
- **A component's comment**: the first `///` line among the doc lines directly above `#[component]` (other attributes may sit between), without `///`, trimmed, cut to 120 characters with `…`. None if there are no such lines.
- **Origin record** (spec "A talk's copy"; my JSON): `BuildEntry` gains `#[serde(default, skip_serializing_if = "Option::is_none")] origin: Option<Origin>`, `Origin { library: String, name: String, source_hash: String }`: the library's id, the component's tag in the library, and the hash of the source copied. `INDEX_FORMAT` stays 1; older apps ignore the field.
- **Update is offered** only when a talk's index entry has `origin.library == ` this library's id, the library has that `origin.name`, and the library's source hash differs from `origin.source_hash`. Never in the show. The talk's copy is *changed* when its source's hash differs from `origin.source_hash`.
- **Exact sentences** (my wording, spec's where it has one):
  - form: *Your library has a newer <Tag>.* — with *Update* and *Show changes*; when changed, add *This talk's copy was changed since it was copied.*; when the library's build isn't up to date, add *Build it in Components… first.* and *Update* is disabled.
  - Update over a changed copy asks: *Replace this talk's changes to <Tag> with your library's?* (*Replace* / *Cancel*).
  - Add to my library, name taken: *Your library already has a <Tag>.* (*Replace* / *Keep the library's*).
  - Remove: *Remove <Tag> from your library? Talks that use it keep their own copy.* (*Remove* / *Cancel*).
  - Opening a file fails: *No program opened <file>. It's at <path>.*
  - Insert list note for a library entry not built: *Build it in Components… first.*
  - Share file refusals: *This file isn't a file of components.* / *This file of components is damaged.* / *This file of components is too large.* / *This file of components was made by a newer version of the app.*
- **Share file** (spec "Sharing"; my format and limits): a zip `<name>.spcomponents` holding `manifest.json` `{"format":1,"app_version":"<x.y.z>","components":[{"tag","file","source_hash","comment","built":bool}]}`, `components/<file>.rs` for each, `build/<file>.wasm` for each `built`, and `build/index.json`. Limits: the file at most 64 MiB, at most 64 components, each source at most 1 MiB (`MAX_SOURCE_BYTES`), each build at most 4 MiB (`MAX_MODULE_BYTES`), 128 MiB uncompressed in all, and no entry but those named here. Each `file` passes `safe_stem`, each source's `component_tag` equals its `tag`, a build whose source hash doesn't match is left out (the component then needs building). Nothing is added until you confirm; each name the library has gets *Replace* or *Keep mine* (default *Keep mine*). Everything added from a share file is `imported`.
- **Every limit and rule of today's components holds** for library and shared components (names, forbidden macros, toolkit only, 4 MiB a build, 16 MiB a talk, reserved names, the sandbox).
- **Tests never touch the real data folder**: every new path is injectable as `set_app_folder_for_test` is, and subprocess tests set `HOME`/`XDG_DATA_HOME` as `tests/support/starter.rs` does.
- Each edit changes only the bytes of what was edited in `slides.md`; files of a talk are written only at save, as pasted ones are.
- Build and test only with `scripts/cargo-safe.sh`; never `cargo fmt`; never `pkill`; never run the GUI on the real display; tests never reach the internet; no GitHub Actions; stage files by name; never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`; invented content only in fixtures; commit trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **A talk made on someone else's computer** (its copies carry another library's id, or none): it draws exactly as before, and no *Update* or *Show changes* is offered, even when your library has a component of the same name. Test in Task 4.
2. **A library component with the same tag as one of the talk's own**: the talk's own is listed and inserted, the library's isn't listed in that talk; and a talk with a *different* component in the same file name (`components/Chip.rs` holding `Badge`) refuses the insert in one sentence. Test in Task 3.
3. **A hostile or damaged share file**: a `../` or absolute entry name, an entry over its limit, a build with no source, a tag that doesn't match its source, a 65th component, a zip that isn't one, a manifest of format 2. Each is refused in its one sentence, and the library is unchanged. Test in Task 6.
4. **Undo and Redo across an *Update*,** and a save between them: the talk draws the old copy after Undo and the new after Redo, and what's saved is what's drawn, in a folder talk and a packed one. Test in Task 4.
5. **No compiler, or a data folder that can't be written**: the library lists the starters as *Needs building* (or isn't there), the Insert tab still lists the talk's own components, nothing panics. Test in Tasks 2 and 3.

---

### Task 1: The library folder, its id, the starter set, and origins in the build index

**Files:**
- Create: `crates/app/src/library/mod.rs` (`Library`, `LibraryEntry`, `LibraryFile`), `crates/app/src/library/comment.rs`
- Modify: `crates/components/src/index.rs` (`Origin`, `BuildEntry.origin`), `crates/components/src/lib.rs` (export), `crates/app/src/lib.rs` (`pub mod library`), every `BuildEntry { .. }` literal (add `origin: None`)
- Test: new `crates/app/tests/library.rs`, `crates/components/tests/index.rs` (or where `BuildIndex` is tested)

**Interfaces:**
- Produces:
  - `pub struct Origin { pub library: String, pub name: String, pub source_hash: String }` (serde, Clone, Debug, PartialEq, Eq) and `BuildEntry.origin: Option<Origin>`.
  - `pub fn component_comment(source: &str) -> Option<String>` in `library/comment.rs`.
  - `pub struct Library { root: PathBuf, id: String, .. }` with `pub fn open(root: &Path) -> Result<Library, LibraryProblem>` (creates the folder, `library.json` and the starters as Global Constraints say), `pub fn id(&self) -> &str`, `pub fn root(&self) -> &Path`, `pub fn entries(&self) -> Vec<LibraryEntry>` (by tag), `pub fn entry(&self, tag: &str) -> Option<LibraryEntry>`, `pub fn source(&self, tag: &str) -> Option<Vec<u8>>`, `pub fn build(&self, tag: &str) -> Option<Vec<u8>>` (only when up to date), `pub fn add(&self, file: LibraryFile, replace: bool, imported: bool) -> io::Result<bool>` (false when the tag is there and `replace` is false), `pub fn remove(&self, tag: &str) -> io::Result<()>`, `pub fn is_imported(&self, tag: &str) -> bool`, `pub fn mark_built_by_you(&self, tag: &str) -> io::Result<()>`.
  - `pub struct LibraryEntry { pub tag: String, pub file: String, pub comment: Option<String>, pub state: ComponentState, pub imported: bool, pub source_hash: String }`.
  - `pub struct LibraryFile { pub tag: String, pub file: String, pub source: Vec<u8>, pub build: Option<Vec<u8>> }`.
  - `pub enum LibraryProblem { Unreadable(PathBuf), Io(io::Error) }` with `Display` giving the Global Constraints' sentence for `Unreadable`.

- [ ] **Step 1: Write the failing tests** (`crates/app/tests/library.rs`, each in a `tempfile` root)
  - `a_new_library_has_an_id_and_the_starter_set`: `Library::open` on an empty root gives a 32-hex-character id, `entries()` tags `["Card","Chip","Kicker","Steps"]`, each `NeedsBuilding`, `imported == false`, and `library.json`'s `starters_added` holds the four.
  - `the_id_stays_and_a_removed_starter_stays_removed`: open, `remove("Chip")`, open again: same id, no `Chip`, `components/chip.rs` absent.
  - `a_starter_never_overwrites_a_file`: write `components/chip.rs` holding a `Badge` component before the first open: it's kept as it is, and `Chip` is not added.
  - `an_unreadable_library_json_is_left_alone`: `library.json` = `{` → `Err(Unreadable(path))`, the file still `{`.
  - `adding_respects_names_and_marks_imports`: `add(file Chip, replace=false, imported=true)` over an existing `Chip` → `Ok(false)`, unchanged; with `replace=true` → replaced, `is_imported("Chip")`; `mark_built_by_you("Chip")` clears it.
  - `the_comment_is_the_first_doc_line_above_the_component`: cases — `/// A small label.\n/// More.\n#[component]\nfn …` → `"A small label."`; doc lines then `#[allow(dead_code)]` then `#[component]` → the first line; a `///` line elsewhere in the file only → `None`; a 200-character line → 120 characters ending in `…`; each starter file gives `Some`.
  - In the index tests: an entry with `origin` round-trips; `{"tag":"A","file":"a","source_hash":"x"}` reads with `origin: None` and writes back without an `origin` key.
- [ ] **Step 2: Run to see them fail** — `scripts/cargo-safe.sh test -p stagepack-studio --test library` and `scripts/cargo-safe.sh test -p slides-components`.
- [ ] **Step 3: Implement.** The id is `uuid::Uuid::new_v4().simple()`. `entries()` reads states the way `TalkComponents::scan` does for a talk folder (reuse it over the library root; don't copy its rules). Writes go through `slides_engine::write_atomically`; the build index through `merge_into_index`.
- [ ] **Step 4: Run** the Step 2 commands, then `scripts/cargo-safe.sh test -p slides-engine` (the new field in every literal). Expected: all pass.
- [ ] **Step 5: Commit** — files by name; `I2 task 1: your library's folder, its id and starter set, and where a talk's copy came from`.

### Task 2: Building the library, and the app knowing where it is

**Files:**
- Modify: `crates/app/src/builds.rs` (`build_these`), `crates/app/src/library/mod.rs` (`LibraryWatch`), `crates/app/src/workspace_view.rs` (open the library with the app folder; `set_library_for_test`), `crates/app/src/workspace_view/starting.rs`
- Test: `crates/app/tests/library.rs`, `crates/app/tests/builds.rs`

**Interfaces:**
- Consumes: Task 1's `Library`.
- Produces:
  - `pub fn build_these(folder: &Path, compile: &Compile, tags: &[String]) -> BuildOutcome` — `build_components` limited to `tags` (`build_components` becomes `build_these` with every tag).
  - `pub fn build_library(library: &Library, compile: &Compile) -> BuildOutcome` — builds the entries that aren't up to date and aren't `imported`.
  - `pub fn build_imported(library: &Library, compile: &Compile, tag: &str) -> BuildOutcome` — builds that one and, if it built, `mark_built_by_you`.
  - `WorkspaceView` holds `library: Option<Rc<Library>>` (shared by every window, opened once from `app_folder`), and `pub fn set_library_for_test(&mut self, Library, cx)`; a library build runs in the background as talk builds do, and its end refreshes every open window's Insert list (Task 3) and library window (Task 5).
  - `LibraryWatch::start(library: Rc<Library>, on_change: impl Fn() + 'static) -> Option<LibraryWatch>` over `watcher::watch(root, ..)`.

- [ ] **Step 1: Write the failing tests**
  - `library.rs` `the_library_builds_its_own_and_not_imports` (fake compiler as `tests/builds.rs` makes one): after `add(Badge, imported=true)`, `build_library` builds the four starters and not `Badge`; `build_imported(.., "Badge")` builds it and it's no longer imported.
  - `library.rs` `a_failed_build_is_a_problem_and_the_rest_build`: a starter edited to not compile → its `Diagnostic` in `problems`, the other three built.
  - `builds.rs` `build_these_builds_only_the_tags_given`.
  - `library.rs` `a_change_in_the_library_builds_it_again` (`#[ignore = "needs the compiler bundle"]`, as the other bundle tests): open with the bundle, wait until built, rewrite `kicker.rs` with a new comment, and within 10 s its state is `UpToDate` again with the new hash.
  - `library.rs` `with_no_compiler_the_starters_wait`: `bundled_compiler()` absent (no `STUDIO_BUNDLE`, injected none) → opening the app's library leaves four `NeedsBuilding`, no panic, no problems listed.
- [ ] **Step 2: Run to see them fail** — `scripts/cargo-safe.sh test -p stagepack-studio --test library --test builds`.
- [ ] **Step 3: Implement.** Opening a window opens the library under `app_folder` only if none is open in the app; a `LibraryProblem` leaves `library: None` and is shown in the library window (Task 5), never as a panic or a dialog at start.
- [ ] **Step 4: Run** the Step 2 command, and with the bundle `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p stagepack-studio --test library -- --include-ignored`. Expected: all pass.
- [ ] **Step 5: Commit** — `I2 task 2: your library builds itself, imports only when you say`.

### Task 3: The Insert tab offers your library, and inserting copies it into the talk

**Files:**
- Modify: `crates/app/src/palette.rs` (`PaletteEntry.library`, the group, the note), `crates/app/src/document/components.rs` (`components_looked_at`, `insert_from_library`), `crates/app/src/document/clipboard.rs` (share the file-bringing rules with `bring_files`), `crates/app/src/workspace_view.rs` (`InsertComponent` for a library entry)
- Test: `crates/app/tests/ui_palette.rs`, `crates/app/tests/ui_insert.rs`, `crates/app/tests/added_files.rs`

**Interfaces:**
- Consumes: Task 1 (`Library`, `Origin`), Task 2 (`WorkspaceView.library`).
- Produces:
  - `PaletteEntry.library: bool`; the list shows the talk's own entries, then a heading *Your library* and the library's entries whose tag the talk doesn't have; a library entry that isn't up to date shows the note *Build it in Components… first.* and can't be picked.
  - `pub struct LibraryCopy { pub tag: String, pub file: String, pub source: Arc<[u8]>, pub build: Arc<[u8]>, pub origin: Origin }` and `Library::copy(&self, tag: &str) -> Option<LibraryCopy>` (only when up to date; `origin.source_hash` = the library source's hash).
  - `Document::insert_from_library(&mut self, copy: &LibraryCopy) -> Result<Vec<usize>, EditRefused>`: adds `components/<file>.rs` and `build/<file>.wasm` as pending files, enters the `BuildEntry` with `origin: Some(copy.origin)`, then inserts the tag as `insert_component` does: one history step, label `INSERT_COMPONENT`. Refused with the clipboard's `different_component(name)` sentence when the talk has a different component in that file name; refused when the tag is built in.

- [ ] **Step 1: Write the failing tests**
  - `ui_palette.rs` `the_library_is_listed_after_the_talks_own`: a talk with its own `Chip` and a library with the starters (built by a fake compiler) lists the talk's `Chip`, then *Your library*, then `Card`, `Kicker`, `Steps` — no second `Chip`.
  - `ui_palette.rs` `an_unbuilt_library_component_says_how_to_build_it`: library with nothing built → each library entry carries the note and picking does nothing.
  - `ui_insert.rs` `inserting_from_the_library_copies_it_into_the_talk`: pick `Kicker` in a folder talk → `slides.md` gains the `<Kicker>` tag (only those bytes), the slide draws it, and after Save the talk has `components/kicker.rs` equal to the library's, `build/kicker.wasm`, and an index entry whose `origin` is `{library: <id>, name: "Kicker", source_hash: <hash>}`; Undo removes the tag in one step and a save after Undo writes no Kicker files.
  - `ui_insert.rs` `inserting_into_a_packed_talk_carries_it`: the same into a packed talk, saved, reopened with no library: the Kicker still draws.
  - `ui_insert.rs` `a_different_component_in_the_same_file_refuses_the_insert` (Review Focus 2).
  - `ui_palette.rs` `with_no_library_the_talks_own_are_listed` (Review Focus 5): `library: None` → the list is the talk's own, as before.
- [ ] **Step 2: Run to see them fail** — `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_palette --test ui_insert --test added_files`.
- [ ] **Step 3: Implement.** A library entry's schema (for its default attributes) is loaded from its build the way `palette_step` loads a talk build, within the same `LOADING_BUDGET`. The file rules live in one place for pastes and library inserts.
- [ ] **Step 4: Run** the Step 2 command and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test clipboard`. Expected: all pass.
- [ ] **Step 5: Commit** — `I2 task 3: the Insert tab offers your library, and a talk gets its own copy`.

### Task 4: *Update*, *Show changes* and *Add to my library* in a component's form

**Files:**
- Modify: `crates/engine/src/files.rs` (`AddedSet::replace`, `AddedSet::replace_build`), `crates/app/src/history.rs` (`Step.files`), `crates/app/src/document/core.rs` (undo/redo apply file swaps), `crates/app/src/saving.rs` (write replaced files and entries), `crates/app/src/inspector.rs`, `crates/app/src/inspector/form.rs`, `crates/app/src/inspector/render.rs`
- Create: `crates/app/src/library/update.rs` (`UpdateOffer`, `offer`), `crates/app/src/library/diff.rs` (`line_changes`)
- Test: `crates/engine/tests/files.rs` (or where `AddedSet` is tested), new `crates/app/tests/ui_library_update.rs`, `crates/app/tests/library.rs`

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces:
  - `AddedSet::replace(&self, path: &str, bytes: Arc<[u8]>)` — the file at `path` is these bytes from now on, over the talk's own; `AddedSet::replace_build(&self, entry: BuildEntry)` — this entry wins over the talk's own for its tag. A save writes replaced files and merges replaced entries with `Unreadable::Replace`.
  - `pub struct FileSwap { pub path: String, pub before: Arc<[u8]>, pub after: Arc<[u8]> }`; a history `Step` holds `files: Vec<FileSwap>` and `entry: Option<(BuildEntry, BuildEntry)>` (before, after); Undo applies each `before`, Redo each `after`. `Document::update_from_library(&mut self, copy: &LibraryCopy) -> Result<(), EditRefused>` makes one step labelled `"Update <Tag>"` with no text change.
  - `pub struct UpdateOffer { pub tag: String, pub changed: bool, pub ready: bool }` and `pub fn offer(library: &Library, entry: &BuildEntry, talk_source: &[u8]) -> Option<UpdateOffer>` per the Global Constraints' rule.
  - `pub enum LineChange { Same(String), Gone(String), Added(String) }` and `pub fn line_changes(old: &str, new: &str) -> Option<Vec<LineChange>>` — a longest-common-subsequence diff of lines; `None` when either side has more than 4000 lines.
  - The form's message row shows the offer's sentence and buttons (ids `INSPECTOR_UPDATE_ID`, `INSPECTOR_SHOW_CHANGES_ID`, `INSPECTOR_ADD_TO_LIBRARY_ID`); *Show changes* opens a dialog listing `line_changes(talk's, library's)` in monospace with `-`/`+` marks, or *These are too long to show here.*; *Add to my library* is shown for a talk's component whose origin isn't this library.

- [ ] **Step 1: Write the failing tests**
  - `files.rs`: `a_replaced_file_is_read_over_the_talks_own` and `a_replaced_build_wins_over_the_talks_entry`.
  - `library.rs` `the_update_offer_follows_the_rule` (Review Focus 1): no origin → `None`; another library's id → `None`; same id, same hash → `None`; library source changed → `Some{changed:false, ready}`; talk source also changed → `changed:true`; library build not up to date → `ready:false`.
  - `library.rs` `line_changes_marks_what_went_and_came`: `"a\nb\nc"` vs `"a\nx\nc"` → `[Same a, Gone b, Added x, Same c]`; 4001 lines → `None`.
  - `ui_library_update.rs` `update_replaces_the_copy_and_undo_brings_it_back` (Review Focus 4): a folder talk with a Kicker copied from the library; change the library's `kicker.rs` (size 24 → 30) and build it; select the Kicker: the form says *Your library has a newer Kicker.*; *Update* → the slide draws the size-30 kicker; Undo → size 24; Redo → 30; Save → `components/kicker.rs` is the library's and the index `origin.source_hash` the new hash; `slides.md` bytes unchanged throughout.
  - `ui_library_update.rs` `the_same_in_a_packed_talk`: Update, Save, reopen without the library → the size-30 kicker.
  - `ui_library_update.rs` `a_changed_copy_asks_first`: edit the talk's `kicker.rs`, then *Update* → the question; *Cancel* changes nothing; *Replace* updates.
  - `ui_library_update.rs` `a_talk_from_another_library_is_offered_nothing` (Review Focus 1): index origin with another id → no message, no buttons; *Add to my library* is shown.
  - `ui_library_update.rs` `add_to_my_library_asks_when_the_name_is_taken`: *Add to my library* on a talk's own `Chip` with the library having `Chip` → the question; *Keep the library's* leaves it; *Replace* replaces it, `imported` per the Global Constraints (talk folder in Always build → not imported; otherwise imported).
  - `ui_library_update.rs` `nothing_is_offered_in_the_show`: the presenter and audience windows show no offer.
- [ ] **Step 2: Run to see them fail** — `scripts/cargo-safe.sh test -p slides-engine --test files` and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test library --test ui_library_update`.
- [ ] **Step 3: Implement.** Saving a folder talk writes replaced files atomically, as it writes pasted ones; repacking a packed talk takes replaced files over the packed ones (`repack_replacing_from`).
- [ ] **Step 4: Run** the Step 2 commands, then `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test clipboard --test ui_inspector --test added_files` and `scripts/cargo-safe.sh test -p slides-engine`. Expected: all pass.
- [ ] **Step 5: Commit** — `I2 task 4: a talk's copy offers Update from your library, undone like any edit`.

### Task 5: The library window

**Files:**
- Create: `crates/app/src/library/window.rs` (`open(window, cx)`, the dialog), `crates/app/src/library/opener.rs` (`Opener`)
- Modify: `crates/app/src/workspace_view.rs` (`ShowLibrary` action, *Components…* in `file_menu` after *Add-ons…*, `set_opener_for_test`), `crates/app/src/workspace_view/starting.rs` (the same action on the start screen)
- Test: new `crates/app/tests/ui_library.rs`

**Interfaces:**
- Consumes: Tasks 1, 2 (`Library`, `build_library`, `build_imported`). The window's *Export…* and *Open share file…* come in Task 6.
- Produces:
  - `pub type Opener = Arc<dyn Fn(&Path) -> io::Result<()> + Send + Sync>` and `pub fn system_opener() -> Opener`: Linux `xdg-open <path>`, Windows `cmd /C start "" <path>`, macOS `open <path>`; the path is always the library's own file, whose name passed `safe_stem`.
  - A modal dialog titled *Your components*, as the Add-ons dialog is opened (`window.open_dialog`, not stacked over another): one row per entry with its tag, comment, and state (*Built*, *Needs building*, *Out of date*, *From someone else, not built*), and per row *Open file*, *Build* (shown when not up to date; for an imported one, after the question), *Remove* (after its question). A `LibraryProblem` shows its sentence instead of rows. Row ids: `library-row-<tag>`, `library-open-<tag>`, `library-build-<tag>`, `library-remove-<tag>`.

- [ ] **Step 1: Write the failing tests** (`ui_library.rs`, library in a temp root, fake compiler, an injected opener recording paths)
  - `the_window_lists_the_library`: four starter rows with their comments and *Built* after a build.
  - `open_file_opens_the_libraries_own_file`: the opener receives `<root>/components/chip.rs`; an opener returning an error shows *No program opened chip.rs. It's at <path>.*
  - `remove_asks_and_a_talk_keeps_its_copy`: a talk with a Kicker copied from the library; *Remove* on Kicker → the question; *Cancel* keeps it; *Remove* removes its source and build; the talk still draws its Kicker.
  - `an_imported_component_is_built_only_when_asked`: an imported `Badge` shows *From someone else, not built*; *Build* asks; *Cancel* builds nothing; *Build* builds it and its row says *Built*.
  - `an_unreadable_library_says_so`: `library.json` = `{` → the window shows *Your library can't be read: <path>.*
  - `the_file_menu_opens_it`: the File menu holds *Components…*, and it opens the window, from a talk and from the start screen.
- [ ] **Step 2: Run to see them fail** — `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_library`.
- [ ] **Step 3: Implement** with `gpui_kit`'s existing dialog, buttons and list styles, as `addons/dialog.rs` does.
- [ ] **Step 4: Run** the Step 2 command and `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_addons --test ui_palette`. Expected: all pass.
- [ ] **Step 5: Commit** — `I2 task 5: Components… lists your library, opens, builds and removes`.

### Task 6: Sharing, the guide, and the record

**Files:**
- Create: `crates/app/src/library/share.rs` (`write_share`, `read_share`, `Share`, `ShareError`), `crates/app/src/library/import.rs` (the import dialog), `docs/checks/plan-i2.md`
- Modify: `crates/app/src/library/window.rs` (*Export…* with a tick per row, all ticked, then a save prompt named `components.spcomponents`; *Open share file…*), `crates/app/src/workspace_view.rs` (`ask_to_open` and `read_talk`: a path ending `.spcomponents` opens the import dialog), `crates/app/src/lib.rs` (argv), `packaging/linux/stagepack-studio-mime.xml`, `packaging/linux/stagepack-studio.desktop.in`, `packaging/windows/stagepack-studio.iss` (the `.spcomponents` association), `docs/guide/components.md` (a section *Your library*: where it is, building, inserting, *Update*, *Add to my library*, sharing), `docs/guide/features.md`, `README.md` if it lists features
- Test: new `crates/app/tests/library_share.rs`, `crates/app/tests/ui_library.rs`, the packaging tests in `crates/xtask` if they check the association files

**Interfaces:**
- Consumes: Tasks 1, 2, 5.
- Produces:
  - `pub fn write_share(library: &Library, tags: &[String], out: &Path, app_version: &str) -> io::Result<()>`.
  - `pub struct Share { pub app_version: String, pub components: Vec<SharedComponent> }`, `pub struct SharedComponent { pub file: LibraryFile, pub comment: Option<String>, pub built: bool }`.
  - `pub fn read_share(path: &Path) -> Result<Share, ShareError>`; `pub enum ShareError { NotAShare, Damaged, TooLarge, TooNew }`, `Display` = the Global Constraints' sentences.
  - `pub fn import(library: &Library, share: &Share, replace: &BTreeSet<String>) -> io::Result<Vec<String>>` — adds each component (replacing only tags in `replace`), all `imported`; returns the tags added.
  - The import dialog: one row per component with its tag, comment and *Built by version <x>* or *Not built*; *Replace* / *Keep mine* for a tag the library has; *Add to my library* and *Cancel*.

- [ ] **Step 1: Write the failing tests**
  - `library_share.rs` `a_share_round_trips`: `write_share` of `Chip` and `Card` (built) then `read_share` gives both with source, build, comment, `built: true`, and the running app's version.
  - `library_share.rs` `an_unbuilt_component_travels_as_source`.
  - `library_share.rs` `a_hostile_share_is_refused` (Review Focus 3), each case its own `assert_eq!` on the error: entry `../x.rs` → `Damaged`; `/abs.rs` → `Damaged`; a 1 MiB + 1 byte source → `TooLarge`; 65 components → `TooLarge`; a build with no source → `Damaged`; tag `Chip` whose source declares `Badge` → `Damaged`; a text file named `.spcomponents` → `NotAShare`; manifest format 2 → `TooNew`; an extra entry `notes.txt` → `Damaged`. After each, the library's `entries()` are unchanged.
  - `library_share.rs` `a_build_that_doesnt_match_its_source_is_left_out`: the component imports as needing building.
  - `library_share.rs` `importing_keeps_yours_unless_you_say_replace`: library `Chip` A, share `Chip` B and `Badge`: `import(.., replace = {})` → `Chip` is A, `Badge` added and imported; with `{"Chip"}` → `Chip` is B, imported.
  - `ui_library.rs` `export_then_open_in_another_library`: export from library 1 via the window (save prompt answered by the test hook) and open the file via *Open share file…* in library 2: the import dialog lists the components; *Cancel* adds nothing; *Add to my library* adds them, imported, and the Insert tab of a talk lists them (built ones insertable).
  - `ui_library.rs` `opening_a_share_file_from_the_open_dialog_imports`: `read_talk`/`ask_to_open` on a `.spcomponents` path opens the import dialog, not a talk.
- [ ] **Step 2: Run to see them fail** — `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test library_share --test ui_library`.
- [ ] **Step 3: Implement.** Read the zip with the same guards `engine/src/packed.rs` uses (`normalise`, entry count and sizes checked before reading, `PackLimits`-style), and the limits above. Write the guide section with every sentence true to the code; `features.md` gets one line per new thing.
- [ ] **Step 4: Run** the Step 2 command, `scripts/cargo-safe.sh test -p xtask` if it tests packaging files, and `scripts/cargo-safe.sh clippy --workspace --all-targets`. Expected: all pass, no warnings.
- [ ] **Step 5: Write `docs/checks/plan-i2.md`** in the shape of `docs/checks/plan-i1.md`: what was built, the test runs, and the owner's hand checks:
  1. first run makes the library with the starters, built;
  2. insert a Kicker from the library into a new talk, save, pack, open the `.sptx` on a second user account (or after moving the library away): it draws;
  3. change `Kicker` in the library (*Open file*), see it rebuild, see *Your library has a newer Kicker.* in the talk, *Show changes*, *Update*, Undo, Redo;
  4. export two components, open the file by double-click, import, build the imported one;
  5. Windows: the same, and *Open file* opens a `.rs` editor or says where the file is.
  Then what's left for I3.
- [ ] **Step 6: Commit** — `I2 task 6: share components as one file; the guide and the record`.
