//! Maps of a talk's own data: GeoJSON, GPX and CSV files in its `assets/` folder, over a
//! background map of vector tiles.

use slides_format::Tag;

use crate::{Basemap, MapOn, Rect, StyleAttrs};

mod basemap;
mod data;
mod draw;
mod mvt;
mod pmtiles;
mod pool;
mod scene;
mod style;
mod tiles;
mod view;

pub use basemap::{BasemapStyle, Ground, MAP_ATTRIBUTION, basemap_name, basemap_style, ground_labels_tried_on_this_thread, map_attribution};
pub use data::{Bounds, Feature, LonLat, MAP_MOST_BYTES, MAP_MOST_FIELD_BYTES, MAP_MOST_FILES, MAP_MOST_VERTICES, MapData, MapLayer, Shape, most_geojson_objects_held, read_map_data};
pub use pool::set_map_draw_threads;
pub use mvt::{TileFeature, TileLayer, TileShape, TileUnread, TileValue, VectorTile, read_tile};
pub use pmtiles::{MAP_MOST_TILES_FILE, PMTILES_HEAD_BYTES, PackedTiles, pmtiles_head_fits, tile_gzipped, tiles_too_large, tiles_unread, write_pmtiles, write_pmtiles_in_leaves};
pub use tiles::{Got, MAP_MOST_TILE_ZOOM, MAP_TILE_MEMORY, MAP_TILES_FILE, TileCache, TileId, TileSet, TilesBox, note_tiles_arrived, set_tile_cache, tile_zoom, tiles_box, tiles_changed, tiles_seen, view_tiles_box};
pub use draw::{GroundLabel, LabelsPlaced, MAP_LABEL_SIZE, MAP_MASK_BUDGET, MAP_POINT_BUDGET, MapLook, Projected, draw_map, draw_map_holding, draw_map_attribution, draw_map_within, feature_at, feature_panel, label_boxes, map_ground, map_labels_placed, panel_lines, panel_place};
pub use scene::{GroundView, Heights, MAP_GROUND_MOST_SIDE, MAP_GROUND_SPAN, MAP_MOST_HEIGHT_M, MAP_SCENE_MOST_VERTICES, MapScene, Picked, RaisedBox, build_map_scene, draw_tilted_map, feature_at_tilted, feature_heights, fill_clear_with_ground, finish_tilted_frame, ground_point, ground_still_fits, ground_view, raised_boxes, scene_for_card, scene_view, tilted_scene, tilted_scene_keeping, KeptGround};
pub use style::{MAP_LINE_WIDTH, MAP_POINT_SIZE, MapStyle, layer_styles};
pub(crate) use style::style_path;
pub use view::{MAP_MOST_LATITUDE, MAP_MOST_TILT, MAP_MOST_VIEWS, MAP_MOST_ZOOM, MAP_WORLD, MapAim, MapView, MapViewUnread, from_world, map_aim, map_bounds, to_world, unwrap_ring, unwrapped_lon};

/// What's needed to find what a map can't show, found without reading its files: its map, what
/// its tag says, and the talk's theme. [`MapProblemAsked::find`] reads its files, so it's for a
/// thread that can wait for them.
#[derive(Clone, Debug)]
pub struct MapProblemAsked {
    pub on: MapOn,
    said: Vec<String>,
    theme: toolkit::Theme,
}

impl MapProblemAsked {
    pub(crate) fn new(on: MapOn, said: Vec<String>, theme: toolkit::Theme) -> MapProblemAsked {
        MapProblemAsked { on, said, theme }
    }

    /// The first plain sentence saying what the map can't show, if there's one: that it has no
    /// data, then what reading its files from `files` said, in order, then which style files
    /// can't be read, then what its tag gives that it can't read or show, then, for a map whose
    /// starting view, or else one of its views, is tilted, that its raised shapes are too many
    /// for that view's scene.
    pub fn find(self, files: &dyn crate::TalkFiles) -> Option<String> {
        let read = read_map_data(files, &self.on.srcs);
        let (styles, unread) = layer_styles(&self.on, &read, files, &self.theme);
        let first = read.notices.iter().cloned().chain(unread).chain(self.said).next();
        first.or_else(|| too_many_raised(&self.on, &read, &styles, &self.theme))
    }
}

