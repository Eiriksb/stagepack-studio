//! Turns what a component returned into nodes of the flow's layout tree, so that a
//! component's children lay out with the same code as the rest of the slide, and into
//! drawing.

use std::cell::Cell;

use slides_format::{Block, Tag};
use taffy::prelude::{
    AlignItems, AlignSelf, Dimension, FlexDirection, JustifyContent, NodeId, Position, Size, Style, auto, length, percent,
};
use tiny_skia::{Path, PathBuilder};
use toolkit::{Color, Ctx, CtxData, Element, Fade, FadeDirection, Placed, Props, RenderInput, ShapeKind, TextAlign, Theme};

use crate::flow::{Content, Drawing, Flow, MAX_NOTICE_CHARS, PlainText, TEXT_TAG, column, rounded_rect, rounded_rect_with};
use slides_components::shortened;
use crate::pictures::{MapStill, ModelStill, Still, icon_pixmap, model_still_size};
use crate::slide::{ALIGN_UNPLACED, MAX_SIZE, SLIDE_HEIGHT, SLIDE_WIDTH, is_positioned, placeholder_color};
use crate::native::Semantic;
use crate::talk_components::{ComponentAnswer, Rendered, read_asset};
use crate::maps::{MAP_IN_TEXT, MAP_NO_DATA, MAP_ROOM, map_srcs, read_map_tag};
use crate::builtins::{MAP_TAG, BUTTON_IN_TEXT, BUTTON_TAG, button_colours, read_button_look};
use crate::{Align, DisplayItem, LayoutEnv, NativeContent, Notice, PLACEMENT_ATTRS, PathStep, RegionDef, layout_by_name};

/// How far a button's label is kept from its edge, across and down, in slide units.
const BUTTON_PADDING: (f32, f32) = (16.0, 10.0);
/// How round a button's corners are, in slide units.
const BUTTON_RADIUS: f32 = 8.0;

/// The tag of a video on a slide.
pub(crate) const VIDEO_TAG: &str = "Video";
/// The room a video's own size is fitted within, when no size is written.
const VIDEO_ROOM: (f32, f32) = (960.0, 540.0);
/// What's said of a video written in the text, not placed on the slide.
pub const VIDEO_IN_TEXT: &str = "This video plays only when it's placed on the slide. Drag it out of the text to place it.";
/// What's said of a video that names no file to play.
pub const VIDEO_NO_FILE: &str = "This video has no file. Insert a video to choose one.";
/// What's said of a video whose named still can't be shown.
const POSTER_UNREAD: &str = "The picture named to show for this video can't be shown, so its first picture shows instead.";
/// The side of the play mark on the panel of a video with no still.
const PLAY_MARK: f32 = 96.0;

/// What's said of a component that places the content between its tags, or one item of it, more
/// than once, as a talk's component that does so is refused.
const PLACED_TWICE: &str = "A component places the tag's content more than once";

/// The items of a tag's content, `children`: each item of the one list written there, or else
/// one item of all of it, or none if there's nothing there.
pub(crate) fn tag_items(children: &[Block]) -> Vec<&[Block]> {
    match children {
        [] => Vec::new(),
        [Block::List { items, .. }] => items.iter().map(Vec::as_slice).collect(),
        _ => vec![children],
    }
}

/// Item `blocks`, split as a component places it: its lead, which is the blocks before its list,
/// and the items of that list. The list counts only when it is the item's last block; an item
/// with no such list is all lead, and has no sub-items.
pub(crate) fn item_parts(blocks: &[Block]) -> (&[Block], Vec<&[Block]>) {
    match blocks.iter().position(|block| matches!(block, Block::List { .. })) {
        Some(at) if at + 1 == blocks.len() => {
            let Block::List { items, .. } = &blocks[at] else { unreachable!("it was found to be a list") };
            (&blocks[..at], items.iter().map(Vec::as_slice).collect())
        }
        _ => (blocks, Vec::new()),
    }
}

/// How many items the list of each item of `children` has.
fn sub_item_counts(children: &[Block]) -> Vec<u32> {
    let counts: Vec<u32> = tag_items(children).iter().map(|item| u32::try_from(item_parts(item).1.len()).unwrap_or(u32::MAX)).collect();
    // Left out when none has a list, as the interface leaves out what holds its default.
    if counts.iter().all(|&count| count == 0) { Vec::new() } else { counts }
}

/// The tag of a 3D model on a slide.
pub(crate) const MODEL_TAG: &str = "Model";
/// The size a model is drawn at when no size is written.
pub(crate) const MODEL_ROOM: (f32, f32) = (960.0, 540.0);
/// What's said of a model written in the text, not placed on the slide.
pub const MODEL_IN_TEXT: &str = "This 3D model shows only when it's placed on the slide. Drag it out of the text to place it.";
/// What's said of a model that names no file to draw.
pub const MODEL_NO_FILE: &str = "This 3D model has no file. Insert a 3D model to choose one.";
/// What's said of a model whose starting view can't be read.
pub const MODEL_VIEW_UNREAD: &str = "This 3D model's starting view can't be read, so the whole model is shown from the front.";
/// What a model's panel says while its still is drawn.
const MODEL_COMING: &str = "3D model";

const DEFAULT_WIDTH: f32 = 400.0;
const DEFAULT_HEIGHT: f32 = 200.0;
/// The width a positioned tag that gives none is told it has.
const POSITIONED_ROOM: f32 = 1200.0;
/// What's said of an interactive component inside another tag, which draws but takes no presses.
pub const INTERACTIVE_NOT_PLACED: &str = "An interactive component works only when it's placed on the slide itself.";
/// The most components a paragraph draws in its lines: each past them shows its words, so an
/// untrusted talk can't make a slide's layout take long.
pub const MOST_INLINE_IN_A_PARAGRAPH: usize = 64;
/// What's said of a paragraph with more components in its lines than it draws.
pub const TOO_MANY_INLINE: &str = "Only the first 64 components in a paragraph are drawn, so the rest show their words.";
/// What's said for a component that didn't run, as the slide's components had used up their time.
const NOT_RUN: &str = "not run, as this slide's components took too long";
const DEFAULT_RADIUS: f32 = 24.0;
const DEFAULT_LINE_WIDTH: f32 = 4.0;
/// As with sizes, so one attribute can't make a layer that needs gigabytes.
const MAX_LINE_WIDTH: f32 = 256.0;
/// How far from its box a path's points can be. Further than any slide, and still small
/// enough that drawing it can't overflow.
const MAX_PATH_COORDINATE: f32 = 1.0e6;
const CALLOUT_TAIL: f32 = 40.0;
const MIN_ARROW_HEAD: f32 = 24.0;
const ARROW_HEAD_PER_LINE_WIDTH: f32 = 6.0;

