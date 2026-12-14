# Plan I9: a live web page on a slide — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A placed `<Web src run stop wait poster>` tag. During a show it puts a real, interactive browser view in its box, after starting what serves the page. Everywhere else it is a picture.

**Architecture:**
- The engine reads the tag into a `WebOn` on the layer, with a still (the poster, or a card naming the address) for every picture path.
- The app adds two modules:
  - `web_view`: one small wrapper over `wry` that parents a system web view (WebKitGTK on X11, WebView2 on Windows) to the show's window;
  - `live_web`: asks once at show start, starts and ends `run`/`stop`, and waits for the page.
- The audience view places, hides and focuses each page through a `WebSurface` trait, so tests drive a fake.

**Tech Stack:** Rust; gpui-kit 0.9 (`gpui-fast`); `wry`, the one new dependency, which needs the owner's yes to download; WebKitGTK 4.1 (dev packages installed); WebView2 on Windows.

**Spec:** `docs/superpowers/specs/2026-12-14-web-tag-design.md`

## Global Constraints

### Tooling and repository

- Build and test only with `scripts/cargo-safe.sh`. Never run `cargo fmt`, `pkill`, docker, `git stash`, `git reset` or `git restore`.
- Never run the GUI on the real display. Any visual check is a hand check for the owner.
- Tests never reach the internet. Pages in tests come from `crates/app/tests/support/server.rs` (`Server::start`) on `127.0.0.1`.
- Downloading `wry` and its dependencies needs the owner's explicit yes, given before Task 1 starts. Add no other new crate without the same yes.
- Stage files by name. Never stage:
  - `docs/superpowers/plans/2026-11-09-roadmap.md`;
  - `.superpowers/`, `.claude/` or `target/`.
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- No real decks, clients or organisations in fixtures. Use "Example talk".
- No GitHub Actions. Windows is checked by hand on the owner's PC.

### What the tag accepts

- Allowed `src`:
  - `http://` or `https://`;
  - a host that is exactly `localhost`, `127.0.0.1` or `[::1]`;
  - any port, path, query or fragment;
  - no user info (`user@`).
- `wait`: default `90`. Allowed is a number from `1` to `600`.
- A page counts as up on any HTTP response to a GET with a 1-second timeout. Checks run every 0.5 s.
- `run` and `stop` are split and checked exactly as `<Terminal run>` is:
  - `slides_terminal::split_command`;
  - `unrunnable` / `words_problem`;
  - `plan` / `resolve_program`.
- Both are remembered in the same `RunPermissions` and `SessionYes` as terminal commands.
- Only a non-zero exit of `run` is an error.

### Exact copy

Notices, in the engine or in `check`:

