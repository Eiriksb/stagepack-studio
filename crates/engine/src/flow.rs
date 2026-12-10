//! Lays a region's blocks out top to bottom and turns them into drawing.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use slides_format::{ALONE, Attr, Block, CLOSE, CellSource, InlineHead, OPEN, Span, Style as TextStyle, Tag};
use taffy::compute_leaf_layout;
use taffy::prelude::{
    AvailableSpace, Display, FlexDirection, NodeId, Size, Style, TaffyTree, auto, evenly_sized_tracks, length, line, zero,
};
use tiny_skia::{Path, PathBuilder, Pixmap};
use toolkit::{Color, Theme};

use crate::elements::{InlineLook, MOST_INLINE_IN_A_PARAGRAPH, PathLook, ShapeLook, TOO_MANY_INLINE, path_items, shape_items};
use crate::native::{MAX_TABLE_CELLS, Semantic, native_elements};
use crate::placeholder::placeholder_items;
use crate::text_geometry::{DrawnBlock, DrawnInline, DrawnTable, DrawnText, LayerText};
use slides_components::shortened;
use crate::{
    Align, Bullet, DisplayItem, Fonts, LayoutEnv, NativeElement, NativeParagraph, NativeRun, Notice, Rect, RegionDef, ShapedText, TableLines, TextRun,
    highlight,
};
use crate::text::{InlineSlot, LINE_HEIGHT, limited_size, shape_text_holding, weight_for};

pub(crate) const GAP: f32 = 24.0;
/// The least a list is indented, however narrow its markers.
const LIST_INDENT: f32 = 48.0;
/// The least space between a list's widest marker and its text.
const MARKER_GAP: f32 = 12.0;
const CELL_PADDING: f32 = 12.0;
const OUTLINE: f32 = 1.0;
const CODE_SIZE: f32 = 32.0;
pub(crate) const CODE_PADDING: f32 = 24.0;
const CODE_RADIUS: f32 = 12.0;
pub(crate) const CODE_PANEL: Color = Color::rgb(0xf1, 0xf5, 0xf9);
/// How far lists, tags and a component's elements can sit inside each other, all counted
/// together. A talk could nest them as deep as it likes, and laying out each level uses up
/// more of the stack.
const MAX_DEPTH: u32 = 64;
const NESTED_TOO_DEEPLY: &str = "Some content is nested too deeply to show";
const TOO_MUCH: &str = "This slide has too much on it to show";
/// The most characters a notice keeps, as many are made from a talk's or a component's text.
pub(crate) const MAX_NOTICE_CHARS: usize = 200;
/// The tag that styles the text inside it. It isn't a component and has nothing of its own to draw.
pub(crate) const TEXT_TAG: &str = "Text";

/// What a leaf draws behind its text.
#[derive(Clone, Copy)]
enum Frame {
    None,
    Panel,
    /// A table's cell, with the table's lines in `color`, and whether it's in the last row.
    Cell { lines: TableLines, color: Color, last_row: bool },
}

/// What a node of the tree draws. A node with no content only arranges its children.
pub(crate) enum Content {
    Text(Leaf),
    Shape(ShapeLook),
    Picture(Arc<Pixmap>),
    Path(PathLook),
    Placeholder(String),
}

impl Content {
    fn measure(&self, known: Size<Option<f32>>, available: Size<AvailableSpace>, fonts: &mut Fonts) -> Size<f32> {
        match self {
            Content::Text(leaf) => leaf.measure(available, fonts),
            Content::Picture(picture) => measure_picture(picture, known, available),
            Content::Shape(_) | Content::Path(_) | Content::Placeholder(_) => Size::ZERO,
        }
    }
}

/// A picture's own size, shrunk to the room there is. With one side known, the other
/// keeps the picture's shape.
fn measure_picture(picture: &Pixmap, known: Size<Option<f32>>, available: Size<AvailableSpace>) -> Size<f32> {
    let (width, height) = (picture.width() as f32, picture.height() as f32);
    let room = match available.width {
        AvailableSpace::Definite(room) => room,
        AvailableSpace::MinContent => 0.0,
        AvailableSpace::MaxContent => width,
    };
    let scale = match (known.width, known.height) {
        (Some(known), _) => known / width,
        (None, Some(known)) => known / height,
        (None, None) => (room / width).min(1.0),
    };
    Size { width: known.width.unwrap_or(width * scale), height: known.height.unwrap_or(height * scale) }
}

/// A piece of text.
pub(crate) struct Leaf {
    runs: Vec<TextRun>,
    align: Align,
    /// A list marker stays on one line, however narrow the indent is.
    wraps: bool,
    /// Whether a line break at the end of the text is drawn as an empty last line, as it is
    /// at the end of a heading or a paragraph.
    end_line: bool,
    frame: Frame,
    /// The components drawn in its lines, each standing in its runs as one run.
    inline: Vec<InlineElement>,
}

impl Leaf {
    fn shape(&self, width: Option<f32>, fonts: &mut Fonts) -> ShapedText {
        let slots: Vec<InlineSlot> = self.inline.iter().map(|element| element.slot).collect();
        shape_text_holding(fonts, &self.runs, &slots, width.filter(|_| self.wraps), self.align, self.end_line)
    }

    /// Takes the space Taffy offers, not its known size: only the space has had the
    /// leaf's padding taken off, so only it is the width the text will be drawn at.
    fn measure(&self, available: Size<AvailableSpace>, fonts: &mut Fonts) -> Size<f32> {
        let width = match available.width {
            AvailableSpace::Definite(width) => Some(width),
            AvailableSpace::MinContent => Some(0.0),
            AvailableSpace::MaxContent => None,
        };
        let text = self.shape(width, fonts);
        Size { width: text.width, height: text.height }
    }
}

/// A component drawn in a line of a leaf's text, laid out alone, waiting for its place on the line.
pub(crate) struct InlineElement {
    /// The run that stands for it.
    slot: InlineSlot,
    size: (f32, f32),
    /// Whether its bottom sits on the baseline, rather than its middle a little above it.
    on_baseline: bool,
    /// Its drawing, its top-left corner at 0,0.
    items: Vec<DisplayItem>,
    source: Range<usize>,
    para_range: Range<usize>,
    /// Its words as drawn, relative to its top-left corner, with offsets in its paragraph's text.
    words: Option<DrawnText>,
    /// What it was laid out from, to lay it out again for its column, and the room it had.
    tag: Tag,
    look: InlineLook,
    room: f32,
}

/// How far above the baseline a component's middle sits in a line, as a share of the text's size.
const INLINE_MIDDLE: f32 = 0.3;
/// How much taller than a component its line is.
const INLINE_ROOM: f32 = 1.1;

/// What a text leaf is of the slide's text: the block it draws and that block's content,
/// with the size its text takes before its spans have their say.
struct ParaKey {
    range: Range<usize>,
    inline: Range<usize>,
    size: f32,
    /// Whether it's a table's cell.
    cell: bool,
}

/// Text a component asks for, as its `Element::Text` says it.
pub(crate) struct PlainText<'a> {
    pub text: &'a str,
    pub size: Option<f32>,
    pub bold: bool,
    pub color: Option<Color>,
    pub weight: Option<u16>,
    pub caps: bool,
    pub spacing: Option<f32>,
}

impl PlainText<'_> {
    /// `text`, saying nothing of how it looks.
    pub fn of(text: &str) -> PlainText<'_> {
        PlainText { text, size: None, bold: false, color: None, weight: None, caps: false, spacing: None }
    }
}