/// What a shape draws, once it knows its size.
#[derive(Clone, Copy)]
pub(crate) struct ShapeLook {
    kind: ShapeKind,
    fill: Option<Color>,
    fade: Option<Fade>,
    outline: Option<Color>,
    outline_width: f32,
    radius: f32,
    /// Whether what's inside sits in the middle, rather than starting at the corner.
    centered: bool,
}

impl ShapeLook {
    fn drawn_radius(&self) -> f32 {
        if self.radius > 0.0 { self.radius } else { DEFAULT_RADIUS }
    }

    /// The shape for export, in the colours and sizes `shape_items` draws it with, and
    /// with no text yet. `inset` is the padding the layout gave it at its sides, `inset_y` at its top.
    pub(crate) fn native(&self, theme: &Theme, inset: f32, inset_y: f32) -> NativeContent {
        let (fill, outline, outline_width) = if matches!(self.kind, ShapeKind::Line | ShapeKind::Arrow) {
            let (color, width) = self.line_look(theme);
            (None, Some(color), width)
        } else {
            (self.fill, self.outline.filter(|_| self.outline_width > 0.0), self.outline_width)
        };
        let radius = if matches!(self.kind, ShapeKind::Rounded | ShapeKind::Callout) { self.drawn_radius() } else { 0.0 };
        NativeContent::Shape { kind: self.kind, fill, fade: if fill.is_some() { self.fade } else { None }, outline, outline_width, radius, paragraphs: Vec::new(), inset, inset_y, centered: self.centered }
    }

    /// The colour and width of a line: the outline colour or, with no outline, the fill.
    fn line_look(&self, theme: &Theme) -> (Color, f32) {
        let color = self.outline.or(self.fill).unwrap_or(theme.text);
        (color, if self.outline_width > 0.0 { self.outline_width } else { DEFAULT_LINE_WIDTH })
    }
}

/// A number from a talk or a component, held to what can be drawn.
fn limited(value: f32, max: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, max) } else { 0.0 }
}

/// One side of something placed in a box, where 0 means as long as the box. Outside a
/// box, 0 leaves the side to the node's content.
fn side(value: f32, boxed: bool) -> Dimension {
    let value = limited(value, MAX_SIZE);
    match (value > 0.0, boxed) {
        (true, _) => length(value),
        (false, true) => percent(1.0),
        (false, false) => auto(),
    }
}

fn size_of(width: f32, height: f32, boxed: bool) -> Size<Dimension> {
    Size { width: side(width, boxed), height: side(height, boxed) }
}

/// The size of something with no content. Outside a box, nothing else says how big it is.
pub(crate) fn size_when_empty(width: f32, height: f32, boxed: bool) -> Size<Dimension> {
    let or_default = |value: f32, default: f32| if value > 0.0 || boxed { value } else { default };
    size_of(or_default(width, DEFAULT_WIDTH), or_default(height, DEFAULT_HEIGHT), boxed)
}

/// Where something narrower than its column sits in it.
fn along_column(align: Align) -> Option<AlignSelf> {
    Some(match align {
        Align::Left => AlignSelf::FLEX_START,
        Align::Center => AlignSelf::CENTER,
        Align::Right => AlignSelf::FLEX_END,
    })
}

/// The size of a positioned tag that gives `wanted` of its sides. A side it leaves out
/// comes from the element's natural size, kept in proportion to the side it gave.
pub(crate) fn box_size(wanted: (Option<f32>, Option<f32>), natural: Option<(f32, f32)>) -> (f32, f32) {
    let (w, h) = match (wanted, natural) {
        ((Some(w), Some(h)), _) => (w, h),
        ((Some(w), None), Some((natural_w, natural_h))) => (w, w * natural_h / natural_w),
        ((None, Some(h)), Some((natural_w, natural_h))) => (h * natural_w / natural_h, h),
        ((None, None), Some(natural)) => natural,
        ((w, h), None) => (w.unwrap_or(DEFAULT_WIDTH), h.unwrap_or(DEFAULT_HEIGHT)),
    };
    (w.min(MAX_SIZE), h.min(MAX_SIZE))
}

/// How text in a positioned tag looks: like the body of a blank slide.
fn positioned_tag_region() -> &'static RegionDef {
    &layout_by_name("blank").expect("the blank layout exists").regions[0]
}

/// Lays out a tag with a layer of its own, and returns the size of its box, its drawing,
/// what it is and where its text is. `wanted` is the width and height the tag gives, and
/// `align` the alignment it asks for.
/// `inline_tags` are the components written in the slide's lines of text.
pub(crate) fn lay_out_positioned_tag(
    tag: &Tag,
    wanted: (Option<f32>, Option<f32>),
    align: Option<Align>,
    theme: &Theme,
    env: &mut LayoutEnv,
    notices: &mut Vec<Notice>,
    inline_tags: &[Tag],
) -> ((f32, f32), Drawing) {
    let room = (wanted.0.unwrap_or(POSITIONED_ROOM), wanted.1.unwrap_or(0.0));
    let mut flow = Flow::new(positioned_tag_region(), room.0, theme, env, notices);
    flow.box_align = align;
    flow.inline_tags = inline_tags;
    let (natural, content) = if tag.name == VIDEO_TAG {
        let (natural, node) = flow.video(tag, true);
        (Some(natural), Some(node))
    } else if tag.name == MODEL_TAG {
        let (w, h) = box_size(wanted, Some(MODEL_ROOM));
        (Some(MODEL_ROOM), Some(flow.model(tag, Some((w, h)))))
    } else if tag.name == MAP_TAG {
        let (w, h) = box_size(wanted, Some(MAP_ROOM));
        (Some(MAP_ROOM), Some(flow.map(tag, Some((w, h)))))
    } else if tag.name == BUTTON_TAG {
        let (node, natural) = flow.placed_button(tag, wanted);
        (Some(natural), Some(node))
    } else {
        let element = flow.render_tag(tag, room, true);
        let natural = element.as_ref().and_then(|element| flow.natural_size(element));
        let content = match element {
            Some(element) => flow.tag_element(tag, &element, align.unwrap_or(Align::Left), true),
            None => Some(flow.placeholder(tag.name.clone(), size_of(0.0, 0.0, true))),
        };
        (natural, content)
    };
    let (w, h) = box_size(wanted, natural);
    let content = if flow.over_budget() { Some(flow.too_much()) } else { content };
    let style = Style {
        size: Size { width: length(w), height: length(h) },
        flex_direction: FlexDirection::Column,
        ..Style::default()
    };
    let root = flow.node(style, content.as_slice());
    ((w, h), flow.finish(root, w))
}

