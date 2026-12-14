mod builtins;
mod chart;
mod deck;
mod display;
mod elements;
mod files;
mod flow;
mod highlight;
mod layouts;
mod maps;
mod native;
mod packed;
mod pictures;
mod placeholder;
mod render;
mod slide;
mod table_look;
mod talk_components;
mod terminal_screen;
mod text;
mod text_geometry;
mod timeline;
mod web;
pub use builtins::{BUTTON_IN_NOTHING, BUTTON_IN_TEXT, BUTTON_MANY_ACTIONS, BUTTON_NO_ACTION, BUTTON_ON_NOTHING, BUTTON_STEP_PAST, BUTTON_TAG, MAP_TAG, builtin_registry, button_fault_notice};
pub use chart::ChartKind;
/// The chart's workings, for its tests.
#[doc(hidden)]
pub mod chart_parts {
    pub use crate::chart::{Axis, ChartData, axis_for, parse_csv, parse_inline, plot_area, series_color};
}
pub use deck::{Deck, DrawJob, DrawnLayer};
pub use elements::{INTERACTIVE_NOT_PLACED, MOST_INLINE_IN_A_PARAGRAPH, TOO_MANY_INLINE, MODEL_IN_TEXT, MODEL_NO_FILE, MODEL_VIEW_UNREAD, MOST_VIEWS as MOST_MODEL_VIEWS, VIDEO_IN_TEXT, model_views as read_model_views, VIDEO_NO_FILE};
/// A drawn picture, such as a slide's thumbnail.
pub use tiny_skia::Pixmap;
pub use display::*;
pub use files::*;
pub use highlight::*;
pub use layouts::*;
pub use maps::{
    Bounds, Feature, LonLat, MAP_MOST_BYTES, MAP_MOST_FIELD_BYTES, MAP_MOST_FILES, MAP_MOST_VERTICES, MAP_NO_DATA, MAP_TOO_MANY_FIELDS, MAP_TOO_MANY_FILES, MAP_TOO_MANY_VERTICES,
    MAP_BACKGROUND_NOT_PACKED, MAP_IN_TEXT, MAP_LAYER_NAMED_TWICE, MAP_MOST_LATITUDE, MAP_MOST_TILT, MAP_MOST_VIEWS, MAP_MOST_ZOOM, MAP_VIEW_UNREAD, MAP_VIEWS_UNREAD, MAP_WORLD,
    MapAim, MapView, MapViewUnread, from_world, map_aim, map_bounds, to_world, unwrap_ring, unwrapped_lon,
    MAP_LABEL_SIZE, MAP_LINE_WIDTH, MAP_MASK_BUDGET, MAP_POINT_BUDGET, MAP_POINT_SIZE, MapLook, MapStyle, Projected, draw_map, draw_map_holding, draw_map_within, feature_at, feature_panel, label_boxes, layer_styles, map_ground, map_style_unread, panel_lines, panel_place,
    MAP_BUTTON_NEEDS_VALUE, MAP_BUTTON_NO_ACTION, MapProblemAsked, MAP_BUTTON_NO_LAYER, MAP_BUTTON_NO_VIEW, MAP_NOTHING_MATCHES, MapAction, read_map_action,
    MapData, MapLayer, Shape, map_no_lat_lon, map_not_that_kind, map_outside, map_too_large, most_geojson_objects_held, read_map_data, set_map_draw_threads,
    TileFeature, TileLayer, TileShape, TileUnread, TileValue, VectorTile, read_tile,
    MAP_MOST_TILES_FILE, PMTILES_HEAD_BYTES, PackedTiles, pmtiles_head_fits, tile_gzipped, tiles_too_large, tiles_unread, write_pmtiles, write_pmtiles_in_leaves,
    Got, MAP_MOST_TILE_ZOOM, MAP_TILE_MEMORY, MAP_TILES_FILE, TileCache, TileId, TileSet, TilesBox, note_tiles_arrived, set_tile_cache, tile_zoom, tiles_box, tiles_changed, tiles_seen, view_tiles_box,
    BasemapStyle, Ground, GroundLabel, LabelsPlaced, MAP_ATTRIBUTION, basemap_name, basemap_style, ground_labels_tried_on_this_thread, map_attribution, map_labels_placed,
    GroundView, Heights, MAP_GROUND_MOST_SIDE, MAP_GROUND_SPAN, MAP_MOST_HEIGHT_M, MAP_SCENE_MOST_VERTICES, MAP_TOO_MANY_RAISED, MapScene, Picked, RaisedBox, build_map_scene, draw_map_attribution, draw_tilted_map, feature_at_tilted, feature_heights, fill_clear_with_ground, finish_tilted_frame, ground_point, ground_still_fits, ground_view, raised_boxes, scene_for_card, scene_view, tilted_scene, tilted_scene_keeping, KeptGround,
};
pub use native::*;
pub use packed::*;
pub use pictures::{DrawModel, DrawScene, MadeStill, MapStillJob, MapTiles, map_background_packed, map_starting_view, map_still_tiles, MeasureVideo, PictureCache, PictureFormat, stills_decoded_on_this_thread, StillJob, StillWanted, icon_names, icon_preview, picture_as_png, picture_format, recording_bytes};
pub use render::*;
pub use slide::*;
pub use table_look::{TableLines, TableLook, talk_table_look};
pub use talk_components::{
    COMPONENTS_FOLDER, ComponentAnswer, ComponentFeed, ComponentInfo, ComponentState, MAX_ASSETS_REMEMBERED, MAX_COMPONENTS, MAX_INDEX_BYTES, MAX_SOURCE_BYTES, SLIDE_RENDER_BUDGET, SchemaLoad, TalkComponents,
};
pub use terminal_screen::{TERMINAL_BAD_SIZE, TERMINAL_IN_TEXT, TERMINAL_NO_FILE, TERMINAL_ROW, screen_items, terminal_complaint, terminal_run_complaint, terminal_size};
pub use text::*;
pub use text_geometry::{CaretRect, DrawnInline, ElementBox, Hit, LineMove, PlacedPara, RegionBox, SelectionRects, TextLayout};
pub use timeline::*;
pub use web::{WEB_TAG, WEB_UNPLACED, web_address_ok};
