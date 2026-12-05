//! Bundled fonts, shaping in slide units, and drawing through a transform.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use cosmic_text::{
    fontdb, Align as TextAlign, Attrs, AttrsList, Buffer, BufferLine, Color as TextColor, Command, Fallback, Family, FontSystem,
    LineEnding, Metrics, PlatformFallback, Shaping, Style, SwashCache, SwashContent, Weight,
};
use unicode_script::Script;
use tiny_skia::{
    Color, ColorU8, FillRule, FilterQuality, Paint, Path, PathBuilder, Pixmap, PixmapMut,
    PixmapPaint, Rect, Shader, Transform,
};
use toolkit::Color as ToolkitColor;

/// The fonts that ship with the app. The faces added later come last, so the others keep their
/// places.
const BUNDLED: [&[u8]; 10] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../assets/fonts/Inter-BoldItalic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../assets/fonts/NotoColorEmoji.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
];

/// The weight text of `weight` is drawn at: the nearest of Inter's bundled weights, 400, 500,
/// 600 and 700. A font with fewer, such as JetBrains Mono, has the nearest of its own found for it.
pub fn drawn_weight(weight: u16) -> u16 {
    match weight {
        0..=450 => 400,
        451..=550 => 500,
        551..=650 => 600,
        _ => 700,
    }
}

/// As [`drawn_weight`], for italic text too: the italics are bundled at 400 and 700 only, and
/// the shaper would rather slant an upright face of the weight asked for than take one of them.
fn drawn_weight_of(weight: u16, italic: bool) -> u16 {
    match drawn_weight(weight) {
        500 if italic => 400,
        600 if italic => 700,
        drawn => drawn,
    }
}

/// The weight of text that's bold or not: 700 or 400.
pub fn weight_for(bold: bool) -> u16 {
    if bold { 700 } else { 400 }
}

/// `text` as it's drawn in capitals: each character whose capital is one character becomes it,
/// and any other, such as `ß` or `ﬁ`, stays as it is, so there is one character drawn for each
/// one written.
pub fn drawn_caps(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(capital), None) => capital,
                _ => c,
            }
        })
        .collect()
}

/// Line height as a multiple of the font size.
pub(crate) const LINE_HEIGHT: f32 = 1.25;

/// The range of text sizes, in slide units. A talk sets the size, and outside this range
/// the font code misbehaves: size 0 means unscaled font units, and huge sizes overflow.
pub(crate) const MIN_TEXT_SIZE: f32 = 1.0;
pub(crate) const MAX_TEXT_SIZE: f32 = 512.0;

pub(crate) fn limited_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
    } else {
        MIN_TEXT_SIZE
    }
}

/// Something the user should hear about, such as a character no font can draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice(pub String);

/// One face of a font that ships with the app or the talk, with the file it lives in.
#[derive(Clone)]
pub struct EmbeddableFace {
    pub family: String,
    /// Weight 600 or more.
    pub bold: bool,
    pub weight: u16,
    pub italic: bool,
    pub data: Arc<Vec<u8>>,
}

/// The bundled colour emoji's family.
const EMOJI_FAMILY: &str = "Noto Color Emoji";

/// The platform's fallback fonts, with the colour emoji first: a computer's own fonts may
/// have some emoji in one colour, and a slide would look different from one computer to
/// the next. The bundled fonts have nothing else the emoji font has, so with them alone the
/// order changes nothing.
struct EmojiFirst {
    platform: PlatformFallback,
    common: Vec<&'static str>,
}

impl EmojiFirst {
    fn new() -> EmojiFirst {
        let platform = PlatformFallback;
        let rest = platform.common_fallback().iter().copied().filter(|family| *family != EMOJI_FAMILY);
        let common = std::iter::once(EMOJI_FAMILY).chain(rest).collect();
        EmojiFirst { platform, common }
    }
}

impl Fallback for EmojiFirst {
    fn common_fallback(&self) -> &[&'static str] {
        &self.common
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        self.platform.forbidden_fallback()
    }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        self.platform.script_fallback(script, locale)
    }
}