/// The text a component in a line sits in.
#[derive(Clone, Copy)]
pub(crate) struct InlineLook {
    pub size: f32,
    pub colour: Color,
    pub bold: bool,
}

/// A component in a line, laid out alone: its size, whether its bottom sits on the baseline, and
/// its drawing, its top-left corner at 0,0.
pub(crate) struct InlineDrawing {
    pub size: (f32, f32),
    pub on_baseline: bool,
    pub drawing: Drawing,
}

/// Whether the component called `name` can't go in a line, and if so what's said of it, if
/// anything is: a region or notes are said of where the slide is laid out.
fn not_in_a_line(name: &str) -> Option<Option<String>> {
    let said = match name {
        "Region" | "Notes" => return Some(None),
        VIDEO_TAG => VIDEO_IN_TEXT.to_string(),
        MODEL_TAG => MODEL_IN_TEXT.to_string(),
        MAP_TAG => MAP_IN_TEXT.to_string(),
        BUTTON_TAG => BUTTON_IN_TEXT.to_string(),
        crate::terminal_screen::TERMINAL_TAG => crate::TERMINAL_IN_TEXT.to_string(),
        crate::web::WEB_TAG => crate::web::WEB_UNPLACED.to_string(),
        "Picture" | "Chart" => crate::slide::in_the_middle_of_a_line(name),
        _ => return None,
    };
    Some(Some(said))
}

/// The problem `element` is, if it is one.
fn problem_of(element: &Element) -> Option<&str> {
    match element {
        Element::Problem { message } => Some(message),
        Element::Hit { child, .. } | Element::Styled { child, .. } | Element::OnBaseline { child } => problem_of(child),
        _ => None,
    }
}

/// Whether `element` asks for its bottom to sit on the baseline of the line it's in.
fn sits_on_baseline(element: &Element) -> bool {
    match element {
        Element::OnBaseline { .. } => true,
        Element::Hit { child, .. } | Element::Styled { child, .. } => sits_on_baseline(child),
        _ => false,
    }
}

impl Flow<'_, '_> {
    /// Lays out `tag`, a component in a line of text that looks as `look` says, as wide as it is,
    /// up to `width`, its column's width, which it's told is its room. `None`, with a notice, if it can't go
    /// in a line: an interactive one, one that isn't there or gives a problem, and those that are
    /// never drawn in text. Its words are shown in its place.
    pub(crate) fn lay_out_inline_tag(&mut self, tag: &Tag, look: InlineLook, width: f32) -> Option<InlineDrawing> {
        if let Some(said) = not_in_a_line(&tag.name) {
            if let Some(said) = said {
                self.notice(said);
            }
            return None;
        }
        if self.env.components.is_interactive(&tag.name) {
            self.notice(INTERACTIVE_NOT_PLACED.to_string());
            return None;
        }
        if self.over_budget() {
            return None;
        }
        let region = RegionDef { size: look.size, bold: look.bold, ..*self.region };
        let mut flow = self.for_a_line(&region, look.colour, width);
        let element = flow.render_tag(tag, (width, 0.0), false)?;
        // One not loaded before is known to be interactive once it's run, and has been said to be.
        if flow.env.components.is_interactive(&tag.name) {
            return None;
        }
        if let Some(problem) = problem_of(&element) {
            flow.notice(problem.to_string());
            return None;
        }
        let on_baseline = sits_on_baseline(&element);
        let content = flow.tag_element(tag, &element, Align::Left, false);
        let (size, drawing) = flow.finish_hugging(content, width);
        Some(InlineDrawing { size, on_baseline, drawing })
    }

    /// What a tag's component returned, or `None`, with a notice, if there's no such
    /// component. It looks for a built-in first, then for one of the talk's own. `room` is
    /// the width and height of the box the tag sits in, where a height of 0 grows with it.
    /// A talk's component that can't give an element gives a problem in its place.
    /// `placed` says the tag is the positioned layer's own: only then is an interactive component
    /// interactive, fed what reached it.
    fn render_tag(&mut self, tag: &Tag, room: (f32, f32), placed: bool) -> Option<Element> {
        if tag.name == TEXT_TAG {
            return Some(Element::Children);
        }
        // A Box's `size` that isn't a text size is said, and left out, so its words keep their size.
        let bad_size = (tag.name == "Box").then(|| tag.attr("size")).flatten().filter(|value| !value.trim().parse::<f32>().is_ok_and(|size| (crate::text::MIN_TEXT_SIZE..=crate::text::MAX_TEXT_SIZE).contains(&size)));
        if let Some(value) = bad_size {
            self.notice(format!("size={value} isn't a text size; it needs a number from 1 to 512."));
        }
        let attrs = tag.attrs.iter().filter(|attr| !PLACEMENT_ATTRS.contains(&attr.name.as_str()) && !(bad_size.is_some() && attr.name == "size"));
        // Backwards, so that the first of a repeated attribute wins, as it does in `Tag::attr`.
        let props = attrs.rev().map(|attr| (attr.name.clone(), attr.value.clone())).collect();
        let moment = self.env.moment;
        let mut data = CtxData::new(moment.step, moment.time, SLIDE_WIDTH, SLIDE_HEIGHT, room.0, room.1, self.theme.clone());
        data.items = u32::try_from(tag_items(&tag.children).len()).unwrap_or(u32::MAX);
        data.sub_items = sub_item_counts(&tag.children);
        // A component in a line sits in that line's text, and one in the flow in its region's.
        data = match self.inline_text {
            Some((size, colour)) => data.with_text(size, colour, true),
            None => data.with_text(self.region.size, self.text_colour(), false),
        };
        if let Some(component) = self.env.registry.get(&tag.name) {
            let (files, used, seen) = (self.env.files, Cell::new(0), self.env.components.assets_read().clone());
            let assets = |path: &str| read_asset(files, path, &used, &seen);
            let ctx = Ctx::new(data, &assets);
            let element = (component.render)(&Props(props), &ctx);
            let output = ctx.finish(element);
            self.env.asks.note(&tag.name, output.steps, output.stepped, output.animated);
            return Some(output.element);
        }
        let name = &tag.name;
        // An interactive component placed on the slide is drawn from its feed at a moment with state.
        let feed = if placed && moment.state != 0 { self.env.components.feed(&tag.range) } else { None };
        let (rendered, answer) = match &feed {
            Some(feed) => {
                let input = RenderInput::new(props, data).with_state(feed.state.clone(), feed.events.clone());
                self.env.components.render_fed(name, &tag.range, &input, feed.hash).map_or((None, false), |(rendered, answer)| (Some(rendered), answer))
            }
            None => (self.env.components.render(name, &RenderInput::new(props, data)), true),
        };
        let Some(rendered) = rendered else {
            self.notice(format!("There is no component called {name}"));
            return None;
        };
        if self.env.components.is_interactive(name) {
            if placed {
                self.interactive = Some(feed.as_ref().map_or(0, |feed| feed.hash));
            } else {
                self.notice(INTERACTIVE_NOT_PLACED.to_string());
            }
        }
        // What came of drawing it from its feed, once for each feed.
        if let Some(feed) = feed.as_ref().filter(|_| answer) {
            let state = match &rendered {
                Rendered::Output(output) => Ok(output.state.clone()),
                Rendered::Failed(error) => Err(error.to_string()),
                Rendered::NeedsBuilding => Err("needs building".to_string()),
                Rendered::OutOfTime => Err(NOT_RUN.to_string()),
            };
            self.env.components.answer(ComponentAnswer { source: tag.range.clone(), hash: feed.hash, state });
        }
        Some(match rendered {
            Rendered::Output(output) => {
                if self.env.components.is_out_of_date(name) {
                    self.notice(format!("{name} is out of date, so this is its last build"));
                }
                self.env.asks.note(name, output.steps, output.stepped, output.animated);
                output.element
            }
            Rendered::NeedsBuilding => toolkit::problem(format!("{name} needs building")),
            Rendered::Failed(error) => toolkit::problem(format!("{name}: {}", error.short())),
            Rendered::OutOfTime => toolkit::problem(format!("{name}: {NOT_RUN}")),
        })
    }

