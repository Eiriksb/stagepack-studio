# Plan H2: what ran, and what to check by hand

The run was on the `plan-h2` branch, in a debug build, on a 16-core Linux laptop (`nproc` says 16), with Rust 1.98.0, on 2026-11-26. The branch hasn't been pushed or merged. **Nothing here has run on Windows, and no test ran a real Docker or Podman**: every test used a stand-in engine (`crates/fake-engine`), which answers the engine's command line and keeps its images and containers in a folder of its own.

## What was built

A talk can carry the recipe for a container, and its live terminals and buttons run in it.

- **The recipe.** A talk *has a container* when its folder (or its `.sptx`) holds `demo/Containerfile`, or else `demo/Dockerfile`. A talk without one behaves as G5 left it, on the host, gate and all. The `demo/` folder is at most 256 MB and 1,000 files, not counting `demo/image.tar.zst` and `demo/image.json`, and holds no links of any kind. Each refusal is one sentence, in the editor's bar and in the AI tool's `check`. A recipe's identity is a sha256 over its files, and its image is tagged `stagepack-demo:<first 16 hex>`.
- **The engine.** `docker`, then `podman`, found on the `PATH` by the existing program rules (one that comes with the talk is refused). Docker 20.10 and Podman 4.0 are the minimums. There is no Docker library: everything is the command line. In a test build the engine comes only from `demo::engine::use_for_tests`, and the `PATH` is read only when `STUDIO_REAL_ENGINE=1`.
- **The File menu.** *Prepare demo* builds the image, from a scratch copy that is checked to be the bytes that were allowed. It is the only thing that goes online, and a test pins that opening, presenting, *Try* and *Start* never run `build` or `pull`. *Pack for travel* saves the image through zstd into `demo/image.tar.zst` with `demo/image.json` beside it (a `.sptx` is rewritten with them). *Reset demo* removes the editor's container and starts a clean one. Each shows progress on the status line with *Cancel*, which kills the engine's child within a second, and is disabled with *This talk has no demo/Containerfile.* without a recipe.
- **The one question.** *Run this talk's demo?*, once for each recipe, before anything of the talk's reaches the engine: it shows the `FROM` lines, the whole recipe before a build, the size before a load, *It can use the network.* and *It sees this talk's folder as /talk.*, with *Run*, *Always for this folder* (folder talks only) and *Don't run*. A changed recipe asks again. A packed image's yes is for that exact image (a sha256 of the archive) and says *This image was built on another computer, and can't be checked against its recipe.* The yes also covers the start that follows.
- **A packed image is never trusted.** Its recipe hash must match the recipe's, or it is out of date and never loaded. The app does not hand the talk's tar to the engine: it reads the archive, checks it, and writes a fresh canonical tar into `load`, with only the recipe's tag. A load that names any other tag, or leaves the tag missing, is undone and says *The packed demo image isn't the one its recipe makes.*
- **What runs where.** The container is `run --rm -i --name stagepack-<pid>-<n> --label io.stagepack-studio=1 --security-opt no-new-privileges --mount type=bind,source=<talk>,target=/talk -w /talk --entrypoint cat <tag>`, with stdin held by the app, so that if the app dies, `cat` ends and `--rm` removes it. There are no other mounts, no `--privileged`, no `--user` and no `-p`. A folder talk sees its own folder as `/talk`, read-write, and a packed talk a scratch copy. Every live terminal is an `exec -it` into it, and a button's typed text goes into that terminal with no question of its own (`untypable` still refuses what it refuses). The show starts a fresh container as it starts and removes it as it ends; the editor keeps one while the talk is open.
- **When the demo can't run** (no engine, not prepared, refused, failed to start), a terminal with a `src` recording plays it, and one without shows a plain panel with the sentence (*This talk's demo isn't prepared yet. Choose File → Prepare demo.* and the others).
- **The guide and the example.** A section *The talk's container* in `docs/guide/writing-talks-for-ai.md`, a paragraph in `docs/guide/features.md`, a bullet in the README, and `fixtures/demo`: a talk with `demo/Containerfile` (`FROM alpine:3.20`, which installs nothing), one live `sh` terminal with a short recording, and a button typing `uname -a`. `a_real_engine_runs_the_example_demo` (ignored) builds it, runs `echo hi` in it and removes the container and the tag.

## How to try it

1. Build the app: `scripts/cargo-safe.sh build -p stagepack-studio`, and the helper: `scripts/cargo-safe.sh build -p slides-terminal-helper`, with `STUDIO_TERMINAL_HELPER=$PWD/target/debug/stagepack-terminal`.
2. Copy `fixtures/demo` to a scratch folder and open it. Choose *File → Prepare demo*, say *Run*, and wait for *The demo is prepared.* (it fetches `alpine:3.20` the first time).
3. Select the terminal and press *Start*, or press F5 and click the button on the slide: `uname -a` prints the container's Linux, not the host's.

## Tests on Linux

