# Plan H2: The talk's container — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A talk that holds `demo/Containerfile` runs every live terminal and every button's typed text inside one container of its own, driven through Docker or Podman. The container is built on *Prepare demo*, can be packed into the talk on *Pack for travel*, needs one yes, and is fresh for each show.

**Architecture:**
- **A new module, `crates/app/src/demo/`.** It has five files:
  - `recipe.rs`: the `demo/` folder, its hash and its limits;
  - `engine.rs`: finding Docker or Podman and running its command line;
  - `ask.rs`: the one question;
  - `jobs.rs`: *Prepare demo*, *Pack for travel* and loading, as background jobs with *Cancel*;
  - `container.rs`: a running container and the `exec` argv for a terminal.
- **Starting a terminal.** The live terminal keeps the helper and its pseudo-terminal. For a talk with a container, `permit` builds a `StartSpec` whose program is the engine and whose args are `exec -it … <name> <words>`, instead of resolving the words on the host.
- **The tests never touch a real engine.** They use a stand-in engine, a tiny binary crate `crates/fake-engine` that logs its argv and acts out each subcommand on the host.

**Tech Stack:**
- Rust 1.98;
- GPUI through gpui-kit 0.9.0;
- the live terminal (G5) and its `stagepack-terminal` helper;
- `sha2` (present already);
- `ruzstd`, exactly pinned at its current release. It is pure Rust, compresses and decompresses, and needs a NOTICES entry.

**Spec:** `docs/superpowers/specs/2026-11-25-live-demos-design.md`, project 2 ("The talk's container"), with its "Constraints" (the network rule and the yes gate) and "What's left to the builder" (engine versions, cancelling a stuck build).

## Global Constraints

- **The recipe.**
  - A talk *has a container* when its folder holds `demo/Containerfile`, or else `demo/Dockerfile`. If both exist, `Containerfile` wins.
  - Only a folder talk or a packed (`.sptx`) talk can have one. An untitled talk has no `demo/`.
  - A talk without a recipe keeps G5's behaviour on the host, gate and all, unchanged.
- **The `demo/` folder's limits**, not counting `demo/image.tar.zst` and `demo/image.json`:
  - at most 256 MB and 1,000 files;
  - no links of any kind.

  The refusals, one sentence each:
  - *The demo folder is over 256 MB, not counting its packed image.*
  - *The demo folder has over 1,000 files.*
  - *The demo folder holds a link, which isn't allowed. Copy the file in instead.*
- **The recipe hash.**
  - It is a sha256 over the recipe's files in sorted order of their `/`-separated paths relative to `demo/`. For each file it takes the path bytes, a 0 byte, the length as a u64 little-endian, then the bytes.
  - The image's tag is `stagepack-demo:<first 16 hex of the hash>`.
  - The remembered yes is keyed by the talk's canonical folder and the full 64-hex hash.
- **Engines.**
  - The app looks for `docker`, then `podman`, on the `PATH`, through the existing `resolve_program` rules. A program that comes with the talk is refused as today.
  - The minimums (my call) are Docker 20.10 and Podman 4.0, read with `version --format {{.Server.Version}}` and `version --format {{.Version}}` respectively.
  - The sentences:
    - *This demo needs Docker or Podman.* (none found, from the spec)
    - *Docker or Podman is installed but isn't running. Start it, then try again.*
    - *This demo needs Docker 20.10 or Podman 4.0 or newer.*
  - There is no Docker API library; everything goes through the command line.
