//! Maps of a talk's own data: GeoJSON, GPX and CSV files in its `assets/` folder.

use slides_format::Tag;
use toolkit::Color;

use crate::{Basemap, MapOn, Rect, StyleAttrs};

mod data;
mod draw;
mod pool;
mod style;
mod view;

pub use data::{Bounds, Feature, LonLat, MAP_MOST_BYTES, MAP_MOST_FIELD_BYTES, MAP_MOST_FILES, MAP_MOST_VERTICES, MapData, MapLayer, Shape, most_geojson_objects_held, read_map_data};
pub use pool::set_map_draw_threads;
pub use draw::{MAP_LABEL_SIZE, MAP_MASK_BUDGET, MapLook, Projected, draw_map, draw_map_within, feature_at, feature_panel, label_boxes, map_ground, panel_lines, panel_place};
pub use style::{MAP_LINE_WIDTH, MAP_POINT_SIZE, MapStyle, layer_styles};
pub(crate) use style::style_path;
pub use view::{MAP_MOST_LATITUDE, MAP_MOST_TILT, MAP_MOST_VIEWS, MAP_MOST_ZOOM, MAP_WORLD, MapAim, MapView, MapViewUnread, from_world, map_aim, map_bounds, to_world, unwrap_ring, unwrapped_lon};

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

/// What a map written in the text flow says.
pub const MAP_IN_TEXT: &str = "A map works only when it's placed on the slide. Drag it out of the text to place it.";
/// What a map says when two of its files have the same name, and so their layers do.
pub const MAP_LAYER_NAMED_TWICE: &str = "Two of this map's files have the same name, so a button can't tell their layers apart.";
/// What a map says when some of its `views` can't be read, or it has more than [`MAP_MOST_VIEWS`].
pub const MAP_VIEWS_UNREAD: &str = "Some of this map's views can't be read, or there are more than 256, so they're left out.";
/// What a map says when its starting view can't be read.
pub const MAP_VIEW_UNREAD: &str = "This map's center, zoom, tilt or turn can't be read, so it starts by showing all its data.";
/// What a map tilted above 0 says: it's drawn flat for now.
pub const MAP_TILT_LATER: &str = "Tilted maps come in a later version, so this map is drawn flat.";
/// What a map with a background map says: it has a plain background for now.
pub const MAP_BASEMAP_LATER: &str = "Background maps come in a later version, so this map shows a plain background.";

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
/// a tilt and a background map it can't show yet, and choices it doesn't have. Its files aren't
/// read here.
pub(crate) fn read_map_tag(tag: &Tag, rect: Rect, rotate: f32) -> (MapOn, Vec<String>) {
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
    if tilt.is_some_and(|tilt| tilt > 0.0) || views.iter().any(|view| view.tilt > 0.0) {
        said.push(MAP_TILT_LATER.to_string());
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
    if basemap != Basemap::None {
        said.push(MAP_BASEMAP_LATER.to_string());
    }
    let online = match tag.attr("online").map(|value| (value, value.trim().to_ascii_lowercase())) {
        None => false,
        Some((_, value)) if value == "true" || value.is_empty() => true,
        Some((_, value)) if value == "false" => false,
        Some((value, _)) => {
            said.push(format!("A map's online can be true or false, not {value}, so it's false."));
            false
        }
    };

    let colour = |name: &str| tag.attr(name).and_then(Color::parse);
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
