# Insert → Terminal: what was checked

*Terminal* on the Insert tab puts a live terminal on the slide without writing Markdown. A shell is ready as the panel opens. Choosing a project's folder, or its Dockerfile or compose file, lists what could be run from it and fills in the first; the command can be changed or written by hand. *Choose what it runs…* in the form of a terminal on a slide opens the same panel, and makes a recording live, with the recording kept as what shows when it doesn't run. *Use a recording…* in the panel is what *Recording* on the Insert tab was.

## What it suggests

It only reads files; it runs nothing of the project's and nothing of Docker's.

1. A shell inside each service of a compose file, then the logs of them all. Each waits until the service runs, so a web page on the same talk can be what starts it.
2. For a Dockerfile, a shell in a new container of its own, which is taken away as the terminal ends, and a shell inside the container the same Dockerfile's web page runs in, which waits for it.
3. A Makefile's `shell`, `bash`, `console`, `repl`, `demo`, `logs` or `run`.
4. A shell in the project's folder.

A talk with a `demo/` container runs its terminals there, so the panel says so and offers no project.

## Checked by tests

- `live_web::suggest` (unit tests): the order, paths with spaces and `$`, and the commands run in a shell with a stand-in for Docker: waiting for a service, and no container left when the shell ends or is ended.
- `ui_live_terminal_tool`: the panel from the ribbon and from the form, the checks of what's written, that each command reads back from the slide as it was shown, and one undo step for each change.

## For the owner to check by hand

- [ ] The panel's look, and that it stays open after the system's dialog.
- [ ] *Terminal*, *Put on slide*, then *Start* on it: a shell.
- [ ] The drone project's folder: what's suggested makes sense, and works with its web page in the same show.
- [ ] A Dockerfile's *Shell in a new container* with real Docker, and `docker ps` after the show: nothing left.

## Left over

- On Windows a Dockerfile on its own isn't offered, and a shell in a service doesn't wait for it: both need `sh`.
- A container without `sh` in it can't be given a shell. The terminal then goes on waiting.

## The last run

Clippy ok; the app's unit tests and every test file that uses the Insert tab ok (246 passed, 1 ignored). The full quick suite was run on the commit afterwards. Everything passed but two tests with a time limit, `a_big_talk_is_checked_quickly` and `a_picture_of_a_model_ends_cleanly_and_soon`, which were too slow then and again when the suite ran them a second time. Run alone straight after, both passed.
