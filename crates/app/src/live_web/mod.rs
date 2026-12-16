//! What serves a show's live web pages: the talk's `run` commands, started after the owner's yes,
//! and its `stop` commands, run when the show ends. A talk is untrusted, so nothing here starts a
//! command without a `Run` from the terminal's own [`decide`]: the same yes, for the same exact
//! words, whatever tag uses them.
//!
//! The same `run` (or `stop`), word for word, is asked about once and started once. When the show
//! starts each page is checked first; one that already answers is left alone, and its `stop` isn't
//! run: the talk only stops what it started. Only a `run` that exits with an error has failed; one
//! that exits 0, leaving a service behind, is waited on as one still running is.

#[cfg(unix)]
mod guard;
mod probe;
mod process;
pub mod suggest;

use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use slides_engine::Deck;

use crate::document::TalkPlace;
use crate::live_terminal::{Decision, Plan, RunAnswer, RunPermissions, SessionYes, TalkFolder, WebCommand, WebQuestion, decide, plan, spelled_plainly, split_command};
use process::Running;

pub use probe::page_answers;
#[cfg(unix)]
pub use guard::{GUARD_ARG, guard_main};
#[cfg(all(unix, feature = "test-hooks"))]
pub use guard::use_guard_program;

/// How long one check of a page may take.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
/// How often a page that hasn't answered is checked.
pub const PROBE_EVERY: Duration = Duration::from_millis(500);
/// How long a `run` still running at the end is given to end when asked, before it's made to.
pub const END_GRACE: Duration = Duration::from_secs(3);
/// How long a `stop` is given to finish.
pub const STOP_WAIT: Duration = Duration::from_secs(10);
/// How long after a `run` exits with an error its last words are waited for.
const OUTPUT_WAIT: Duration = Duration::from_millis(500);

/// What a page's box shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageState {
    /// Not answering yet: *Starting…*
    Starting,
    /// It answers: the live page.
    Up,
    /// It didn't answer within its `wait`.
    TimedOut { secs: u32 },
    /// Its `run`, as written, stopped with an error, with the last line it printed that isn't
    /// blank. A `run` that can't be run at all (the terminal's checks refuse it) fails with none.
    Failed { command: String, last_line: Option<String> },
    /// An empty or refused `src`: the card, never checked.
    Card,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Run,
    Stop,
}

/// Where a `run` is.
enum Life {
    NotStarted,
    /// Started; `exited` is when its first process ended, and whether with exit 0.
    Started { exited: Option<(bool, Instant)> },
    /// It ended by itself (`ok` for exit 0), or couldn't start, or was ended.
    Ended { ok: bool, last_line: Option<String> },
}

/// One distinct command.
struct Command {
    kind: Kind,
    /// As the talk writes it.
    text: String,
    /// The words it splits into, which make it distinct.
    words: Vec<String>,
    /// What it runs and what its yes is for, or why it can't be run.
    plan: Result<Plan, String>,
    /// Whether it has a `Run` from [`decide`], as [`WebRuns::begin`] found.
    allowed: bool,
    /// Whether this show started it: only then is its page's `stop` run.
    ours: bool,
    life: Life,
    /// What it started, kept for the whole show whatever its first process does, so that what
    /// it leaves behind is ended with the show.
    process: Option<Running>,
}

/// One distinct `src`, with the `run`, `stop` and `wait` of the first tag that shows it.
struct Page {
    src: String,
    run: Option<usize>,
    stop: Option<usize>,
    wait_secs: u32,
    /// The check under way, and when the last one started.
    probe: Option<JoinHandle<bool>>,
    probed_at: Option<Instant>,
    /// What the first check found, once it has.
    first: Option<bool>,
    up: bool,
    deadline: Option<Instant>,
    timed_out: bool,
}

impl Page {
    fn card(&self) -> bool {
        self.src.is_empty()
    }
}

/// The web pages of one show and what serves them. Dropping it ends the show's commands as
/// [`WebRuns::end`] does, and waits as long, so drop it where a wait does no harm.
pub struct WebRuns {
    place: TalkPlace,
    commands: Vec<Command>,
    pages: Vec<Page>,
    /// The new empty folder a packed or untitled talk's commands run in, made when first needed.
    scratch: Option<PathBuf>,
    begun: bool,
    ended: bool,
}

