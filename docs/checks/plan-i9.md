# Plan I9: what ran, and what to check by hand

The run was on the `plan-i9` branch, in a debug build (the final quick run is under *The full run*), on a Linux laptop under X11, on 2026-12-14. The branch hasn't been pushed or merged. **Nothing here has run on Windows, and the Windows code has never been compiled.** No test reached the internet: every page in the tests came from a test server on `127.0.0.1`.

## What was built

Plan I9 adds a live web page to a slide, the `<Web>` tag (`docs/superpowers/specs/2026-12-14-web-tag-design.md`).

- **A web view in the show's window** (Task 1). The page is drawn by the system's own engine through `wry` 0.58.2: WebKitGTK 4.1 on Linux, as a child of the show's X11 window, and WebView2 on Windows. It lives in a library of its own, `crates/web-view` (`libstagepack_web_view.so`, `stagepack_web_view.dll`), which the app loads only when a show opens its first page. The app itself never links WebKitGTK, so it starts without it, and only the page's box says it's missing. X errors from GDK are caught and logged, never fatal.
- **The engine reads `<Web>`** (Task 2). `src`, `run`, `stop`, `wait` and `poster`, with the notices of the constraints. `src` must be `http` or `https` on this computer (`localhost`, `127.0.0.1` or `[::1]`), with no `user@`. A `<Web>` is solid for the covered-text check. The inspector knows it.
- **The talk starts what serves its pages** (Task 3, `crates/app/src/live_web`). Every `run` is asked about in one question at show start, with the terminal's rules and the terminal's remembered yes, and started then. A page already up isn't started, and its `stop` isn't run. The app checks each address twice a second (any HTTP response, or any TLS record for `https`, counts as up). A service a `run` leaves behind lives until the show ends; then a `run` still going is ended (its process group on Linux, a Job object on Windows) and `stop` runs.
- **The page in the show** (Task 4). The view sits over the box when the slide and its click are showing and nothing covers it, and hides otherwise. The box shows the poster or the card with *Starting…*, the time-out sentence or the error sentence until the page answers. A click in the page gives it the keys, with a thin frame and, the first time, *Click outside the page to get the show's keys back.*; a click outside gives them back. The presenter window shows *Live on the audience screen*. A top-level navigation off this computer is refused. The page's session data lives in a scratch folder that is removed when the show ends. Quitting the app waits for the pages' ending, so `stop` runs.
- **Everywhere but the show, a picture** (Task 5). The editor, thumbnails, `picture`, PDF and PowerPoint draw the poster, or a card that says *Web page* above the address, and the exports say which slides' pages became pictures. The Slidev export writes an `iframe` for an allowed address, and bakes the rest.
- **The guides and the packaging** (Task 6). `docs/guide/features.md` and `docs/guide/writing-talks-for-ai.md` (*Live web pages*, with an example that `check` passes). The staged app folder now holds the engine library beside the program, built in the same release; its dependencies' licences are in `NOTICES.txt`.

**Internet pages are left out on purpose.** A `src` anywhere but this computer is refused, with a notice and the card. A later version could add a per-talk yes to go online, as `<Map online>` has.

## Packaging

- `package stage` builds `-p stagepack-web-view` in release, with the same flags and target folder as the app, and copies the library beside the program (`xtask::stage::built_files`). The app's shipped build looks for it only there.
- `NOTICES.txt` gathers `stagepack-web-view`'s graph too (`notices::ROOTS`): `wry`, `webkit2gtk`, `gtk`, `webview2-com` and the rest.
- **WebView2's loader.** `webview2-com-sys` 0.39.1 links `WebView2LoaderStatic.lib` for an MSVC target (`link(name = "WebView2LoaderStatic", kind = "static")`), and only a GNU target needs `WebView2Loader.dll`. The shipped Windows build is MSVC, so no `WebView2Loader.dll` is shipped. The WebView2 runtime itself comes with Windows 11 and an up-to-date Windows 10.
- **Size.** The release library is 0.7 MB on Linux. The budget (600 MB) is unchanged. The folder was last measured at 561 MB (plan E); it hasn't been staged again here.
- **No `.deb`.** The Linux package is a `.tar.zst` with `install.sh`, not a `.deb`, so there is no `Recommends:` line to add. WebKitGTK stays optional: `install.sh` doesn't ask for it, and the app runs without it. The container that builds the package (`packaging/linux/build.Dockerfile`) now installs `libwebkit2gtk-4.1-dev`, which building the library needs; that image hasn't been rebuilt here.
- Tests: `the_web_pages_engine_goes_beside_the_app` (stage), the library in the staged layout of `the_staged_app_needs_nothing_else` and in the tarball's parts (both slow, not run here), `the_installer_ships_the_helper_and_the_bundle` (windows), and `wry`, `webkit2gtk` and `webview2-com` in `every_dependency_has_its_notice`.