- **Under `test-hooks`, the engine comes only from `demo::engine::use_for_tests(path)`, and never from the `PATH`.** The one exception is the ignored test `a_real_engine_runs_the_example_demo`, which reads the `PATH` only when `STUDIO_REAL_ENGINE=1` is set.
- **The exact command lines.** `<e>` is the engine's resolved path.
  - *Build:* `<e> build -f <Containerfile|Dockerfile> -t <tag> <context>`. `<context>` is a scratch copy of the recipe's files, without the packed image.
  - *Ready check:* `<e> image inspect --format {{.Id}} <tag>`. Exit 0 means the image is ready.
  - *Save:* `<e> save <tag>`. Its stdout is compressed with zstd to `demo/image.tar.zst.part`, then renamed to `demo/image.tar.zst`. Then `demo/image.json` is written as `{"recipe":"<64 hex>","bytes":<compressed length>}`. Unknown fields are refused.
  - *Load:* `demo/image.tar.zst` is decompressed into the stdin of `<e> load`, then the ready check is run. If the tag isn't there afterwards: *The packed demo image isn't the one its recipe makes.*
  - *Start:* `<e> run --rm -i --name stagepack-<pid>-<n> --label io.stagepack-studio=1 --security-opt no-new-privileges --mount type=bind,source=<talk>,target=/talk -w /talk --entrypoint cat <tag>`. It runs as a child of the app with stdin piped and held open. When the app ends, even by crashing, `cat` sees end of input, the container stops, and `--rm` removes it. Nothing else cleans up after a crash.
    - The container is ready when `<e> inspect -f {{.State.Running}} <name>` prints `true`, within 30 s.
    - If `cat` is missing, or it isn't ready by then: *This demo's image can't be kept running: it needs `cat`. Base it on an image with a shell.*
  - *A terminal:* `<e> exec -it -w /talk -e TERM=xterm-256color -e COLUMNS=<c> -e LINES=<r> <name> <word>…`. The words are the `<Terminal run>` words, split as today. They are not resolved on the host. The `unrunnable` checks on words still refuse.
  - *Remove:* close the `cat` child's stdin, then `<e> rm -f <name>`, and wait at most 10 s.
- **There are no other mounts, no `--privileged`, no `--user`, and no `-p`.** A recipe can't ask for more. The container's network is the engine's default, which is on.
- **`/talk`.**
  - For a folder talk, it is the folder itself, read-write.
  - For a packed talk, it is a scratch copy of the talk's files, unpacked when the container starts and removed with it.
- **The yes.**
  - It is one question per recipe hash, asked before anything of the talk's reaches the engine: before the first build, the first load or the first start, whichever comes first.
  - The title is *Run this talk's demo?*.
  - It shows:
    - the `FROM` line(s);
    - before a build, the whole recipe text, scrollable;
    - before a load, the packed image's size, in the existing `progress_words` style;
    - the sentences *It can use the network.* and *It sees this talk's folder as /talk.*
  - The answers are *Run*, *Always for this folder* (folder talks only) and *Don't run*, which is the default.
  - A changed recipe means a new hash, so it asks again.
  - Commands and typed text inside an allowed container are never asked about one by one. `untypable` still refuses what it refuses.
- **Lifetimes.**
  - *The show:* starting the show (Present or Rehearse) starts a fresh container in the background, so the first command doesn't wait. Ending the show removes it. The editor's container, if any, is left as it is.
  - *The editor:* a container starts on the first *Try* or *Start* of a terminal and is kept while the talk is open. *Reset demo* removes it and starts a clean one. Closing the talk or window removes it, through the same paths that end live terminals today: `end_all`, window closed, and `Drop`.
  - There is at most one editor container and one show container per open talk. My call: the spec's "one container per open talk" is read as one at a time for each, since a fresh show beside a kept editor container needs two.
- **When the demo can't run** (no engine, not prepared, refused, or failed to start), a terminal with a `src` shows its recording, as G5 does. Otherwise it shows a plain panel with the sentence. *Not prepared* is *This talk's demo isn't prepared yet. Choose File → Prepare demo.*
- **The network rule.** The app itself still opens no connection. The engine goes online only on the *Prepare demo* click, through `build`. Opening a talk, presenting, *Try*, *Pack for travel* and loading never run `build` or `pull`. A test pins this with the stand-in engine's log.
- **The packed image.**
  - `demo/image.tar.zst` may be at most 4 GB (`MAX_LARGE_FILE`). It is a large kind: stored, not deflated, in a `.sptx`. Refusal: *The packed demo image is over 4 GB.*
  - A packed image whose `image.json` recipe hash differs from the recipe's is *out of date*. The editor's bar and the AI tool's `check` say *The packed demo image was made from an older recipe. Prepare demo and Pack for travel again.* An out-of-date image is never loaded.