- `A web page's src must be an http or https address on this computer (localhost, 127.0.0.1 or [::1]), not {value}.`
- `A <Web> has no src, so it shows nothing.`
- `wait={value} isn't a number of seconds from 1 to 600, so it waits 90.`
- `A <Web> with a run needs a poster: it shows until the page answers, and in exports.`
- `The poster {path} can't be read, so the box shows the address.`
- `A <Web> needs a place on the slide: give it x, y, w and h.`
- A `<Web>` inside a sentence uses I8's existing copy: `A {Tag} written inside a sentence can't be placed. Put it on lines of its own, with a blank line before and after.`

In the show, inside the box:

- `Starting…`
- `The page at {src} didn't answer within {n} seconds.`
- `{command} stopped with an error.`, followed by the command's last non-empty output line on its own line, if there is one.
- `This computer can't show web pages: WebKitGTK 4.1 is missing. Install it with: sudo apt install libwebkit2gtk-4.1-0`
- `Live on the audience screen` (the presenter window's copy of the box)
- `Click outside the page to get the show's keys back.` (a hint, the first time a page takes the keys in a show)

The ask, in one question at show start:

- Title `This talk starts web pages`.
- Body: one line per distinct command, `Runs {shown words}` or `Stops with {shown words}`.
- Buttons *Run*, *Always for this folder* (folder talks only) and *Don't run* (the default).

Export notice: `Slide {n}'s web page is a picture here; it's live only in the show.`

Card (the still with no poster): the label `Web page` above the `src` text, in the box.

## Review Focus

1. **A `src` that only looks local** must be refused, with the src notice and the card. For example `http://localhost.example.com/`, `http://127.0.0.1.nip.io/`, `http://localhost@example.com/`, `file:///etc/passwd` and `javascript:…`. Task 2 pins it with `a_lookalike_address_is_refused`.
2. **The show ends while `run` is still starting or waiting.** The process tree is ended, `stop` runs once, and nothing is left running. Task 3 pins it with `ending_while_waiting_ends_run_then_stops`.
3. **The owner answers *Don't run*.** No process starts and `stop` never runs, but the page is still checked and shown if something else serves it. Task 3 pins it with `dont_run_starts_nothing_but_still_shows_a_page_that_is_up`.
4. **The window is resized, or a Rehearsal half-screen window is used.** The page's box follows the slide box on the next frame. Task 4 pins it with `the_page_follows_the_box_when_the_window_changes`.
5. **A page is on screen when the slide changes, a transition runs, or the show draws over it.** The page is hidden from the first frame of the change until the slide is still again. Task 4 pins it with `the_page_hides_during_a_transition_and_comes_back`.

---

### Task 1: The embedded view, and whether it works at all (spike with a gate)

**Files:**
- Modify: `crates/app/Cargo.toml` (add `wry`, at the version that supports `build_as_child` with raw-window-handle 0.6 (the latest 0.5x at the time of building), Linux and Windows only)
- Create: `crates/app/src/web_view/mod.rs`, `crates/app/src/web_view/wry_view.rs`
- Create: `crates/app/examples/web_spike.rs`
- Modify: `crates/app/src/lib.rs` (the `mod web_view;` line)
- Test: `crates/app/tests/web_view.rs`

**Interfaces:**
- Produces, in `web_view`:
  - `pub struct PaneBox { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }`. These are window pixels, logical.
  - `pub trait WebSurface { fn set_box(&mut self, b: PaneBox, zoom: f64); fn set_visible(&mut self, on: bool); fn focus(&mut self); fn has_focus(&self) -> bool; fn load(&mut self, url: &str); }`. The surface is closed by dropping it.
  - `pub enum WebViewError { NoEngine, NoWindowHandle, Failed(String) }`.
  - `pub fn open_surface(window: &gpui::Window, data_dir: &Path, b: PaneBox, zoom: f64) -> Result<Box<dyn WebSurface>, WebViewError>`.
    - Under tests, and anywhere the window has no raw handle (`HandleError::NotSupported`), it returns `NoWindowHandle`.
    - When WebKitGTK can't be loaded, it returns `NoEngine`.
  - `pub fn zoom_for(box_px_w: f32, box_units_w: f32) -> f64`, which returns `box_px_w / box_units_w`.
  - `pub struct FakeSurface` (test-support feature), which records every call in a `Vec<SurfaceCall>`, for later tasks' tests.
- The GTK loop on Linux: `wry` on X11 needs GTK initialised and its events pumped. Pump them from the app's frame loop with `gtk::main_iteration_do(false)` while any surface exists.

- [ ] **Step 1: Write the failing tests** in `crates/app/tests/web_view.rs`:
  - `zoom_maps_box_pixels_to_slide_units`: `assert_eq!(zoom_for(500.0, 1000.0), 0.5); assert_eq!(zoom_for(2000.0, 1000.0), 2.0);`
  - `a_test_window_has_no_handle_so_no_surface`: opening a surface in a `TestAppContext` window returns `Err(WebViewError::NoWindowHandle)`.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p app --test web_view`. Expected: FAIL, because the module doesn't exist.
- [ ] **Step 3:** Implement `web_view` with `wry_view.rs` as the only file that names `wry`.
  - Build the `wry` web view as a child of the window's raw handle at the box.
  - Set the session data folder to `data_dir`.
  - Set the zoom with `wry`'s zoom call.
  - Show and hide with `set_visible`, and move with `set_bounds`.
  - Refuse new windows and downloads (`wry`'s new-window and download handlers return no), so a link that opens a window does nothing.
- [ ] **Step 4:** Run the same test. Expected: PASS. Also run `scripts/cargo-safe.sh build -p app --example web_spike`. Expected: it builds.
- [ ] **Step 5: The gate.** The `web_spike` example opens one gpui-kit window with a web view over its middle at `http://127.0.0.1:8765/` or a URL given as its first argument. It moves the view every 2 s, and hides and shows it every 5 s. Write in the report how the owner runs it:

  ```bash
  scripts/cargo-safe.sh run -p app --example web_spike -- http://127.0.0.1:8000/
  ```

  Then stop with status BLOCKED, and the reason "hand check: web view in a gpui-fast window". The controller asks the owner to run it and say whether the page shows, moves, hides and takes typing. If it fails, the plan stops and the owner is asked (spec: no fallback on our own).
- [ ] **Step 6: Commit** `I9 task 1: a web view in the show's window` (the files above).

### Task 2: The engine reads `<Web>`

**Files:**
- Create: `crates/engine/src/web.rs` (`WEB_TAG`, `read_web`, `web_address_ok`, `web_still`)
- Modify:
  - `crates/engine/src/builtins.rs` (`web_component`, in `builtin_registry()`);
  - `crates/engine/src/display.rs` (`WebOn`, `LayerSpec.web`);
  - `crates/engine/src/slide.rs` (`positioned_layer`; `is_solid` true for Web);
  - `crates/engine/src/elements.rs` (`lay_out_positioned_tag`, `Flow::tag`, `not_in_a_line`);
  - `crates/engine/src/text_geometry.rs` (`keeps_shape`);
  - `crates/engine/src/deck.rs` (`webs`, `webs_at`, `default_size` 1280×720, `web_problem`);
  - `crates/engine/src/lib.rs` (exports);
  - every `LayerSpec {` literal (for example `crates/pptx/src/write.rs:~503`).
- Test: `crates/engine/tests/web.rs`; update the sorted built-in list in `crates/engine/tests/talk_components.rs:~1143`.

**Interfaces:**
- Produces:
  - `pub const WEB_TAG: &str = "Web";`
  - `pub struct WebOn { pub src: String, pub run: Option<String>, pub stop: Option<String>, pub wait_secs: u32, pub poster: Option<String>, pub rect: Rect, pub rotate: f32 }`
  - `LayerSpec.web: Option<WebOn>`
  - `pub fn web_address_ok(src: &str) -> bool`
  - `Deck::webs_at(slide: usize) -> Vec<(usize /*layer*/, WebOn)>`
  - `Deck::webs() -> Vec<(usize /*slide*/, usize, WebOn)>`
- Schema:
  - `src` Text, required;
  - `run` Text;
  - `stop` Text;
  - `wait` Number;
  - `poster` File(images).
- The still goes in the layer's `items`:
  - the poster, scaled to fill the box, if it reads;
  - otherwise the card from the Global Constraints, drawn like the live-terminal panel (`command_items`).

- [ ] **Step 1: Write the failing tests** in `crates/engine/tests/web.rs`, using a `deck_of` helper as `terminal.rs` does:
  - `a_placed_web_tag_is_a_layer_with_its_settings`: `<Web src="http://127.0.0.1:8765/studio.html" run="make up" stop="make down" wait="30" x="100" y="100" w="1000" h="560"/>`. Assert that `webs_at(0)` has one entry with:
    - `src` as written;
    - `run == Some("make up")`;
    - `stop == Some("make down")`;
    - `wait_secs == 30`;
    - `rect == Rect{x:100,y:100,w:1000,h:560}`.
    Also assert there are no notices.
  - `wait_defaults_to_90_and_a_bad_wait_says_so`: no `wait` gives 90. `wait="0"`, `wait="601"` and `wait="soon"` each give `wait_secs == 90` and the notice `wait={value} isn't a number of seconds from 1 to 600, so it waits 90.`
  - `a_lookalike_address_is_refused`: for each of the following, there is no live page, the src notice with that value, and the card in `items`:
    - `http://localhost.example.com/`
    - `http://127.0.0.1.nip.io/`
    - `http://localhost@example.com/`
    - `file:///etc/passwd`
    - `javascript:alert(1)`
    - `ftp://127.0.0.1/`
    - `http://192.168.1.2/`

    "No live page" means `WebOn.src` is empty, and later tasks treat an empty src as "show the card, never load".
  - `local_addresses_are_allowed`: `http://localhost:3000/a?b=c#d`, `https://127.0.0.1/`, `http://[::1]:8765/studio.html` and `HTTP://LOCALHOST/`. Assert no notice, and `src` kept as written.
  - `no_src_says_so`, `unplaced_web_says_so` and `web_in_a_sentence_says_so`, each asserting its exact copy.
  - `run_without_poster_is_a_notice` (exact copy), and `a_poster_wins_over_the_card` (the poster's picture is in `items`; the `Web page` label is not).
  - `an_unreadable_poster_says_so_and_shows_the_card`.
  - `a_web_box_covers_text`: region text under a `<Web>` gets I8's covered notice, so `is_solid` holds.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p slides_engine --test web`. Expected: FAIL, because `WEB_TAG` doesn't exist.
- [ ] **Step 3:** Implement as in the Interfaces block.
  - `web_address_ok` parses with the `url` crate if it is already in the workspace's `Cargo.lock`; otherwise it parses by hand.
  - Compare the host after lowercasing, and refuse any user info.
- [ ] **Step 4:** Run `scripts/cargo-safe.sh test -p slides_engine`. Expected: PASS, with the `talk_components` list updated.
- [ ] **Step 5: Commit** `I9 task 2: the engine reads <Web>`.

### Task 3: Starting, waiting and stopping (`live_web`)

**Files:**
- Create: `crates/app/src/live_web/mod.rs`, `crates/app/src/live_web/probe.rs`, `crates/app/src/live_web/process.rs`
- Modify:
  - `crates/app/src/live_terminal/ask.rs` (`WebQuestion`, `ask_web_to_run`);
  - `crates/app/src/live_terminal/permission.rs` (only to make `plan`, `decide` and `words_problem` reachable from `live_web`, if they aren't already);
  - `crates/app/src/lib.rs`.
- Test: `crates/app/tests/live_web.rs`

**Interfaces:**
- Consumes:
  - `Deck::webs()` and `WebOn` (Task 2);
  - `plan`, `decide`, `Decision`, `SessionYes`, `RunPermissions` and `TalkFolder` (`live_terminal::permission`).
- Produces:
  - `pub struct WebRuns`, the set for one show.
    - `WebRuns::of(deck: &Deck, place: &TalkPlace) -> WebRuns` collects distinct `run`s and distinct `stop`s by exact words, with each `src`'s run and stop.
    - `fn needs_asking(&self, yes: &SessionYes, perms: &RunPermissions) -> Vec<String>` returns shown lines in the order written, in the copy's form.
    - `fn answered(&mut self, a: RunAnswer, yes: &mut SessionYes, perms: &mut RunPermissions)`.
    - `fn begin(&mut self, now: Instant)`. For each `src` with a `run`, it probes first. If the page already answers, it marks that `run` as not ours, and its `stop` won't run. Otherwise it starts the allowed `run`.
    - `fn step(&mut self, now: Instant)` polls the probes and processes.
    - `fn state_of(&self, src: &str) -> PageState`.
    - `fn end(&mut self)` ends running `run` trees (TERM, then KILL after 3 s), then runs each allowed `stop` of a `run` that was ours, once, and waits up to 10 s for it.
  - `pub enum PageState { Starting, Up, TimedOut { secs: u32 }, Failed { command: String, last_line: Option<String> }, Card }`. `Card` covers an empty or refused src.
  - `pub fn page_answers(url: &str, timeout: Duration) -> bool` in `probe.rs`. It is a plain HTTP/1.1 GET over `std::net::TcpStream` for `http`. For `https` it checks only that a TLS connection opens, and it never follows redirects. Any status line is "up".
  - `process.rs` starts the resolved `Program` with `std::process::Command` in the talk's folder:
    - stdout and stderr piped into a ring that keeps the last non-empty line;
    - on Unix, its own process group (`process_group(0)`), ended with `killpg`;
    - on Windows, a Job object with kill-on-close, if `windows-sys` is already a dependency. If it isn't, use `taskkill /T /F /PID`, and note that in the report.
- In `ask.rs`: `pub struct WebQuestion { pub lines: Vec<String>, pub can_always: bool }` and `pub fn ask_web_to_run(window, cx, q: WebQuestion, answer: impl FnOnce(RunAnswer, &mut Window, &mut App) + 'static) -> bool`. It reuses the existing dialog's buttons, ids and default, with the Global Constraints' title and lines.

- [ ] **Step 1: Write the failing tests** in `crates/app/tests/live_web.rs`. Use `Server` for pages. For commands, use small test programs that sleep, exit 0, exit 1 or print-then-exit, written as `sh -c` on Unix (`#[cfg(unix)]`, as `ui_live_terminal.rs` does). Remember permissions in a temp folder, as `live_terminal_yes.rs` does.
  - `the_same_run_twice_is_asked_and_started_once`: two tags with `run="sh -c \"sleep 30\""` give one ask line and one process (check by counting with `processes_with`, or the module's own count).
  - `a_page_already_up_is_not_started_or_stopped`: the server answers before `begin`. Assert no process starts, and that `end()` doesn't run `stop` (stop writes a marker file; assert it's absent).
  - `run_exiting_0_keeps_waiting_and_stop_runs_at_the_end`: `run` exits 0 at once, the server starts answering 1 s later, and the state goes `Starting` → `Up`. After `end()`, the stop marker exists.
  - `run_failing_says_so_with_its_last_line`: `run` prints `boom` and exits 1. Assert `Failed{command, last_line: Some("boom")}`.
  - `no_answer_within_wait_times_out`: `wait="1"`, nothing answers, and after 1.6 s the state is `TimedOut{secs:1}`.
  - `ending_while_waiting_ends_run_then_stops`: `run` is a `sh -c "sleep 300"` that spawns a child sleep. `end()` leaves no process of that group alive, and the stop marker exists once.
  - `dont_run_starts_nothing_but_still_shows_a_page_that_is_up`: answer `DontRun` and start the server separately. Assert no process starts, the state reaches `Up`, and `end()` runs no stop.
  - `always_is_remembered_for_the_folder_and_a_changed_stop_asks_again`.
  - `a_lookalike_src_is_a_card_and_never_probed`: the server counts zero requests.
- [ ] **Step 2:** Run `scripts/cargo-safe.sh test -p app --test live_web`. Expected: FAIL, because `live_web` doesn't exist.
- [ ] **Step 3:** Implement as in the Interfaces block. Never start a command without a `Run` or `Always` decision from `decide`.
- [ ] **Step 4:** Run the same test. Expected: PASS. Then run `scripts/cargo-safe.sh test -p app --test live_terminal_yes`. Expected: still PASS.
- [ ] **Step 5: Commit** `I9 task 3: the talk starts what serves its pages`.

### Task 4: The page in the show

**Files:**
- Modify:
  - `crates/app/src/present_view.rs`:
    - `Presentation` gains `web: Option<WebRuns>` and `pages: HashMap<(usize, usize), PageSlot>`;
    - `start_show_for` asks and begins;
    - `end` ends;
    - `AudienceView::show_place` and `animate` place the pages;
    - `PresenterView` draws `Live on the audience screen`.
  - `crates/app/src/interactive.rs`: `InteractiveKind::Web(usize)`, built from `webs_at`.
  - `crates/app/src/slide_canvas.rs`: only if a helper from slide box to window pixels needs to become `pub`.
- Create: `crates/app/src/present_view/pages.rs`, if `present_view.rs` would otherwise grow by more than ~250 lines.
- Test: `crates/app/tests/ui_web.rs`

**Interfaces:**
- Consumes:
  - `WebSurface`, `open_surface`, `FakeSurface`, `PaneBox` and `zoom_for` (Task 1);
  - `WebRuns`, `PageState` and `ask_web_to_run` (Task 3);
  - `Deck::webs_at` (Task 2).
- Produces:
  - `struct PageSlot { surface: Option<Box<dyn WebSurface>>, loaded: bool }`. There is one per `(slide, layer)`. It is created the first time its slide is shown, kept until the show ends, and dropped in `Presentation::end`. Session data lives in a `tempfile::TempDir` that `Presentation` owns.
  - `#[cfg(feature = "test-hooks")] Presentation::use_fake_surfaces()` makes `open_surface` return `FakeSurface`s, so UI tests can read their calls.
- Rules:
  - **Showing the page.** A page is visible only when all of these hold:
    - its slide is shown;
    - `arrival_at(now)` and `reveal_at(now)` are `None`;
    - its click has passed;
    - there is no outgoing canvas;
    - no dialog or help is open;
    - its state is `Up`.
    Otherwise the box draws the still with the state's copy over it. `Up` with no surface (`NoWindowHandle` or `NoEngine`) draws the still and, for `NoEngine`, the WebKitGTK copy.
  - **Placing it.** The box is `slide_bounds().origin + rect * (slide.width / 1920)` on every frame. The zoom is `zoom_for(box_px_w, rect.w)`. Load `src` once, on the first visible frame.
  - **Taking and giving back the keys.** A press inside a visible page's box focuses it, and the show's keys are then released, as for a live terminal. The box gets a 3 px frame in the talk's accent colour while `has_focus()`, and the hint shows once per show. A press on the slide outside the box takes the keys back: GPUI gets it, because it's outside the native view.
  - **Asking.** The ask happens in `start_show_for`, after the windows open, in the presenter window (or the audience window when there is none). The show is not held while the question is open: pages show `Starting…`.

- [ ] **Step 1: Write the failing tests** in `crates/app/tests/ui_web.rs`, with the `Show` harness from `ui_interactive.rs` and `use_fake_surfaces()`:
  - `a_page_shows_in_its_box_once_it_answers`: `Server` answers. After `settle`, the fake has `load(src)`, `set_visible(true)` and a `set_box` equal to the converted rect.
  - `the_page_hides_during_a_transition_and_comes_back`: go to the next slide and back. During `arrival_at` the last call is `set_visible(false)`. After settling it is `set_visible(true)`, and there is no second `load`, so the page kept its state.
  - `the_page_follows_the_box_when_the_window_changes`: resize the test window, and assert the next `set_box` matches the new slide bounds.
  - `starting_shows_the_still_with_starting`: the server is silent. The page isn't visible, and the canvas has the text `Starting…`.
  - `a_press_in_the_box_gives_it_the_keys_and_outside_takes_them_back`: after the press inside, there is a `focus()` call, and the show's arrow key doesn't change the slide. After a press outside, the arrow key moves to the next slide.
  - `the_presenter_window_says_live_on_the_audience_screen` (in the `Both` window plan in tests, if the harness can make one; otherwise test the presenter view's drawing function directly).
  - `ending_the_show_drops_every_surface_and_ends_runs`: the fakes are dropped, and `WebRuns::end` ran (check its marker as in Task 3).
  - `asked_once_at_show_start`: a talk with two `<Web run>` tags opens one dialog with two lines before the first slide is left.
- [ ] **Step 2:** Run `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p app --test ui_web --features test-hooks` (build the bundle first with `scripts/make-bundle.sh target/bundle` if it's missing). Expected: FAIL.
- [ ] **Step 3:** Implement as in the Rules above.
- [ ] **Step 4:** Run the same test, plus `ui_interactive`, `ui_present` and `ui_live_terminal`. Expected: PASS.
- [ ] **Step 5: Commit** `I9 task 4: the page in the show`.

### Task 5: Pictures, exports, the inspector, `check` and `describe`

**Files:**
- Modify:
  - `crates/pptx/src/write.rs`: the still as a picture with alt text `Web page: {src}`, if the generic layer path doesn't already write `items` as a picture.
  - `crates/app/src/export.rs`: `webs_as_pictures`, which gives the export notice per slide.
  - `crates/slidev-addon/src/export.rs`:
    - `"Web" => self.web(..)` writes `<iframe src="{src}" style="position:absolute;left:{x}px;top:{y}px;width:{w}px;height:{h}px;border:0"></iframe>`, with a refused or empty src baked as a picture;
    - `crates/app/src/addons/bake.rs` doesn't bake a Web whose src is allowed.
  - `crates/app/src/ai_tool/check.rs`: routes `Web` to `web_problem` and adds it to `tags_on`.
  - `crates/app/src/ai_tool/describe.rs`: `BUILT_IN_ORDER` gains `Web` (the array length 10 → 11).
  - `crates/app/src/inspector/labels.rs`:
    - `BUILT_INS` gets a `Web` entry, with `src` "Address", `run` "Starts it with", `stop` "Stops it with", `wait` "Wait (seconds)" and `poster` "Still picture", each with a one-line meaning;
    - `NEEDED` gets `("Web","src")`, and its array length grows.
  - `crates/app/src/selection.rs`: the display name `Web page`.
- Test:
  - `crates/pptx/tests/elements.rs`;
  - `crates/app/tests/export.rs`;
  - `crates/slidev-addon/tests/export.rs`;
  - `crates/app/tests/ai_tool.rs`, which updates the tag lists at ~158, ~733 and ~863;
  - `crates/app/tests/ui_inspector.rs`.

**Interfaces:**
- Consumes: `WebOn`, `web_address_ok` and `Deck::webs` (Task 2).

- [ ] **Step 1: Write the failing tests:**
  - `a_web_page_is_a_picture_in_powerpoint` (alt text `Web page: http://127.0.0.1:8765/`);
  - `exporting_a_web_page_says_it_is_a_picture` (the exact export notice);
  - `slidev_writes_an_iframe_for_a_local_page` and `slidev_bakes_a_refused_page`;
  - `check_reports_a_web_without_a_poster_and_a_bad_src`;
  - `describe_lists_web_with_its_settings`;
  - `the_web_inspector_shows_its_fields` (labels in this order: Address, Starts it with, Stops it with, Wait (seconds), Still picture, Left, Top, Width, Height, Turn);
  - `picture_of_a_web_slide_draws_the_card` (via `picture()`; the PNG isn't blank in the box).
- [ ] **Step 2:** Run each test file. Expected: FAIL.
- [ ] **Step 3:** Implement as listed.
- [ ] **Step 4:** Run `scripts/cargo-safe.sh test -p pptx -p slidev-addon` and `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p app --test export --test ai_tool --test ui_inspector`. Expected: PASS.
- [ ] **Step 5: Commit** `I9 task 5: a web page everywhere but the show`.

### Task 6: The guides and the record

**Files:**
- Modify: `docs/guide/features.md`, `docs/guide/writing-talks-for-ai.md`
- Create: `docs/checks/plan-i9.md`, in the shape of `docs/checks/plan-i8.md`

- [ ] **Step 1: Write the guide sections.**
  - `writing-talks-for-ai.md` gets a `### Live web pages` section. It covers:
    - every attribute;
    - local-only addresses;
    - that the tool never runs `run`/`stop`, which only the owner's app does, after a yes;
    - always giving a `poster`;
    - running in another folder with `make -C /path up`.
  - Add an example that checks clean:

    ```html
    <Web src="http://127.0.0.1:8765/studio.html" run="make -C /path/to/project up" stop="make -C /path/to/project down" poster="assets/studio.png" x="160" y="140" w="1600" h="860" />
    ```

    The fixture must include `assets/studio.png`, or the example must use an existing guide asset.
  - `features.md` gets one paragraph, in the style of the `<Terminal>` paragraph.
- [ ] **Step 2:** Run `STUDIO_BUNDLE=$PWD/target/bundle scripts/cargo-safe.sh test -p app --test ai_tool`. Expected: PASS, including `every_example_in_the_guide_checks_clean`.
- [ ] **Step 3: Write `docs/checks/plan-i9.md`.** It records:
  - what ran;
  - the spike's hand check;
  - the hand checks still owed:
    - Windows WebView2 on the owner's PC;
    - the drone studio demo end to end (`make up` → page → `make down`);
    - two screens;
    - the keys frame;
  - and that internet pages are left out on purpose.
- [ ] **Step 4:** Run `scripts/test-all.sh --quick > target/test-all-i9.txt 2>&1`, in the background, and wait. Expected: `all steps ok`. Re-run any failure on the known-flaky list alone, and record it.
- [ ] **Step 5: Commit** `I9 task 6: the guides and the record`.
