//! A talk's container: the recipe in its `demo/` folder, and what is made from it.

pub mod container;
pub mod engine;
pub mod recipe;
pub mod ask;
pub mod jobs;
pub mod tar;

pub use container::{Container, Demos};
pub use recipe::archive_digest;

use crate::document::TalkPlace;
use crate::live_terminal::{Decision, RunPermissions, SessionYes, TalkFolder, container_key};
use recipe::Recipe;

/// Whether `key`'s talk has a yes for it this session or remembered: `archive` `None` is the yes
/// to build, or to start what was built here; `Some` is the yes to load that exact archive.
fn has_yes(talk: &TalkPlace, recipe: &Recipe, archive: Option<&str>, session: &SessionYes, remembered: &RunPermissions) -> Option<bool> {
    let hash = recipe.hex();
    let key = container_key(talk, &hash, archive)?;
    if session.container_allowed(&key) {
        return Some(true);
    }
    if session.container_refused(&key) {
        return Some(false);
    }
    // Only a talk kept in a folder is remembered for.
    let kept = TalkFolder::of(talk).is_some_and(|folder| remembered.always_container(&folder, &hash, archive));
    kept.then_some(true)
}

/// Whether the talk's container may be built, or started, now: `Run` from a yes to this talk's
/// recipe (this session, or remembered for the folder), or, when `archive` is the sha256 of the
/// packed image in place, from the yes to load that exact archive. A load is never covered by this
/// (see [`may_load`]). `Refused` for a talk that was said no to this session, and for an untitled
/// talk, which has no `demo/`; anything else is `Ask` (a packed talk is asked every session). This
/// is the gate before anything of the talk's reaches the engine, even its version.
pub fn may_use(talk: &TalkPlace, recipe: &Recipe, archive: Option<&str>, session: &SessionYes, remembered: &RunPermissions) -> Decision {
    let hash = recipe.hex();
    if container_key(talk, &hash, None).is_none() {
        return Decision::Refused;
    }
    let by_recipe = has_yes(talk, recipe, None, session, remembered);
    let by_archive = archive.and_then(|archive| has_yes(talk, recipe, Some(archive), session, remembered));
    match (by_recipe, by_archive) {
        (Some(true), _) | (_, Some(true)) => Decision::Run,
        (Some(false), _) => Decision::Refused,
        _ => Decision::Ask,
    }
}

/// Whether the packed image with the sha256 `archive` may be loaded now: only from a yes to load
/// that exact archive, for this talk and recipe. A yes to build is never one to load.
pub fn may_load(talk: &TalkPlace, recipe: &Recipe, archive: &str, session: &SessionYes, remembered: &RunPermissions) -> Decision {
    match has_yes(talk, recipe, Some(archive), session, remembered) {
        Some(true) => Decision::Run,
        Some(false) => Decision::Refused,
        None if container_key(talk, &recipe.hex(), Some(archive)).is_none() => Decision::Refused,
        None => Decision::Ask,
    }
}