impl WebRuns {
    /// The pages of `deck`, a talk kept at `place`, with their distinct `run`s and `stop`s.
    pub fn of(deck: &mut Deck, place: &TalkPlace) -> WebRuns {
        let mut runs = WebRuns { place: place.clone(), commands: Vec::new(), pages: Vec::new(), scratch: None, begun: false, ended: false };
        for (_, _, on) in deck.webs() {
            if runs.pages.iter().any(|page| page.src == on.src) {
                continue;
            }
            let card = on.src.is_empty();
            // A card never starts anything, nor a stop with nothing it stops.
            let run = on.run.as_deref().filter(|_| !card).map(|text| runs.command(Kind::Run, text));
            let stop = on.stop.as_deref().filter(|_| run.is_some()).map(|text| runs.command(Kind::Stop, text));
            runs.pages.push(Page {
                src: on.src.clone(),
                run,
                stop,
                wait_secs: on.wait_secs,
                probe: None,
                probed_at: None,
                first: None,
                up: false,
                deadline: None,
                timed_out: false,
            });
        }
        runs
    }

    /// The command `text` of `kind`, once for the same words.
    fn command(&mut self, kind: Kind, text: &str) -> usize {
        let split = split_command(text);
        let words = split.clone().unwrap_or_else(|_| vec![text.to_string()]);
        if let Some(index) = self.commands.iter().position(|one| one.kind == kind && one.words == words) {
            return index;
        }
        let plan = split.and_then(|words| plan(&self.place, &words));
        self.commands.push(Command { kind, text: text.to_string(), words, plan, allowed: false, ours: false, life: Life::NotStarted, process: None });
        self.commands.len() - 1
    }

    /// Whether a command may matter: a `run` that can be run, or a `stop` of a page whose `run` can.
    fn may_start(&self, index: usize) -> bool {
        self.pages.iter().any(|page| {
            let run_ok = page.run.is_some_and(|run| self.commands[run].plan.is_ok());
            run_ok && (page.run == Some(index) || page.stop == Some(index)) && self.commands[index].plan.is_ok()
        })
    }

    /// The plans of the commands still to be asked about, each yes once, in the order written.
    fn to_ask(&self, yes: &SessionYes, perms: &RunPermissions) -> Vec<usize> {
        let mut asked: Vec<usize> = Vec::new();
        for (index, command) in self.commands.iter().enumerate() {
            let Ok(plan) = &command.plan else { continue };
            if !self.may_start(index) || decide(plan, yes, perms) != Decision::Ask {
                continue;
            }
            let same_key = |other: &usize| self.commands[*other].plan.as_ref().is_ok_and(|other| other.key() == plan.key());
            if !asked.iter().any(same_key) {
                asked.push(index);
            }
        }
        asked
    }

    /// The lines of the one question, `Runs …` or `Stops with …`, for every command that has no yes
    /// or no yet, in the order written. Empty when there's nothing to ask.
    pub fn needs_asking(&self, yes: &SessionYes, perms: &RunPermissions) -> Vec<String> {
        self.question(yes, perms).map(|question| question.lines()).unwrap_or_default()
    }

    /// The one question to ask with [`ask_web_to_run`](crate::live_terminal::ask_web_to_run), or
    /// none when there's nothing to ask: each command as [`Self::needs_asking`] lists them, with
    /// what to know about its program, and the folder they run in.
    pub fn question(&self, yes: &SessionYes, perms: &RunPermissions) -> Option<WebQuestion> {
        let commands: Vec<WebCommand> = self
            .to_ask(yes, perms)
            .into_iter()
            .filter_map(|index| {
                let command = &self.commands[index];
                let plan = command.plan.as_ref().ok()?;
                Some(WebCommand {
                    stops: command.kind == Kind::Stop,
                    words: plan.shown_words(),
                    program_in_talk: plan.program_in_talk(),
                    program_by_path: plan.program_named_by_path(),
                })
            })
            .collect();
        let folder = TalkFolder::of(&self.place).map(|folder| spelled_plainly(folder.path()));
        (!commands.is_empty()).then_some(WebQuestion { commands, folder })
    }

    /// Whether *Always for this folder* can be offered: only for a talk kept in a folder.
    pub fn can_always(&self) -> bool {
        TalkFolder::of(&self.place).is_some()
    }

