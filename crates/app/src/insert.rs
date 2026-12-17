//! What a new thing on a slide is written as, and where it goes: the pure part of the Insert
//! tab, which knows nothing of the window.

use toolkit::{Color, Theme};

/// The slide's size, in slide units.
const SLIDE: (f32, f32) = (1920.0, 1080.0);
/// How far down and right a new thing is put from one already where it would go.
const STEP: f32 = 40.0;
/// The most times a new thing steps aside.
const MOST_STEPS: usize = 10;

/// The size of a new shape that has an inside, and of a line or an arrow.
pub const SHAPE_SIZE: (f32, f32) = (480.0, 320.0);
pub const LINE_SIZE: (f32, f32) = (480.0, 120.0);
/// The size of a new text box.
pub const TEXT_BOX_SIZE: (f32, f32) = (640.0, 200.0);
/// The most room a new video takes: it's its own size, made smaller to fit in this.
pub const VIDEO_ROOM: (f32, f32) = (960.0, 540.0);
/// The size of a new 3D model, which has no shape of its own on the slide.
pub const MODEL_SIZE: (f32, f32) = (960.0, 540.0);
/// The size of a new map, as large as a 3D model.
pub const MAP_SIZE: (f32, f32) = (960.0, 540.0);
/// How thick a new line or arrow is drawn.
const LINE_WIDTH: &str = "6";

/// What Undo calls putting each kind of thing on a slide.
pub const INSERT_PICTURE: &str = "Insert picture";
pub const INSERT_SHAPE: &str = "Insert shape";
pub const INSERT_TEXT_BOX: &str = "Insert text box";
pub const INSERT_ICON: &str = "Insert icon";
pub const INSERT_TABLE: &str = "Insert table";
pub const INSERT_COMPONENT: &str = "Insert component";
pub const INSERT_VIDEO: &str = "Insert video";
pub const INSERT_MODEL: &str = "Insert 3D model";
pub const INSERT_MAP: &str = "Insert map";
pub const INSERT_TERMINAL: &str = "Insert terminal recording";
pub const INSERT_BUTTON: &str = "Insert button";
pub const INSERT_WEB_PAGE: &str = "Insert web page";
pub const INSERT_LIVE_TERMINAL: &str = "Insert live terminal";

/// The columns and rows of a new live terminal: few enough to be read from the back of a room.
pub const LIVE_SCREEN: (u16, u16) = (80, 24);

/// The size of a new web page: large enough to be used, with the slide's heading above it.
pub const WEB_PAGE_SIZE: (f32, f32) = (1600.0, 800.0);

/// What a new button is written with: words on it, and an action every slide has, so that
/// nothing's wrong with it until it's given its own.
pub const NEW_BUTTON: [(&str, &str); 2] = [("label", "Button"), ("step", "0")];
/// The size of a new button.
pub const BUTTON_SIZE: (f32, f32) = (320.0, 96.0);

/// How big a new icon is, as its `size` is written: its width and its height.
pub const ICON_SIZE: &str = "128";

/// The kinds of shape the Shapes list offers, by the talk's names for them.
pub const SHAPE_KINDS: [&str; 6] = ["rect", "rounded", "ellipse", "line", "arrow", "callout"];

/// How big a new video `size` pixels big is put on a slide, in slide units: its own size, its
/// shape kept, made smaller to fit in [`VIDEO_ROOM`]. One with no size is the room itself.
pub fn video_size(size: (u32, u32)) -> (f32, f32) {
    let (w, h) = (size.0 as f32, size.1 as f32);
    if w <= 0.0 || h <= 0.0 {
        return VIDEO_ROOM;
    }
    let scale = (VIDEO_ROOM.0 / w).min(VIDEO_ROOM.1 / h).min(1.0);
    (w * scale, h * scale)
}

/// How big a new terminal recording whose screen is `screen`, its columns and rows, is put on a
/// slide, in slide units: the screen at its own size, its shape kept, made smaller to fit the
/// slide.
pub fn terminal_size(screen: (u16, u16)) -> (f32, f32) {
    let (w, h) = slides_engine::terminal_size(screen.0, screen.1);
    if w <= 0.0 || h <= 0.0 {
        return VIDEO_ROOM;
    }
    let scale = (SLIDE.0 / w).min(SLIDE.1 / h).min(1.0);
    (w * scale, h * scale)
}

/// `view` as a new model's starting view is written, so that a person can read it: its angles
/// to a thousandth of a degree, and its distance and the point it looks at to four figures of
/// the distance, however large or small the model is.
pub fn written_view(view: slides_model::View) -> slides_model::View {
    let view = view.cleaned();
    let places = |scale: f32| (3 - scale.log10().floor() as i32).clamp(0, 12) as usize;
    // Written as decimals and read back, each prints as it was written.
    let rounded = |v: f32, places: usize| format!("{v:.places$}").parse::<f32>().ok().filter(|r| r.is_finite()).unwrap_or(v);
    let near = places(view.distance);
    // A distance rounded to nothing would be no view.
    let distance = Some(rounded(view.distance, near)).filter(|d| *d > 0.0).unwrap_or(view.distance);
    slides_model::View { yaw: rounded(view.yaw, 3), pitch: rounded(view.pitch, 3), distance, target: view.target.map(|v| rounded(v, near)) }
}