/// How the text in a block looks, for what its spans don't say: as the `<Text>` tags and a
/// component's `Styled` elements around it ask, the innermost having the last say.
#[derive(Clone, Default)]
pub(crate) struct AskedStyle {
    size: Option<f32>,
    color: Option<Color>,
    bold: bool,
    italic: bool,
    underline: bool,
    caps: bool,
    weight: Option<u16>,
    spacing: Option<f32>,
}

impl AskedStyle {
    /// Changes this style as the attribute `name` of a `<Text>` tag says to, read as
    /// [`TextStyle::apply_text_attr`] reads it, a colour named as `theme` names it.
    fn apply_text_attr(&mut self, name: &str, value: &str, theme: &Theme) {
        let mut read = TextStyle::default();
        read.apply_text_attr(name, value);
        match name {
            "color" => self.color = read.color.as_deref().and_then(|color| crate::resolve_colour(color, theme)),
            "size" => self.size = read.size.map(|size| size as f32),
            "bold" => self.bold = read.bold,
            "italic" => self.italic = read.italic,
            "underline" => self.underline = read.underline,
            "caps" => self.caps = read.caps,
            "weight" => self.weight = read.weight,
            "spacing" => self.spacing = read.spacing,
            _ => {}
        }
    }

    /// Changes this style as a component's `Styled` element asks: what it sets wins, held to
    /// the toolkit's limits, and what it leaves out stays. A weight it sets wins over bold
    /// around it.
    fn apply_styled(&mut self, style: &toolkit::TextStyle) {
        if let Some(size) = style.size.filter(|size| size.is_finite()) {
            self.size = Some(size);
        }
        if let Some(color) = style.color {
            self.color = Some(color);
        }
        if let Some(weight) = style.weight {
            self.weight = Some(weight.clamp(100, 900));
            self.bold = false;
        }
        self.bold |= style.bold;
        self.caps |= style.caps;
        if let Some(spacing) = style.spacing.filter(|spacing| spacing.is_finite()) {
            self.spacing = Some(spacing.clamp(-0.5, 2.0));
        }
    }
}

/// What of a tag's content its component has placed: all of it, or some of its items.
#[derive(Default)]
struct ContentPlaced {
    all: bool,
    items: HashSet<u32>,
    /// The items whose lead is placed.
    leads: HashSet<u32>,
    /// The sub-items placed, as (item, sub-item).
    subs: HashSet<(u32, u32)>,
}

impl ContentPlaced {
    /// Whether any of item `index` is placed, whole or in part.
    fn any_of(&self, index: u32) -> bool {
        self.items.contains(&index) || self.leads.contains(&index) || self.subs.iter().any(|(item, _)| *item == index)
    }
}

/// The size and weight text takes before its spans have their say.
#[derive(Clone, Copy)]
struct TextLook {
    size: f32,
    bold: bool,
    /// The colour of text that has none of its own, if not the text colour.
    color: Option<Color>,
}

/// A layout tree being built for one layer, and what building it needs.
pub(crate) struct Flow<'a, 'env> {
    tree: TaffyTree<Content>,
    /// What the tree's nodes are, for export.
    semantics: HashMap<NodeId, Semantic>,
    pub(crate) region: &'a RegionDef,
    /// How wide the flow is, which a component is told as the room it has.
    pub(crate) width: f32,
    pub(crate) theme: &'a Theme,
    pub(crate) env: &'a mut LayoutEnv<'env>,
    notices: &'a mut Vec<Notice>,
    /// How deep the block or element being laid out is, counting both.
    depth: u32,
    /// What of the tag being laid out's content has been placed.
    placed: ContentPlaced,
    /// Whether the slide had too much on it, so nothing more is laid out in this layer.
    stopped: bool,
    /// What the `<Text>` tags and `Styled` elements around the current block ask of the text in it.
    text_style: AskedStyle,
    /// The alignment a positioned tag asks for, which wins over a shape's centring.
    pub(crate) box_align: Option<Align>,
    /// The text leaves that are a heading's or a paragraph's text.
    paras: HashMap<NodeId, ParaKey>,
    /// The content of each empty list item, by the item's bytes.
    empty_items: HashMap<NodeId, Range<usize>>,
    /// The node of each block, by its bytes.
    blocks: HashMap<NodeId, Range<usize>>,
    /// The cells of each table, row by row, by the table's node, with the table's bytes.
    tables: HashMap<NodeId, (Range<usize>, Vec<Vec<NodeId>>)>,
    /// Where `draw` found those, for the editor.
    drawn: LayerText,
    /// The nodes an interactive component named, by the names it gave them.
    pub(crate) hit_names: HashMap<NodeId, String>,
    /// Where `draw` found those, in layer coordinates, in the order they're drawn.
    hits: Vec<(String, Rect)>,
    /// The state the tag laid out is drawn from, if it's an interactive component: 0 for none yet.
    pub(crate) interactive: Option<u64>,
    /// The components written in the slide's lines of text, wherever they are, in source order.
    pub(crate) inline_tags: &'a [Tag],
    /// The size and colour of the text the tag laid out sits in, if it's a component in a line.
    pub(crate) inline_text: Option<(f32, Color)>,
}

/// A layer's drawing, what it is for export, and where its text is.
pub(crate) struct Drawing {
    pub items: Vec<DisplayItem>,
    pub native: Vec<NativeElement>,
    pub text: LayerText,
    /// What an interactive component named under the pointer, and where, in the order drawn.
    pub hits: Vec<(String, Rect)>,
    /// The state an interactive component is drawn from, if the layer is one: 0 for none yet.
    pub interactive: Option<u64>,
    /// How tall the laid-out column is, which can be more than the region's height.
    pub height: f32,
}

/// A column with the gap between blocks.
pub(crate) fn column() -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size { width: zero(), height: length(GAP) },
        ..Style::default()
    }
}

/// Lays `blocks` out in a column `width` wide and returns their drawing and what they
/// are, in layer coordinates. The column is as tall as its content, which can be taller
/// than the region.
/// `inline_tags` are the components written in the slide's lines of text.
pub(crate) fn flow_region(
    blocks: &[&Block],
    region: &RegionDef,
    width: f32,
    theme: &Theme,
    env: &mut LayoutEnv,
    notices: &mut Vec<Notice>,
    inline_tags: &[Tag],
) -> Drawing {
    let mut flow = Flow::new(region, width, theme, env, notices);
    flow.inline_tags = inline_tags;
    let children: Vec<NodeId> = blocks.iter().filter_map(|block| flow.block(block, region.align)).collect();
    let root = flow.node(Style { size: Size { width: length(width), height: auto() }, ..column() }, &children);
    flow.finish(root, width)
}

/// One block, or one item of a list, drawn on its own: `rect` is its box in the region's
/// coordinates, and the items and native elements are relative to that box.
pub(crate) struct Piece {
    pub rect: Rect,
    pub source: Range<usize>,
    pub items: Vec<DisplayItem>,
    pub native: Vec<NativeElement>,
    pub text: LayerText,
}