/// [`MAP_TOO_MANY_RAISED`], if the scene of the first tilted view of the map `on`, its starting
/// view then its views, holds more raised corners than a scene can. The scene is built, with no
/// ground picture, so it's for a thread that can wait for it.
fn too_many_raised(on: &MapOn, data: &MapData, styles: &[MapStyle], theme: &toolkit::Theme) -> Option<String> {
    let view = on.start.into_iter().chain(on.views.iter().copied()).find(|view| view.cleaned().tilt > 0.0)?;
    let heights = feature_heights(data, styles);
    if heights.layers.iter().flatten().all(Option::is_none) {
        return None;
    }
    let projected = Projected::new(data, styles);
    let room = (f64::from(on.rect.w), f64::from(on.rect.h));
    let ground = ground_view(view, room, 1.0);
    let look = MapLook { view, hidden: &[], highlight: &[], scale: 1.0, ground: None, attribution: false };
    let blank = tiny_skia::Pixmap::new(1, 1)?;
    build_map_scene(&projected, styles, &heights, &look, &ground, &blank, theme).notices.into_iter().next()
}

/// What a map says when its `src` names no file.
pub const MAP_NO_DATA: &str = "This map has no data. Give it a file with src.";
/// What a map says when its files hold more than [`MAP_MOST_VERTICES`] points.
pub const MAP_TOO_MANY_VERTICES: &str = "This map has more than 1 million points in its shapes, so it shows only the files that fit.";
/// What a map says when its files' fields hold more than [`MAP_MOST_FIELD_BYTES`].
pub const MAP_TOO_MANY_FIELDS: &str = "This map's files hold more than 32 MB of fields, so it shows only the files that fit.";
/// What a map says when its `src` names more than [`MAP_MOST_FILES`] files.
pub const MAP_TOO_MANY_FILES: &str = "A map can show at most 16 files, so the rest are left out.";

/// What a map says of `name`, as its tag wrote it, when that file is outside `assets/`, a link
/// out of the talk, or missing.
pub fn map_outside(name: &str) -> String {
    format!("{name} is outside the talk, so this map can't show it.")
}

/// What a map says of `name` when it can't be read as the kind of file its ending says.
pub fn map_not_that_kind(name: &str) -> String {
    format!("{name} isn't the kind of file its name says, so this map leaves it out.")
}

/// What a map says of `name` when it's over [`MAP_MOST_BYTES`].
pub fn map_too_large(name: &str) -> String {
    format!("{name} is larger than 64 MB, so this map leaves it out.")
}

/// What a map says of the CSV `name` when no columns name its latitude and longitude.
pub fn map_no_lat_lon(name: &str) -> String {
    format!("{name} has no lat and lon columns, so this map leaves it out.")
}

/// What a map says of the style file `name`, as the tag would write it, when it isn't a JSON
/// object of the style's keys, each of its kind.
pub fn map_style_unread(name: &str) -> String {
    format!("{name} can't be read as a map style, so its layer uses the theme's style.")
}

/// What `check` says of a map with a background whose starting view's tiles aren't all in the
/// talk's packed tiles.
pub const MAP_BACKGROUND_NOT_PACKED: &str = "This map's background isn't packed, so the show needs the internet for it. Pack for travel to take it along.";
/// What a map written in the text flow says.
pub const MAP_IN_TEXT: &str = "A map works only when it's placed on the slide. Drag it out of the text to place it.";
/// What a map says when two of its files have the same name, and so their layers do.
pub const MAP_LAYER_NAMED_TWICE: &str = "Two of this map's files have the same name, so a button can't tell their layers apart.";
/// What a map says when some of its `views` can't be read, or it has more than [`MAP_MOST_VIEWS`].
pub const MAP_VIEWS_UNREAD: &str = "Some of this map's views can't be read, or there are more than 256, so they're left out.";
/// What a map says when its starting view can't be read.
pub const MAP_VIEW_UNREAD: &str = "This map's center, zoom, tilt or turn can't be read, so it starts by showing all its data.";
/// What a tilted map says when its raised shapes come to more than [`MAP_SCENE_MOST_VERTICES`]
/// corners: those past it lie flat.
pub const MAP_TOO_MANY_RAISED: &str = "This map's raised shapes come to more than 3 million corners, so the rest are drawn flat.";