    /// The size `element` has of its own, if it has one.
    fn natural_size(&mut self, element: &Element) -> Option<(f32, f32)> {
        match element {
            Element::Shape { width, height, .. } | Element::Path { width, height, .. } | Element::Canvas { width, height, .. } if *width > 0.0 && *height > 0.0 => {
                Some((*width, *height))
            }
            Element::Picture { src, .. } => {
                let picture = self.env.pictures.get(src, self.env.files)?;
                Some((picture.width() as f32, picture.height() as f32))
            }
            Element::Icon { size, .. } => Some((icon_side(*size), icon_side(*size))),
            Element::Hit { child, .. } | Element::Styled { child, .. } | Element::OnBaseline { child } => self.natural_size(child),
            _ => None,
        }
    }

    /// The node for a tag that flows among other blocks.
    pub(crate) fn tag(&mut self, tag: &Tag, align: Align) -> Option<NodeId> {
        if is_positioned(tag) {
            self.notice(format!("{} is inside another tag, so the place it asks for is ignored", tag.name));
        }
        if tag.attr("align").is_some() {
            self.notice(ALIGN_UNPLACED.to_string());
        }
        if tag.name == VIDEO_TAG {
            self.notice(VIDEO_IN_TEXT.to_string());
            return Some(self.video(tag, false).1);
        }
        if tag.name == MODEL_TAG {
            self.notice(MODEL_IN_TEXT.to_string());
            return Some(self.model(tag, None));
        }
        if tag.name == MAP_TAG {
            self.notice(MAP_IN_TEXT.to_string());
            return Some(self.map(tag, None));
        }
        if tag.name == BUTTON_TAG {
            self.notice(BUTTON_IN_TEXT.to_string());
            return Some(self.button(tag, false));
        }
        if tag.name == crate::terminal_screen::TERMINAL_TAG {
            self.notice(crate::TERMINAL_IN_TEXT.to_string());
            return Some(self.block_placeholder(crate::terminal_screen::TERMINAL_LABEL.to_string()));
        }
        if tag.name == crate::web::WEB_TAG {
            self.notice(crate::web::WEB_UNPLACED.to_string());
            return Some(self.block_placeholder(crate::web::WEB_LABEL.to_string()));
        }
        match self.render_tag(tag, (self.width, 0.0), false) {
            Some(element) => self.tag_element(tag, &element, align, false),
            None => Some(self.block_placeholder(tag.name.clone())),
        }
    }

    /// The node for what `tag`'s component returned, which places the tag's content once.
    fn tag_element(&mut self, tag: &Tag, element: &Element, align: Align, boxed: bool) -> Option<NodeId> {
        self.in_tag(|flow| flow.with_text_style_of(tag, |flow| flow.element(element, &tag.children, align, boxed)))
    }

    pub(crate) fn placeholder(&mut self, label: String, size: Size<Dimension>) -> NodeId {
        self.leaf(Style { size, ..Style::default() }, Content::Placeholder(label))
    }

    /// The placeholder for something that takes up a block in the flow.
    pub(crate) fn block_placeholder(&mut self, label: String) -> NodeId {
        self.placeholder(label, size_when_empty(0.0, 0.0, false))
    }

    /// The node for `element`, or `None` if it has nothing in it or the slide already has
    /// too much on it. `blocks` is what its `Element::Children` stands for, which is laid
    /// out the first time only. `boxed` says it sits in a box of a known size.
    fn element(&mut self, element: &Element, blocks: &[Block], align: Align, boxed: bool) -> Option<NodeId> {
        if self.over_budget() {
            return None;
        }
        match self.deeper(|flow| flow.element_node(element, blocks, align, boxed)) {
            Some(node) => node,
            None => Some(self.nested_too_deeply(size_when_empty(0.0, 0.0, boxed))),
        }
    }

