# Insert → Web page: what was checked

*Web page* on the Insert tab puts a running page or app on the slide without writing Markdown. The owner chooses a project's folder, or its Dockerfile or compose file; the app lists the ways to start it that it found and fills in the first; the address and both commands can be changed or written by hand. *Set up from a project…* in the form of a web page on a slide opens the same panel to change it.

## How it finds them

It only reads files (the folder and the folders directly in it); it runs nothing of the project's and nothing of Docker's.

1. A Makefile's `up`, `start`, `serve`, `dev` or `run`, with its `down` or `stop`, its `PORT`, and `BROWSER=0` if it would open a browser.
2. A compose file, one way for each port it publishes. It runs without `-d`, so its services end with the app even if the app ends suddenly.
3. A Dockerfile or Containerfile, built and run on the port it exposes (8080 as a guess, said as one, if it exposes none). If it can't be built, as with no network, the image built before is run.

A path inside the talk's folder is written from there. Podman is used where there is no Docker.

## Checked by tests

- `live_web::suggest` (unit tests): each kind of file, the order, paths with spaces, quotes and `$`, and the Dockerfile's command run in a shell with a stand-in for Docker.
- `ui_web_page`: the panel from the ribbon and from the inspector, the dialogs, the checks of what's written by hand, and one undo step for each change.

## Checked by hand by the owner

- [ ] The panel's look, and that it stays open after the system's dialog.
- [ ] The drone project chosen by its folder: `make up` is suggested first; put it on a slide, Rehearse, and the studio shows.
- [ ] A project with only a Dockerfile, with real Docker.
- [ ] A compose project, with real Docker: its containers are gone after the show.

## Left over

- On Windows a Dockerfile on its own isn't offered: its command needs `sh`. A compose file is.
- Compose files are read by a small reader of the app's own, not a whole YAML one: a file using anchors or `extends` may show no port, and the address is then written by hand.
- A web page put on this way has no still picture (`poster`) yet, so exports and the editor show its address, and `check` says so.

## The last run

`test-all --quick`: clippy, components and packaging ok; in workspace one timed test failed on a busy computer and passed when rerun (`a_guest_that_loops_while_loading_is_stopped`).
