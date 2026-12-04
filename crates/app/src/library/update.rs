//! Whether a talk's copy of one of your library's components has a newer one to update to, and
//! what's said of it.

use slides_components::{BuildEntry, source_hash};
use slides_engine::ComponentState;

use super::{Library, LibraryEntry};

/// What the form of a talk's copy of a component offers: an update from your library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateOffer {
    /// The talk's component.
    pub tag: String,
    /// Whether the talk's copy was changed since it was copied.
    pub changed: bool,
    /// Whether your library's is built from its source as it is, so it can be copied.
    pub ready: bool,
}

/// What *Update* offers for `entry`, the talk's index entry of a component whose source is
/// `talk_source`: only when it was copied from `library`, by its id, the library has the
/// component it was copied from, and that one's source is no longer what was copied, nor what
/// the talk's copy is now, as it is once the talk's copy was given back.
pub fn offer(library: &Library, entry: &BuildEntry, talk_source: &[u8]) -> Option<UpdateOffer> {
    offer_from(library.id(), &library.entries(), entry, talk_source)
}

/// [`offer`], from the library's id and its components as last looked at, as the window keeps
/// them, so that nothing in the library is read again.
pub fn offer_from(id: &str, entries: &[LibraryEntry], entry: &BuildEntry, talk_source: &[u8]) -> Option<UpdateOffer> {
    let origin = entry.origin.as_ref()?;
    if origin.library != id {
        return None;
    }
    let theirs = entries.iter().find(|theirs| theirs.tag == origin.name)?;
    let talks = source_hash(talk_source);
    if theirs.source_hash == origin.source_hash || theirs.source_hash == talks {
        return None;
    }
    Some(UpdateOffer {
        tag: entry.tag.clone(),
        changed: talks != origin.source_hash,
        ready: theirs.state == ComponentState::UpToDate,
    })
}

/// What the form says when your library has a newer `tag`.
pub fn newer(tag: &str) -> String {
    format!("Your library has a newer {tag}.")
}

/// What the form adds when the talk's copy was changed since it was copied.
pub const CHANGED_SINCE: &str = "This talk's copy was changed since it was copied.";

/// What *Update* asks over a talk's copy that was changed.
pub fn replace_changes(tag: &str) -> String {
    format!("Replace this talk's changes to {tag} with your library's?")
}

/// What *Add to my library* asks when your library has a component of that name.
pub fn name_taken(tag: &str) -> String {
    format!("Your library already has a {tag}.")
}

/// What *Show changes* says in place of changes too long to list.
pub const TOO_LONG_TO_SHOW: &str = "These are too long to show here.";
