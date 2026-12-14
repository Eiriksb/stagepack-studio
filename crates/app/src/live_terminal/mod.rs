//! A live terminal: a program the talk names, run in a terminal of its own by a helper, and shown
//! as a recording is. The helper is a separate program, `stagepack-terminal`, spoken to in short
//! frames over its standard input and output, so the app never links a pseudo-terminal library.
//!
//! This is what runs a talk's command, so nothing here starts one by itself: a [`Session`] runs
//! only what it's given, and what asks for the yes is above it.

mod ask;
mod helper;
mod keys;
mod live;
mod permission;
mod resolve;
mod session;

pub use ask::{
    CHARACTERS_THAT_FIT, LONGEST_WORD_THAT_FITS, RUN_LONG, RUN_WORDS_BAR_ID, RUN_WORDS_SCROLLBAR, WORDS_THAT_FIT, RUN_ALWAYS_ID, RUN_ASK_ID, RUN_HEAD_ID, RUN_HEAD_LINE_ID, RUN_IN_NEW_FOLDER, RUN_LINE_ID, RUN_NOT_ASCII, RUN_NO_ID, RUN_WORDS_ID, RUN_PROGRAM_BY_PATH, RUN_PROGRAM_IN_TALK, RUN_QUESTION, RUN_WARNING, RUN_YES_ID, RUN_INTO_ID, RUN_TITLE, RUN_TITLE_ID, RUN_TYPED_FOLDER_ID, RUN_TYPED_ID, TYPE_INTO, TYPE_TITLE, RunAnswer, RunQuestion, RUN_NOTE_ID, WEB_TITLE, WebCommand, WebQuestion, ask_to_run, ask_web_to_run, shown_command,
};
pub use helper::{HELPER_ENV, find_helper};
pub use keys::{key_bytes, key_bytes_in};
pub use live::{
    COULDNT_START, DIDNT_END, LiveId, LiveTerminals, MOST_LIVE, NOT_INSTALLED, PROGRAM_ENDED, Polled, TOO_MANY, GIVE_BACK_HINT, gives_keys_back,
};
pub use permission::{
    Decision, MOST_TYPED_BYTES, Permit, Plan, RunKey, RunPermissions, SessionYes, TYPED_CONTROL, TYPED_HIDES, TYPED_TOO_LONG, TalkFolder, may_run, may_type, untypable, plain_drive_path, spelled_plainly, may_run_with_path, permit, permit_in, plan, plan_with_path, start_after_yes, start_in, words_problem,
};
pub(crate) use permission::{TypeKey, decide, hides, type_key};
pub use permission::{ContainerKey, container_key};
pub use resolve::{Program, resolve_program};
#[cfg(feature = "test-hooks")]
pub use resolve::forbid_for_tests;
pub use session::{Look, MOST_FLOOD_A_SECOND, Session, recording_stem, SessionState, THREAD_NAME, threads_running};
pub use slides_terminal::split_command;