    fn element_node(&mut self, element: &Element, blocks: &[Block], align: Align, boxed: bool) -> Option<NodeId> {
        match element {
            Element::Text { text, size, bold, color, weight, caps, spacing } => {
                Some(self.plain_text(PlainText { text, size: *size, bold: *bold, color: *color, weight: *weight, caps: *caps, spacing: *spacing }, align))
            }
            Element::Stack { horizontal, gap, children } => self.stack(*horizontal, *gap, children, blocks, align),
            Element::Shape { kind, width, height, fill, outline, outline_width, radius, padding, padding_x, fade, child } => {
                let child = child.as_deref();
                // Whatever is in a stack starts at the corner. Anything else is centred, unless
                // the positioned tag asks for an alignment.
                let centered = !matches!(child, Some(Element::Stack { .. }));
                let inner_align = if centered { self.box_align.unwrap_or(Align::Center) } else { align };
                let across = match inner_align {
                    Align::Left if centered => AlignItems::FLEX_START,
                    Align::Right if centered => AlignItems::FLEX_END,
                    _ => AlignItems::CENTER,
                };
                let content = child.and_then(|child| self.element(child, blocks, inner_align, boxed));
                let size = match content {
                    Some(_) => size_of(*width, *height, boxed),
                    None => size_when_empty(*width, *height, boxed),
                };
                let tail = if *kind == ShapeKind::Callout { CALLOUT_TAIL } else { 0.0 };
                let pad = length(limited(padding_x.unwrap_or(*padding), MAX_SIZE));
                let style = Style {
                    size,
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::CENTER,
                    align_items: across,
                    // A shape given a width keeps it in a row, so a round one stays round.
                    // Only the width: a given height still gives way in a short column.
                    min_size: Size { width: if *width > 0.0 { length(limited(*width, MAX_SIZE)) } else { auto() }, height: auto() },
                    padding: taffy::Rect {
                        left: pad,
                        right: pad,
                        top: length(limited(*padding, MAX_SIZE)),
                        bottom: length(limited(*padding, MAX_SIZE) + tail),
                    },
                    ..Style::default()
                };
                let look = ShapeLook {
                    kind: *kind,
                    fill: *fill,
                    fade: *fade,
                    outline: *outline,
                    outline_width: limited(*outline_width, MAX_LINE_WIDTH),
                    radius: limited(*radius, MAX_SIZE),
                    centered,
                };
                Some(self.node_with_content(style, content.as_slice(), Content::Shape(look)))
            }
            Element::Picture { src, width, height } => Some(self.picture(src, "", *width, *height, align, boxed)),
            Element::Icon { name, size, color } => Some(self.icon(name, *size, *color, align)),
            Element::Path { data, width, height, fill, stroke, stroke_width } => {
                Some(self.path(data, (*width, *height), (*fill, *stroke, *stroke_width), align))
            }
            Element::Canvas { width, height, items } => Some(self.canvas(*width, *height, items, blocks, align)),
            Element::Problem { message } => {
                let message = shortened(message, MAX_NOTICE_CHARS);
                self.notice(message.clone());
                Some(self.placeholder(message, size_when_empty(0.0, 0.0, boxed)))
            }
            // Where it is is found once it's laid out.
            Element::Hit { name, child } => {
                let node = self.element(child, blocks, align, boxed)?;
                self.hit_names.insert(node, name.clone());
                Some(node)
            }
            Element::Children if self.place_children() => self.child_blocks(blocks, align),
            // An item past the last is nothing.
            Element::Item { index } if self.place_item(*index) => {
                tag_items(blocks).get(*index as usize).and_then(|item| self.child_blocks(item, align))
            }
            Element::ItemLead { index } if self.place_lead(*index) => {
                let item = tag_items(blocks).get(*index as usize).copied()?;
                self.child_blocks(item_parts(item).0, align)
            }
            Element::SubItem { index, sub } if self.place_sub_item(*index, *sub) => {
                let item = tag_items(blocks).get(*index as usize).copied()?;
                let sub_item = item_parts(item).1.get(*sub as usize).copied()?;
                self.child_blocks(sub_item, align)
            }
            Element::Children | Element::Item { .. } | Element::ItemLead { .. } | Element::SubItem { .. } => {
                self.notice(PLACED_TWICE.to_string());
                Some(self.placeholder(PLACED_TWICE.to_string(), size_when_empty(0.0, 0.0, boxed)))
            }
            Element::Styled { style, child } => self.with_styled(style, |flow| flow.element(child, blocks, align, boxed)),
            // Where it sits on a line matters only in a line, where the line places it.
            Element::OnBaseline { child } => self.element(child, blocks, align, boxed),
            // Empty, and whatever a later version adds that this one can't draw.
            _ => None,
        }
    }

    fn stack(&mut self, horizontal: bool, gap: f32, children: &[Element], blocks: &[Block], align: Align) -> Option<NodeId> {
        let nodes: Vec<NodeId> = children.iter().filter_map(|child| self.element(child, blocks, align, false)).collect();
        if nodes.is_empty() {
            return None;
        }
        let gap = limited(gap, MAX_SIZE);
        // A row still fills its column, and places its children along it as the column's text sits.
        let justify = match align {
            _ if !horizontal => JustifyContent::FLEX_START,
            Align::Left => JustifyContent::FLEX_START,
            Align::Center => JustifyContent::CENTER,
            Align::Right => JustifyContent::FLEX_END,
        };
        let style = Style {
            flex_direction: if horizontal { FlexDirection::Row } else { FlexDirection::Column },
            justify_content: justify,
            gap: Size { width: length(gap), height: length(gap) },
            // All the room there is, even inside a parent that centres.
            flex_grow: 1.0,
            align_self: Some(AlignSelf::STRETCH),
            ..Style::default()
        };
        let stack = self.node(style, &nodes);
        self.note(stack, Semantic::Stack);
        Some(stack)
    }

    fn child_blocks(&mut self, blocks: &[Block], align: Align) -> Option<NodeId> {
        let nodes: Vec<NodeId> = blocks.iter().filter_map(|block| self.block(block, align)).collect();
        if nodes.is_empty() {
            return None;
        }
        Some(self.node(column(), &nodes))
    }

    /// A picture, or its placeholder. With no size set and no box, it is the size of the
    /// picture, shrunk to fit its column.
    pub(crate) fn picture(&mut self, src: &str, alt: &str, width: f32, height: f32, align: Align, boxed: bool) -> NodeId {
        match self.env.pictures.get(src, self.env.files) {
            Some(picture) => {
                let style =
                    Style { size: size_of(width, height, boxed), align_self: along_column(align), ..Style::default() };
                let node = self.leaf(style, Content::Picture(picture));
                self.note(node, Semantic::File { src: src.to_string(), alt: alt.to_string() });
                node
            }
            None => {
                self.notice(format!("Can't show the picture {src}"));
                self.placeholder(src.to_string(), size_when_empty(width, height, boxed))
            }
        }
    }

    /// A button: its label in the middle of a rounded box, 16 across and 10 down from its edge,
    /// coloured from the theme for its look. `boxed` says it fills a box of a known size.
    fn button(&mut self, tag: &Tag, boxed: bool) -> NodeId {
        self.button_and_label(tag, boxed).0
    }

    /// A button placed on the slide, and the size of its box: what `wanted` gives, and for a side it
    /// doesn't give, its label's with the padding, the label on one line unless a width is given.
    fn placed_button(&mut self, tag: &Tag, wanted: (Option<f32>, Option<f32>)) -> (NodeId, (f32, f32)) {
        let (node, label) = self.button_and_label(tag, true);
        let inside = wanted.0.map(|w| (w - 2.0 * BUTTON_PADDING.0).max(0.0));
        let (w, h) = self.text_size(label, inside);
        let natural = (wanted.0.unwrap_or(w + 2.0 * BUTTON_PADDING.0), wanted.1.unwrap_or(h + 2.0 * BUTTON_PADDING.1));
        (node, natural)
    }