pub struct Fonts {
    pub system: FontSystem,
    pub cache: SwashCache,
    /// Fonts that ship with the app or the talk. Any other font came from this computer.
    known: HashSet<fontdb::ID>,
    /// These fonts for another thread, as they were when there were as many faces as it says.
    seed: Option<(usize, FontsSeed)>,
}

impl Fonts {
    fn build(with_system: bool) -> Fonts {
        let mut db = fontdb::Database::new();
        let mut known = HashSet::new();
        for data in BUNDLED {
            known.extend(db.load_font_source(fontdb::Source::Binary(Arc::new(data))));
        }
        db.set_sans_serif_family("Inter");
        db.set_monospace_family("JetBrains Mono");
        if with_system {
            db.load_system_fonts();
        }
        Fonts {
            system: FontSystem::new_with_locale_and_db_and_fallback("en-US".to_string(), db, EmojiFirst::new()),
            cache: SwashCache::new(),
            known,
            seed: None,
        }
    }

    /// Only the fonts in this crate, so a talk lays out the same on every machine.
    pub fn bundled_only() -> Fonts {
        Fonts::build(false)
    }

    /// The bundled fonts first, then the fonts of this computer for what they lack.
    pub fn with_system_fallback() -> Fonts {
        Fonts::build(true)
    }

    /// The bytes of the file a face lives in, and its index in that file. `None` if the
    /// face is gone or its file can't be read.
    pub fn face_bytes(&mut self, id: fontdb::ID) -> Option<(Arc<Vec<u8>>, u32)> {
        self.system.db().with_face_data(id, |data, index| (Arc::new(data.to_vec()), index))
    }

    /// The faces of `family` (named in any case) among the fonts of the app and the talk, for a
    /// file that carries its fonts. A font from this computer is never in it. A face that is one
    /// of several in a font collection is left out, as the file would be taken whole.
    pub fn embeddable_faces(&self, family: &str) -> Vec<EmbeddableFace> {
        let db = self.system.db();
        let mut faces = Vec::new();
        for face in db.faces() {
            if !self.known.contains(&face.id) || face.index != 0 {
                continue;
            }
            let Some((name, _)) = face.families.iter().find(|(name, _)| name.eq_ignore_ascii_case(family)) else { continue };
            let Some(data) = db.with_face_data(face.id, |data, _| Arc::new(data.to_vec())) else { continue };
            faces.push(EmbeddableFace {
                family: name.clone(),
                bold: face.weight.0 >= 600,
                weight: face.weight.0,
                italic: face.style != fontdb::Style::Normal,
                data,
            });
        }
        faces
    }

    /// A font that travels inside the talk file.
    pub fn load_talk_font(&mut self, data: impl Into<Arc<Vec<u8>>>) {
        let data: Arc<Vec<u8>> = data.into();
        let ids = self
            .system
            .db_mut()
            .load_font_source(fontdb::Source::Binary(data));
        self.known.extend(ids);
        self.seed = None;
    }
}

/// The fonts as they are now, to draw with on another thread: the same faces, by the same ids, so
/// text shaped with the fonts it came from draws the same with these. Shared, as it holds every
/// font of the computer as well.
#[derive(Clone)]
pub struct FontsSeed(Arc<(fontdb::Database, HashSet<fontdb::ID>)>);

impl Fonts {
    /// These fonts as they are now, for another thread: made once until a font is added.
    pub fn seed(&mut self) -> FontsSeed {
        let faces = self.system.db().len();
        if let Some((seeded, seed)) = &self.seed
            && *seeded == faces
        {
            return seed.clone();
        }
        let seed = FontsSeed(Arc::new((self.system.db().clone(), self.known.clone())));
        self.seed = Some((faces, seed.clone()));
        seed
    }
}

impl FontsSeed {
    /// Fonts of the faces these were taken from: for the thread they're for, as the faces are
    /// copied.
    pub fn fonts(self) -> Fonts {
        let (db, known) = Arc::unwrap_or_clone(self.0);
        Fonts {
            system: FontSystem::new_with_locale_and_db_and_fallback("en-US".to_string(), db, EmojiFirst::new()),
            cache: SwashCache::new(),
            known,
            seed: None,
        }
    }
}

