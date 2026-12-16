//! The Insert tab's Web page tool: a panel that puts a running page or app on the slide. A
//! project's folder, or its Dockerfile or compose file, is chosen in the system's dialog, the
//! ways to start it that were found ([`crate::live_web::suggest`]) are listed, and picking one
//! fills in the address and the commands, which can be changed or written by hand. Nothing is
//! run here: the show asks before it starts anything. The inspector opens the same panel to
//! change a web page that's on a slide.

use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use slides_engine::web_address_ok;

use crate::document::{Document, Selected, TalkPlace};
use crate::live_terminal::resolve_program;
use crate::live_web::suggest::{Found, Way, command_ok, look_at};

pub const WEB_PAGE_PANEL_ID: &str = "web-page-panel";
pub const WEB_PAGE_FOLDER_ID: &str = "web-page-folder";
pub const WEB_PAGE_FILE_ID: &str = "web-page-file";
pub const WEB_PAGE_ADDRESS_ID: &str = "web-page-address";
pub const WEB_PAGE_RUN_ID: &str = "web-page-run";
pub const WEB_PAGE_STOP_ID: &str = "web-page-stop";
/// What's in the way of putting the page on the slide, or what to know about the project.
pub const WEB_PAGE_SAYS_ID: &str = "web-page-says";
pub const WEB_PAGE_DONE_ID: &str = "web-page-done";

pub const NEEDS_ADDRESS: &str = "Write the page's address, such as http://localhost:8080/.";
pub const ONLY_LOCAL: &str = "The address must be on this computer: http://localhost or http://127.0.0.1, with a port if it has one.";
pub const BAD_COMMAND: &str = "A command here can't be run as it's written. Check its quotes and spaces.";
pub const STOP_ALONE: &str = "Write what starts it too, or leave out what stops it.";

/// The id of the button that picks way `index`.
pub fn way_id(index: usize) -> SharedString {
    format!("web-page-way-{index}").into()
}

/// What was chosen: a web page to put on the slide, or what `change`, one on a slide, is to be.
#[derive(Clone, Debug, PartialEq)]
pub struct WebPageChosen {
    pub change: Option<Selected>,
    pub src: String,
    pub run: Option<String>,
    pub stop: Option<String>,
    /// How long to wait for it, when a way that was found says.
    pub wait: Option<u32>,
}

// Opens the panel to change the web page selected.
actions!(web_page_tool, [ChangeWebPage]);

impl EventEmitter<WebPageChosen> for WebPageTool {}

pub struct WebPageTool {
    document: Option<Entity<Document>>,
    open: bool,
    /// The web page being changed, rather than a new one.
    change: Option<Selected>,
    /// The project chosen, and what was found in it once it's been looked at.
    project: Option<(PathBuf, Option<Found>)>,
    picked: Option<usize>,
    /// The programs the ways need that aren't on this computer.
    absent: Vec<&'static str>,
    address: Entity<InputState>,
    run: Entity<InputState>,
    stop: Entity<InputState>,
    /// The dialog's failure, if it couldn't be shown.
    failed: Option<&'static str>,
    _subscriptions: Vec<Subscription>,
}

