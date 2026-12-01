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
    /// What looks every [`TILES_LOOK`].
    look: Option<Task<()>>,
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
    pub fn set_tile_permissions_for_test(&mut self, permissions: TilePermissions) {
        self.tile_permissions = Some(permissions);
    }

    /// Starts looking at the talk's background maps every [`TILES_LOOK`], for as long as the window
    /// is open. The app's cache is looked in from now on: that sends nothing.
    pub(super) fn watch_tiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tiles.look.is_some() {
            return;
        }
        crate::map_tiles::install_cache();
        self.tiles.look = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TILES_LOOK).await;
                if this.update_in(cx, |this, window, cx| this.look_at_tiles(window, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Looks at the talk's background maps: draws again the stills drawn before tiles that have
    /// come since; asks for the yes if a map on the slide shown loads its background online and
    /// the talk has no answer yet, unless a show is on; wants the tiles its stills lack while it
    /// has the yes; and has the editor say so once the source can or can't be reached.
    pub(super) fn look_at_tiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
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
            match self.tiles_answer(cx) {
                TilesAnswer::Unasked if self.current_show().is_none() => self.ask_for_tiles(window, cx),
                TilesAnswer::Allowed => self.want_still_tiles(online, cx),
                TilesAnswer::Unasked | TilesAnswer::NotNow => {}
            }
        }
        let unreachable = crate::map_tiles::unreachable();
        if unreachable != self.tiles.unreachable {
            self.tiles.unreachable = unreachable;
            self.slide_editor.update(cx, |editor, cx| editor.tiles_answered(cx));
        }
    }

    /// What the talk's window has been told about fetching tiles: for a talk in a folder that
    /// has no answer here yet, yes if that folder is remembered, as another window may have just
    /// written.
    fn tiles_answer(&mut self, cx: &mut Context<Self>) -> TilesAnswer {
        let Some(document) = self.document.clone() else { return TilesAnswer::Unasked };
        let answer = document.read(cx).tiles_answer();
        if answer != TilesAnswer::Unasked {
            return answer;
        }
        let TalkPlace::Folder(folder) = document.read(cx).place().clone() else { return answer };
        let Some(permissions) = self.tile_permissions.as_mut() else { return answer };
        permissions.reload();
        if !permissions.allowed(&folder) {
            return answer;
        }
        document.update(cx, |document, _| document.set_tiles_answer(TilesAnswer::Allowed));
        self.slide_editor.update(cx, |editor, cx| editor.tiles_answered(cx));
        TilesAnswer::Allowed
    }

    /// Asks whether to load background maps, unless it's being asked: as *Load background maps*
    /// does, or a map that loads its background first on screen. A question that can't be asked
    /// now, as another dialog is open, is asked at a later look.
    pub(super) fn ask_for_tiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = &self.document else { return };
        if self.tiles.asking {
            return;
        }
        let (view, asked_of) = (cx.weak_entity(), document.entity_id());
        let asked = ask_tiles(window, cx, move |answer, _, cx| {
            view.update(cx, |view, cx| view.tiles_answered(answer, asked_of, cx)).ok();
        });
        self.tiles.asking = asked;
    }

    /// Takes in `answer`, asked of the talk whose document is `asked_of`: kept for it in this
    /// window, and Allow remembered for its folder if it has one.
    fn tiles_answered(&mut self, answer: TilesAnswer, asked_of: EntityId, cx: &mut Context<Self>) {
        self.tiles.asking = false;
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
