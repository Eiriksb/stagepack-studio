//! Background maps in the window: the yes asked for, in the editor only, when a map that loads
//! its background online is first on screen; what it's told kept with the talk's document in this
//! window, and for a talk in a folder remembered in the app's data folder, never in the talk; the
//! tiles of the stills on the slide shown wanted while it has the yes; and, every so often, the
//! stills drawn again once tiles have come: a burst of tiles is one redraw a look at most.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use slides_engine::{Basemap, Got, MapOn, TileId, TileSet, map_still_tiles, tiles_changed};

use super::*;
use crate::map_tiles::TilesAnswer;
use crate::map_tiles::ask::ask_tiles;
use crate::map_tiles::permission::TilePermissions;

/// How often the window looks at its background maps.
pub const TILES_LOOK: Duration = Duration::from_millis(100);
/// How many looks pass before the stills' tiles are wanted again, the maps on screen the same:
/// one that failed is asked for again only once the fetcher lets it be.
const WANT_AGAIN_AFTER: u32 = 10;

/// What the window keeps of its background maps.
#[derive(Default)]
pub(super) struct TilesWatch {
    /// Whether something looks every [`TILES_LOOK`]: only while the talk may have a map with a
    /// background.
    looking: bool,
    /// The talk whose remembered yes has been looked for.
    resolved_for: Option<EntityId>,
    /// What [`tiles_changed`] was at the last look.
    told: u64,
    /// Whether the source couldn't be reached at the last look.
    unreachable: bool,
    /// The tiles of each still on the slide shown, as last found, by its map.
    still_tiles: Vec<(MapOn, Arc<Vec<TileId>>)>,
    /// Whether they're being found, and the lacking wanted.
    finding: bool,
    /// The maps they were last wanted for, and how many looks ago.
    wanted_for: Vec<MapOn>,
    looks_since: u32,
    /// Whether the question is showing.
    asking: bool,
}

impl WorkspaceView {
    /// Keeps the folders said yes to in `permissions`, in place of the app's own.
    pub fn set_tile_permissions_for_test(&mut self, permissions: TilePermissions, cx: &mut Context<Self>) {
        self.tile_permissions = Some(permissions);
        self.tiles.resolved_for = None;
        self.remembered_yes(cx);
    }