    /// [`Self::button`], and the node of its label.
    fn button_and_label(&mut self, tag: &Tag, boxed: bool) -> (NodeId, NodeId) {
        let (look, problem) = read_button_look(tag.attr("look"));
        if let Some(problem) = problem {
            self.notice(problem);
        }
        let (fill, words) = button_colours(look, self.theme);
        let label = self.plain_text(PlainText { color: Some(words), ..PlainText::of(tag.attr("label").unwrap_or_default()) }, Align::Center);
        let style = Style {
            size: size_of(0.0, 0.0, boxed),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::CENTER,
            align_items: AlignItems::CENTER,
            padding: taffy::Rect { left: length(BUTTON_PADDING.0), right: length(BUTTON_PADDING.0), top: length(BUTTON_PADDING.1), bottom: length(BUTTON_PADDING.1) },
            ..Style::default()
        };
        let look = ShapeLook { kind: ShapeKind::Rounded, fill: Some(fill), fade: None, outline: None, outline_width: 0.0, radius: BUTTON_RADIUS, centered: true };
        (self.node_with_content(style, &[label], Content::Shape(look)), label)
    }

    /// A video's still: the picture its `poster` names, if that can be read, or else its first
    /// picture, or else a plain panel with a play mark, while that's made or if it can't be.
    /// Why it can't be played is a notice. Its own size is given too, fitted within
    /// [`VIDEO_ROOM`], or the room itself while that isn't known.
    fn video(&mut self, tag: &Tag, boxed: bool) -> ((f32, f32), NodeId) {
        let src = tag.attr("src").unwrap_or_default().trim();
        // One with no file is never looked for.
        let still = if src.is_empty() { Still::Cannot(slides_video::CantPlay::CouldNotRead) } else { self.env.pictures.still(src, self.env.files) };
        match &still {
            Still::Cannot(_) if src.is_empty() => self.notice(VIDEO_NO_FILE.to_string()),
            Still::Cannot(why) => self.notice(why.to_string()),
            Still::Frame(..) | Still::Coming(_) => {}
        }
        let poster = tag.attr("poster").map(str::trim).filter(|poster| !poster.is_empty());
        let poster = poster.and_then(|poster| {
            let picture = self.env.pictures.get(poster, self.env.files);
            if picture.is_none() {
                self.notice(POSTER_UNREAD.to_string());
            }
            picture
        });
        let own = match &still {
            Still::Frame(_, size) | Still::Coming(Some(size)) => Some(*size),
            Still::Coming(None) | Still::Cannot(_) => None,
        };
        let natural = match own {
            Some((w, h)) => fitted(w as f32, h as f32),
            None => poster.as_ref().map_or(VIDEO_ROOM, |poster| fitted(poster.width() as f32, poster.height() as f32)),
        };
        let picture = match still {
            Still::Frame(frame, _) => poster.or(Some(frame)),
            Still::Cannot(_) | Still::Coming(_) => poster,
        };
        let node = match picture {
            Some(picture) => {
                let size = if boxed { size_of(0.0, 0.0, true) } else { size_of(natural.0, natural.1, false) };
                self.leaf(Style { size, ..Style::default() }, Content::Picture(picture))
            }
            None if boxed => self.video_panel(size_when_empty(0.0, 0.0, true)),
            None => self.video_panel(size_of(natural.0, natural.1, false)),
        };
        (natural, node)
    }

    /// A 3D model's still: it drawn at its view, `size` units large, or a still of it drawn at
    /// another size while that's made, or else a panel saying why it can't be drawn, or that it's
    /// a model while it's drawn. Only a model placed on the slide, with a `size`, is drawn.
    fn model(&mut self, tag: &Tag, size: Option<(f32, f32)>) -> NodeId {
        let src = tag.attr("src").unwrap_or_default().trim();
        let view = model_view(tag.attr("view"));
        if view.is_err() {
            self.notice(MODEL_VIEW_UNREAD.to_string());
        }
        let boxed = size.is_some();
        let node_size = if boxed { size_of(0.0, 0.0, true) } else { size_of(MODEL_ROOM.0, MODEL_ROOM.1, false) };
        let still = match size {
            _ if src.is_empty() => {
                self.notice(MODEL_NO_FILE.to_string());
                None
            }
            None => None,
            Some((w, h)) => Some(self.env.pictures.model_still(src, view.ok().flatten(), model_still_size(w, h), self.env.files)),
        };
        let label = match still {
            Some(ModelStill::Drawn(still) | ModelStill::Coming(Some(still))) => {
                return self.leaf(Style { size: node_size, ..Style::default() }, Content::Picture(still));
            }
            Some(ModelStill::Cannot(why)) => {
                self.notice(why.to_string());
                why.to_string()
            }
            _ if src.is_empty() => MODEL_NO_FILE.to_string(),
            _ => MODEL_COMING.to_string(),
        };
        self.placeholder(label, node_size)
    }

    /// A map's still: its starting view drawn `size` units large, or a still of it drawn at
    /// another size while that's made, or else a placeholder labelled with the files it shows, or
    /// saying it has none. Only a map placed on the slide, with a `size`, is drawn: as large as its
    /// box. Its files are read and drawn aside when stills are, as this may be the window's thread.
    fn map(&mut self, tag: &Tag, size: Option<(f32, f32)>) -> NodeId {
        let srcs = map_srcs(tag.attr("src"));
        let label = if srcs.is_empty() {
            self.notice(MAP_NO_DATA.to_string());
            MAP_NO_DATA.to_string()
        } else {
            srcs.join(", ")
        };
        let node_size = if size.is_some() { size_of(0.0, 0.0, true) } else { size_of(MAP_ROOM.0, MAP_ROOM.1, false) };
        if let Some((w, h)) = size
            && !srcs.is_empty()
        {
            let theme = self.theme.clone();
            let (on, _) = read_map_tag(tag, crate::Rect { x: 0.0, y: 0.0, w, h }, 0.0, &theme);
            let env = &mut *self.env;
            if let MapStill::Drawn(still) | MapStill::Coming(Some(still)) = env.pictures.map_still(&on, (w, h), model_still_size(w, h), &theme, env.fonts, env.files) {
                return self.leaf(Style { size: node_size, ..Style::default() }, Content::Picture(still));
            }
        }
        self.placeholder(label, node_size)
    }

