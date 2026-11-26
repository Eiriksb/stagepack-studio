//! A talk's container: the recipe in its `demo/` folder, and what is made from it.

pub mod engine;
pub mod recipe;
pub mod ask;

use crate::document::TalkPlace;
use crate::live_terminal::{Decision, RunPermissions, SessionYes, TalkFolder};
use recipe::Recipe;

/// Whether the talk's container may be used now: `Run` only from a yes given in this session to
/// this recipe's hash, or, for a talk kept in a folder only, one remembered for that folder and
/// that hash. A talk that was said no to this session is `Refused`, and isn't asked again, and so
/// is an untitled talk, which has no `demo/`. Anything else is `Ask`: a packed talk is asked every
/// session. This is the gate before anything of the talk's reaches the engine, even its version.
pub fn may_use(talk: &TalkPlace, recipe: &Recipe, session: &SessionYes, remembered: &RunPermissions) -> Decision {
    let hash = recipe.hex();
    if session.container_refused(&hash) {
        return Decision::Refused;
    }
    if session.container_allowed(&hash) {
        return Decision::Run;
    }
    match talk {
        TalkPlace::Untitled(_) => Decision::Refused,
        TalkPlace::Packed(_) => Decision::Ask,
        TalkPlace::Folder(_) => match TalkFolder::of(talk) {
            None => Decision::Refused,
            Some(folder) if remembered.always_container(&folder, &hash) => Decision::Run,
            Some(_) => Decision::Ask,
        },
    }
}