/// As `flow_region`, laid out the same way, but each top-level block and each item of a
/// top-level list is drawn on its own.
pub(crate) fn flow_region_each(
    blocks: &[&Block],
    region: &RegionDef,
    width: f32,
    theme: &Theme,
    env: &mut LayoutEnv,
    notices: &mut Vec<Notice>,
    inline_tags: &[Tag],
) -> Vec<Piece> {
    let mut flow = Flow::new(region, width, theme, env, notices);
    flow.inline_tags = inline_tags;
    let placed: Vec<(&Block, NodeId)> =
        blocks.iter().filter_map(|block| flow.block(block, region.align).map(|node| (*block, node))).collect();
    let children: Vec<NodeId> = placed.iter().map(|(_, node)| *node).collect();
    let root = flow.node(Style { size: Size { width: length(width), height: auto() }, ..column() }, &children);
    flow.compute(root, width);

    let mut pieces = Vec::new();
    for (block, node) in placed {
        match block {
            Block::List { items, .. } => {
                let rows = flow.tree.children(node).expect("every node is in the tree");
                let list_at = flow.tree.layout(node).expect("every node is in the tree").location;
                for (row, item) in rows.into_iter().zip(items) {
                    let source = match (item.first(), item.last()) {
                        (Some(first), Some(last)) => first.range().start..last.range().end,
                        _ => block.range().clone(),
                    };
                    pieces.push(flow.piece(row, (list_at.x, list_at.y), source));
                }
            }
            _ => pieces.push(flow.piece(node, (0.0, 0.0), block.range().clone())),
        }
    }
    pieces
}

impl<'a, 'env> Flow<'a, 'env> {
    /// `node` drawn on its own. `parent` is the corner of its parent.
    fn piece(&mut self, node: NodeId, parent: (f32, f32), source: Range<usize>) -> Piece {
        let layout = *self.tree.layout(node).expect("every node is in the tree");
        let (x, y) = (parent.0 + layout.location.x, parent.1 + layout.location.y);
        let inside = (parent.0 - x, parent.1 - y);
        let mut items = Vec::new();
        self.draw(node, inside, &mut items);
        let native = self.native(node, inside);
        let text = std::mem::take(&mut self.drawn);
        Piece { rect: Rect { x, y, w: layout.size.width, h: layout.size.height }, source, items, native, text }
    }

    pub(crate) fn new(
        region: &'a RegionDef,
        width: f32,
        theme: &'a Theme,
        env: &'a mut LayoutEnv<'env>,
        notices: &'a mut Vec<Notice>,
    ) -> Flow<'a, 'env> {
        let mut tree = TaffyTree::new();
        // Slide units aren't pixels. Rounding would also leave text a sliver narrower than it was measured at.
        tree.disable_rounding();
        Flow {
            tree,
            semantics: HashMap::new(),
            region,
            width,
            theme,
            env,
            notices,
            depth: 0,
            placed: ContentPlaced::default(),
            stopped: false,
            text_style: AskedStyle::default(),
            box_align: None,
            paras: HashMap::new(),
            empty_items: HashMap::new(),
            blocks: HashMap::new(),
            tables: HashMap::new(),
            drawn: LayerText::default(),
            hit_names: HashMap::new(),
            hits: Vec::new(),
            interactive: None,
            inline_tags: &[],
            inline_text: None,
        }
    }

    /// Lays out the tree under `root`, `width` wide, and returns its drawing, what it is and
    /// where its text is.
    pub(crate) fn finish(mut self, root: NodeId, width: f32) -> Drawing {
        self.compute(root, width);
        let mut items = Vec::new();
        self.draw(root, (0.0, 0.0), &mut items);
        let native = self.native(root, (0.0, 0.0));
        let height = self.tree.layout(root).expect("every node is in the tree").size.height;
        Drawing { items, native, text: self.drawn, hits: self.hits, interactive: self.interactive, height }
    }