    /// A plain panel in the theme's colours, with a play mark in the middle.
    fn video_panel(&mut self, size: Size<Dimension>) -> NodeId {
        let triangle = vec![
            PathStep::Move(PLAY_MARK * 0.25, PLAY_MARK * 0.15),
            PathStep::Line(PLAY_MARK * 0.85, PLAY_MARK * 0.5),
            PathStep::Line(PLAY_MARK * 0.25, PLAY_MARK * 0.85),
            PathStep::Close,
        ];
        let mark_look = PathLook { steps: triangle, fill: Some(self.theme.background), stroke: None, stroke_width: 0.0 };
        let mark_size = Size { width: length(PLAY_MARK), height: length(PLAY_MARK) };
        let mark = self.leaf(Style { size: mark_size, flex_shrink: 0.0, ..Style::default() }, Content::Path(mark_look));
        let look = ShapeLook {
            kind: ShapeKind::Rect,
            fill: Some(placeholder_color(self.theme)),
            fade: None,
            outline: None,
            outline_width: 0.0,
            radius: 0.0,
            centered: true,
        };
        let style = Style {
            size,
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::CENTER,
            align_items: AlignItems::CENTER,
            overflow: taffy::Point { x: taffy::Overflow::Hidden, y: taffy::Overflow::Hidden },
            ..Style::default()
        };
        self.node_with_content(style, &[mark], Content::Shape(look))
    }

    fn icon(&mut self, name: &str, size: f32, color: Option<Color>, align: Align) -> NodeId {
        let size = icon_side(size);
        let box_size = Size { width: length(size), height: length(size) };
        match icon_pixmap(name, size, color.unwrap_or(self.theme.text)) {
            Some(icon) => {
                self.leaf(Style { size: box_size, align_self: along_column(align), ..Style::default() }, Content::Picture(icon))
            }
            None => {
                self.notice(format!("There is no icon called {name}"));
                self.placeholder(name.to_string(), box_size)
            }
        }
    }

    fn path(&mut self, data: &str, (width, height): (f32, f32), (fill, stroke, stroke_width): (Option<Color>, Option<Color>, f32), align: Align) -> NodeId {
        let (width, height) = (limited(width, MAX_SIZE).max(1.0), limited(height, MAX_SIZE).max(1.0));
        let size = Size { width: length(width), height: length(height) };
        let stroke_width = limited(stroke_width, MAX_LINE_WIDTH);
        let stroke = stroke.filter(|_| stroke_width > 0.0);
        // With neither, the path is still shown, in the text colour.
        let fill = fill.or_else(|| stroke.is_none().then_some(self.theme.text));
        match parse_path(data) {
            Some(steps) => {
                let style = Style { size, align_self: along_column(align), ..Style::default() };
                self.leaf(style, Content::Path(PathLook { steps, fill, stroke, stroke_width }))
            }
            None => {
                self.notice("A component's path can't be drawn".to_string());
                self.placeholder("path".to_string(), size)
            }
        }
    }

    /// A node of a fixed size, with each of `items` at its own place in it.
    fn canvas(&mut self, width: f32, height: f32, items: &[Placed], blocks: &[Block], align: Align) -> NodeId {
        let nodes: Vec<NodeId> = items.iter().filter_map(|placed| self.placed(placed, blocks)).collect();
        let style = Style {
            size: Size { width: length(limited(width, MAX_SIZE)), height: length(limited(height, MAX_SIZE)) },
            // Taller than the room there is, it still keeps its size.
            flex_shrink: 0.0,
            align_self: along_column(align),
            ..Style::default()
        };
        self.node(style, &nodes)
    }

    /// `placed` as a node that stands alone in an export, or `None` if it has nothing in it.
    fn placed(&mut self, placed: &Placed, blocks: &[Block]) -> Option<NodeId> {
        let align = match placed.align {
            TextAlign::Left => Align::Left,
            TextAlign::Center => Align::Center,
            TextAlign::Right => Align::Right,
            _ => Align::Left,
        };
        let content = self.element(&placed.element, blocks, align, false)?;
        let at = |value: f32| if value.is_finite() { length(value.clamp(-MAX_SIZE, MAX_SIZE)) } else { length(0.0) };
        let style = Style {
            position: Position::Absolute,
            inset: taffy::Rect { left: at(placed.x), top: at(placed.y), right: auto(), bottom: auto() },
            size: Size { width: side(placed.width, false), height: auto() },
            flex_direction: FlexDirection::Column,
            ..Style::default()
        };
        let node = self.node(style, &[content]);
        self.note(node, Semantic::Stack);
        Some(node)
    }
}

/// The steps of SVG path `data`, with arcs and the rest as curves, or `None` if it can't
/// be read, has nothing in it or reaches beyond what can be drawn.
fn parse_path(data: &str) -> Option<Vec<PathStep>> {
    use svgtypes::SimplePathSegment as Segment;
    let mut steps = Vec::new();
    for segment in svgtypes::SimplifyingPathParser::from(data) {
        let n = |value: f64| value as f32;
        steps.push(match segment.ok()? {
            Segment::MoveTo { x, y } => PathStep::Move(n(x), n(y)),
            Segment::LineTo { x, y } => PathStep::Line(n(x), n(y)),
            Segment::Quadratic { x1, y1, x, y } => PathStep::Quad(n(x1), n(y1), n(x), n(y)),
            Segment::CurveTo { x1, y1, x2, y2, x, y } => PathStep::Cubic(n(x1), n(y1), n(x2), n(y2), n(x), n(y)),
            Segment::ClosePath => PathStep::Close,
        });
    }
    let reachable = |value: f32| value.is_finite() && value.abs() <= MAX_PATH_COORDINATE;
    let all_reachable = steps.iter().all(|step| match *step {
        PathStep::Move(a, b) | PathStep::Line(a, b) => reachable(a) && reachable(b),
        PathStep::Quad(a, b, c, d) => [a, b, c, d].into_iter().all(reachable),
        PathStep::Cubic(a, b, c, d, e, f) => [a, b, c, d, e, f].into_iter().all(reachable),
        PathStep::Close => true,
    });
    (!steps.is_empty() && all_reachable).then_some(steps)
}

/// What a path draws, with its steps relative to its box.
pub(crate) struct PathLook {
    steps: Vec<PathStep>,
    fill: Option<Color>,
    stroke: Option<Color>,
    stroke_width: f32,
}

impl PathLook {
    pub(crate) fn native(&self) -> NativeContent {
        NativeContent::Path { steps: self.steps.clone(), fill: self.fill, stroke: self.stroke, stroke_width: self.stroke_width }
    }
}

