//! Maps of a talk's own data: GeoJSON, GPX and CSV files in its `assets/` folder.

mod data;

pub use data::{Bounds, Feature, LonLat, MAP_MOST_BYTES, MAP_MOST_FIELD_BYTES, MAP_MOST_FILES, MAP_MOST_VERTICES, MapData, MapLayer, Shape, most_geojson_objects_held, read_map_data};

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