#[derive(Clone)]
pub struct TextRun {
    /// The text as it's written; capitals are only drawn.
    pub text: String,
    pub size: f32,
    /// 100 to 900; bold is 700. It's drawn at the nearest bundled weight, [`drawn_weight`].
    pub weight: u16,
    pub italic: bool,
    pub underline: bool,
    pub color: ToolkitColor,
    pub family: String,
    /// Drawn in capitals, as [`drawn_caps`] makes them.
    pub caps: bool,
    /// Letter spacing, in em, added after each character.
    pub spacing: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone)]
pub struct ShapedText {
    pub buffer: Arc<Buffer>,
    pub width: f32,
    pub height: f32,
    /// `(x, y, width, color)` of each underlined run on each line, in slide units.
    pub underlines: Vec<(f32, f32, f32, ToolkitColor)>,
    pub notices: Vec<Notice>,
}

/// A run that stands for a component drawn in a line: one character with no width of its own,
/// as wide as the component through its letter spacing, and a line at least `line_height` tall.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InlineSlot {
    pub run: usize,
    pub line_height: f32,
}

fn run_attrs(run: &TextRun, index: usize) -> Attrs<'_> {
    run_attrs_holding(run, index, None)
}

/// As [`run_attrs`], for a run whose lines are at least `line_height` tall, if it says.
fn run_attrs_holding(run: &TextRun, index: usize, line_height: Option<f32>) -> Attrs<'_> {
    let size = limited_size(run.size);
    let line_height = line_height.filter(|height| height.is_finite()).map_or(size * LINE_HEIGHT, |height| height.max(size * LINE_HEIGHT));
    Attrs::new()
        .family(Family::Name(&run.family))
        .weight(Weight(drawn_weight_of(run.weight, run.italic)))
        .letter_spacing(if run.spacing.is_finite() { run.spacing } else { 0.0 })
        .style(if run.italic { Style::Italic } else { Style::Normal })
        .color(TextColor::rgba(run.color.r, run.color.g, run.color.b, run.color.a))
        .metrics(Metrics::new(size, line_height))
        .metadata(index)
}

/// Shapes `runs` in slide units. With a width the text wraps at it.
pub fn shape_text(fonts: &mut Fonts, runs: &[TextRun], width: Option<f32>, align: Align) -> ShapedText {
    shape_text_with(fonts, runs, width, align, false)
}

/// Whether `c` ends a line, as the shaper splits text into lines.
fn ends_a_line(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2029}')
}

/// As [`shape_text`]. With `end_line`, text that ends with a line break has an empty line
/// after it, as a paragraph ending in a break is drawn, where the shaper would leave none.
pub(crate) fn shape_text_with(fonts: &mut Fonts, runs: &[TextRun], width: Option<f32>, align: Align, end_line: bool) -> ShapedText {
    shape_text_holding(fonts, runs, &[], width, align, end_line)
}