/// What a button on a map says when it asks for something a map doesn't do.
pub const MAP_BUTTON_NO_ACTION: &str = "A map can highlight, fly-to, show, hide or toggle, so this button does nothing.";
/// What a button on a map says when its value names no layer the map has.
pub const MAP_BUTTON_NO_LAYER: &str = "This map has no layer by that name, so this button does nothing.";
/// What a button on a map says when its value names no view the map has.
pub const MAP_BUTTON_NO_VIEW: &str = "This map has no view by that number, so this button does nothing.";
/// What a button that highlights or flies to features says when its value isn't `field=value`.
pub const MAP_BUTTON_NEEDS_VALUE: &str = "To highlight or fly to features, give the button a value like name=Harbour.";
/// What the status line says in the show when a button's `field=value` matches nothing on its map.
pub const MAP_NOTHING_MATCHES: &str = "Nothing on this map has that value.";

/// What a button asks of a map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapAction {
    /// Lights every feature whose `field` has `value`, opens the first's panel, and flies so they
    /// fit unless they do already.
    Highlight { field: String, value: String },
    /// Flies to the map's view of this number, from 1.
    FlyToView(usize),
    /// Flies to fit every feature whose `field` has `value`.
    FlyToFeatures { field: String, value: String },
    /// Shows, hides, or shows if hidden and hides if shown, the layer of this name.
    Show(String),
    Hide(String),
    Toggle(String),
}

/// `value` read as `<field>=<value>`, each trimmed, the field not empty.
fn field_equals(value: &str) -> Option<(String, String)> {
    let (field, value) = value.split_once('=')?;
    let field = field.trim();
    (!field.is_empty()).then(|| (field.to_string(), value.trim().to_string()))
}

/// What the button action `name`, with `value`, if it gives one, asks of a map; or the sentence
/// saying why it asks nothing a map can do. The check on the slide and the press in the show both
/// read it so. Whether the map has the layer or view it names is asked apart.
pub fn read_map_action(name: &str, value: Option<&str>) -> Result<MapAction, &'static str> {
    let value = value.map(str::trim).filter(|value| !value.is_empty());
    let layer = || value.map(str::to_string).ok_or(MAP_BUTTON_NO_LAYER);
    match name.trim().to_ascii_lowercase().as_str() {
        "highlight" => {
            let (field, value) = value.and_then(field_equals).ok_or(MAP_BUTTON_NEEDS_VALUE)?;
            Ok(MapAction::Highlight { field, value })
        }
        "fly-to" => {
            let value = value.ok_or(MAP_BUTTON_NEEDS_VALUE)?;
            if let Some((field, value)) = field_equals(value) {
                return Ok(MapAction::FlyToFeatures { field, value });
            }
            // A whole number is a view's, from 1; any other is no view's.
            let digits = value.strip_prefix(['-', '+']).unwrap_or(value);
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return match value.parse::<usize>() {
                    Ok(number) if number >= 1 => Ok(MapAction::FlyToView(number)),
                    _ => Err(MAP_BUTTON_NO_VIEW),
                };
            }
            Err(MAP_BUTTON_NEEDS_VALUE)
        }
        "show" => layer().map(MapAction::Show),
        "hide" => layer().map(MapAction::Hide),
        "toggle" => layer().map(MapAction::Toggle),
        _ => Err(MAP_BUTTON_NO_ACTION),
    }
}

/// What's wrong with a button asking `name`, with `value`, of the map `on`: an action a map
/// doesn't have, a layer or view it hasn't, or a value that isn't `field=value`.
pub(crate) fn map_button_problem(on: &MapOn, name: &str, value: Option<&str>) -> Option<&'static str> {
    match read_map_action(name, value) {
        Err(why) => Some(why),
        Ok(MapAction::FlyToView(number)) => (number > on.views.len()).then_some(MAP_BUTTON_NO_VIEW),
        Ok(MapAction::Show(layer) | MapAction::Hide(layer) | MapAction::Toggle(layer)) => {
            (!on.srcs.iter().take(MAP_MOST_FILES).any(|src| layer_name(src) == layer)).then_some(MAP_BUTTON_NO_LAYER)
        }
        Ok(MapAction::Highlight { .. } | MapAction::FlyToFeatures { .. }) => None,
    }
}

/// How large a map is when its tag doesn't say: as large as a 3D model.
pub(crate) const MAP_ROOM: (f32, f32) = crate::elements::MODEL_ROOM;

/// The files a map's `src` names, set apart by semicolons or commas, as they're written.
pub(crate) fn map_srcs(written: Option<&str>) -> Vec<String> {
    written.unwrap_or_default().split([';', ',']).map(str::trim).filter(|src| !src.is_empty()).map(str::to_string).collect()
}