    /// Takes in the answer to the question [`Self::needs_asking`] made, for each command it asked
    /// about. Says whether every *Always* was kept; one that couldn't be written is still a yes for
    /// this session.
    pub fn answered(&mut self, answer: RunAnswer, yes: &mut SessionYes, perms: &mut RunPermissions) -> bool {
        let mut kept = true;
        for index in self.to_ask(yes, perms) {
            let Ok(plan) = &self.commands[index].plan else { continue };
            let key = plan.key();
            match answer {
                RunAnswer::DontRun => yes.refuse(key),
                RunAnswer::Run => yes.allow(key),
                RunAnswer::Always => {
                    yes.allow(key);
                    kept &= plan.folder().is_some_and(|folder| perms.remember(folder, key.command()).is_ok());
                }
            }
        }
        kept
    }

    /// Starts the show's pages at `now`: each command's yes is looked at, once, and each page is
    /// checked. What a page that doesn't answer needs is started by [`Self::step`] once its first
    /// check is back.
    pub fn begin(&mut self, now: Instant, yes: &SessionYes, perms: &RunPermissions) {
        if self.begun || self.ended {
            return;
        }
        self.begun = true;
        for index in 0..self.commands.len() {
            let may_start = self.may_start(index);
            let command = &mut self.commands[index];
            command.allowed = may_start && command.plan.as_ref().is_ok_and(|plan| decide(plan, yes, perms) == Decision::Run);
        }
        for page in self.pages.iter_mut().filter(|page| !page.card()) {
            page.deadline = Some(now + Duration::from_secs(u64::from(page.wait_secs)));
            probe(page, now);
        }
    }

    /// Looks at the checks and the commands at `now`.
    pub fn step(&mut self, now: Instant) {
        if !self.begun || self.ended {
            return;
        }
        for index in 0..self.pages.len() {
            let page = &mut self.pages[index];
            if page.card() {
                continue;
            }
            if let Some(answered) = page.probe.take_if(|probe| probe.is_finished()).map(|probe| probe.join().unwrap_or(false)) {
                page.up |= answered;
                if page.first.is_none() {
                    page.first = Some(answered);
                    if !answered && let Some(run) = page.run {
                        self.start_run(run);
                    }
                }
            }
            let page = &mut self.pages[index];
            if page.deadline.is_some_and(|deadline| now >= deadline) {
                page.timed_out = true;
            }
            // A page is checked until it answers, even once its wait is over.
            if !page.up && page.probe.is_none() && page.probed_at.is_none_or(|at| now >= at + PROBE_EVERY) {
                probe(page, now);
            }
        }
        for command in self.commands.iter_mut().filter(|command| command.kind == Kind::Run) {
            let (Life::Started { exited }, Some(process)) = (&mut command.life, &mut command.process) else { continue };
            if exited.is_none()
                && let Some(ok) = process.exited()
            {
                *exited = Some((ok, now));
            }
            if let Some((ok, at)) = *exited
                && (process.output_read() || now >= at + OUTPUT_WAIT)
            {
                command.life = Life::Ended { ok, last_line: if ok { None } else { process.last_line() } };
            }
        }
    }

    /// Starts the `run` at `index`, if it has a yes and hasn't been started.
    fn start_run(&mut self, index: usize) {
        let folder = match self.folder() {
            Ok(folder) => folder,
            Err(why) => {
                let command = &mut self.commands[index];
                if command.allowed && matches!(command.life, Life::NotStarted) {
                    command.life = Life::Ended { ok: false, last_line: Some(why) };
                }
                return;
            }
        };
        let command = &mut self.commands[index];
        if !matches!(command.life, Life::NotStarted) {
            return;
        }
        let plan = match &command.plan {
            Ok(plan) => plan,
            // One the terminal's checks refuse is never started, and says so.
            Err(_) => {
                command.life = Life::Ended { ok: false, last_line: None };
                return;
            }
        };
        if !command.allowed {
            return;
        }
        let words = plan.key().command();
        command.life = match Running::start(&words[0], &words[1..], &folder, true, Duration::ZERO) {
            Ok(process) => {
                command.ours = true;
                command.process = Some(process);
                Life::Started { exited: None }
            }
            Err(error) => Life::Ended { ok: false, last_line: Some(error.to_string()) },
        };
    }

