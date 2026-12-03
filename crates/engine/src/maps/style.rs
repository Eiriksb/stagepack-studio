//! How each layer of a map looks: from its `<stem>.style.json`, then the tag, then the theme.

use serde_json::Value;
use toolkit::{Color, Theme};

use super::{MapData, map_style_unread};
use crate::MapOn;
use crate::files::TalkFiles;
use crate::packed::normalise;

/// A line's width, in slide units, unless a style says.
pub const MAP_LINE_WIDTH: f32 = 3.0;
/// A point's width across, in slide units, unless a style says.
pub const MAP_POINT_SIZE: f32 = 10.0;
/// How far round the colour wheel from the accent each layer's colour is, in degrees, in turn.
const LAYER_TURNS: [f32; 6] = [0.0, 150.0, 60.0, 210.0, 120.0, 270.0];
/// The largest style file read: far more than any style needs.
const MOST_STYLE_BYTES: usize = 64 * 1024;

/// How one layer looks: polygons filled with `fill`, at 35 % of its opacity, and outlined with
/// `line`; lines in `line`; points filled with `fill`. Widths are in slide units. `label` names
/// the field its labels are taken from, and `height` the field heights will be.
#[derive(Clone, Debug, PartialEq)]
pub struct MapStyle {
    pub fill: Color,
    pub line: Color,
    pub width: f32,
    pub point_size: f32,
    pub label: Option<String>,
    pub height: Option<String>,
}

/// What a style file gives, where it gives it.
#[derive(Default)]
struct Given {
    fill: Option<Color>,
    line: Option<Color>,
    width: Option<f32>,
    point_size: Option<f32>,
    label: Option<String>,
    height: Option<String>,
}

/// The style of each of `data`'s layers, as the map `on` shows them in `theme`, and a sentence for
/// each style file that can't be read. Each key is taken from the layer's `.style.json` beside its
/// file, then from the tag, then from the theme, whose colour for layer *i* is the accent turned
/// round the colour wheel.
pub fn layer_styles(on: &MapOn, data: &MapData, files: &dyn TalkFiles, theme: &Theme) -> (Vec<MapStyle>, Vec<String>) {
    let mut notices = Vec::new();
    let styles = data
        .layers
        .iter()
        .enumerate()
        .map(|(at, layer)| {
            let given = match style_file(&layer.src) {
                Some((path, name)) => match read_style(files, &path, theme) {
                    Ok(given) => given,
                    Err(()) => {
                        notices.push(map_style_unread(&name));
                        Given::default()
                    }
                },
                None => Given::default(),
            };
            let colour = turned(theme.accent, LAYER_TURNS[at % LAYER_TURNS.len()]);
            let tag = &on.style;
            MapStyle {
                fill: given.fill.or(tag.fill).unwrap_or(colour),
                line: given.line.or(tag.line).unwrap_or(colour),
                width: given.width.or(tag.width).unwrap_or(MAP_LINE_WIDTH),
                point_size: given.point_size.or(tag.point_size).unwrap_or(MAP_POINT_SIZE),
                label: given.label.or_else(|| tag.label.clone()),
                height: given.height.or_else(|| tag.height.clone()),
            }
        })
        .collect();
    (styles, notices)
}

/// The style file beside the data file `src`, as a path in the talk and as the tag would write
/// it: the file's name with `.style.json` for its ending.
fn style_file(src: &str) -> Option<(String, String)> {
    let path = normalise(src)?;
    let beside = |file: &str| {
        let (folder, name) = file.rsplit_once(['/', '\\']).map_or(("", file), |(folder, name)| (folder, name));
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        if folder.is_empty() { format!("{stem}.style.json") } else { format!("{folder}/{stem}.style.json") }
    };
    Some((beside(&path), beside(src.trim())))
}

/// The style file beside the data file at `path` in the talk.
pub(crate) fn style_path(path: &str) -> Option<String> {
    style_file(path).map(|(path, _)| path)
}

/// What the style file at `path` gives: nothing if there's no such file, or `Err` if it isn't a
/// JSON object of the style's keys, each of its kind.
fn read_style(files: &dyn TalkFiles, path: &str, theme: &Theme) -> Result<Given, ()> {
    if files.len(path).is_some_and(|len| len > MOST_STYLE_BYTES as u64) {
        return Err(());
    }
    let Some(bytes) = files.read_prefix(path, MOST_STYLE_BYTES + 1) else { return Ok(Given::default()) };
    if bytes.len() > MOST_STYLE_BYTES {
        return Err(());
    }
    let Ok(Value::Object(keys)) = serde_json::from_slice::<Value>(&bytes) else { return Err(()) };
    let mut given = Given::default();
    for (key, value) in keys {
        let colour = || value.as_str().and_then(|value| crate::resolve_colour(value, theme)).ok_or(());
        let number = |low: f32, high: f32| value.as_f64().filter(|n| n.is_finite()).map(|n| (n as f32).clamp(low, high)).ok_or(());
        let field = || value.as_str().map(str::trim).filter(|field| !field.is_empty()).map(str::to_string).ok_or(());
        match key.as_str() {
            "fill" => given.fill = Some(colour()?),
            "line" => given.line = Some(colour()?),
            "width" => given.width = Some(number(0.5, 24.0)?),
            "point-size" => given.point_size = Some(number(2.0, 64.0)?),
            "label" => given.label = Some(field()?),
            "height" => given.height = Some(field()?),
            _ => return Err(()),
        }
    }
    Ok(given)
}

/// `colour` turned `degrees` round the colour wheel, at its own lightness and saturation.
pub(crate) fn turned(colour: Color, degrees: f32) -> Color {
    if degrees.rem_euclid(360.0) == 0.0 {
        return colour;
    }
    let (r, g, b) = (f32::from(colour.r) / 255.0, f32::from(colour.g) / 255.0, f32::from(colour.b) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = (most + least) / 2.0;
    let range = most - least;
    if range == 0.0 {
        return colour;
    }
    let saturation = range / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue = if most == r {
        60.0 * ((g - b) / range).rem_euclid(6.0)
    } else if most == g {
        60.0 * ((b - r) / range + 2.0)
    } else {
        60.0 * ((r - g) / range + 4.0)
    };
    let hue = (hue + degrees).rem_euclid(360.0);
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let second = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (hue / 60.0) as u32 {
        0 => (chroma, second, 0.0),
        1 => (second, chroma, 0.0),
        2 => (0.0, chroma, second),
        3 => (0.0, second, chroma),
        4 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    let lift = lightness - chroma / 2.0;
    let channel = |value: f32| ((value + lift) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color { r: channel(r), g: channel(g), b: channel(b), a: colour.a }
}