/// The drawing of a path whose box starts at (`x`, `y`).
pub(crate) fn path_items(look: &PathLook, x: f32, y: f32) -> Vec<DisplayItem> {
    let mut b = PathBuilder::new();
    for step in &look.steps {
        match *step {
            PathStep::Move(a, c) => b.move_to(x + a, y + c),
            PathStep::Line(a, c) => b.line_to(x + a, y + c),
            PathStep::Quad(a, c, d, e) => b.quad_to(x + a, y + c, x + d, y + e),
            PathStep::Cubic(a, c, d, e, f, g) => b.cubic_to(x + a, y + c, x + d, y + e, x + f, y + g),
            PathStep::Close => b.close(),
        }
    }
    let Some(path) = b.finish() else {
        return Vec::new();
    };
    let fill = look.fill.map(|color| DisplayItem::Fill { path: path.clone(), color });
    let stroke = look.stroke.map(|color| DisplayItem::Stroke { path, color, width: look.stroke_width });
    fill.into_iter().chain(stroke).collect()
}

/// A size made no larger than [`VIDEO_ROOM`], keeping its shape.
fn fitted(w: f32, h: f32) -> (f32, f32) {
    let (room_w, room_h) = VIDEO_ROOM;
    if w <= 0.0 || h <= 0.0 {
        return VIDEO_ROOM;
    }
    let scale = (room_w / w).min(room_h / h).min(1.0);
    (w * scale, h * scale)
}

fn icon_side(size: f32) -> f32 {
    limited(size, MAX_SIZE).max(1.0)
}

/// The drawing of a shape at (`x`, `y`), `w` by `h`.
pub(crate) fn shape_items(look: &ShapeLook, x: f32, y: f32, w: f32, h: f32, theme: &Theme) -> Vec<DisplayItem> {
    if matches!(look.kind, ShapeKind::Line | ShapeKind::Arrow) {
        return line_items(look, x, y, w, h, theme);
    }
    let Some(path) = closed_path(look, x, y, w, h) else {
        return Vec::new();
    };
    let fill = look.fill.map(|color| match look.fade {
        Some(fade) => {
            let (start, end) = fade_ends(fade.direction, x, y, w, h);
            DisplayItem::Fade { path: path.clone(), from: color, to: fade.to, start, end }
        }
        None => DisplayItem::Fill { path: path.clone(), color },
    });
    let stroke = look.outline.filter(|_| look.outline_width > 0.0).map(|color| DisplayItem::Stroke { path, color, width: look.outline_width });
    fill.into_iter().chain(stroke).collect()
}

/// The midpoints of the two edges a fade in `direction` runs between, from the first to the second.
fn fade_ends(direction: FadeDirection, x: f32, y: f32, w: f32, h: f32) -> ((f32, f32), (f32, f32)) {
    match direction {
        FadeDirection::Right => ((x, y + h / 2.0), (x + w, y + h / 2.0)),
        FadeDirection::Left => ((x + w, y + h / 2.0), (x, y + h / 2.0)),
        FadeDirection::Down => ((x + w / 2.0, y), (x + w / 2.0, y + h)),
        FadeDirection::Up => ((x + w / 2.0, y + h), (x + w / 2.0, y)),
    }
}

fn closed_path(look: &ShapeLook, x: f32, y: f32, w: f32, h: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let radius = look.drawn_radius();
    match look.kind {
        ShapeKind::Rounded => rounded_rect(x, y, w, h, radius),
        ShapeKind::Ellipse => PathBuilder::from_oval(tiny_skia::Rect::from_xywh(x, y, w, h)?),
        ShapeKind::Callout => {
            let tail = CALLOUT_TAIL.min(h / 2.0);
            let bottom = y + h - tail;
            rounded_rect_with(x, y, w, h - tail, radius, |b| {
                b.line_to(x + w * 0.35, bottom);
                b.line_to(x + w * 0.15, y + h);
                b.line_to(x + w * 0.2, bottom);
            })
        }
        _ => Some(PathBuilder::from_rect(tiny_skia::Rect::from_xywh(x, y, w, h)?)),
    }
}

fn line_path(from: (f32, f32), to: (f32, f32)) -> Option<Path> {
    let mut b = PathBuilder::new();
    b.move_to(from.0, from.1);
    b.line_to(to.0, to.1);
    b.finish()
}

/// A line from the top-left corner to the bottom-right one, in the outline colour or,
/// with no outline, the fill. An arrow has a filled head at the bottom-right end.
fn line_items(look: &ShapeLook, x: f32, y: f32, w: f32, h: f32, theme: &Theme) -> Vec<DisplayItem> {
    let length = w.hypot(h);
    if length == 0.0 {
        return Vec::new();
    }
    let (color, width) = look.line_look(theme);
    let (start, end) = ((x, y), (x + w, y + h));
    let mut items = Vec::new();
    let mut shaft_end = end;
    if look.kind == ShapeKind::Arrow {
        let head = (width * ARROW_HEAD_PER_LINE_WIDTH).max(MIN_ARROW_HEAD).min(length);
        let (along_x, along_y) = (w / length, h / length);
        shaft_end = (end.0 - along_x * head, end.1 - along_y * head);
        let (half_x, half_y) = (-along_y * head / 2.0, along_x * head / 2.0);
        let mut b = PathBuilder::new();
        b.move_to(end.0, end.1);
        b.line_to(shaft_end.0 + half_x, shaft_end.1 + half_y);
        b.line_to(shaft_end.0 - half_x, shaft_end.1 - half_y);
        b.close();
        items.extend(b.finish().map(|path| DisplayItem::Fill { path, color }));
    }
    items.extend(line_path(start, shaft_end).map(|path| DisplayItem::Stroke { path, color, width }));
    items
}

/// The most views a model flies through, one a click.
pub const MOST_VIEWS: usize = 256;

/// The view a model's `view` says: `Ok(None)` if it says none, and `Err` if it can't be read.
pub(crate) fn model_view(written: Option<&str>) -> Result<Option<slides_model::View>, ()> {
    match written.map(str::trim).filter(|written| !written.is_empty()) {
        None => Ok(None),
        Some(written) => slides_model::View::parse(written).map(Some).ok_or(()),
    }
}

/// The views a model's `views` says, each six numbers, set apart by semicolons or commas, and
/// whether any couldn't be read or there were more than [`MOST_VIEWS`]: those are left out.
pub fn model_views(written: Option<&str>) -> (Vec<slides_model::View>, bool) {
    let mut views = Vec::new();
    let mut left_out = false;
    for written in written.unwrap_or_default().split([';', ',']).map(str::trim).filter(|written| !written.is_empty()) {
        // Those past the most aren't read.
        if views.len() == MOST_VIEWS {
            left_out = true;
            break;
        }
        match slides_model::View::parse(written) {
            Some(view) => views.push(view),
            None => left_out = true,
        }
    }
    (views, left_out)
}