    /// A flow for a component in a line of this one's text, `width` wide, its text looking
    /// as `region` says and as the tags and elements around this one's text ask. The component is
    /// told it sits in text of `region`'s size, coloured `colour`.
    pub(crate) fn for_a_line<'b>(&'b mut self, region: &'b RegionDef, colour: Color, width: f32) -> Flow<'b, 'env> {
        let mut flow = Flow::new(region, width, self.theme, &mut *self.env, &mut *self.notices);
        flow.inline_text = Some((region.size, colour));
        flow.text_style = self.text_style.clone();
        flow.depth = self.depth;
        flow.inline_tags = self.inline_tags;
        flow
    }

    /// Lays out `content` as wide as it is, up to `width`, and returns its size and its drawing,
    /// its top-left corner at 0,0. What it is for export isn't needed.
    pub(crate) fn finish_hugging(mut self, content: Option<NodeId>, width: f32) -> ((f32, f32), Drawing) {
        let hugging = Style {
            flex_direction: FlexDirection::Column,
            // Narrower than its content if it must be, with its text wrapped.
            min_size: Size { width: length(0.0), height: auto() },
            ..Style::default()
        };
        let hug = self.node(hugging, content.as_slice());
        let row = Style {
            size: Size { width: length(width), height: auto() },
            align_items: taffy::prelude::AlignItems::FLEX_START,
            ..Style::default()
        };
        let root = self.node(row, &[hug]);
        self.compute(root, width);
        // As big as what's drawn, which can be wider than the room if its own size says so.
        let size = self.tree.layout(content.unwrap_or(hug)).expect("every node is in the tree").size;
        let mut items = Vec::new();
        self.draw(root, (0.0, 0.0), &mut items);
        let height = self.tree.layout(root).expect("every node is in the tree").size.height;
        let drawing = Drawing { items, native: Vec::new(), text: self.drawn, hits: self.hits, interactive: self.interactive, height };
        ((size.width, size.height), drawing)
    }

    /// What `node` and its children are, for export. Call it once, after laying out.
    fn native(&mut self, node: NodeId, parent: (f32, f32)) -> Vec<NativeElement> {
        native_elements(&self.tree, &mut self.semantics, self.theme, &self.env.table, node, parent)
    }

    /// Notes what `node` is, for export.
    pub(crate) fn note(&mut self, node: NodeId, semantic: Semantic) {
        self.semantics.insert(node, semantic);
    }

    /// Lays out the tree under `root`, `width` wide, with each component in a line held to its
    /// paragraph's column, which is known only once it's laid out.
    fn compute(&mut self, root: NodeId, width: f32) {
        self.compute_once(root, width);
        if self.hold_to_columns() {
            self.compute_once(root, width);
        }
    }

    fn compute_once(&mut self, root: NodeId, width: f32) {
        let available = Size { width: AvailableSpace::Definite(width), height: AvailableSpace::MaxContent };
        let fonts = &mut *self.env.fonts;
        self.tree
            .compute_layout_with_measure(root, available, |inputs, _, content, style| {
                compute_leaf_layout(inputs, style, |_, _| 0.0, |known, available| {
                    content.map_or(Size::ZERO, |content| content.measure(known, available, fonts))
                })
            })
            .expect("every node is in the tree");
    }

    pub(crate) fn node(&mut self, style: Style, children: &[NodeId]) -> NodeId {
        self.env.components.count_node();
        self.tree.new_with_children(style, children).expect("every child is in the tree")
    }

    pub(crate) fn node_with_content(&mut self, style: Style, children: &[NodeId], content: Content) -> NodeId {
        let node = self.node(style, children);
        self.tree.set_node_context(node, Some(content)).expect("the node was just added");
        node
    }

    pub(crate) fn leaf(&mut self, style: Style, content: Content) -> NodeId {
        self.env.components.count_node();
        self.tree.new_leaf_with_context(style, content).expect("a new leaf can always be added")
    }

    /// Whether the slide has made more nodes than it can have.
    pub(crate) fn over_budget(&self) -> bool {
        self.env.components.too_many_nodes()
    }

    /// The box that takes the place of a block once the slide has too much on it, after
    /// which nothing more is laid out in this layer.
    pub(crate) fn too_much(&mut self) -> NodeId {
        self.stopped = true;
        self.notice(TOO_MUCH.to_string());
        self.block_placeholder(TOO_MUCH.to_string())
    }

    /// The box for something nested deeper than the limit.
    pub(crate) fn nested_too_deeply(&mut self, size: Size<taffy::prelude::Dimension>) -> NodeId {
        self.notice(NESTED_TOO_DEEPLY.to_string());
        self.placeholder("Nested too deeply".to_string(), size)
    }

    /// Runs `lay_out` one level deeper, or gives `None` past the limit.
    pub(crate) fn deeper<T>(&mut self, lay_out: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let laid = lay_out(self);
        self.depth -= 1;
        Some(laid)
    }

    /// Runs `lay_out` for a tag, whose content, and each item of it, can be placed once.
    pub(crate) fn in_tag<T>(&mut self, lay_out: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::take(&mut self.placed);
        let laid = lay_out(self);
        self.placed = outer;
        laid
    }

    /// Whether the tag being laid out can place all its content, which it can if none of it is
    /// placed yet. It's placed from now on.
    pub(crate) fn place_children(&mut self) -> bool {
        let free = !self.placed.all && self.placed.items.is_empty() && self.placed.leads.is_empty() && self.placed.subs.is_empty();
        self.placed.all = true;
        free
    }

    /// Whether the tag being laid out can place item `index` of its content, which it can if
    /// neither that item nor the whole content is placed yet. It's placed from now on.
    pub(crate) fn place_item(&mut self, index: u32) -> bool {
        let free = !self.placed.all && !self.placed.any_of(index);
        self.placed.items.insert(index);
        free
    }

    /// Whether the tag being laid out can place the lead of item `index`, which it can if neither
    /// the lead, nor the item, nor the whole content is placed yet. It's placed from now on.
    pub(crate) fn place_lead(&mut self, index: u32) -> bool {
        let free = !self.placed.all && !self.placed.items.contains(&index) && !self.placed.leads.contains(&index);
        self.placed.leads.insert(index);
        free
    }

    /// Whether the tag being laid out can place sub-item `sub` of item `index`, which it can if
    /// neither that sub-item, nor the item, nor the whole content is placed yet. It's placed from
    /// now on.
    pub(crate) fn place_sub_item(&mut self, index: u32, sub: u32) -> bool {
        let free = !self.placed.all && !self.placed.items.contains(&index) && !self.placed.subs.contains(&(index, sub));
        self.placed.subs.insert((index, sub));
        free
    }

    /// Says `text` to the user, once however often it comes up.
    pub(crate) fn notice(&mut self, text: String) {
        let notice = Notice(shortened(&text, MAX_NOTICE_CHARS));
        if !self.notices.contains(&notice) {
            self.notices.push(notice);
        }
    }

    /// The colour text is drawn in here, as a `<Text>` tag around it says, or else the theme's.
    pub(crate) fn text_colour(&self) -> toolkit::Color {
        self.text_style.color.unwrap_or(self.theme.text)
    }

    fn region_look(&self) -> TextLook {
        TextLook { size: self.region.size, bold: self.region.bold, color: None }
    }

    fn heading_look(&self, level: u8) -> TextLook {
        if self.region.name == "title" {
            return self.region_look();
        }
        let size = match level {
            1 => 64.0 * self.region.scale,
            2 => 48.0 * self.region.scale,
            3 => 40.0 * self.region.scale,
            _ => self.region.size,
        };
        TextLook { size, bold: true, color: None }
    }

    /// Runs `draw`, with what's drawn styled by `tag` if it's a `<Text>` tag.
    pub(crate) fn with_text_style_of<T>(&mut self, tag: &Tag, draw: impl FnOnce(&mut Self) -> T) -> T {
        if tag.name != TEXT_TAG {
            return draw(self);
        }
        let outer = self.text_style.clone();
        for attr in &tag.attrs {
            self.text_style.apply_text_attr(&attr.name, &attr.value, self.theme);
        }
        let drawn = draw(self);
        self.text_style = outer;
        drawn
    }

    /// Runs `draw`, with what's drawn styled by a component's `Styled` element as `style` says.
    pub(crate) fn with_styled<T>(&mut self, style: &toolkit::TextStyle, draw: impl FnOnce(&mut Self) -> T) -> T {
        let outer = self.text_style.clone();
        self.text_style.apply_styled(style);
        let drawn = draw(self);
        self.text_style = outer;
        drawn
    }

    /// A span's own style wins over the `<Text>` tags and `Styled` elements around it, as it
    /// does inside an inline tag.
    fn run(&self, span: &Span, look: TextLook) -> TextRun {
        let style = &span.style;
        let tag = &self.text_style;
        let color = if style.link.is_some() {
            self.theme.accent
        } else {
            // A colour the span writes that can't be read is none, as it always was.
            match &style.color {
                Some(written) => crate::resolve_colour(written, self.theme),
                None => tag.color.or(look.color),
            }
            .unwrap_or(self.theme.text)
        };
        // Bold is 700; else the span's own weight, then the tag's, then the look's.
        let weight = if style.bold {
            700
        } else {
            style.weight.or(tag.bold.then_some(700)).or(tag.weight).unwrap_or(weight_for(look.bold))
        };
        TextRun {
            // Line endings as the text model has them, so that a caret's offset is the drawn text's.
            text: drawn_text(&span.text),
            size: style.size.map(|size| size as f32).or(tag.size).unwrap_or(look.size),
            weight,
            italic: style.italic || tag.italic,
            underline: style.underline || tag.underline || style.link.is_some(),
            color,
            family: if style.code { self.theme.mono_font.clone() } else { self.theme.font.clone() },
            caps: style.caps || tag.caps,
            spacing: style.spacing.or(tag.spacing).unwrap_or(0.0),
        }
    }

    /// The runs of `spans`, for drawing and for export.
    fn runs(&self, spans: &[Span], look: TextLook) -> (Vec<TextRun>, Vec<NativeRun>) {
        spans
            .iter()
            .map(|span| {
                let run = self.run(span, look);
                let native = NativeRun::new(&run, span.style.link.clone());
                (run, native)
            })
            .unzip()
    }

    /// A heading's or a paragraph's text, of the block at `range` whose content is at `inline`. One
    /// with nothing in it is still a line of its look's height, and a break at its end is an empty
    /// last line. Each component in it that can go in a line is drawn there.
    fn text(&mut self, spans: &[Span], look: TextLook, align: Align, range: &Range<usize>, inline: &Range<usize>) -> NodeId {
        let (mut runs, mut native) = self.runs(spans, look);
        let mut elements = Vec::new();
        if runs.iter().all(|run| run.text.is_empty()) {
            let run = self.run(&Span { text: String::new(), style: Default::default() }, look);
            native = vec![NativeRun::new(&run, None)];
            runs = vec![run];
        } else if spans.iter().any(|span| span.text.contains([OPEN, ALONE])) {
            (runs, elements) = self.in_line(spans, runs, range, inline);
        }
        let leaf = Leaf { runs, align, wraps: true, end_line: true, frame: Frame::None, inline: elements };
        let node = self.leaf(Style::default(), Content::Text(leaf));
        self.note(node, Semantic::Paragraph(NativeParagraph::new(native, align)));
        node
    }

    /// How big the text of `node`, a leaf of text, is on lines `width` wide, or on one line with no
    /// width. A node that isn't text has no size.
    pub(crate) fn text_size(&mut self, node: NodeId, width: Option<f32>) -> (f32, f32) {
        let fonts = &mut *self.env.fonts;
        match self.tree.get_node_context(node) {
            Some(Content::Text(leaf)) => {
                let text = leaf.shape(width, fonts);
                (text.width, text.height)
            }
            _ => (0.0, 0.0),
        }
    }

    /// Text from a component. Whatever it leaves out comes from the region, and what it says
    /// wins over the `<Text>` tags around it.
    pub(crate) fn plain_text(&mut self, text: PlainText, align: Align) -> NodeId {
        let PlainText { text, size, bold, color, weight, caps, spacing } = text;
        let look = TextLook { size: size.unwrap_or(self.region.size), bold: self.region.bold, color: None };
        let mut run = self.run(&Span { text: text.to_string(), style: Default::default() }, look);
        run.color = color.unwrap_or(run.color);
        run.size = size.unwrap_or(run.size);
        if bold {
            run.weight = 700;
        } else if let Some(weight) = weight {
            run.weight = weight.clamp(100, 900);
        }
        run.caps |= caps;
        run.spacing = spacing.filter(|spacing| spacing.is_finite()).map_or(run.spacing, |spacing| spacing.clamp(-0.5, 2.0));
        let paragraph = NativeParagraph::new(vec![NativeRun::new(&run, None)], align);
        let node = self.leaf(Style::default(), Content::Text(Leaf { runs: vec![run], align, wraps: true, end_line: false, frame: Frame::None, inline: Vec::new() }));
        self.note(node, Semantic::Paragraph(paragraph));
        node
    }

    /// The node for one block, if it's a block this flow draws.
    /// Once the slide has too much on it, the top-level block being laid out becomes a box
    /// saying so, and nothing more is laid out in its layer.
    pub(crate) fn block(&mut self, block: &Block, align: Align) -> Option<NodeId> {
        if self.stopped {
            return None;
        }
        let top = self.depth == 0;
        if self.over_budget() {
            return top.then(|| self.too_much());
        }
        let laid = self.deeper(|flow| flow.block_node(block, align));
        let Some(node) = laid else {
            return Some(self.nested_too_deeply(crate::elements::size_when_empty(0.0, 0.0, false)));
        };
        if top && self.over_budget() {
            return Some(self.too_much());
        }
        if let Some(node) = node {
            self.blocks.insert(node, block.range().clone());
        }
        node
    }

    fn block_node(&mut self, block: &Block, align: Align) -> Option<NodeId> {
        match block {
            Block::Heading { level, spans, range, inline, .. } => Some(self.para(spans, self.heading_look(*level), align, range, inline)),
            Block::Paragraph { spans, range, inline, .. } => Some(self.para(spans, self.region_look(), align, range, inline)),
            Block::List { ordered, items, item_ranges, .. } => Some(self.list(*ordered, items, item_ranges)),
            Block::Table { rows, cells, range, .. } => Some(self.table(rows, cells, range, align)),
            Block::Code { language, code, .. } => Some(self.code(language.as_deref(), code)),
            Block::Picture { src, alt, .. } => Some(self.picture(src, alt, 0.0, 0.0, align, false)),
            Block::Tag(tag) => self.tag(tag, align),
            Block::Region { .. } => None,
        }
    }

    /// A heading's or a paragraph's text, noted as the text of the block at `range`.
    fn para(&mut self, spans: &[Span], look: TextLook, align: Align, range: &Range<usize>, inline: &Range<usize>) -> NodeId {
        let node = self.text(spans, look, align, range, inline);
        self.paras.insert(node, ParaKey { range: range.clone(), inline: inline.clone(), size: look.size, cell: false });
        node
    }

    /// Each item is a row of its marker, in the indent, and a column of its blocks.
    /// A list always reads from the left, whatever the region's alignment.
    fn list(&mut self, ordered: bool, items: &[Vec<Block>], item_ranges: &[Range<usize>]) -> NodeId {
        let markers: Vec<Leaf> = (1..=items.len())
            .map(|number| self.marker(if ordered { format!("{number}.") } else { "•".to_string() }))
            .collect();
        let widest = markers.iter().map(|marker| marker.shape(None, self.env.fonts).width).fold(0.0, f32::max);
        let indent = LIST_INDENT.max(widest + MARKER_GAP);
        let mut rows = Vec::with_capacity(items.len());
        for (index, (marker, item)) in markers.into_iter().zip(items).enumerate() {
            if self.over_budget() {
                break;
            }
            let in_the_indent = Style {
                size: Size { width: length(indent), height: auto() },
                flex_shrink: 0.0,
                ..Style::default()
            };
            let color = marker.runs[0].color;
            let marker = self.leaf(in_the_indent, Content::Text(marker));
            let blocks: Vec<NodeId> = item.iter().filter_map(|block| self.block(block, Align::Left)).collect();
            let content = Style {
                flex_grow: 1.0,
                flex_basis: length(0.0),
                min_size: Size { width: length(0.0), height: auto() },
                ..column()
            };
            let content = self.node(content, &blocks);
            if let Some(range) = item_ranges.get(index).filter(|_| item.is_empty()) {
                self.empty_items.insert(content, range.clone());
            }
            let row = self.node(Style::default(), &[marker, content]);
            self.note(row, Semantic::ListItem(if ordered { Bullet::Number(index as u32 + 1) } else { Bullet::Dot }, color));
            rows.push(row);
        }
        self.node(column(), &rows)
    }

    fn marker(&self, label: String) -> Leaf {
        let span = Span { text: label, style: Default::default() };
        let run = self.run(&span, self.region_look());
        Leaf { runs: vec![run], align: Align::Left, wraps: false, end_line: false, frame: Frame::None, inline: Vec::new() }
    }

    /// Columns share the width evenly. Cells are placed by number, so a row with too
    /// few cells leaves the end of the row empty. Each cell's text is noted as the text of its
    /// bytes, `sources` beside `rows`, for the editor.
    fn table(&mut self, rows: &[Vec<Vec<Span>>], sources: &[Vec<CellSource>], range: &Range<usize>, align: Align) -> NodeId {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut cells = Vec::new();
        let mut grid = Vec::with_capacity(rows.len());
        let mut native_rows = Vec::with_capacity(rows.len());
        let table = self.env.table;
        let line_colour = table.line.unwrap_or(self.theme.text);
        for (r, row) in rows.iter().enumerate() {
            let header = if r == 0 { table.header } else { None };
            let look = TextLook { bold: r == 0 || self.region.bold, color: header, ..self.region_look() };
            let frame = Frame::Cell { lines: table.lines, color: line_colour, last_row: r + 1 == rows.len() };
            let mut native_row = Vec::with_capacity(row.len());
            if self.over_budget() {
                break;
            }
            for (c, spans) in row.iter().enumerate() {
                let style = Style {
                    grid_row: line(r as i16 + 1),
                    grid_column: line(c as i16 + 1),
                    padding: length(CELL_PADDING),
                    ..Style::default()
                };
                let (runs, native) = self.runs(spans, look);
                self.no_components_in_a_cell(spans);
                let cell = self.leaf(style, Content::Text(Leaf { runs, align, wraps: true, end_line: false, frame, inline: Vec::new() }));
                if let Some(source) = sources.get(r).and_then(|row| row.get(c)) {
                    self.paras.insert(cell, ParaKey { range: source.range.clone(), inline: source.inline.clone(), size: look.size, cell: true });
                }
                native_row.push((cell, NativeParagraph::new(native, align)));
                cells.push(cell);
            }
            grid.push(native_row.iter().map(|(cell, _)| *cell).collect());
            native_rows.push(native_row);
        }
        let style = Style {
            display: Display::Grid,
            grid_template_columns: evenly_sized_tracks(columns as u16),
            // Room for the last row's and last column's outlines, which sit just past their cells.
            padding: taffy::Rect { left: zero(), top: zero(), right: length(OUTLINE), bottom: length(OUTLINE) },
            ..Style::default()
        };
        let table = self.node(style, &cells);
        self.tables.insert(table, (range.clone(), grid));
        if rows.len() * columns > MAX_TABLE_CELLS {
            self.notice("This table is too big to export, so it's shown as text".to_string());
            self.note(table, Semantic::TableTooBig);
        } else {
            self.note(table, Semantic::Table(native_rows));
        }
        table
    }

    fn code(&mut self, language: Option<&str>, code: &str) -> NodeId {
        let tag = &self.text_style;
        let tag_color = tag.color;
        let mut runs = Vec::new();
        let mut lines = Vec::new();
        for line in highlight(code, language) {
            let mut native = Vec::with_capacity(line.len());
            for (color, text) in line {
                let run = TextRun {
                    text,
                    size: tag.size.unwrap_or(CODE_SIZE),
                    weight: if tag.bold { 700 } else { tag.weight.unwrap_or(400) },
                    italic: tag.italic,
                    underline: tag.underline,
                    color: tag_color.unwrap_or(color),
                    family: self.theme.mono_font.clone(),
                    caps: tag.caps,
                    spacing: tag.spacing.unwrap_or(0.0),
                };
                native.push(NativeRun::new(&run, None));
                runs.push(run);
            }
            lines.push(NativeParagraph::new(without_line_ending(native), Align::Left));
        }
        let style = Style { padding: length(CODE_PADDING), ..Style::default() };
        let node = self.leaf(style, Content::Text(Leaf { runs, align: Align::Left, wraps: true, end_line: false, frame: Frame::Panel, inline: Vec::new() }));
        self.note(node, Semantic::Code(lines));
        node
    }

    /// Adds what `node` and its children draw. `parent` is the corner of `node`'s parent.
    fn draw(&mut self, node: NodeId, parent: (f32, f32), items: &mut Vec<DisplayItem>) {
        let layout = *self.tree.layout(node).expect("every node is in the tree");
        let (x, y) = (parent.0 + layout.location.x, parent.1 + layout.location.y);
        let (w, h) = (layout.size.width, layout.size.height);
        match self.tree.get_node_context(node) {
            Some(Content::Text(leaf)) => {
                items.extend(self.frame(leaf.frame, x, y, layout.size));
                let text = leaf.shape(Some(layout.content_box_width()), self.env.fonts);
                let align = leaf.align;
                let drawn: String = leaf.runs.iter().map(|run| run.text.as_str()).collect();
                let at = (x + layout.padding.left, y + layout.padding.top);
                let placed = placed_in_line(&leaf.inline, &text, at);
                for notice in &text.notices {
                    self.notice(notice.0.clone());
                }
                if let Some(key) = self.paras.get(&node) {
                    let rect = Rect { x: at.0, y: at.1, w: layout.content_box_width(), h: layout.content_box_height() };
                    let (range, inline, size) = (key.range.clone(), key.inline.clone(), key.size);
                    let cell = key.cell.then_some(Rect { x, y, w, h });
                    self.drawn.texts.push(DrawnText { range, inline, rect, size, align, shaped: Some((drawn, text.buffer.clone())), cell, base: 0 });
                }
                items.push(DisplayItem::Text { text, x: at.0, y: at.1 });
                for (inline, drawing) in placed {
                    items.extend(drawing);
                    self.drawn.inlines.push(inline);
                }
            }
            Some(Content::Shape(look)) => items.extend(shape_items(look, x, y, w, h, self.theme)),
            Some(Content::Path(look)) => items.extend(path_items(look, x, y)),
            Some(Content::Picture(picture)) if w > 0.0 && h > 0.0 => {
                let src = match self.semantics.get(&node) {
                    Some(Semantic::File { src, .. }) => Some(src.clone()),
                    _ => None,
                };
                items.push(DisplayItem::Picture { pixmap: picture.clone(), src, rect: Rect { x, y, w, h } });
            }
            Some(Content::Placeholder(label)) => {
                items.extend(placeholder_items(label, Rect { x, y, w, h }, self.theme, self.env.fonts));
            }
            _ => {}
        }
        if let Some(range) = self.blocks.get(&node) {
            self.drawn.blocks.push(DrawnBlock { range: range.clone(), rect: Rect { x, y, w, h } });
        }
        if let Some(name) = self.hit_names.get(&node) {
            self.hits.push((name.clone(), Rect { x, y, w, h }));
        }
        if let Some((range, grid)) = self.tables.get(&node) {
            let cells = grid
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| {
                            let cell = self.tree.layout(*cell).expect("every node is in the tree");
                            Rect { x: x + cell.location.x, y: y + cell.location.y, w: cell.size.width, h: cell.size.height }
                        })
                        .collect()
                })
                .collect();
            self.drawn.tables.push(DrawnTable { range: range.clone(), cells });
        }
        if let Some(range) = self.empty_items.get(&node) {
            let inline = range.end..range.end;
            let rect = Rect { x, y, w, h };
            let size = self.region.size;
            self.drawn.texts.push(DrawnText { range: range.clone(), inline, rect, size, align: Align::Left, shaped: None, cell: None, base: 0 });
        }
        for child in self.tree.children(node).expect("every node is in the tree") {
            self.draw(child, (x, y), items);
        }
    }

    fn frame(&self, frame: Frame, x: f32, y: f32, size: Size<f32>) -> Option<DisplayItem> {
        match frame {
            Frame::None => None,
            Frame::Panel => {
                let path = rounded_rect(x, y, size.width, size.height, CODE_RADIUS)?;
                Some(DisplayItem::Fill { path, color: CODE_PANEL })
            }
            Frame::Cell { lines: TableLines::Grid, color, .. } => {
                // Half a unit along, so at scale 1 the line covers whole pixels and
                // neighbouring cells draw their shared edge in the same place.
                let rect = tiny_skia::Rect::from_xywh(x + OUTLINE / 2.0, y + OUTLINE / 2.0, size.width, size.height)?;
                Some(DisplayItem::Stroke { path: PathBuilder::from_rect(rect), color, width: OUTLINE })
            }
            // Along the bottom edge, where the grid draws it, end to end with the row's other cells.
            Frame::Cell { lines: TableLines::Rows, color, last_row: false } => {
                let mut path = PathBuilder::new();
                path.move_to(x, y + size.height + OUTLINE / 2.0);
                path.line_to(x + size.width, y + size.height + OUTLINE / 2.0);
                Some(DisplayItem::Stroke { path: path.finish()?, color, width: OUTLINE })
            }
            Frame::Cell { .. } => None,
        }
    }
}