    /// Where the commands run: the talk's folder, or for a packed or untitled talk a new empty one.
    fn folder(&mut self) -> Result<PathBuf, String> {
        if let Some(folder) = TalkFolder::of(&self.place) {
            return Ok(spelled_plainly(folder.path()));
        }
        if let Some(scratch) = &self.scratch {
            return Ok(scratch.clone());
        }
        let scratch = new_folder().map_err(|error| error.to_string())?;
        self.scratch = Some(scratch.clone());
        Ok(scratch)
    }

    /// What the box of the page at `src` shows.
    pub fn state_of(&self, src: &str) -> PageState {
        let Some(page) = self.pages.iter().find(|page| page.src == src).filter(|page| !page.card()) else {
            return PageState::Card;
        };
        if page.up {
            return PageState::Up;
        }
        if let Some(run) = page.run {
            let command = &self.commands[run];
            if let Life::Ended { ok: false, last_line } = &command.life {
                return PageState::Failed { command: command.text.clone(), last_line: last_line.clone() };
            }
        }
        if page.timed_out {
            return PageState::TimedOut { secs: page.wait_secs };
        }
        PageState::Starting
    }

    /// What each page's box shows, in the order written: it changes when any of them does.
    pub fn states(&self) -> Vec<PageState> {
        self.pages.iter().map(|page| self.state_of(&page.src)).collect()
    }

    /// How many `run`s this show started.
    pub fn started(&self) -> usize {
        self.commands.iter().filter(|command| command.ours).count()
    }

    /// Ends the show's commands, once: each `run` still running is ended with everything it
    /// started (asked, then made after [`END_GRACE`]), then each allowed `stop` of a page whose
    /// `run` this show started is run once, in the order written, and given [`STOP_WAIT`]. This
    /// waits for all of that.
    pub fn end(&mut self) {
        if self.ended {
            return;
        }
        self.ended = true;
        for page in &mut self.pages {
            page.probe = None;
        }
        // Every tree this show started is asked to end at once, whether or not its first process
        // has (one that exited 0 may have left a service behind), and given one grace together.
        let mut started: Vec<Running> = self.commands.iter_mut().filter(|command| command.kind == Kind::Run).filter_map(|command| command.process.take()).collect();
        for process in &mut started {
            process.ask_to_end();
        }
        let until = Instant::now() + END_GRACE;
        for process in &mut started {
            process.finish_ending(until);
        }
        for index in 0..self.commands.len() {
            let command = &self.commands[index];
            if command.kind != Kind::Stop || !command.allowed {
                continue;
            }
            // Only a page that didn't answer at first had its run started for it.
            let ran_ours = self
                .pages
                .iter()
                .any(|page| page.stop == Some(index) && page.first == Some(false) && page.run.is_some_and(|run| self.commands[run].ours));
            let Ok(plan) = &command.plan else { continue };
            if !ran_ours {
                continue;
            }
            let words = plan.key().command().to_vec();
            let Ok(folder) = self.folder() else { continue };
            if let Ok(mut process) = Running::start(&words[0], &words[1..], &folder, false, STOP_WAIT) {
                self.commands[index].ours = true;
                process.wait_for(STOP_WAIT);
                // Whatever it left, or itself if it's still going, ends now.
                process.ask_to_end();
                process.finish_ending(Instant::now());
            }
        }
        if let Some(scratch) = self.scratch.take() {
            let _ = std::fs::remove_dir_all(scratch);
        }
    }
}

impl Drop for WebRuns {
    /// A show that goes without ending its pages still ends what it started.
    fn drop(&mut self) {
        self.end();
    }
}

/// Starts a check of `page` at `now`.
fn probe(page: &mut Page, now: Instant) {
    let src = page.src.clone();
    page.probed_at = Some(now);
    page.probe = std::thread::Builder::new().name("web-page-check".into()).spawn(move || page_answers(&src, PROBE_TIMEOUT)).ok();
}

/// A new empty folder for a packed or untitled talk's commands.
fn new_folder() -> std::io::Result<PathBuf> {
    static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = MADE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let folder = std::env::temp_dir().join(format!("stagepack-web-{}-{nanos}-{count}", std::process::id()));
    std::fs::create_dir(&folder)?;
    Ok(folder)
}