/// `view` as a map's view is written, so that a person can read it: its latitude and longitude to
/// five decimals, about a metre, its zoom to two, and its turn and tilt to one.
pub fn written_map_view(view: slides_engine::MapView) -> slides_engine::MapView {
    let view = view.cleaned();
    // Written as decimals and read back, each prints as it was written; adding nothing makes a
    // minus nothing plain nothing.
    let rounded = |v: f64, places: usize| format!("{v:.places$}").parse::<f64>().ok().filter(|r| r.is_finite()).unwrap_or(v) + 0.0;
    slides_engine::MapView { lat: rounded(view.lat, 5), lon: rounded(view.lon, 5), zoom: rounded(view.zoom, 2), turn: rounded(view.turn, 1), tilt: rounded(view.tilt, 1) }
}

/// The top-left corner, in slide units, of a new thing of `size`: centred on the slide, moved
/// 40 down and right for each time that exact place is in `taken`, the top-left corners of the
/// things on the slide, at most ten times, and then held inside the slide. A thing bigger than
/// the slide goes at its corner. Whole numbers, as they're written.
pub fn place_for(size: (f32, f32), taken: &[(f32, f32)]) -> (f32, f32) {
    let (w, h) = size;
    let at = step_aside((((SLIDE.0 - w) / 2.0).round(), ((SLIDE.1 - h) / 2.0).round()), taken);
    let held = |at: f32, length: f32, room: f32| at.min((room - length).round()).max(0.0);
    (held(at.0, w, SLIDE.0), held(at.1, h, SLIDE.1))
}

/// `at`, a top-left corner in slide units, moved 40 down and right for each time that exact
/// place is in `taken`, the top-left corners of the things on the slide, at most ten times.
pub fn step_aside(at: (f32, f32), taken: &[(f32, f32)]) -> (f32, f32) {
    let step = step_aside_together(&[at], taken);
    (at.0 + step, at.1 + step)
}

/// How far down and right, the same for all of them, things put on a slide at the top-left
/// corners `at` are moved so that none lands exactly on one of `taken`, the corners of the
/// things there: the fewest steps of 40 that does it, at most ten. Moved together, things put
/// together keep how they lay.
pub fn step_aside_together(at: &[(f32, f32)], taken: &[(f32, f32)]) -> f32 {
    let is_taken = |(x, y): (f32, f32)| taken.iter().any(|&(tx, ty)| (tx - x).abs() < 0.5 && (ty - y).abs() < 0.5);
    let mut step = 0.0;
    for _ in 0..MOST_STEPS {
        if !at.iter().any(|&(x, y)| is_taken((x + step, y + step))) {
            break;
        }
        step += STEP;
    }
    step
}

/// Whether a shape of kind `kind` is a line, with no inside to fill.
pub fn is_line(kind: &str) -> bool {
    matches!(kind, "line" | "arrow")
}

/// The size a new shape of kind `kind` is given.
pub fn shape_size(kind: &str) -> (f32, f32) {
    if is_line(kind) { LINE_SIZE } else { SHAPE_SIZE }
}

/// The attributes of a new shape of kind `kind`, before where it is: a shape with an inside is
/// filled with the theme's accent, a line or an arrow drawn in its text colour.
pub fn shape_attrs(kind: &str, theme: &Theme) -> Vec<(&'static str, String)> {
    let kind_attr = ("kind", kind.to_string());
    if is_line(kind) {
        vec![kind_attr, ("outline", hex(theme.text)), ("outline-width", LINE_WIDTH.to_string())]
    } else {
        vec![kind_attr, ("fill", hex(theme.accent))]
    }
}

/// `color` as a talk writes it, `#rrggbb`.
pub fn hex(color: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

/// A whole number of slide units, as a place or a size is written.
pub fn whole(value: f32) -> String {
    format!("{}", value.round().max(0.0) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slides_model::View;

    #[test]
    fn a_written_view_keeps_four_figures_of_its_distance() {
        let view = |distance: f32, target: f32| View { yaw: 12.34567, pitch: 20.0, distance, target: [target, -target, 0.0] };
        assert_eq!(written_view(view(3.680_629, 0.5)).to_string(), "12.346 20 3.681 0.5 -0.5 0");
        assert_eq!(written_view(view(0.002_345_67, 0.000_123_456)).to_string(), "12.346 20 0.002346 0.000123 -0.000123 0");
        assert_eq!(written_view(view(12_345.678, 1_234.567)).to_string(), "12.346 20 12346 1235 -1235 0");
    }
}