/// One line of code's runs, with its line ending gone. An empty line keeps one empty run,
/// so that it stays as tall as the others.
fn without_line_ending(mut runs: Vec<NativeRun>) -> Vec<NativeRun> {
    while let Some(last) = runs.last_mut() {
        last.text.truncate(last.text.trim_end_matches(['\r', '\n']).len());
        if !last.text.is_empty() || runs.len() == 1 {
            break;
        }
        runs.pop();
    }
    runs
}

pub(crate) fn rounded_rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    rounded_rect_with(x, y, w, h, radius, |_| {})
}

/// A rounded rectangle with `along_bottom` adding to its outline, which runs right to
/// left along the bottom edge.
pub(crate) fn rounded_rect_with(x: f32, y: f32, w: f32, h: f32, radius: f32, along_bottom: impl FnOnce(&mut PathBuilder)) -> Option<Path> {
    let r = radius.min(w / 2.0).min(h / 2.0);
    let (right, bottom) = (x + w, y + h);
    let mut b = PathBuilder::new();
    b.move_to(x + r, y);
    b.line_to(right - r, y);
    b.quad_to(right, y, right, y + r);
    b.line_to(right, bottom - r);
    b.quad_to(right, bottom, right - r, bottom);
    along_bottom(&mut b);
    b.line_to(x + r, bottom);
    b.quad_to(x, bottom, x, bottom - r);
    b.line_to(x, y + r);
    b.quad_to(x, y, x + r, y);
    b.close();
    b.finish()
}