impl WebPageTool {
    pub fn new(document: Option<Entity<Document>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("http://localhost:8080/"));
        let run = cx.new(|cx| InputState::new(window, cx).placeholder("Nothing: it's already running"));
        let stop = cx.new(|cx| InputState::new(window, cx).placeholder("Nothing"));
        let _subscriptions = [&address, &run, &stop]
            .map(|input| {
                cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                    if let InputEvent::Change = event {
                        cx.notify();
                    }
                })
            })
            .into();
        WebPageTool { document, open: false, change: None, project: None, picked: None, absent: Vec::new(), address, run, stop, failed: None, _subscriptions }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// What the panel holds the keyboard by as it opens.
    pub fn focus(&self, cx: &App) -> FocusHandle {
        self.address.read(cx).focus_handle(cx)
    }

    /// Opens the panel for a new web page, or closes it. What was found and written is kept
    /// until it's used, so a click outside loses nothing.
    pub fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        if open && self.change.is_some() {
            self.clear(window, cx);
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

    /// Opens the panel to change `thing`, a web page with this address and these commands.
    pub fn open_to_change(&mut self, thing: Selected, [src, run, stop]: [String; 3], window: &mut Window, cx: &mut Context<Self>) {
        self.clear(window, cx);
        self.change = Some(thing);
        self.fill([src, run, stop], window, cx);
        self.open = true;
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.change, self.project, self.picked, self.failed) = (None, None, None, None);
        self.fill(Default::default(), window, cx);
    }

    fn fill(&mut self, values: [String; 3], window: &mut Window, cx: &mut Context<Self>) {
        for (input, value) in [&self.address, &self.run, &self.stop].into_iter().zip(values) {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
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

    /// Looks for the ways to start the project at `path`, off the window's thread, and picks the
    /// first.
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
            let found = look_at(&path, talk.as_deref(), engine());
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
        let Some(way) = self.ways().get(index).cloned() else { return };
        self.picked = Some(index);
        self.fill([way.address.unwrap_or_default(), way.run, way.stop.unwrap_or_default()], window, cx);
        cx.notify();
    }

    /// What the address and the two commands say now.
    pub fn values(&self, cx: &App) -> [String; 3] {
        [&self.address, &self.run, &self.stop].map(|input| input.read(cx).value().trim().to_string())
    }

    /// What's in the way of using what's written, if anything is.
    pub fn problem(&self, cx: &App) -> Option<&'static str> {
        let [src, run, stop] = self.values(cx);
        if src.is_empty() {
            Some(NEEDS_ADDRESS)
        } else if !web_address_ok(&src) {
            Some(ONLY_LOCAL)
        } else if run.is_empty() && !stop.is_empty() {
            Some(STOP_ALONE)
        } else if [run, stop].iter().any(|command| !command.is_empty() && !command_ok(command)) {
            Some(BAD_COMMAND)
        } else {
            None
        }
    }

    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.problem(cx).is_some() {
            return;
        }
        let [src, run, stop] = self.values(cx);
        let written = |text: String| (!text.is_empty()).then_some(text);
        let wait = self.picked.and_then(|index| self.ways().get(index)).filter(|way| way.run == run).map(|way| way.wait);
        let chosen = WebPageChosen { change: self.change.clone(), src, run: written(run), stop: written(stop), wait };
        self.clear(window, cx);
        self.close(cx);
        cx.emit(chosen);
    }

    /// The ways found, each a row that picks it.
    fn way_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (muted, border, chosen, hover, radius) =
            (cx.theme().muted_foreground, cx.theme().border, cx.theme().primary, cx.theme().accent, cx.theme().radius);
        self.ways()
            .iter()
            .enumerate()
            .map(|(index, way)| {
                let on = self.picked == Some(index);
                let name = SharedString::from(if index == 0 { format!("{} (suggested)", way.title) } else { way.title.clone() });
                v_flex()
                    .id(way_id(index))
                    .test_support()
                    .aria_label(name.clone())
                    .px_2()
                    .py_1()
                    .border_1()
                    .border_color(if on { chosen } else { border })
                    .rounded(radius)
                    .cursor_pointer()
                    .hover(move |row| row.bg(hover))
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .text_sm()
                            .child(name)
                            .child(div().text_xs().text_color(muted).child(SharedString::from(way.from.clone()))),
                    )
                    .when(!way.about.is_empty(), |row| row.child(div().text_xs().text_color(muted).child(SharedString::from(way.about.clone()))))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick(index, window, cx)))
                    .into_any_element()
            })
            .collect()
    }

    /// What to say under the fields: what's in the way, then what to know.
    fn says(&self, cx: &App) -> SharedString {
        if let Some(failed) = self.failed {
            return failed.into();
        }
        match &self.project {
            Some((_, None)) => return "Looking for ways to start it…".into(),
            Some((_, Some(Found { note: Some(note), ways }))) if ways.is_empty() && self.values(cx).iter().all(String::is_empty) => {
                return (*note).into();
            }
            _ => {}
        }
        if let Some(problem) = self.problem(cx) {
            return problem.into();
        }
        let missing = self.picked.and_then(|index| self.ways().get(index)).map(|way| way.program).filter(|program| self.absent.contains(program));
        match missing {
            Some(program) => format!("\"{program}\" isn't installed on this computer, so it can't be started here.").into(),
            None if self.run.read(cx).value().trim().is_empty() => "The page must be running when you present.".into(),
            None => "Started when the show starts, after asking you. Rehearse to try it.".into(),
        }
    }
}

/// Whether `program` is on this computer.
fn here(program: &str) -> bool {
    resolve_program(program, None::<&Path>, std::env::var_os("PATH").as_deref()).is_ok()
}

/// The program containers are run with here: Docker, unless there's only Podman.
fn engine() -> &'static str {
    if !here("docker") && here("podman") { "podman" } else { "docker" }
}

impl Render for WebPageTool {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let field = |id: &'static str, label: &'static str, input: &Entity<InputState>| {
            v_flex()
                .id(id)
                .test_support()
                .gap_1()
                .child(div().text_xs().text_color(muted).child(label))
                .child(Input::new(input).small().aria_label(label))
        };
        let project = self.project.as_ref().map(|(path, _)| SharedString::from(path.display().to_string()));
        let says = self.says(cx);
        let ways = self.way_rows(cx);
        let ready = self.problem(cx).is_none();
        v_flex()
            .id(WEB_PAGE_PANEL_ID)
            .test_support()
            .w(px(440.))
            .p_1()
            .gap_2()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Show a running page or app"))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new(WEB_PAGE_FOLDER_ID)
                            .small()
                            .label("Choose project folder…")
                            .on_click(cx.listener(|this, _, window, cx| this.ask(true, window, cx))),
                    )
                    .child(
                        Button::new(WEB_PAGE_FILE_ID)
                            .small()
                            .label("Choose Dockerfile or compose file…")
                            .on_click(cx.listener(|this, _, window, cx| this.ask(false, window, cx))),
                    ),
            )
            .when_some(project, |this, project| this.child(div().text_xs().text_color(muted).truncate().child(project)))
            .when(!ways.is_empty(), |this| this.child(v_flex().id("web-page-ways").gap_1().max_h(px(200.)).overflow_y_scroll().children(ways)))
            .child(field(WEB_PAGE_ADDRESS_ID, "Address", &self.address))
            .child(field(WEB_PAGE_RUN_ID, "Starts it with", &self.run))
            .child(field(WEB_PAGE_STOP_ID, "Stops it with", &self.stop))
            .child(div().id(WEB_PAGE_SAYS_ID).test_support().aria_label(says.clone()).text_xs().text_color(muted).child(says))
            .child(
                h_flex().justify_end().child(
                    Button::new(WEB_PAGE_DONE_ID)
                        .small()
                        .primary()
                        .label(if self.change.is_some() { "Change" } else { "Put on slide" })
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| this.done(window, cx))),
                ),
            )
    }
}
