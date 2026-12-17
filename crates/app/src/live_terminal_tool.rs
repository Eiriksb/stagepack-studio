//! The Insert tab's Terminal tool: a panel that puts a live terminal on the slide. A shell is
//! ready as it opens; choosing a project's folder, or its Dockerfile or compose file, lists what
//! could be run from it ([`crate::live_web::suggest::look_for_terminal`]), and picking one fills
//! in the command, which can be changed or written by hand. Nothing is run here: the app asks
//! before a terminal runs anything. The inspector opens the same panel to change a terminal
//! that's on a slide, and a terminal's recording is chosen from here too.

use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::document::{Document, Selected, TalkPlace};
use crate::insert_tools::{INSERT_TERMINAL_ID, InsertTerminal};
use crate::live_web::suggest::{Found, Way, command_ok, look_for_terminal};
use crate::web_page_tool::{engine, here, way_row};

pub const LIVE_TERMINAL_PANEL_ID: &str = "live-terminal-panel";
pub const LIVE_TERMINAL_FOLDER_ID: &str = "live-terminal-folder";
pub const LIVE_TERMINAL_FILE_ID: &str = "live-terminal-file";
pub const LIVE_TERMINAL_COMMAND_ID: &str = "live-terminal-command";
/// What's in the way of putting the terminal on the slide, or what to know about it.
pub const LIVE_TERMINAL_SAYS_ID: &str = "live-terminal-says";
pub const LIVE_TERMINAL_DONE_ID: &str = "live-terminal-done";

pub const NEEDS_COMMAND: &str = "Write what the terminal runs, such as bash.";
pub const BAD_COMMAND: &str = "This command can't be run as it's written. Check its quotes and spaces.";
pub const IN_THE_DEMO: &str = "It runs in this talk's demo container, with the talk's files in /talk.";
pub const ASKED_FIRST: &str = "You're asked before it runs. Once it's on the slide, press Start to try it.";

/// The id of the button that picks way `index`.
pub fn way_id(index: usize) -> SharedString {
    format!("live-terminal-way-{index}").into()
}

/// What was chosen: a live terminal to put on the slide, or what `change`, one on a slide, is to
/// run.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveTerminalChosen {
    pub change: Option<Selected>,
    pub run: String,
}

// Opens the panel to change the terminal selected.
actions!(live_terminal_tool, [ChangeLiveTerminal]);

impl EventEmitter<LiveTerminalChosen> for LiveTerminalTool {}

pub struct LiveTerminalTool {
    document: Option<Entity<Document>>,
    open: bool,
    /// The terminal being changed, rather than a new one.
    change: Option<Selected>,
    /// The project chosen, and what was found in it once it's been looked at.
    project: Option<(PathBuf, Option<Found>)>,
    picked: Option<usize>,
    /// The programs the ways need that aren't on this computer.
    absent: Vec<&'static str>,
    /// Whether the talk has a container of its own, which its terminals then run in.
    demo: bool,
    command: Entity<InputState>,
    /// The dialog's failure, if it couldn't be shown.
    failed: Option<&'static str>,
    _typed: Subscription,
}

impl LiveTerminalTool {
    pub fn new(document: Option<Entity<Document>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let command = cx.new(|cx| InputState::new(window, cx).placeholder("bash"));
        let _typed = cx.subscribe(&command, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        });
        LiveTerminalTool { document, open: false, change: None, project: None, picked: None, absent: Vec::new(), demo: false, command, failed: None, _typed }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// What the panel holds the keyboard by as it opens.
    pub fn focus(&self, cx: &App) -> FocusHandle {
        self.command.read(cx).focus_handle(cx)
    }