/// A component in a paragraph's text: where it is in the text, opening marker to past closing
/// one, and its head.
struct InText<'s> {
    range: Range<usize>,
    head: &'s InlineHead,
    /// Its words' spans, cut from the paragraph's, if it has words.
    words: Option<Vec<Span>>,
}

/// The components in `spans`, a paragraph's text with its line endings as they're drawn, in order.
fn components_in(spans: &[Span]) -> Vec<InText<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    let mut open: Option<(usize, &InlineHead)> = None;
    for span in spans {
        for (offset, c) in span.text.char_indices() {
            let here = at + offset;
            match (c, &span.style.element) {
                (OPEN, Some(head)) => open = Some((here, head)),
                (ALONE, Some(head)) => found.push(InText { range: here..here + ALONE.len_utf8(), head, words: None }),
                (CLOSE, Some(_)) => {
                    if let Some((start, head)) = open.take() {
                        let words = cut(spans, start + OPEN.len_utf8()..here);
                        found.push(InText { range: start..here + CLOSE.len_utf8(), head, words: Some(words) });
                    }
                }
                _ => {}
            }
        }
        at += span.text.len();
    }
    found
}

/// The pieces of `spans` within `range` of their text joined.
fn cut(spans: &[Span], range: Range<usize>) -> Vec<Span> {
    let mut pieces = Vec::new();
    let mut at = 0;
    for span in spans {
        let end = at + span.text.len();
        let (from, to) = (range.start.max(at), range.end.min(end));
        if from < to {
            pieces.push(Span { text: span.text[from - at..to - at].to_string(), style: span.style.clone() });
        }
        at = end;
    }
    pieces
}

