//! How a talk's tables look: which lines they have, in what colour, and the header's colour,
//! which the first slide's `table.*` settings decide.

use slides_format::Talk;
use toolkit::{Color, Theme};

use crate::Notice;

/// Which lines a table has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableLines {
    /// Every cell outlined.
    #[default]
    Grid,
    /// A line under every row but the last, and none down the sides or between the columns.
    Rows,
    /// No lines at all.
    None,
}

/// How the talk's tables look. A colour that is `None` is the one a table always had: the line
/// in the text colour, and the header in the colour of the cells' text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TableLook {
    pub lines: TableLines,
    pub line: Option<Color>,
    pub header: Option<Color>,
}

/// The look the first slide's `table.lines`, `table.line` and `table.header` settings give,
/// with the talk's colours from `theme`. A `table.lines` that isn't one of its words is a grid,
/// which `notices` is told. A colour that can't be read is the default; the check says so.
pub fn talk_table_look(talk: &Talk, theme: &Theme, notices: &mut Vec<Notice>) -> TableLook {
    let Some(settings) = talk.slides.first().and_then(|slide| slide.settings.as_ref()) else {
        return TableLook::default();
    };
    let written = |key: &str| settings.get(key).map(str::trim).filter(|value| !value.is_empty());
    let lines = match written("table.lines") {
        None | Some("grid") => TableLines::Grid,
        Some("rows") => TableLines::Rows,
        Some("none") => TableLines::None,
        Some(other) => {
            notices.push(Notice(format!("table.lines can be grid, rows or none, not {other}, so it's grid.")));
            TableLines::Grid
        }
    };
    let colour = |key: &str| written(key).and_then(|value| crate::resolve_colour(value, theme));
    TableLook { lines, line: colour("table.line"), header: colour("table.header") }
}