- **The File menu** gains *Prepare demo*, *Pack for travel* and *Reset demo*. Without a recipe, each is disabled with *This talk has no demo/Containerfile.*. While a job runs, the status line shows its progress, and *Cancel* stops it within 1 s by killing the engine's child process (never `pkill`). A cancelled build or save leaves no `*.part` file and no new tag.
- **Rules:**
  - No real decks, clients or organisations in commits or docs.
  - Stage by name, never `git add -A`, and never stage `docs/superpowers/plans/2026-11-09-roadmap.md`, `.superpowers/`, `.claude/` or `target/`.
  - Use `scripts/cargo-safe.sh` for cargo. Never `cargo fmt`, never `pkill` in any form, and never run the GUI on the real display.
  - Never touch `~/.local/share/stagepack-studio`, `~/.cache/stagepack-studio`, `~/Documents`, or the real `~/.local/bin` or `~/.local/lib`.
  - No test runs the real `docker` or `podman`, except the ignored opt-in one.
  - No GitHub Actions.
  - The commit trailer is `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **A hostile recipe or talk.** This covers:
   - a link in `demo/` pointing at `~/.ssh`;
   - a terminal word with a hidden character;
   - a talk that names its own `docker`;
   - an `image.json` that lies about its hash.

   Each is refused before the engine sees anything of the talk's. Tasks 1 and 3 pin this.
2. **The engine is installed but stopped, or too old,** as on a conference laptop where Docker Desktop isn't started. The presenter gets the right one of the three sentences, and a terminal with a recording shows it instead of hanging. Tasks 2 and 5 pin this.
3. **Cancel or a crash in the middle.** Cancel during a build, save or load leaves no `.part` file and no half-made state. An app that dies leaves no container running, because of `cat` and `--rm`. Tasks 4 and 5 pin this, the crash with the stand-in engine killing its `cat` child.
4. **Rehearsing twice.** The second show's container doesn't see files the first one wrote outside `/talk`, and the editor's container isn't removed by ending a show. Task 5 pins this.
5. **A packed talk.** Its `/talk` is a scratch copy, so a demo writing files never changes the `.sptx`. Saving it again keeps `demo/`, and the 4 GB image opens. Tasks 1 and 5 pin this.

---

### Task 1: The recipe, its hash and its place in the talk

**Files:**
- Create: `crates/app/src/demo/mod.rs` and `crates/app/src/demo/recipe.rs`. Add `pub mod demo;` to `crates/app/src/lib.rs`.
- Modify: `crates/engine/src/packed.rs`. Add `"demo"` to `PACKED_FOLDERS`.
- Modify: `crates/engine/src/files.rs`. `is_large_kind` also accepts exactly `demo/image.tar.zst`.
- Modify: `crates/app/src/ai_tool/check.rs`. Add the out-of-date line and the recipe's limit refusals to `talk_problems`.
- Test: `crates/app/tests/demo_recipe.rs`; `crates/engine/tests/packed.rs`, or the existing packed test file.

**Interfaces:**
- Produces:
  - `demo::recipe::Recipe { file: PathBuf, text: String, from: Vec<String>, hash: [u8; 32] }`;
  - `Recipe::find(files_root: &Path) -> Result<Option<Recipe>, String>`, where `Ok(None)` means the talk has no recipe;
  - `Recipe::tag(&self) -> String`;
  - `Recipe::hex(&self) -> String`;
  - `Recipe::copy_context(&self, to: &Path, stop: &AtomicBool) -> Result<(), String>`;
  - `demo::recipe::Packed { recipe: String, bytes: u64 }`;
  - `Packed::read(files_root) -> Result<Option<Packed>, String>`;
  - `demo::recipe::image_state(&Recipe, Option<&Packed>) -> ImageFile { None, Current, OutOfDate }`;
  - the exact sentences as `pub const`s;
  - `demo::recipe::OUT_OF_DATE`.

- [ ] **Step 1: Write the failing tests:**
  - `a_talk_without_demo_has_no_recipe`;
  - `containerfile_wins_over_dockerfile`;
  - `the_hash_is_stable_and_ignores_the_packed_image` (adding `image.tar.zst` or `image.json` leaves the hash unchanged; changing a byte of any other file changes it);
  - `from_lines_are_read` (two `FROM` lines in a multi-stage recipe, in order; `from` is case-insensitive and ignores leading spaces);
  - `a_link_in_demo_is_refused` (a symlink, and on Windows a junction where the test can make one);
  - `over_256_mb_or_1000_files_is_refused`;
  - `the_context_copy_leaves_out_the_image`;
  - `an_image_json_with_unknown_fields_is_refused`;
  - `a_packed_image_from_an_older_recipe_is_out_of_date`;
  - `check_says_the_packed_image_is_out_of_date`;
  - in the engine crate:
    - `a_packed_talk_keeps_its_demo_folder` (pack, then unpack, then `demo/Containerfile` is there);
    - `a_4_gb_packed_image_is_a_large_kind` (`is_large_kind("demo/image.tar.zst")` is true, `demo/other.zst` is false, and it is stored).
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test demo_recipe` and `scripts/cargo-safe.sh test -p slides-engine --test packed`. Expected: both fail.
- [ ] **Step 3:** Implement. Walk `demo/` with `symlink_metadata`, never following links. Count bytes while hashing, and stop at the limit.
- [ ] **Step 4:** Run the tests again. Expected: they pass. Also run `clippy --workspace --all-targets -- -D warnings`. Expected: clean.
- [ ] **Step 5:** Commit.