/// As [`shape_text_with`], with the runs `slots` name standing for components in the lines.
pub(crate) fn shape_text_holding(fonts: &mut Fonts, runs: &[TextRun], slots: &[InlineSlot], width: Option<f32>, align: Align, end_line: bool) -> ShapedText {
    // Each run's slot, if it stands for a component, found by the run's index.
    let mut by_run: Vec<Option<&InlineSlot>> = vec![None; runs.len()];
    for slot in slots {
        if let Some(entry) = by_run.get_mut(slot.run) {
            *entry = Some(slot);
        }
    }
    let slot_of = |index: usize| by_run.get(index).copied().flatten();
    let biggest = runs.iter().map(|r| limited_size(r.size)).fold(MIN_TEXT_SIZE, f32::max);
    let mut buffer = Buffer::new(&mut fonts.system, Metrics::new(biggest, biggest * LINE_HEIGHT));
    // A line's last letter keeps its spacing when the text is shaped, though that isn't measured.
    // Wrapping at a measured width, with that spacing added back, keeps the last letter on its line.
    // A component's spacing is its width, which is measured.
    let slack = runs
        .iter()
        .enumerate()
        .filter(|(index, run)| run.spacing.is_finite() && slot_of(*index).is_none())
        .map(|(_, run)| run.spacing * limited_size(run.size))
        .fold(0.0, f32::max);
    buffer.set_size(width.map(|width| width + slack), None);
    let alignment = match align {
        Align::Left => TextAlign::Left,
        Align::Center => TextAlign::Center,
        Align::Right => TextAlign::Right,
    };
    // Capitals have one character for each written one, so a caret goes by characters alike.
    let drawn: Vec<std::borrow::Cow<str>> = runs.iter().map(|run| if run.caps { drawn_caps(&run.text).into() } else { run.text.as_str().into() }).collect();
    buffer.set_rich_text(
        runs.iter().zip(&drawn).enumerate().map(|(i, (run, text))| (text.as_ref(), run_attrs_holding(run, i, slot_of(i).map(|slot| slot.line_height)))),
        &Attrs::new().family(Family::Name("Inter")),
        Shaping::Advanced,
        Some(alignment),
    );
    let last = runs.iter().rev().find(|run| !run.text.is_empty());
    if end_line && let Some(last) = last.filter(|run| run.text.ends_with(ends_a_line)) {
        let mut line = BufferLine::new("", LineEnding::None, AttrsList::new(&run_attrs(last, runs.len())), Shaping::Advanced);
        line.set_align(Some(alignment));
        buffer.lines.push(line);
    }
    buffer.shape_until_scroll(&mut fonts.system, false);

    let mut shaped_width = 0.0_f32;
    let mut height = 0.0_f32;
    let mut underlines = Vec::new();
    let mut missing = BTreeSet::new();
    let mut borrowed = BTreeSet::new();
    for line in buffer.layout_runs() {
        // The shaper adds a letter's spacing after it, the line's last letter too: that isn't measured.
        // A component's is its width, which is.
        let last = line.glyphs.last().filter(|glyph| slot_of(glyph.metadata).is_none());
        let trailing = last.and_then(|glyph| runs.get(glyph.metadata).map(|run| (glyph, run))).map_or(0.0, |(glyph, run)| {
            if run.spacing.is_finite() { run.spacing * glyph.font_size } else { 0.0 }
        });
        shaped_width = shaped_width.max(line.line_w - trailing);
        height = height.max(line.line_top + line.line_height);
        // Glyphs of one run are contiguous on a line, so one span per run index.
        let mut spans: Vec<(usize, f32, f32)> = Vec::new();
        for glyph in line.glyphs {
            let text = line.text.get(glyph.start..glyph.end).unwrap_or("");
            if glyph.glyph_id == 0 {
                missing.extend(text.chars().filter(|c| !c.is_whitespace()));
            } else if !fonts.known.contains(&glyph.font_id) {
                borrowed.extend(text.chars().filter(|c| !c.is_whitespace()));
            }
            if runs.get(glyph.metadata).is_some_and(|r| r.underline) {
                match spans.last_mut() {
                    Some(span) if span.0 == glyph.metadata => span.2 = glyph.x + glyph.w,
                    _ => spans.push((glyph.metadata, glyph.x, glyph.x + glyph.w)),
                }
            }
        }
        for (index, from, to) in spans {
            let run = &runs[index];
            underlines.push((from, line.line_y + limited_size(run.size) * 0.12, to - from, run.color));
        }
    }

    let mut notices = Vec::new();
    for c in missing {
        notices.push(Notice(format!("No font has the character {c}")));
    }
    for c in borrowed {
        notices.push(Notice(format!("Uses a font on this computer for {c}")));
    }
    ShapedText { buffer: Arc::new(buffer), width: shaped_width, height, underlines, notices }
}

fn outline_path(commands: &[Command]) -> Option<Path> {
    let mut b = PathBuilder::new();
    for command in commands {
        match *command {
            Command::MoveTo(p) => b.move_to(p.x, -p.y),
            Command::LineTo(p) => b.line_to(p.x, -p.y),
            Command::QuadTo(c, p) => b.quad_to(c.x, -c.y, p.x, -p.y),
            Command::CurveTo(c1, c2, p) => b.cubic_to(c1.x, -c1.y, c2.x, -c2.y, p.x, -p.y),
            Command::Close => b.close(),
        }
    }
    b.finish()
}