## The spike's hand check (Task 1)

The owner ran the gate program, `crates/app/examples/web_spike.rs`, on X11:

- **All four worked:** the page shows in the window, moves with its box, hides, and takes typing (f438758).
- Closing and reopening a page, and getting the keys back, worked with the test server up.
- **Found and fixed:** an X error (`BadWindow`, `X_ConfigureWindow`) that ended the program with the server down, now caught by a lasting GDK error trap (d0df169); then a GTK assertion (`gtk_widget_unregister_window`) from destroying the view twice, fixed by letting `wry` alone tear each page down (99601b2).
- **The soak:** at 99601b2, about an hour (3764 s) and about 270 closes of both kinds, with the server down and then up, until the owner stopped it. No crash. `BadWindow` (code 3) errors were still sent after about half the closes; each was caught and logged.

## Tests on Linux

From each task's report and the review notes:

- Task 1: `web_view` (2), the library's own tests, and clippy. Fix rounds: pages by number, calls on a closed page do nothing (unit-tested).
- Task 2: engine `web` tests (14), red first for `each_web_page_has_its_own_problem`; the inspector's labels test.
- Task 3: `live_web` 17, `live_terminal_yes` 46, `ui_live_terminal` 65, `ui_demo` 27, and four unit tests of the probe. Red first: `an_address_with_a_line_break_is_never_asked`, `a_shared_run_doesnt_stop_a_page_that_was_already_up`, `a_service_left_by_a_run_lives_until_the_end_of_the_show`.
- Task 4: `ui_web` 8 with fake surfaces, and `a_page_goes_only_to_this_computer` in the library.
- Task 5: PowerPoint, the Slidev add-on, export, `ai_tool`, `ui_inspector`, and `web_address_parity` (the three copies of the address rule agree over 20 addresses; red seen against broken copies).
- Task 6: `--test ai_tool` 51 passed, including `every_example_in_the_guide_checks_clean` and `the_guide_names_every_built_in`; the fast xtask tests (`stage`, `windows`, `xtask`) passed.

## The full run