### Task 2: Finding the engine, and the stand-in engine

**Files:**
- Create: `crates/fake-engine/` (`publish = false`, a binary named `fake-engine`), and add it to the workspace members.
- Create: `crates/app/src/demo/engine.rs`.
- Create: `crates/app/tests/support/engine.rs`. It holds `fake_engine() -> PathBuf`, built the way `support/helper.rs` builds the terminal helper.
- Test: `crates/app/tests/demo_engine.rs`.

**Interfaces:**
- Produces:
  - `demo::engine::Engine { path: PathBuf, kind: EngineKind { Docker, Podman }, version: String }`;
  - `demo::engine::find() -> Result<Engine, String>`;
  - `find_with_path(path_var: Option<&OsStr>) -> Result<Engine, String>`;
  - `Engine::command(&self, args: &[&str]) -> std::process::Command`, with stdin, stdout and stderr set by the caller. It runs with `cwd` set to the temp dir;
  - `Engine::run_to_end(&self, args, stop: &AtomicBool, limit: Duration) -> Result<Output, String>`, which kills the child on stop or at the limit;
  - `#[cfg(feature = "test-hooks")] demo::engine::use_for_tests(Option<PathBuf>)`.
- **The stand-in engine's behaviour.** It appends each argv as one JSON line to `$FAKE_ENGINE_LOG`, then acts:
  - `version` prints `$FAKE_ENGINE_VERSION`, or `29.0.0` by default. With `$FAKE_ENGINE_DOWN` set, it fails with a "Cannot connect to the Docker daemon" message;
  - `build` and `load` record the tag in `$FAKE_ENGINE_STATE/images`. `build` sleeps `$FAKE_ENGINE_BUILD_MS`, so cancel can be tested;
  - `image inspect` exits 0 only for a recorded tag;
  - `save` writes a few KB of bytes derived from the tag;
  - `run` waits on stdin, like `cat`, and records `running/<name>`;
  - `inspect -f` prints whether that file exists;
  - `exec` runs the remaining words as a program on the host, word for word with no shell, in `$FAKE_ENGINE_TALK`, which stands in for the mount;
  - `rm -f` removes the record.