- `scripts/test-all.sh --quick` (2026-11-26): clippy ok (warnings as errors) and packaging ok (59 passed, 4 ignored). The workspace step had 3,154 passed, 3 failed and 68 ignored, and the components step 77 passed. So the workspace step was not clean from one end to the other: the three failures were rerun alone by the script and passed (3 passed):
  - `a_guest_that_loops_while_loading_is_stopped` (`addon_host`), a known flake: 27 passed and 1 failed in the full run, and passed alone in 0.33 s;
  - `a_component_placing_its_content_many_times_shows_a_box` (`talk_components`): 45 passed and 1 failed in the full run, on a machine that was also compiling and running other steps;
  - `draw_never_blocks_the_caller` (`slides-model`'s `draw`): 16 passed and 1 failed in the full run. It passed alone this time, so the graphics device answered.
- The tests this plan added, from the same run: `demo_recipe` 15 passed, `demo_engine` 13 passed, `ui_demo` 57 passed, `live_terminal_yes` 44 passed, `ai_tool` 31 passed (the guide's examples check clean; run alone it was also 31 passed), and `demo_real` 0 passed, 1 ignored, which is the real-engine test, skipped as meant. `fixtures/demo` checks clean in the AI tool (*No problems found.*).
- The ignored test was **never run** in this session. It must be run by the owner, as below.

## Hand checks for the owner

Each of these needs a real engine, and none has been done. Use a scratch copy of `fixtures/demo` and a scratch Docker or Podman if you can.

1. **The ignored test.** `STUDIO_REAL_ENGINE=1 scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test demo_real -- --ignored`. It builds the example, starts it, runs `echo hi`, sees `hi`, and removes the container and the image tag. Afterwards `docker ps -a` and `docker images stagepack-demo` should show nothing of it.
2. **Docker on Linux.** Open the example, *Prepare demo*, say *Run*, then *Start* the terminal and press the `uname -a` button. Present it (F5): the terminal runs inside the container (`cat /etc/os-release` says Alpine), `/talk` is the talk's folder and a file made there appears in the folder. End the show: `docker ps` shows no `stagepack-` container. Quit the app while a container runs (and kill it with a signal): the container goes away within a few seconds.
3. **Podman on Linux.** The same, with no `docker` on the `PATH`. Also *Pack for travel* and load the packed image on a computer, or after `podman rmi`, that has no such image: its layout (Podman saves and loads differently from Docker) must load, and the tag must be the recipe's.
4. **Docker Desktop on Windows.** The same steps. A talk in a folder under `C:\Users\…` must mount as `/talk`. A talk reached by a `\\?\UNC\…` path (a network share) reaches the mount verbatim and may not work: check what happens, and that nothing is run with a wrong path. A recipe's `demo/` folder holding a junction must be refused with *The demo folder holds a link, which isn't allowed. Copy the file in instead.*, since junctions are untested.
5. **Docker stopped.** Stop the engine and try each of *Prepare demo*, *Start* and the show: *Docker or Podman is installed but isn't running. Start it, then try again.* on the status line, the recording playing for a terminal with a `src`, and a plain panel for one without. With neither engine installed: *This demo needs Docker or Podman.*
6. **A cable pulled after *Pack for travel*.** Prepare and pack, then remove the image from the engine (`docker rmi stagepack-demo:…`), turn the network off, and present: the question says the image was built on another computer, with its size; say *Run*, and the image loads and runs with no network (no `pull`).
7. **Cancel against a real BuildKit.** Press *Cancel* during a slow *Prepare demo* (for example a recipe with `RUN sleep 120`). The CLI is killed within a second, but BuildKit may keep building in the daemon: check `docker images stagepack-demo` for a new tag afterwards, and that the status line says it stopped.
8. **Cancel and a killed load.** Cancel a big load: the classic Docker loader may finish a killed load after the app has removed the image, leaving a tag. Check `docker images` afterwards.
9. **Rewriting a `.sptx` in place.** With a packed talk open, *Pack for travel* rewrites the file; the editor's "changed outside" bar might come up for the app's own write. Check it doesn't, or does only once.
10. **Over the limits.** A `demo/` folder with a link, with 1,001 files, and over 256 MB: each gives its sentence, in the bar and in `check`. A packed image made from an older recipe says *The packed demo image was made from an older recipe. Prepare demo and Pack for travel again.* and is never loaded.
11. **A hostile packed image.** A `.sptx` whose `demo/image.tar.zst` names another tag (for example `alpine:latest`), holds links or is not a tar: it is refused and no tag of yours is changed.

## Owner items

- The container's network is the engine's default, which is on: a recipe can't ask for less or more. The question says so.
- A talk folder whose path holds a comma, a double quote or a line break can't run a demo (the mount would be misread), and says so.
- A packed image can't be checked against its recipe: the yes is for those exact bytes, on trust.
- The 30 second wait for a container to be running can stretch to about 40 seconds.
- Deferred small items from the reviews, for the final review to weigh: the show starting while the editor's container waits for its yes can leave the editor's slot waiting; a fresh index writes the short ref name `<hex16>` where Podman names an OCI-shaped load from it; a repeated *Prepare demo* rehashes up to 256 MB each time.

## The final review