/// The pieces of `runs` within `range` of their text joined.
fn cut_runs(runs: &[TextRun], range: Range<usize>, into: &mut Vec<TextRun>) {
    let mut at = 0;
    for run in runs {
        let end = at + run.text.len();
        let (from, to) = (range.start.max(at), range.end.min(end));
        if from < to {
            into.push(TextRun { text: run.text[from - at..to - at].to_string(), ..run.clone() });
        }
        at = end;
    }
}

/// The run that holds offset `at` of `runs`' text joined, or the last.
fn run_at(runs: &[TextRun], at: usize) -> &TextRun {
    let mut start = 0;
    for run in runs {
        if at < start + run.text.len() {
            return run;
        }
        start += run.text.len();
    }
    runs.last().expect("a paragraph has a run")
}

/// `len` bytes of text that draws nothing, takes no room and never breaks a line: invisible
/// separators, three bytes each, with a combining grapheme joiner or two, of two bytes, for the
/// rest. Any length but 1 can be made; a component's text is never 1 byte long.
fn filler(len: usize) -> String {
    let joiners = [0, 2, 1][len % 3].min(len / 2);
    let separators = (len - 2 * joiners) / 3;
    let mut filler = "\u{2063}".repeat(separators);
    filler.push_str(&"\u{34F}".repeat(joiners));
    filler
}

/// A component in a line, laid out, as it will stand in its paragraph's runs.
struct Standing {
    range: Range<usize>,
    run: TextRun,
    element: InlineElement,
}

impl Flow<'_, '_> {
    /// The components written in lines of text within `inline`, outside any other's words, in order.
    fn tags_in(&self, inline: &Range<usize>) -> Vec<&Tag> {
        let tags = self.inline_tags;
        let within = |outer: &Range<usize>, inner: &Range<usize>| outer != inner && outer.start <= inner.start && inner.end <= outer.end;
        tags.iter()
            .filter(|tag| inline.start <= tag.range.start && tag.range.end <= inline.end)
            .filter(|tag| !tags.iter().any(|other| within(&other.range, &tag.range)))
            .collect()
    }

    /// `runs`, of `spans`, the text of the block at `range` whose content is at `inline`, with each
    /// component in it that can go in a line standing as one run, and those components laid out.
    /// One that can't is its words, with a notice.
    fn in_line(&mut self, spans: &[Span], runs: Vec<TextRun>, range: &Range<usize>, inline: &Range<usize>) -> (Vec<TextRun>, Vec<InlineElement>) {
        // Line endings as they're drawn, so that offsets are those of the runs.
        let spans: Vec<Span> = spans.iter().map(|span| Span { text: drawn_line_endings(&span.text), style: span.style.clone() }).collect();
        let tags: Vec<Tag> = self.tags_in(inline).into_iter().cloned().collect();
        let mut standing = Vec::new();
        for (index, component) in components_in(&spans).into_iter().enumerate() {
            // Past the most a paragraph draws, the rest show their words.
            if standing.len() >= MOST_INLINE_IN_A_PARAGRAPH {
                self.notice(TOO_MANY_INLINE.to_string());
                break;
            }
            // One that no tag written in the talk matches shows its words, as nothing says where it's written.
            let Some(tag) = tags.get(index).filter(|tag| tag.name == component.head.name) else { continue };
            for inner in self.inline_tags.iter().filter(|inner| inner.range != tag.range && tag.range.start <= inner.range.start && inner.range.end <= tag.range.end) {
                self.notice(format!("{} can't go inside {}'s words, so its words are shown as they are.", inner.name, tag.name));
            }
            // The text it sits in is its words', or else its marker's.
            let words_at = component.range.start + OPEN.len_utf8();
            let base = run_at(&runs, if component.words.as_ref().is_some_and(|words| !words.is_empty()) { words_at } else { component.range.start }).clone();
            let children = component.words.map(|words| {
                // Its words come after a marker's worth of text that takes no room, so that, from
                // the marker's offset, their offsets are the paragraph's.
                let style = words.first().map_or_else(TextStyle::default, |span| span.style.clone());
                let mut words_spans = vec![Span { text: "\u{2063}".to_string(), style }];
                words_spans.extend(words);
                vec![Block::Paragraph { spans: words_spans, range: range.clone(), inline: inline.clone(), only_text: true }]
            });
            let source = tag.range.clone();
            let head = component.head;
            let attrs = head.attrs.iter().map(|(name, value)| Attr { name: name.clone(), value: value.clone(), name_range: 0..0, value_range: 0..0 }).collect();
            let open_end = tag.open_end;
            let tag = Tag { name: head.name.clone(), attrs, children: children.unwrap_or_default(), range: source.clone(), open_end };
            let size = limited_size(base.size);
            let look = InlineLook { size, colour: base.color, bold: base.weight >= 600 };
            // The column isn't known yet: the flow's width, until it's laid out.
            let Some(element) = self.inline_element(tag, look, self.width, source, component.range.clone()) else { continue };
            let run = TextRun { text: "\u{2063}".to_string(), spacing: element.size.0 / size, underline: false, caps: false, ..base };
            standing.push(Standing { range: component.range, run, element });
        }
        if standing.is_empty() {
            return (runs, Vec::new());
        }
        // Each component stands as its one run, and text that takes no room for the rest of its bytes.
        let len: usize = runs.iter().map(|run| run.text.len()).sum();
        let mut placed = Vec::new();
        let mut elements = Vec::new();
        let mut at = 0;
        for Standing { range, run, mut element } in standing {
            cut_runs(&runs, at..range.start, &mut placed);
            element.slot.run = placed.len();
            let rest = filler(range.len() - run.text.len());
            let rest = TextRun { text: rest, spacing: 0.0, ..run.clone() };
            placed.push(run);
            if !rest.text.is_empty() {
                placed.push(rest);
            }
            elements.push(element);
            at = range.end;
        }
        cut_runs(&runs, at..len, &mut placed);
        (placed, elements)
    }