- [ ] **Step 1: Write the failing tests:**
  - `docker_is_found_before_podman`;
  - `podman_is_used_without_docker`;
  - `no_engine_says_this_demo_needs_docker_or_podman`;
  - `a_stopped_engine_says_start_it`;
  - `an_old_engine_says_which_versions` (19.03 and Podman 3.4 are refused; 20.10.0 and 4.0.0 are accepted);
  - `an_engine_inside_the_talk_is_refused`;
  - `a_test_build_never_finds_the_real_engine` (with the hook unset, `find()` under `test-hooks` is `Err` even though `PATH` holds a `docker`);
  - `run_to_end_stops_within_a_second_on_cancel`.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test demo_engine`. Expected: it fails.
- [ ] **Step 3:** Implement. Parse versions as numbers; `20.10.24+dfsg` reads as 20.10.24.
- [ ] **Step 4:** Run the tests again. Expected: they pass. Clippy must be clean.
- [ ] **Step 5:** Commit.

### Task 3: The one question

**Files:**
- Create: `crates/app/src/demo/ask.rs`.
- Modify: `crates/app/src/live_terminal/permission.rs`:
  - `Stored` gains `containers: Vec<{folder, recipe}>`, with `#[serde(default)]`;
  - `RunPermissions` gains `always_container(&TalkFolder, &str) -> bool` and `remember_container(&TalkFolder, &str) -> io::Result<()>`;
  - `SessionYes` gains `container_allowed`, `allow_container`, `refuse_container` and the `*_for_tests` forms, keyed by the hex hash.
- Modify: `crates/app/src/workspace_view.rs`. Add `ask_for_demo` and `demo_answered`, in the style of `ask_to_run` and `run_answered`.
- Test: `crates/app/tests/ui_demo.rs`, the first tests of this file; `crates/app/tests/live_terminal_yes.rs`.

**Interfaces:**
- Produces:
  - `demo::ask::DemoQuestion { recipe: Recipe, packed_bytes: Option<u64>, folder: Option<PathBuf>, before: Before { Build, Load, Start } }`;
  - `demo::ask::ask_demo(window, cx, DemoQuestion, answer: impl Fn(RunAnswer, &mut Window, &mut App)) -> bool`;
  - the element ids `DEMO_ASK_ID`, `DEMO_YES_ID`, `DEMO_ALWAYS_ID`, `DEMO_NO_ID` and `DEMO_RECIPE_ID` (the scrollable recipe);
  - `demo::may_use(talk: &TalkPlace, recipe: &Recipe, session: &SessionYes, remembered: &RunPermissions) -> Decision`.

