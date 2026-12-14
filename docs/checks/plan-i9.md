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
- `no_compiler_says_so` (`ui_slides`) failed because the run was started with `STUDIO_BUNDLE` set in its environment, so the test found the compiler bundle it expects to be missing (the workspace step doesn't set it itself). Run alone without it, it passes; with `STUDIO_BUNDLE` set it fails. This branch doesn't touch it. The run was the builder's mistake, not the code's.
- `the_cargo_file_works_with_cargo` (`builds`) fails alone too: `cargo check --offline` can't resolve `serde = "^1"` because the only `serde` in the local cargo cache is 1.0.229, which the crates.io index, refreshed on this machine on 2026-12-14 when `wry` was downloaded, now marks as yanked. It isn't from this branch's code. It passes again once a later `serde` (1.0.230) is in the cache, which needs a download and the owner's yes.

Every other test passed, including every I9 test. The Windows run is still owed.

## Hand checks for the owner

Done: the spike's (above). None of these has been done:

- [ ] **Windows.** Build on the owner's PC (`scripts/test-all.ps1 -Quick`): the Job-object code in `crates/app/src/live_web` and the WebView2 path of `crates/web-view` have never been compiled. Then a page in a show through WebView2, and a `run` whose service is ended with the show.
- [ ] **The drone studio, end to end.** A talk with `<Web src="http://127.0.0.1:8765/studio.html" run="make -C … up" stop="make -C … down" poster=…>`: the question, `make up`, *Starting…*, the page and its map, then `make down` when the show ends.
- [ ] **Quitting mid-show.** Quit the app while a page's show is on, then check with `ps` that `stop` ran and the server is gone.
- [ ] **Two screens.** The page on the audience screen, and *Live on the audience screen* in the presenter window.
- [ ] **The keys frame.** A click in the page: the frame and the one-time hint; a click outside gives the show its keys back.
- [ ] **Without WebKitGTK.** The packaged app on a Linux without `libwebkit2gtk-4.1-0` installs and runs, and a page's box shows *This computer can't show web pages: WebKitGTK 4.1 is missing. Install it with: sudo apt install libwebkit2gtk-4.1-0*.
- [ ] **The package.** `scripts/package-linux.sh` (its image now installs `libwebkit2gtk-4.1-dev`), and `the_staged_app_needs_nothing_else`, which now looks for the library; neither has run.

## Left over

- On Windows, a missing WebView2 shows the WebKitGTK sentence.
- `BadWindow` errors after about half the closes are caught and logged, but their source isn't found. Each close leaks a few KB (a hidden GTK window that `wry` never destroys).
- A `<Web>` that comes only from a layout or a component isn't started (it shows its card); a rotated `<Web>` is placed unrotated.
- Sub-resources of a page (pictures, scripts, fetches) aren't held to this computer; only top-level navigation is.
- A second tag with the same `src` quietly takes the first one's `run`, `stop` and `wait`.
- The minor findings of each task's review are in the ledger.