fn solid(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(Color::from_rgba8(r, g, b, a)),
        anti_alias: true,
        ..Paint::default()
    }
}

/// Draws shaped text with slide units mapped through `transform`, so outlines stay
/// sharp at any zoom or rotation. Glyphs with no outline (colour emoji) are drawn
/// from their bitmap, placed and scaled by the same transform.
pub fn draw_text(target: &mut PixmapMut, text: &ShapedText, fonts: &mut Fonts, transform: Transform) {
    for run in text.buffer.layout_runs() {
        for glyph in run.glyphs.iter() {
            let physical = glyph.physical((0.0, 0.0), 1.0);
            let at = transform.pre_translate(glyph.x, run.line_y + physical.y as f32);
            let path = fonts
                .cache
                .get_outline_commands(&mut fonts.system, physical.cache_key)
                .filter(|commands| !commands.is_empty())
                .and_then(outline_path);
            if let Some(path) = path {
                let c = glyph.color_opt.unwrap_or(TextColor::rgb(0, 0, 0));
                target.fill_path(&path, &solid(c.r(), c.g(), c.b(), c.a()), FillRule::Winding, at, None);
                continue;
            }
            let Some(image) = fonts.cache.get_image(&mut fonts.system, physical.cache_key) else {
                continue;
            };
            if image.content != SwashContent::Color || image.placement.width == 0 {
                continue;
            }
            let Some(mut bitmap) = Pixmap::new(image.placement.width, image.placement.height) else {
                continue;
            };
            for (pixel, rgba) in bitmap.pixels_mut().iter_mut().zip(image.data.as_chunks::<4>().0) {
                *pixel = ColorU8::from_rgba(rgba[0], rgba[1], rgba[2], rgba[3]).premultiply();
            }
            let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
            let place = at.pre_translate(image.placement.left as f32, -image.placement.top as f32);
            target.draw_pixmap(0, 0, bitmap.as_ref(), &paint, place, None);
        }
    }
    let thickness = (text.buffer.metrics().font_size / 16.0).max(1.0);
    for &(x, y, width, color) in &text.underlines {
        if let Some(rect) = Rect::from_xywh(x, y, width, thickness) {
            target.fill_rect(rect, &solid(color.r, color.g, color.b, color.a), transform, None);
        }
    }
}

/// Draws a halo around shaped text: each glyph's outline stroked `width` wide in `color`, half
/// of it outside the glyph, with slide units mapped through `transform` as [`draw_text`] maps
/// them. Drawn before the text, it sets the text apart from what's under it. Glyphs with no
/// outline, colour emoji, have none.
pub fn draw_text_halo(target: &mut PixmapMut, text: &ShapedText, fonts: &mut Fonts, transform: Transform, color: ToolkitColor, width: f32) {
    if !(width.is_finite() && width > 0.0) {
        return;
    }
    let paint = solid(color.r, color.g, color.b, color.a);
    let stroke = tiny_skia::Stroke { width, line_join: tiny_skia::LineJoin::Round, line_cap: tiny_skia::LineCap::Round, ..tiny_skia::Stroke::default() };
    for run in text.buffer.layout_runs() {
        for glyph in run.glyphs.iter() {
            let physical = glyph.physical((0.0, 0.0), 1.0);
            let at = transform.pre_translate(glyph.x, run.line_y + physical.y as f32);
            let path = fonts
                .cache
                .get_outline_commands(&mut fonts.system, physical.cache_key)
                .filter(|commands| !commands.is_empty())
                .and_then(outline_path);
            if let Some(path) = path {
                target.stroke_path(&path, &paint, &stroke, at, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fonts_are_seeded_once_until_they_change() {
        let mut fonts = Fonts::bundled_only();
        let seed = fonts.seed();
        assert!(Arc::ptr_eq(&seed.0, &fonts.seed().0), "shared");
        fonts.load_talk_font(BUNDLED[0].to_vec());
        assert!(!Arc::ptr_eq(&seed.0, &fonts.seed().0), "seeded again once a font is added");
    }
}