- [ ] **Step 1: Write the failing tests:**
  - `the_question_shows_from_and_the_recipe_before_a_build`;
  - `the_question_shows_the_size_before_a_load`;
  - `dont_run_is_the_default_and_nothing_reaches_the_engine` (the stand-in engine's log is empty after *Don't run*, and after Escape);
  - `always_is_offered_for_a_folder_only` (it is offered for a folder talk, and absent for a packed one);
  - `always_is_remembered_by_folder_and_hash` (the yes survives a new window; changing one byte of the recipe asks again);
  - `a_yes_for_the_demo_never_covers_a_host_command` (a talk without a recipe still asks G5's question);
  - `stored_permissions_from_before_h2_still_load` (a file without `containers` loads, and keeps its `always_run` entries after `remember_container`).
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_demo --test live_terminal_yes`. Expected: the new tests fail.
- [ ] **Step 3:** Implement. Reuse `ask.rs`'s dialog look and its "returns false while another dialog is open" rule.
- [ ] **Step 4:** Run the tests again, plus `ui_live_terminal`. Expected: they pass. Clippy must be clean.
- [ ] **Step 5:** Commit.

### Task 4: Prepare demo, Pack for travel, and loading

**Files:**
- Create: `crates/app/src/demo/jobs.rs`.
- Modify: `crates/app/src/workspace_view.rs`:
  - the actions `PrepareDemo`, `PackDemo` and `ResetDemo`;
  - `file_menu` items, disabled with the sentence when there's no recipe;
  - a bar like `build_bar`, offering *Prepare demo* when the talk has a recipe and its image isn't ready, or saying `OUT_OF_DATE`.
- Modify: `crates/app/Cargo.toml`, adding `ruzstd`, exactly pinned. Modify `crates/xtask/src/notices*` if the walk doesn't pick it up.
- Test: `crates/app/tests/ui_demo.rs`.

**Interfaces:**
- Consumes: `Recipe` (Task 1), `Engine` (Task 2), `ask_for_demo` (Task 3), and `start_progress`/`end_progress`/`Meter` (existing).
- Produces:
  - `demo::jobs::prepare(engine: &Engine, recipe: &Recipe, meter: &Meter) -> Result<(), String>` (build);
  - `pack(engine, recipe, files_root: &Path, meter) -> Result<Packed, String>` (save, compress, write `image.json`);
  - `load(engine, recipe, files_root, meter) -> Result<(), String>`;
  - `ready(engine, recipe) -> bool`;
  - `ensure_image(engine, recipe, files_root, meter) -> Result<(), String>`. It is ready, or else it loads a current packed image, or else it errs with the *not prepared* sentence. It never builds.
- **The build error** is *The demo couldn't be prepared: <the engine's last non-empty output line, at most 200 characters>.*
- **Progress.** The build shows the engine's latest output line on the status line. Save and load show bytes.
- **Pack for travel on a packed talk** writes into the `.sptx` through the existing repack path (`repack_with_slides_from` with `extra`). On a folder talk it writes into `demo/`.

- [ ] **Step 1: Write the failing tests:**
  - `prepare_builds_after_the_yes_with_the_exact_argv`;
  - `prepare_is_the_only_thing_that_builds` (the network rule: opening, presenting, *Try* and *Pack for travel* never log `build` or `pull`);
  - `cancel_during_a_build_stops_within_a_second`;
  - `pack_writes_the_image_and_its_hash` (the decompressed `image.tar.zst` equals the stand-in engine's `save` bytes, and `image.json`'s `bytes` equals the file's length);
  - `cancel_during_pack_leaves_no_part_file`;
  - `a_current_packed_image_is_loaded_instead_of_built`;
  - `an_out_of_date_packed_image_is_never_loaded` (the bar says `OUT_OF_DATE`, and the log has no `load`);
  - `a_load_that_doesnt_make_the_tag_is_refused`;
  - `the_menu_items_are_disabled_without_a_recipe`;
  - `pack_for_travel_on_a_packed_talk_keeps_it_openable`.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_demo`. Expected: the new tests fail.
- [ ] **Step 3:** Implement. Stream through `ruzstd` (save stdout into the encoder into the file, and the file into the decoder into load's stdin), and never hold the image in memory.
- [ ] **Step 4:** Run the tests again, then `scripts/cargo-safe.sh test -p xtask --test xtask`. Expected: they pass, and `every_dependency_has_its_notice` passes. Clippy must be clean.
- [ ] **Step 5:** Commit.

### Task 5: Running inside the container

**Files:**
- Create: `crates/app/src/demo/container.rs`.
- Modify: `crates/app/src/live_terminal/permission.rs`. `permit` and `start_after_yes` take the talk's container, if it has one, and build the `exec` `StartSpec`. This stays the one place a program is started.
- Modify: `crates/app/src/workspace_view/running.rs` (`start_live`, `live_step`, `button_next`, `end_live`, `end_live_with_window`, `Drop`), `workspace_view.rs` (`present`) and `present_view.rs` (`Presentation::end`, only if `end_live` doesn't already cover it).
- Test: `crates/app/tests/ui_demo.rs`; `crates/app/tests/ui_live_terminal.rs`.

**Interfaces:**
- Consumes: Tasks 1 to 4.
- Produces:
  - `demo::container::Container`, which owns the `run` child and the scratch `/talk` copy for a packed talk;
  - `Container::start(engine: &Engine, recipe: &Recipe, talk: &TalkPlace, stop: &AtomicBool) -> Result<Container, String>`;
  - `Container::exec_spec(&self, words: &[String], size: (u16, u16)) -> StartSpec`;
  - `Container::remove(self) -> Result<(), String>`, also called from `Drop`;
  - `demo::Demos { editor: Option<Container>, show: Option<Container> }`, held by `WorkspaceView`;
  - `Demos::reset_editor` and `Demos::end_show`.
- **Waiting.** While the show's container is starting, a terminal on screen shows *Starting the demo…* and starts as soon as it's ready. If the start fails, the terminal falls back as the constraints say.

- [ ] **Step 1: Write the failing tests:**
  - `a_terminal_in_a_talk_with_a_container_runs_by_exec` (the exact argv; G5's question isn't asked; the output reaches the terminal through the stand-in engine);
  - `a_button_types_into_the_container_terminal_without_asking`, while `untypable` text is still refused;
  - `a_hidden_character_in_a_terminal_word_is_refused_before_exec`;
  - `the_show_starts_its_container_as_it_starts` (the `run` is logged before any slide with a terminal is shown);
  - `ending_the_show_removes_its_container_and_keeps_the_editors`;
  - `rehearsing_twice_gives_two_fresh_containers` (two different names, the first one removed);
  - `reset_demo_starts_a_clean_editor_container`;
  - `closing_the_window_removes_every_container`;
  - `the_app_dying_leaves_nothing_running` (dropping the `run` child's stdin ends the stand-in engine's `run`);
  - `a_packed_talk_runs_on_a_scratch_copy` (a file the demo writes in `/talk` isn't in the `.sptx`, and the scratch copy is gone after the show);
  - `no_engine_shows_the_recording_or_the_sentence`;
  - `not_prepared_says_choose_prepare_demo`;
  - `an_image_without_cat_says_so`;
  - `a_talk_without_a_recipe_still_runs_on_the_host` (G5's question is unchanged, and no engine is logged);
  - `keep_as_recording_works_in_a_container` (the G5 *Keep* button keeps the container terminal's recording, as on the host).
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ui_demo --test ui_live_terminal`. Expected: the new tests fail.
- [ ] **Step 3:** Implement. Start containers in `cx.background_spawn`, and never wait on the engine on the UI thread. `remove` runs in the background too, except in `Drop`, where it only closes stdin and starts `rm -f` without waiting.
- [ ] **Step 4:** Run the tests again, then the whole app suite: `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks`. Expected: it passes. Clippy must be clean.
- [ ] **Step 5:** Commit.

### Task 6: The guide, the example and the record

**Files:**
- Create: `fixtures/demo/`, a small talk with `demo/Containerfile` (`FROM alpine:3.20`, which installs nothing), one live terminal running `sh`, and a button typing `uname -a`.
- Create: `crates/app/tests/demo_real.rs`, holding `#[ignore] a_real_engine_runs_the_example_demo` (`STUDIO_REAL_ENGINE=1`). It builds, starts, execs `echo hi`, sees `hi`, and removes the container. The owner runs it by hand: `STUDIO_REAL_ENGINE=1 scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test demo_real -- --ignored`.
- Modify: `docs/guide/writing-talks-for-ai.md`, `docs/guide/features.md` and `README.md` (one line). They cover the `demo/` folder, the three menu items, the question, what runs where, and the fallback.
- Create: `docs/checks/plan-h2.md`, in plan-h1's shape. It covers:
  - what was built;
  - the test counts from the commands' own output;
  - the hand checks:
    - Docker on Linux;
    - Podman on Linux;
    - Docker Desktop on Windows;
    - Docker stopped;
    - a cable pulled after *Pack for travel*;
    - the ignored test;
  - "## The final review", left for the controller.

- [ ] **Step 1:** Write the fixture and the ignored test. The ignored test compiles, and is skipped by a normal run.
- [ ] **Step 2:** Write the guide, the README line and the record. Run `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test ai_tool`, since the guide is tested. Expected: it passes.
- [ ] **Step 3:** Run `scripts/test-all.sh --quick`. Expected: clean, or only the known flakes, each rerun alone.
- [ ] **Step 4:** Commit.