/// The name of the layer the file `src` gives: its name without its folder or ending.
fn layer_name(src: &str) -> &str {
    let file = src.rsplit(['/', '\\']).next().unwrap_or(src);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// A number written as `written`, if it's one from `low` to `high`.
fn number_within(written: &str, low: f64, high: f64) -> Option<f64> {
    written.trim().parse::<f64>().ok().filter(|n| n.is_finite() && (low..=high).contains(n))
}

/// The map the placed tag `tag` shows, where its layer is placed, and what it says of what it
/// gives, in order: two files of one name, views it leaves out, a starting view it can't read,
/// a tilt it can't show yet, and choices it doesn't have. Its files aren't
/// read here.
pub(crate) fn read_map_tag(tag: &Tag, rect: Rect, rotate: f32, theme: &toolkit::Theme) -> (MapOn, Vec<String>) {
    let mut said = Vec::new();
    let srcs = map_srcs(tag.attr("src"));
    let names: Vec<&str> = srcs.iter().take(MAP_MOST_FILES).map(|src| layer_name(src)).collect();
    if names.iter().enumerate().any(|(at, name)| names[..at].contains(name)) {
        said.push(MAP_LAYER_NAMED_TWICE.to_string());
    }

    let mut views = Vec::new();
    let mut left_out = false;
    for written in tag.attr("views").unwrap_or_default().split([';', ',']).map(str::trim).filter(|written| !written.is_empty()) {
        if views.len() == MAP_MOST_VIEWS {
            left_out = true;
            break;
        }
        match written.parse::<MapView>() {
            Ok(view) => views.push(view),
            Err(_) => left_out = true,
        }
    }
    if left_out {
        said.push(MAP_VIEWS_UNREAD.to_string());
    }

    // Each of the four that's given must be read, or the map fits its data.
    let mut unread = false;
    let mut read = |name: &str, low: f64, high: f64| {
        let written = tag.attr(name)?;
        let number = number_within(written, low, high);
        unread |= number.is_none();
        number
    };
    let zoom = read("zoom", 0.0, MAP_MOST_ZOOM);
    let turn = read("turn", -180.0, 180.0);
    let tilt = read("tilt", 0.0, MAP_MOST_TILT);
    let center = tag.attr("center").map(|written| {
        let numbers: Vec<&str> = written.split_whitespace().collect();
        match numbers[..] {
            [lat, lon] => number_within(lat, -90.0, 90.0).zip(number_within(lon, -180.0, 180.0)),
            _ => None,
        }
    });
    if center == Some(None) {
        unread = true;
    }
    let start = match (center.flatten(), zoom) {
        (Some((lat, lon)), Some(zoom)) if !unread => {
            Some(MapView { lat: lat.clamp(-MAP_MOST_LATITUDE, MAP_MOST_LATITUDE), lon, zoom, turn: turn.unwrap_or(0.0), tilt: tilt.unwrap_or(0.0) })
        }
        _ => None,
    };
    if unread {
        said.push(MAP_VIEW_UNREAD.to_string());
    }

    let basemap = match tag.attr("basemap").map(|value| (value, value.trim().to_ascii_lowercase())) {
        None => Basemap::None,
        Some((_, value)) if value == "none" => Basemap::None,
        Some((_, value)) if value == "streets" => Basemap::Streets,
        Some((_, value)) if value == "light" => Basemap::Light,
        Some((_, value)) if value == "dark" => Basemap::Dark,
        Some((value, _)) => {
            said.push(format!("A map's basemap can be streets, light, dark or none, not {value}, so it has none."));
            Basemap::None
        }
    };
    let online = match tag.attr("online").map(|value| (value, value.trim().to_ascii_lowercase())) {
        None => false,
        Some((_, value)) if value == "true" || value.is_empty() => true,
        Some((_, value)) if value == "false" => false,
        Some((value, _)) => {
            said.push(format!("A map's online can be true or false, not {value}, so it's false."));
            false
        }
    };

    let colour = |name: &str| tag.attr(name).and_then(|value| crate::resolve_colour(value, theme));
    let size = |name: &str, low: f32, high: f32| tag.attr(name)?.trim().parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(low, high));
    let field = |name: &str| tag.attr(name).map(str::trim).filter(|field| !field.is_empty()).map(str::to_string);
    let style = StyleAttrs {
        fill: colour("fill"),
        line: colour("line"),
        width: size("width", 0.5, 24.0),
        point_size: size("point-size", 2.0, 64.0),
        label: field("label"),
        height: field("height"),
    };
    (MapOn { srcs, start, views, basemap, online, style, rect, rotate }, said)
}
