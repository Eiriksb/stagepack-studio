use crate::color::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ShapeKind {
    Rect,
    Rounded,
    Ellipse,
    Line,
    Arrow,
    Callout,
}

/// The way a fade runs, from the fill's colour to the second one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FadeDirection {
    #[default]
    Right,
    Left,
    Down,
    Up,
}

/// A fill that fades from the shape's fill to `to`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fade {
    pub to: Color,
    pub direction: FadeDirection,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Element {
    Text {
        text: String,
        size: Option<f32>,
        bold: bool,
        color: Option<Color>,
        /// From 100 to 900, where `None` is the usual one, or bold's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weight: Option<u16>,
        /// Drawn in capitals.
        #[serde(default, skip_serializing_if = "is_false")]
        caps: bool,
        /// Letter spacing, in em.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spacing: Option<f32>,
    },
    Stack { horizontal: bool, gap: f32, children: Vec<Element> },
    Shape {
        kind: ShapeKind,
        width: f32,
        height: f32,
        fill: Option<Color>,
        outline: Option<Color>,
        outline_width: f32,
        /// The corner radius of a `Rounded` shape, where 0 means the usual one.
        radius: f32,
        /// Space kept clear between the edge and what is inside.
        padding: f32,
        /// Space kept clear at the left and right, where it isn't `padding`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        padding_x: Option<f32>,
        /// A fill that fades to a second colour, in place of the plain one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade: Option<Fade>,
        child: Option<Box<Element>>,
    },
    Picture { src: String, width: f32, height: f32 },
    Icon { name: String, size: f32, color: Option<Color> },
    Path {
        data: String,
        width: f32,
        height: f32,
        fill: Option<Color>,
        #[serde(default)]
        stroke: Option<Color>,
        #[serde(default)]
        stroke_width: f32,
    },
    /// A fixed area, with each thing in it placed by hand.
    Canvas { width: f32, height: f32, items: Vec<Placed> },
    /// What can't be shown, and why: a labelled box on the slide.
    Problem { message: String },
    /// `child`, which an interactive component is told is under the pointer by `name`.
    Hit { name: String, child: Box<Element> },
    /// Where the content between a component's tags goes.
    Children,
    Empty,
    /// `child`, with the text in it drawn in `style` where the text doesn't set its own.
    Styled { style: TextStyle, child: Box<Element> },
    /// Where one item of the list between a component's tags goes, the first being 0.
    Item { index: u32 },
    /// Where an item's own words go, before its list of sub-items, the first item being 0. An
    /// item with no such list is all lead.
    ItemLead { index: u32 },
    /// Where one item of item `index`'s list goes, the first of each list being 0.
    SubItem { index: u32, sub: u32 },
    /// `child`, which in a line of text sits with its bottom on the line's baseline. Anywhere
    /// else it is just `child`.
    OnBaseline { child: Box<Element> },
}

fn is_false(value: &bool) -> bool {
    !value
}

/// How the text inside a `Styled` element is drawn, for what it doesn't set itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextStyle {
    pub size: Option<f32>,
    /// From 100 to 900.
    pub weight: Option<u16>,
    pub bold: bool,
    /// Drawn in capitals.
    pub caps: bool,
    /// Letter spacing, in em.
    pub spacing: Option<f32>,
    pub color: Option<Color>,
}