    /// Opens the panel for a new terminal, with a shell in it, or closes it. What was found and
    /// written is kept until it's used, so a click outside loses nothing.
    pub fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        if open {
            if self.change.is_some() {
                self.clear(window, cx);
            }
            self.ready(window, cx);
        }
        self.open = open;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.notify();
        }
    }

    /// Opens the panel to change what `thing`, a terminal that runs `run`, runs.
    pub fn open_to_change(&mut self, thing: Selected, run: String, window: &mut Window, cx: &mut Context<Self>) {
        self.clear(window, cx);
        self.change = Some(thing);
        self.fill(run, window, cx);
        self.ready(window, cx);
        self.open = true;
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.change, self.project, self.picked, self.failed) = (None, None, None, None);
        self.fill(String::new(), window, cx);
    }

    /// Looks at where the talk's terminals run, and has a shell there ready if nothing's written.
    fn ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo = self.document.as_ref().is_some_and(|document| document.read(cx).has_demo_recipe());
        if self.command(cx).is_empty() {
            let shell = if self.demo { "sh" } else { shell() };
            self.fill(shell.to_string(), window, cx);
        }
    }

    fn fill(&mut self, command: String, window: &mut Window, cx: &mut Context<Self>) {
        self.command.update(cx, |input, cx| input.set_value(command, window, cx));
    }

    /// Asks for the project's folder, or one of its files, in the system's dialog.
    fn ask(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: !folder, directories: folder, multiple: false, prompt: Some("Choose".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let answer = chosen.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.look(path, window, cx);
                    }
                }
                Ok(Err(_)) => {
                    this.failed = Some(crate::workspace_view::DIALOG_FAILED);
                    cx.notify();
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// Looks for what could be run from the project at `path`, off the window's thread, and picks
    /// the first.
    pub fn look(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let talk = self.document.as_ref().and_then(|document| match document.read(cx).place() {
            TalkPlace::Folder(folder) => Some(folder.clone()),
            _ => None,
        });
        (self.project, self.picked, self.failed) = (Some((path.clone(), None)), None, None);
        // The dialog may have closed the panel by taking the press.
        self.open = true;
        cx.notify();
        let asked = path.clone();
        let looking = cx.background_executor().spawn(async move {
            let found = look_for_terminal(&path, talk.as_deref(), engine(), shell());
            let mut absent: Vec<&'static str> = found.ways.iter().map(|way| way.program).collect();
            absent.dedup();
            absent.retain(|program| !here(program));
            (found, absent)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (found, absent) = looking.await;
            this.update_in(cx, |this, window, cx| {
                // Another may have been chosen since.
                let Some((project, held)) = &mut this.project else { return };
                if *project != asked || held.is_some() {
                    return;
                }
                let any = !found.ways.is_empty();
                *held = Some(found);
                this.absent = absent;
                if any {
                    this.pick(0, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn ways(&self) -> &[Way] {
        self.project.as_ref().and_then(|(_, found)| found.as_ref()).map_or(&[], |found| &found.ways)
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.ways().get(index).map(|way| way.run.clone()) else { return };
        self.picked = Some(index);
        self.fill(run, window, cx);
        cx.notify();
    }

    /// What the command says now.
    pub fn command(&self, cx: &App) -> String {
        self.command.read(cx).value().trim().to_string()
    }

    /// What's in the way of using what's written, if anything is.
    pub fn problem(&self, cx: &App) -> Option<&'static str> {
        let command = self.command(cx);
        if command.is_empty() {
            Some(NEEDS_COMMAND)
        } else if !command_ok(&command) {
            Some(BAD_COMMAND)
        } else {
            None
        }
    }

    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.problem(cx).is_some() {
            return;
        }
        let chosen = LiveTerminalChosen { change: self.change.clone(), run: self.command(cx) };
        self.clear(window, cx);
        self.close(cx);
        cx.emit(chosen);
    }

    /// The ways found, each a row that picks it.
    fn way_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let rows = self.ways().iter().enumerate().map(|(index, way)| {
            let pick = cx.listener(move |this, _: &ClickEvent, window, cx| this.pick(index, window, cx));
            way_row(way_id(index), way, index == 0, self.picked == Some(index), pick, cx)
        });
        rows.collect()
    }

    /// What to say under the command: what's in the way, then what to know.
    fn says(&self, cx: &App) -> SharedString {
        if let Some(failed) = self.failed {
            return failed.into();
        }
        match &self.project {
            Some((_, None)) => return "Looking for what it could run…".into(),
            Some((_, Some(Found { note: Some(note), ways }))) if ways.is_empty() => return (*note).into(),
            _ => {}
        }
        if let Some(problem) = self.problem(cx) {
            return problem.into();
        }
        let picked = self.picked.and_then(|index| self.ways().get(index)).filter(|way| way.run == self.command(cx));
        match picked.map(|way| way.program).filter(|program| self.absent.contains(program)) {
            Some(program) => format!("\"{program}\" isn't installed on this computer, so it can't be run here.").into(),
            None if self.demo => IN_THE_DEMO.into(),
            None => ASKED_FIRST.into(),
        }
    }
}

/// The shell a terminal runs here unless it's told otherwise.
fn shell() -> &'static str {
    if cfg!(windows) {
        "powershell.exe"
    } else if here("bash") {
        "bash"
    } else {
        "sh"
    }
}

impl Render for LiveTerminalTool {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let project = self.project.as_ref().map(|(path, _)| SharedString::from(path.display().to_string()));
        let says = self.says(cx);
        let ways = self.way_rows(cx);
        let ready = self.problem(cx).is_none();
        let new = self.change.is_none();
        v_flex()
            .id(LIVE_TERMINAL_PANEL_ID)
            .test_support()
            .w(px(440.))
            .p_1()
            .gap_2()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Run a live terminal"))
            // A talk with a container of its own runs its terminals there, where no project is.
            .when(!self.demo, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new(LIVE_TERMINAL_FOLDER_ID)
                                .small()
                                .label("Choose project folder…")
                                .on_click(cx.listener(|this, _, window, cx| this.ask(true, window, cx))),
                        )
                        .child(
                            Button::new(LIVE_TERMINAL_FILE_ID)
                                .small()
                                .label("Choose Dockerfile or compose file…")
                                .on_click(cx.listener(|this, _, window, cx| this.ask(false, window, cx))),
                        ),
                )
            })
            .when_some(project, |this, project| this.child(div().text_xs().text_color(muted).truncate().child(project)))
            .when(!ways.is_empty(), |this| this.child(v_flex().id("live-terminal-ways").gap_1().max_h(px(240.)).overflow_y_scroll().children(ways)))
            .child(
                v_flex()
                    .id(LIVE_TERMINAL_COMMAND_ID)
                    .test_support()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child("Runs"))
                    .child(Input::new(&self.command).small().aria_label("Runs")),
            )
            .child(div().id(LIVE_TERMINAL_SAYS_ID).test_support().aria_label(says.clone()).text_xs().text_color(muted).child(says))
            .child(
                h_flex()
                    .justify_between()
                    .child(div().when(new, |this| {
                        this.child(
                            Button::new(INSERT_TERMINAL_ID)
                                .small()
                                .ghost()
                                .label("Use a recording…")
                                .accessibility_label("Terminal recording")
                                .tooltip("Put a recording of a terminal, made by asciinema, on the slide")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close(cx);
                                    window.dispatch_action(InsertTerminal.boxed_clone(), cx);
                                })),
                        )
                    }))
                    .child(
                        Button::new(LIVE_TERMINAL_DONE_ID)
                            .small()
                            .primary()
                            .label(if new { "Put on slide" } else { "Change" })
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.done(window, cx))),
                    ),
            )
    }
}