    /// `tag`, a component in a line of text that looks as `look` says, laid out with `room` for
    /// its column, or `None`, with a notice, if it can't go in a line.
    fn inline_element(&mut self, tag: Tag, look: InlineLook, room: f32, source: Range<usize>, para_range: Range<usize>) -> Option<InlineElement> {
        let laid = self.lay_out_inline_tag(&tag, look, room)?;
        let (w, h) = laid.size;
        let mut line_height = (LINE_HEIGHT * look.size).max(INLINE_ROOM * h);
        if laid.on_baseline {
            // Room above the baseline for all of it, the baseline sitting a little below the line's middle.
            line_height = line_height.max(2.0 * h - 0.7 * look.size);
        }
        // Its words are drawn from its opening marker's offset in the paragraph's text. The
        // drawing's first text is its words: a text is drawn only for the talk's own text, never
        // for one the component makes, and a component in a line has one paragraph of words.
        let words = laid.drawing.text.texts.into_iter().next().map(|words| DrawnText { base: para_range.start, ..words });
        Some(InlineElement {
            slot: InlineSlot { run: 0, line_height },
            size: (w, h),
            on_baseline: laid.on_baseline,
            items: laid.drawing.items,
            source,
            para_range,
            words,
            tag,
            look,
            room,
        })
    }

    /// Lays each component in a line out again for the column its paragraph turned out to have,
    /// where that's narrower than the room it was laid out with. Whether any was.
    fn hold_to_columns(&mut self) -> bool {
        let nodes: Vec<NodeId> = self.paras.keys().copied().collect();
        let mut changed = false;
        for node in nodes {
            let column = self.tree.layout(node).expect("every node is in the tree").content_box_width();
            let Some(Content::Text(leaf)) = self.tree.get_node_context(node) else { continue };
            let narrower: Vec<usize> = (0..leaf.inline.len()).filter(|&index| column + 0.01 < leaf.inline[index].room).collect();
            for index in narrower {
                let Some(Content::Text(leaf)) = self.tree.get_node_context(node) else { continue };
                let old = &leaf.inline[index];
                let (tag, look, source, para_range, run) = (old.tag.clone(), old.look, old.source.clone(), old.para_range.clone(), old.slot.run);
                let Some(mut element) = self.inline_element(tag, look, column, source, para_range) else { continue };
                let Some(Content::Text(leaf)) = self.tree.get_node_context_mut(node) else { continue };
                element.slot.run = run;
                leaf.runs[element.slot.run].spacing = element.size.0 / look.size;
                leaf.inline[index] = element;
                self.tree.mark_dirty(node).expect("every node is in the tree");
                changed = true;
            }
        }
        changed
    }

    /// Says of each component in a table's cell, `spans`, that it can't go there.
    fn no_components_in_a_cell(&mut self, spans: &[Span]) {
        for component in components_in(spans) {
            self.notice(format!("{} can't go in a table cell, so its words are shown as they are.", component.head.name));
        }
    }
}

/// Each of `elements` placed on the lines of `text`, drawn at `at`: where it is, and its drawing there.
fn placed_in_line(elements: &[InlineElement], text: &ShapedText, at: (f32, f32)) -> Vec<(DrawnInline, Vec<DisplayItem>)> {
    // Where each run's first glyph is, by the run, in one pass over the glyphs.
    let mut first: HashMap<usize, (f32, f32, f32)> = HashMap::new();
    if !elements.is_empty() {
        let slots: HashSet<usize> = elements.iter().map(|element| element.slot.run).collect();
        for line in text.buffer.layout_runs() {
            for glyph in line.glyphs.iter().filter(|glyph| slots.contains(&glyph.metadata)) {
                first.entry(glyph.metadata).or_insert((glyph.x, glyph.font_size, line.line_y));
            }
        }
    }
    let mut placed = Vec::new();
    for element in elements {
        let Some(&(x, size, baseline)) = first.get(&element.slot.run) else { continue };
        let (w, h) = element.size;
        let below = if element.on_baseline { h } else { INLINE_MIDDLE * size + h / 2.0 };
        let rect = Rect { x: at.0 + x, y: at.1 + baseline - below, w, h };
        let items = element.items.iter().filter_map(|item| moved_item(item, rect.x, rect.y)).collect();
        let words = element.words.clone().map(|mut words| {
            words.rect = Rect { x: words.rect.x + rect.x, y: words.rect.y + rect.y, ..words.rect };
            words
        });
        placed.push((DrawnInline { source: element.source.clone(), para_range: element.para_range.clone(), rect, words }, items));
    }
    placed
}

/// `item` moved `dx` across and `dy` down.
fn moved_item(item: &DisplayItem, dx: f32, dy: f32) -> Option<DisplayItem> {
    let along = tiny_skia::Transform::from_translate(dx, dy);
    Some(match item {
        DisplayItem::Fill { path, color } => DisplayItem::Fill { path: path.clone().transform(along)?, color: *color },
        DisplayItem::Fade { path, from, to, start, end } => {
            DisplayItem::Fade { path: path.clone().transform(along)?, from: *from, to: *to, start: (start.0 + dx, start.1 + dy), end: (end.0 + dx, end.1 + dy) }
        }
        DisplayItem::Stroke { path, color, width } => DisplayItem::Stroke { path: path.clone().transform(along)?, color: *color, width: *width },
        DisplayItem::Text { text, x, y } => DisplayItem::Text { text: text.clone(), x: x + dx, y: y + dy },
        DisplayItem::Picture { pixmap, src, rect } => DisplayItem::Picture { pixmap: pixmap.clone(), src: src.clone(), rect: Rect { x: rect.x + dx, y: rect.y + dy, ..*rect } },
    })
}

/// Whether `c` is one of the code points that mark a component in a line, which a run never draws.
fn is_marker(c: char) -> bool {
    ('\u{FFF9}'..='\u{FFFC}').contains(&c)
}

/// `text` as it's drawn: line endings as the text model has them, so that a caret's offset is
/// the drawn text's, and each marker of a component in a line drawn as an invisible separator: nothing,
/// no wider, and neither a place to break nor one that can't be. Like the marker it's three bytes long, so that a caret's
/// offset in the text is still its offset in what's drawn.
fn drawn_text(text: &str) -> String {
    let text = drawn_line_endings(text);
    if text.contains(is_marker) { text.replace(is_marker, "\u{2063}") } else { text }
}

/// `text` with its line endings as the text model has them.
fn drawn_line_endings(text: &str) -> String {
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_string() }
}