    /// Starts looking at the talk's background maps every [`TILES_LOOK`], if the talk may have a
    /// map with a background and nothing looks yet; the looking ends once it has none. The
    /// remembered yes of the talk's folder is taken in first, so that its show, wherever the
    /// editor is, has it. The app's cache is looked in from now on: that sends nothing.
    pub(super) fn watch_tiles(&mut self, cx: &mut Context<Self>) {
        crate::map_tiles::install_cache();
        self.remembered_yes(cx);
        if self.tiles.looking || !self.may_have_backgrounds(cx) {
            return;
        }
        self.tiles.looking = true;
        let window = self.window_handle;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TILES_LOOK).await;
                let more = window.update(cx, |_, window, cx| this.update(cx, |this, cx| this.look_at_tiles(window, cx)));
                if !matches!(more, Ok(Ok(true))) {
                    this.update(cx, |this, _| this.tiles.looking = false).ok();
                    break;
                }
            }
        })
        .detach();
    }

    /// Whether the talk may have a map with a background: whether its text says `basemap` at all.
    fn may_have_backgrounds(&self, cx: &App) -> bool {
        self.document.as_ref().is_some_and(|document| document.read(cx).source().contains("basemap"))
    }

    /// For a talk in a folder that has no answer in this window yet, takes in the folder's
    /// remembered yes, once for each talk shown in the window: when it's opened in the window.
    fn remembered_yes(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
        if self.tiles.resolved_for == Some(document.entity_id()) {
            return;
        }
        self.tiles.resolved_for = Some(document.entity_id());
        self.allowed_by_folder(false, cx);
    }

    /// Whether the talk's folder is remembered as said yes to, read again from the file first if
    /// `again`, as another window may have written it: if it is, the talk has the yes in this
    /// window from now on.
    pub(super) fn allowed_by_folder(&mut self, again: bool, cx: &mut Context<Self>) -> bool {
        let Some(document) = self.document.clone() else { return false };
        if document.read(cx).tiles_answer() != TilesAnswer::Unasked {
            return false;
        }
        let TalkPlace::Folder(folder) = document.read(cx).place().clone() else { return false };
        let Some(permissions) = self.tile_permissions.as_mut() else { return false };
        if again {
            permissions.reload();
        }
        if !permissions.allowed(&folder) {
            return false;
        }
        document.update(cx, |document, _| document.set_tiles_answer(TilesAnswer::Allowed));
        self.slide_editor.update(cx, |editor, cx| editor.tiles_answered(cx));
        true
    }

    /// Looks at the talk's background maps: draws again the stills drawn before tiles that have
    /// come since; asks for the yes if a map on the slide shown loads its background online and
    /// the talk has no answer yet, unless a show is on; wants the tiles its stills lack while it
    /// has the yes; and has the editor say so once the source can or can't be reached. Says
    /// whether to go on looking: while the talk may have a map with a background.
    pub(super) fn look_at_tiles(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(document) = self.document.clone() else { return false };
        self.remembered_yes(cx);
        let now = tiles_changed();
        if now != self.tiles.told {
            self.tiles.told = now;
            if document.update(cx, |document, _| document.tiles_arrived()) {
                self.show_slide(cx);
            }
        }
        let online: Vec<MapOn> = document
            .update(cx, |document, _| document.maps_here())
            .into_iter()
            .map(|map| map.on)
            .filter(|on| on.basemap != Basemap::None && on.online)
            .collect();
        if !online.is_empty() && !self.tiles.asking {
            match document.read(cx).tiles_answer() {
                // Before asking, the folder's file is read again: another window may have said yes.
                TilesAnswer::Unasked if self.current_show().is_none() => {
                    if self.allowed_by_folder(true, cx) {
                        self.want_still_tiles(online, cx);
                    } else {
                        self.ask_for_tiles(window, cx);
                    }
                }
                TilesAnswer::Allowed => self.want_still_tiles(online, cx),
                TilesAnswer::Unasked | TilesAnswer::NotNow => {}
            }
        }
        let unreachable = crate::map_tiles::unreachable();
        if unreachable != self.tiles.unreachable {
            self.tiles.unreachable = unreachable;
            self.slide_editor.update(cx, |editor, cx| editor.tiles_answered(cx));
        }
        self.may_have_backgrounds(cx) || self.tiles.asking
    }

    /// Asks whether to load background maps, unless it's being asked: as *Load background maps*
    /// does, *Pack for travel*, or a map that loads its background first on screen. Says whether
    /// the question is showing: one that can't be asked now, as another dialog is open, is asked
    /// at a later look.
    pub(super) fn ask_for_tiles(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(document) = &self.document else { return false };
        if self.tiles.asking {
            return true;
        }
        let (view, asked_of) = (cx.weak_entity(), document.entity_id());
        let asked = ask_tiles(window, cx, move |answer, window, cx| {
            view.update(cx, |view, cx| view.tiles_answered(answer, asked_of, window, cx)).ok();
        });
        self.tiles.asking = asked;
        asked
    }

    /// Takes in `answer`, asked of the talk whose document is `asked_of`: kept for it in this
    /// window, and Allow remembered for its folder if it has one. A *Pack for travel* waiting for
    /// it goes on with Allow; with Not now, nothing is packed.
    fn tiles_answered(&mut self, answer: TilesAnswer, asked_of: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.tiles.asking = false;
        let pack_waiting = self.take_pack_waiting_yes();
        let Some(document) = self.document.clone().filter(|document| document.entity_id() == asked_of) else { return };
        document.update(cx, |document, _| document.set_tiles_answer(answer));
        if answer == TilesAnswer::Allowed
            && let TalkPlace::Folder(folder) = document.read(cx).place().clone()
            && let Some(permissions) = self.tile_permissions.as_mut()
            && let Err(error) = permissions.allow(&folder)
        {
            // It lasts for this window all the same.
            self.say(format!("This talk's yes to background maps couldn't be remembered ({error}), so it lasts while this window is open."), cx);
        }
        self.tiles.wanted_for.clear();
        self.slide_editor.update(cx, |editor, cx| editor.tiles_answered(cx));
        cx.notify();
        if pack_waiting && answer == TilesAnswer::Allowed {
            self.pack_maps_now(window, cx);
        }
    }

    /// Wants, off the window's thread, the tiles the stills of `maps` on the slide shown lack:
    /// when the maps on screen change, and every [`WANT_AGAIN_AFTER`] looks while they don't.
    fn want_still_tiles(&mut self, maps: Vec<MapOn>, cx: &mut Context<Self>) {
        self.tiles.looks_since += 1;
        if self.tiles.finding || (maps == self.tiles.wanted_for && self.tiles.looks_since < WANT_AGAIN_AFTER) {
            return;
        }
        let Some(document) = self.document.clone() else { return };
        let (files, tiles) = document.update(cx, |document, _| (document.files_for_export(), document.map_tiles()));
        let known = self.tiles.still_tiles.clone();
        self.tiles.finding = true;
        self.tiles.wanted_for = maps.clone();
        self.tiles.looks_since = 0;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    let found: Vec<(MapOn, Arc<Vec<TileId>>)> = maps
                        .into_iter()
                        .map(|on| {
                            let ids = known.iter().find(|(known, _)| *known == on).map(|(_, ids)| ids.clone());
                            let ids = ids.unwrap_or_else(|| Arc::new(catch_unwind(AssertUnwindSafe(|| map_still_tiles(&on, &*files))).unwrap_or_default()));
                            (on, ids)
                        })
                        .collect();
                    let set = tiles.get_or_init(|| TileSet::for_talk(&*files).0).clone();
                    let lacking: Vec<TileId> = found.iter().flat_map(|(_, ids)| ids.iter().copied()).filter(|&id| matches!(set.get(id), Got::Missing)).collect();
                    crate::map_tiles::want(&lacking);
                    found
                })
                .await;
            this.update(cx, |this, _| {
                this.tiles.finding = false;
                this.tiles.still_tiles = found;
            })
            .ok();
        })
        .detach();
    }
}
