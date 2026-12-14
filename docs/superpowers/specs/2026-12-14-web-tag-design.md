# A live web page on a slide: the `<Web>` tag

## Intent

The owner wants to demo a web app inside the talk, without leaving the show. The first case is
the drone studio from the `s2m` project: `make up` starts its container, and the page at
`http://127.0.0.1:8765/studio.html` is its interface, with a maplibre (WebGL) map. During the talk
the owner reaches a slide, and the studio's real interface is there in the slide's box. They click,
scroll and type in it as in a browser. The talk itself starts the studio, so there is nothing to
prepare by hand before presenting.

## Goals

1. **The tag.** `<Web src="http://127.0.0.1:8765/studio.html" x y w h />` is a placed tag, like
   `<Terminal>` or `<Video>`. While the show is on that slide, a real browser view fills the tag's
   box, and the page is live and interactive: mouse, wheel, keys, WebGL.
2. **The talk starts it.** The tag can take `run="…"`: a command that starts what serves the page.
   It also takes an optional `stop="…"` that runs when the show ends. Both are written and checked
   exactly as `<Terminal run>` is: the same word splitting, the same rules on the program, and the
   same yes. A talk is untrusted, so the app asks once, naming the exact commands. The answers are
   *Run*, *Always for this folder* (folder talks only) and *Don't run*, which is the default.
3. **Started early.** The `run` commands of every `<Web>` tag in the talk are asked about, and
   started, when the show starts, not when the slide is reached. A container can take tens of
   seconds to boot, and this hides that time.
4. **Waits for the page.** Until the page answers, the box shows the poster, or a plain card with
   the address, saying *Starting…*. The app checks the address about twice a second and shows the
   page once it answers. If `run` ends with an error, or the page hasn't answered after `wait`
   seconds (default 90), the box says so in one sentence, with the command's last output line if
   there is one. The show goes on either way.
5. **Ends cleanly.** When the show ends, a `run` that is still running is ended (servers that stay
   in the foreground), and then `stop` runs. Ending the talk or closing the window does the same.
6. **Elsewhere, a picture.** The editor canvas, the slide strip, thumbnails, `picture`, PDF and
   PowerPoint show `poster="assets/…png"` if given, or a plain card naming the address. The Slidev
   export writes an `<iframe>` of `src` in the box, with no `run` and no `stop`.
7. **The keys.** While a page is on screen, a click in it gives the page the keys, and the show's
   keys stop working, as with a live terminal. The page gives the keys back the same way a live
   terminal does, and a click outside the box gives them back too.
8. **`check` and the guides.** `check` gives notices for a bad `src`, a `run` that can't be run,
   and a `<Web>` with `run` but no `poster`. The AI guide and the features guide describe the tag,
   with an example that checks clean.

## Non-goals

- Pages on the internet. In this version `src` must be `http://` or `https://` on this computer:
  `localhost`, `127.0.0.1` or `[::1]`, with any port and path. Anything else gives a notice and
  shows the card. (A later version could add a per-talk yes to go online, as `<Map online>` has.)
- A live page in the editor. The editor shows the picture. Editing with a native view over the
  canvas would cover the selection handles.
- Recording the page, or saving what it showed.
- Navigation controls (back, address bar), several tabs, downloads, file pickers or popups. A link
  that opens a new window does nothing.
- Wayland without XWayland.

## Anti-goals (failures even if it works)

- A talk that runs a command without the owner's yes, or a yes that carries over to a changed
  command.
- A process left running after the show ends because of `run`.
- A page that stays on screen over the wrong slide, during a transition, or over something the
  show draws: the help, the end of the show, a notice. The view is hidden whenever the slide isn't
  still and on screen.
- The show getting stuck because the page never came up or `run` failed.
- A talk without `<Web>` that pays for it, in start time or in a browser engine loaded at start.
  The engine is created only when a show reaches a `<Web>` page.

## Constraints

- A native Rust app on gpui-kit 0.9 with `gpui-fast`. Linux needs X11 or XWayland; the owner's
  desktop is X11. Windows uses WebView2, which ships with Windows 10 and 11.
- WebKitGTK 4.1 on Linux. It is installed on the owner's machine (2.52). If it's missing, the
  `<Web>` box says so in one sentence, with the command that installs it, and the rest of the app
  works.
- The crate that embeds the web view is not on this machine. Downloading it needs the owner's yes,
  asked at the start of building.