`scripts/test-all.sh --quick` on the final code (2026-12-14, before the commit of Task 6, with Task 6's changes in place) printed:

```
clippy: ok
workspace: FAILED the first time (2 tests); ok alone: dropping_it_ends_the_thread_quickly; not shown to pass alone: no_compiler_says_so
components: FAILED the first time (1 tests); not shown to pass alone: the_cargo_file_works_with_cargo
packaging: ok
(--quick: the release timing step and the packaging tests that stage the app were skipped)
SOME STEPS FAILED (logs in target/test-all)
```

It is not a clean `all steps ok`. None of the three failures is from I9:

- `dropping_it_ends_the_thread_quickly` is a timing test that failed under load and passed when the script reran it alone.
- `no_compiler_says_so` (`ui_slides`) failed because the run was started with `STUDIO_BUNDLE` set in its environment, so the test found the compiler bundle it expects to be missing (the workspace step doesn't set it itself). The script's own rerun inherited the same environment, which is why its summary says it wasn't shown to pass alone. The controller then ran it alone without `STUDIO_BUNDLE`, and it passed. This branch doesn't touch it. The run was the builder's mistake, not the code's.
- `the_cargo_file_works_with_cargo` (`builds`) fails alone too: `cargo check --offline` can't resolve `serde = "^1"` because the only `serde` in the local cargo cache is 1.0.229, which the crates.io index, refreshed on this machine on 2026-12-14 when `wry` was downloaded, now marks as yanked. It isn't from this branch's code. It passes again once a later `serde` (1.0.230) is in the cache, which needs a download and the owner's yes.

Every other test passed, including every I9 test. The Windows run is still owed.

## The final review's fix wave

The final whole-branch review found four Important issues and two must-fix minors. Each fix has a test that failed first:

- **`check` and a `<Web>` command that can't be run (I1).** `check` now says what it says of a terminal's: `run` with the terminal's own sentence, `stop` as *The stop command …* (`Deck::web_run_problem`). Test: `check_reports_a_web_run_or_stop_that_cant_be_run` (`ai_tool`).
- **A show started while the last one's pages are ending (I2).** A new show doesn't begin its pages (check them, start its runs) until every earlier show's ending, `stop`s included, is done; its boxes say *Starting…* meanwhile, and no frame waits. Before, the old service counted as already up, and the old `stop` took it down mid-show. Test: `a_show_started_while_the_last_one_ends_waits_for_its_stop` (`ui_web`).
- **The run tree after the app dies on Unix (I3).** Each `run` and `stop` tree now has a guard: the app's own program, started again with a hidden argument (`--web-run-guard <group>`), in the tree's process group, holding a pipe from the app. When the app ends a tree itself it sends the guard away first; if the pipe closes with nothing said (a crash, an abort, SIGKILL), the guard sends TERM to the group, waits 3 s, then KILL. Being in the group keeps the group's id from being reused while the guard acts. Windows already had the Job's kill-on-close. Tests: `a_tree_is_ended_when_the_app_that_started_it_is_gone`, `a_guard_sent_away_ends_nothing`, `each_run_has_a_guard_until_the_end_of_the_show` (`live_web`).
- **The page's box after a window change (I4).** Pages are now placed in the paint of each frame, from the same letterbox the slide is drawn with, so a window that moves the slide without rescaling it has the page in place in that frame. The resize test now draws one frame only (the one the resize makes), and checks a height-only change too; it failed against the old code.
- **The Windows wording.** On Windows a missing engine says *This computer can't show web pages: the Microsoft Edge WebView2 Runtime is missing. Install it from Microsoft's WebView2 download page.*; Linux keeps the WebKitGTK sentence. Only a WebView2 failure on a computer where no WebView2 Runtime is found (`wry::webview_version` fails) is a missing engine; any other failure is shown, on every platform and in both windows, as *This computer couldn't open the web page: {reason}*. Tests: `what_a_box_says_of_a_view_that_could_not_be_made_depends_on_the_computer` (app unit test) and `only_a_missing_webview2_runtime_is_a_missing_engine` (web-view).
- **This record** no longer contradicts itself about `no_compiler_says_so`, and the guide's *Live web pages* now says that a packed or untitled talk runs its commands in a new empty folder, that tags sharing a `src` share one start with the first tag's `run`, `stop` and `wait`, and that `check` reports a `run` or `stop` that can't be run.

## Hand checks for the owner

Done: the spike's (above), and on 15 December 2026, on X11 with one show of a small talk (a test page and the drone studio), the two ticked below. The rest haven't been done:

- [ ] **Windows.** Build on the owner's PC (`scripts/test-all.ps1 -Quick`): the Job-object code in `crates/app/src/live_web` and the WebView2 path of `crates/web-view` have never been compiled. Then a page in a show through WebView2, and a `run` whose service is ended with the show.
- [x] **The drone studio, end to end.** A talk with `<Web src="http://127.0.0.1:8765/studio.html" run="make -C … up" stop="make -C … down" poster=…>`: the question, `make up`, *Starting…*, the page and its map, then `make down` when the show ends. The owner ran it and said it all worked; afterwards nothing was listening on either page's port and no server, guard or web process was left. Whether the show was ended first or the app was quit during it wasn't noted.
- [ ] **Quitting mid-show.** Quit the app while a page's show is on, then check with `ps` that `stop` ran and the server is gone.
- [ ] **Two screens.** The page on the audience screen, and *Live on the audience screen* in the presenter window.
- [x] **The keys frame.** A click in the page: the frame and the one-time hint; a click outside gives the show its keys back. Worked in the same show.
- [ ] **Without WebKitGTK.** The packaged app on a Linux without `libwebkit2gtk-4.1-0` installs and runs, and a page's box shows *This computer can't show web pages: WebKitGTK 4.1 is missing. Install it with: sudo apt install libwebkit2gtk-4.1-0*.
- [ ] **The window shrinks (I4).** In a rehearsal, make the audience window shorter while it's bound by its width (bars above and below): the live page moves with the slide at once.
- [ ] **The app killed mid-show (I3).** Present a talk whose `run` starts a server, then `kill -9` the app: within about 3 s the server is gone (`ps`), and no `--web-run-guard` process is left.
- [ ] **The package.** `scripts/package-linux.sh` (its image now installs `libwebkit2gtk-4.1-dev`), and `the_staged_app_needs_nothing_else`, which now looks for the library; neither has run.

## Left over

- `BadWindow` errors after about half the closes are caught and logged, but their source isn't found. Each close leaks a few KB (a hidden GTK window that `wry` never destroys).
- A `<Web>` that comes only from a layout or a component isn't started (it shows its card); a rotated `<Web>` is placed unrotated.
- Sub-resources of a page (pictures, scripts, fetches) aren't held to this computer; only top-level navigation is.
- A second tag with the same `src` takes the first one's `run`, `stop` and `wait` (now said in the guide, not by `check`).
- A service outside the run's process tree (`docker compose up -d`) can't be ended if the app dies: its `stop` never runs then.
- If the app dies while a `stop` is running, stops that hadn't started yet don't run. On Windows the running one is still ended with the app, at once.
- A `stop` is given 10 s. The drone studio's `make down` allows its container 30 s; in the owner's show it was done in time.
- Other minor findings: an unplaced `<Web>` becomes a 1280x720 `iframe` in the Slidev export while the app shows nothing; a `<Web>` in a sentence gets two notices; what a `stop` leaves behind is killed with no grace; `install.sh` doesn't notice a missing engine library; the question's "long" counts written lines, not wrapped ones; `swv_*` calls other than `swv_open` don't catch a panic; asking who has the keys is a round trip to X each time; the address parser and some hide rules are thinly tested.

## Fixed after the merge

Both are tested in `web_run_guard`, which plays the app with a copy of itself and kills it with SIGKILL; each scene failed first.

- **A reinstall while the app is open** (Linux). The app looked for its guard by its own file name, which Linux gives as `stagepack-studio (deleted)` once the file is replaced, so later runs went unguarded with no sign. The guard is now the running program itself (`/proc/self/exe`), whatever is at its path.
- **A `stop` running when the app dies** (Unix). Its guard now lets it finish within the 10 s a `stop` is given, counted from its start, before it sends TERM.

## The last runs

- On `plan-i9` at 91c9830, `test-all --quick` had four timed tests fail on a busy computer; all pass when rerun. One, `a_run_that_wont_end_when_asked_is_made_to`, didn't wait long enough for its process and now does (64da248). The other three are `slides-components` examples this plan doesn't touch.
- `the_cargo_file_works_with_cargo` passes again since `serde` 1.0.230 was downloaded.
- On `main` after the merge (103bca6), `test-all --quick`: **all steps ok** (clippy, workspace, components, packaging).
- With the two fixes above, the steps of `test-all --quick`: clippy, components and packaging ok; in workspace four tests failed on a busy computer and passed when rerun (`a_guest_that_loops_while_loading_is_stopped`, `any_bytes_read_or_say_why` and its named cases, `the_question_comes_when_an_online_map_is_first_on_screen_in_the_editor`).
