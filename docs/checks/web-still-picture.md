# Keep a still picture

While rehearsing, the Presenter window has *Keep a still picture* whenever a live web page shows on
the slide. It takes the page as it is then, puts it in the talk as a PNG, and names it in the tag's
`poster`, as one step Undo takes back.

## Checked by tests

- The button is there only while a page shows, says when the picture is being taken and kept, and can
  be pressed again when none came within ten seconds.
- The picture is kept for its own page when the show has moved on, is saved with the talk, and one
  Undo takes it back.
- The engine library's picture keeps its pixels on a screen of any scale, and is white where the page
  is see-through.

## For the owner to check by hand (Linux)

1. Rehearse a talk with a live page, click around in the page, then press *Keep a still picture* in
   the Presenter window. The page goes on as it was.
2. End the show: the slide in the editor shows the page as it was, sharp and whole.
3. Export a PDF: the page's picture is in it.

No test takes a picture with WebKitGTK itself: that needs a screen.

## Left over

- Windows has no button yet: WebView2 can take a picture, but that code can't be built or tried here.
- A show before an audience has no button, and neither does the editor: the page runs only in a show.

## The last run

`test-all --quick`: components and packaging ok; in workspace two timed tests failed on a busy computer and passed when rerun (`a_guest_that_loops_while_loading_is_stopped`, `a_component_placing_its_content_many_times_shows_a_box`); clippy failed on one line of `crates/web-view/src/engine.rs`, which was changed, and then passed, as did the tests of the page views, the shows with pages and the engine library.