- Tests never reach the internet. A test server on `127.0.0.1` is fine.
- No GitHub Actions. Windows is checked by hand on the owner's PC.

## Approaches

- **A. A real browser view placed over the tag's box (chosen by the owner).** It uses the system
  engine (WebKitGTK or WebView2) as a child of the show's window. It gives full speed, WebGL and
  real input. It floats above the GPUI drawing, so the app hides it whenever anything should cover
  it.
- **B. A hidden browser whose frames are drawn into the slide.** The page is truly part of the
  slide, but it needs Chrome, WebGL off-screen is slow, input lags, and it's much more code.
- **C. A separate browser window lined up over the slide.** Cheapest, but it's a second window
  fighting the full-screen show for focus, and lining it up is fragile.

## Decided

- Approach A (owner).
- The talk starts what serves the page (owner): `run` and an optional `stop`, with the Terminal
  yes.
- Started when the show starts, waits with *Starting…*, local addresses only, a picture everywhere
  but the show, and Slidev gets an iframe (my calls, shown to the owner with the approaches).

## My calls, for the owner to check

- `run` runs in the talk's folder, like `<Terminal run>`. To run in another project, write that in
  the command, for example `run="make -C /path/to/project up"`.
- `wait` defaults to 90 seconds. A number from 1 to 600 can be given.
- The yes for `run` and the yes for `stop` are asked together in one question, but kept as two
  remembered commands. A changed `stop` asks again.
- Embedding crate: `gpui-webview` if a version builds with gpui-kit 0.9 and `gpui-fast`; otherwise
  `wry` directly, as a child of the show's window. Whichever is used is wrapped in one small module,
  so the rest of the app doesn't depend on it.
- The page keeps its own session data (cookies, local storage) only while the show runs, in a
  temporary folder that is deleted afterwards. A talk can't leave data behind.
- The page is shown at the box's size in screen pixels. The page's zoom is set so the page lays out
  as if the box were its size in slide units, so it looks the same on any screen.

## Settled after the builder check (my calls)

- **State across slides.** Each `<Web>` tag gets one view, created the first time the show reaches
  it and kept for the rest of the show. Leaving and coming back keeps the page as it was: the map's
  position, typed text, the session. All views are destroyed when the show ends.
- **The same `run` twice.** Tags whose `run` words are exactly the same start one process and are
  asked about once. The same goes for `stop`.
- **A page that is already up.** When the show starts, the app first checks each `src` that has a
  `run`. If the page already answers, its `run` is not started, and its `stop` is not run at the
  end. The talk only stops what it started.
- **What counts as failing.** Only a non-zero exit is an error. A `run` that exits 0 and leaves a
  service behind, as `make up` does, is fine: the app keeps waiting for the page, and `stop` runs at
  the end. A `run` still running when the show ends is ended, and then `stop` runs.
- **One question.** At show start, one ask lists every `<Web>` `run` and `stop` in the talk, each
  remembered as its own command. `<Terminal>` keeps its own ask.
- **The keys.** A native view takes the keyboard straight from the system, so GPUI's Ctrl+Shift+Q
  can't reach it while it has focus. A click on the slide outside the box, which GPUI does receive,
  gives the keys back to the show. That is the one way back. The page's box shows a thin frame in
  the slide's accent colour while it has the keys, and a one-line hint the first time: *Click
  outside the page to get the show's keys back.*
- **Size and zoom.** The page lays out as if its box were its size in slide units (a 1000 × 560 box
  lays out as a 1000 × 560 page), scaled to the box's size on screen with the engine's zoom. Clicks
  land where they look like they land.
- **Two screens.** With a presenter and an audience window, the live page is in the audience window,
  where the owner demos it. The presenter window shows the poster or card for that box, with the
  words *Live on the audience screen*.
- **Can it be embedded at all?** The plan starts with a spike: a native web view as a child of a
  gpui-fast window on X11, shown, moved, hidden and typed into. If neither `gpui-webview` nor `wry`
  can do that, building stops and the owner is asked. It does not fall back to another approach on
  its own.

## Left to the builder

- How the view is positioned and hidden as the show's window changes size, moves between screens,
  or goes full screen.
- How the "is it up yet" check is done (an HTTP GET with a short timeout is enough), and what counts
  as answering: any HTTP response.
- The exact notice copy, in the project's plain style, and where the inspector shows the new
  fields.
- Which tests can run headless (address rules, the start, wait and stop states with a local test
  server, the yes, `check`, and the exports) and what must be a hand check (the live view on Linux
  and Windows).