/// The lightest and heaviest weight, and the least and most letter spacing in em.
const WEIGHTS: (u16, u16) = (100, 900);
const SPACINGS: (f32, f32) = (-0.5, 2.0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Something on a canvas, with its top-left corner at (`x`, `y`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Placed {
    pub x: f32,
    pub y: f32,
    /// The width to lay it out in, where 0 means its own width.
    #[serde(default)]
    pub width: f32,
    /// Where text sits inside that width.
    #[serde(default)]
    pub align: TextAlign,
    pub element: Element,
}

impl Placed {
    pub fn centered_in(mut self, width: f32) -> Placed {
        self.width = width;
        self.align = TextAlign::Center;
        self
    }

    pub fn right_aligned_in(mut self, width: f32) -> Placed {
        self.width = width;
        self.align = TextAlign::Right;
        self
    }
}

/// What a component's body receives for the content between its tags. As an element, it is
/// all of that content; `items` gives each item of the list written there.
#[derive(Clone, Debug, PartialEq)]
pub struct Children {
    items: u32,
    sub_items: Vec<u32>,
}

impl Children {
    /// Content with `items` items.
    pub fn new(items: u32) -> Children {
        Children { items, sub_items: Vec::new() }
    }

    /// The same content, told how many items each item's list has.
    pub fn with_sub_items(self, sub_items: Vec<u32>) -> Children {
        Children { sub_items, ..self }
    }

    /// What item `item` says before its list of sub-items: all of it if it has no such list.
    pub fn lead(&self, item: u32) -> Element {
        Element::ItemLead { index: item }
    }

    /// One element for each item of item `item`'s list, first to last: none if it has no list.
    /// A list counts only when it is the last thing in the item.
    pub fn sub_items(&self, item: u32) -> Vec<Element> {
        let count = self.sub_items.get(item as usize).copied().unwrap_or(0);
        (0..count).map(|sub| Element::SubItem { index: item, sub }).collect()
    }

    /// One element for each item of the list between the tags, first to last: none if there is
    /// no content, and one holding all of it if it isn't one list.
    pub fn items(&self) -> Vec<Element> {
        (0..self.items).map(|index| Element::Item { index }).collect()
    }
}

impl From<Children> for Element {
    fn from(_: Children) -> Element {
        Element::Children
    }
}

pub fn text(text: impl Into<String>) -> Element {
    Element::Text { text: text.into(), size: None, bold: false, color: None, weight: None, caps: false, spacing: None }
}

pub fn shape(kind: ShapeKind, width: f32, height: f32) -> Element {
    Element::Shape { kind, width, height, fill: None, outline: None, outline_width: 0.0, radius: 0.0, padding: 0.0, padding_x: None, fade: None, child: None }
}

pub fn picture(src: impl Into<String>, width: f32, height: f32) -> Element {
    Element::Picture { src: src.into(), width, height }
}

pub fn icon(name: impl Into<String>, size: f32) -> Element {
    Element::Icon { name: name.into(), size, color: None }
}

pub fn path(data: impl Into<String>, width: f32, height: f32) -> Element {
    Element::Path { data: data.into(), width, height, fill: None, stroke: None, stroke_width: 0.0 }
}

pub fn canvas(width: f32, height: f32, items: Vec<Placed>) -> Element {
    Element::Canvas { width, height, items }
}

/// Places `element` on a canvas, at its own width.
pub fn at(x: f32, y: f32, element: Element) -> Placed {
    Placed { x, y, width: 0.0, align: TextAlign::Left, element }
}

pub fn problem(message: impl Into<String>) -> Element {
    Element::Problem { message: message.into() }
}

/// `child`, named `name` in the events of the pointer over it.
pub fn hit(name: impl Into<String>, child: Element) -> Element {
    Element::Hit { name: name.into(), child: Box::new(child) }
}

/// `children` one under the next.
pub fn col_of(children: Vec<Element>) -> Element {
    stack(false, children)
}

/// `children` side by side.
pub fn row_of(children: Vec<Element>) -> Element {
    stack(true, children)
}

#[doc(hidden)]
pub fn stack(horizontal: bool, children: Vec<Element>) -> Element {
    Element::Stack { horizontal, gap: 0.0, children }
}

#[macro_export]
macro_rules! row {
    ($($child:expr),* $(,)?) => { $crate::stack(true, vec![$($child),*]) };
}

#[macro_export]
macro_rules! col {
    ($($child:expr),* $(,)?) => { $crate::stack(false, vec![$($child),*]) };
}

impl Element {
    /// Whether a text style set on this element wraps it in `Styled`, or merges into its style.
    fn takes_a_wrapper(&self) -> bool {
        matches!(self, Element::Children | Element::Item { .. } | Element::Stack { .. } | Element::Styled { .. })
    }

    /// This element with `change` made to its style: merged into a `Styled` one's, or else in a
    /// new `Styled` around it.
    fn restyled(self, change: impl FnOnce(&mut TextStyle)) -> Element {
        match self {
            Element::Styled { mut style, child } => {
                change(&mut style);
                Element::Styled { style, child }
            }
            other => {
                let mut style = TextStyle::default();
                change(&mut style);
                Element::Styled { style, child: Box::new(other) }
            }
        }
    }

    /// A `Styled` element with `change` made to its child: what isn't text style reaches through
    /// the style, so the order modifiers are written in doesn't matter.
    fn through_style(self, change: impl FnOnce(Element) -> Element) -> Element {
        match self {
            Element::Styled { style, child } => Element::Styled { style, child: Box::new(change(*child)) },
            other => change(other),
        }
    }

    /// Font size for text, edge length for an icon, and the size of the text in the tag's
    /// content, an item, a stack or a styled element. Other elements are unchanged.
    pub fn size(mut self, value: f32) -> Element {
        if self.takes_a_wrapper() {
            return self.restyled(|style| style.size = Some(value));
        }
        match &mut self {
            Element::Text { size, .. } => *size = Some(value),
            Element::Icon { size, .. } => *size = value,
            _ => {}
        }
        self
    }

    /// Bold text, here or in the tag's content, an item, a stack or a styled element. Other
    /// elements are unchanged.
    pub fn bold(mut self) -> Element {
        if self.takes_a_wrapper() {
            return self.restyled(|style| style.bold = true);
        }
        if let Element::Text { bold, .. } = &mut self {
            *bold = true;
        }
        self
    }

    /// Text and icon colour, or the fill of a shape or path, or the colour of the text in the
    /// tag's content, an item, a stack or a styled element.
    pub fn fill(mut self, value: Color) -> Element {
        if self.takes_a_wrapper() {
            return self.restyled(|style| style.color = Some(value));
        }
        match &mut self {
            Element::Text { color, .. } | Element::Icon { color, .. } => *color = Some(value),
            Element::Shape { fill, .. } | Element::Path { fill, .. } => *fill = Some(value),
            _ => {}
        }
        self
    }

    /// Text drawn in capitals. Anything but text is wrapped in, or merged into, a `Styled`.
    pub fn caps(mut self) -> Element {
        if let Element::Text { caps, .. } = &mut self {
            *caps = true;
            return self;
        }
        self.restyled(|style| style.caps = true)
    }

    /// Letter spacing in em, from -0.5 to 2. A value that isn't a number is ignored. Anything
    /// but text is wrapped in, or merged into, a `Styled`.
    pub fn spacing(mut self, em: f32) -> Element {
        if !em.is_finite() {
            return self;
        }
        let em = em.clamp(SPACINGS.0, SPACINGS.1);
        if let Element::Text { spacing, .. } = &mut self {
            *spacing = Some(em);
            return self;
        }
        self.restyled(|style| style.spacing = Some(em))
    }

    /// The weight of text, from 100 to 900. Anything but text is wrapped in, or merged into, a
    /// `Styled`.
    pub fn weight(mut self, w: u16) -> Element {
        let w = w.clamp(WEIGHTS.0, WEIGHTS.1);
        if let Element::Text { weight, .. } = &mut self {
            *weight = Some(w);
            return self;
        }
        self.restyled(|style| style.weight = Some(w))
    }

    /// Outlines a shape; a shape with no width yet gets one of 1.
    pub fn outline(mut self, value: Color) -> Element {
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.outline(value));
        }
        if let Element::Shape { outline, outline_width, .. } = &mut self {
            *outline = Some(value);
            if *outline_width == 0.0 {
                *outline_width = 1.0;
            }
        }
        self
    }

    /// The width of a shape's outline, from 0 to 64. A value that isn't a number is ignored.
    /// Other elements are unchanged.
    pub fn outline_width(mut self, width: f32) -> Element {
        if !width.is_finite() {
            return self;
        }
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.outline_width(width));
        }
        if let Element::Shape { outline_width, .. } = &mut self {
            *outline_width = width.clamp(0.0, 64.0);
        }
        self
    }

    /// The line around a path. Other elements are unchanged.
    pub fn stroke(mut self, color: Color, width: f32) -> Element {
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.stroke(color, width));
        }
        if let Element::Path { stroke, stroke_width, .. } = &mut self {
            *stroke = Some(color);
            *stroke_width = width;
        }
        self
    }

    pub fn gap(mut self, value: f32) -> Element {
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.gap(value));
        }
        if let Element::Stack { gap, .. } = &mut self {
            *gap = value;
        }
        self
    }

    /// The space a shape keeps clear between its edge and what is inside. Other elements are unchanged.
    pub fn padding(mut self, value: f32) -> Element {
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.padding(value));
        }
        if let Element::Shape { padding, padding_x, .. } = &mut self {
            *padding = value;
            *padding_x = None;
        }
        self
    }

    /// The space a shape keeps clear at its left and right, and at its top and bottom. `padding`
    /// sets both alike again. Other elements are unchanged.
    pub fn padding_sides(mut self, horizontal: f32, vertical: f32) -> Element {
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.padding_sides(horizontal, vertical));
        }
        if let Element::Shape { padding, padding_x, .. } = &mut self {
            *padding = vertical;
            *padding_x = Some(horizontal);
        }
        self
    }

    /// In a line of text, this element sits with its bottom on the baseline, not centred on the
    /// letters. Outside text it changes nothing.
    pub fn on_baseline(self) -> Element {
        Element::OnBaseline { child: Box::new(self) }
    }

    /// What is inside a shape. Other elements are unchanged.
    pub fn child(mut self, inside: Element) -> Element {
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.child(inside));
        }
        if let Element::Shape { child, .. } = &mut self {
            *child = Some(Box::new(inside));
        }
        self
    }

    /// The colour a shape's fill fades to, running in `direction`. Other elements are unchanged.
    pub fn fill_to(mut self, to: Color, direction: FadeDirection) -> Element {
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.fill_to(to, direction));
        }
        if let Element::Shape { fade, .. } = &mut self {
            *fade = Some(Fade { to, direction });
        }
        self
    }

    /// The corner radius of a `Rounded` shape or a callout. Other elements are unchanged.
    pub fn radius(mut self, value: f32) -> Element {
        if let Element::Styled { .. } = self {
            return self.through_style(|child| child.radius(value));
        }
        if let Element::Shape { radius, .. } = &mut self {
            *radius = value;
        }
        self
    }
}
