//! What crosses between the app and a talk's own components, as JSON. Components already
//! built depend on this, so `tests/interface_v1.rs` and `tests/interface_v2.rs` hold it fixed.
//! What version 4 added, a shape's fade, is left out the same way, and `tests/interface_v4.rs` holds it.
//! What version 2 added is left out of the text when it's empty. What version 3 added is left
//! out in the same way when it holds its default, and `tests/interface_v3.rs` holds it. A tag
//! now always carries its text size and colour, so an older module is sent fields it doesn't
//! know; it ignores them, as nothing here refuses an unknown field, and gives back what it
//! did before.

use crate::color::{Color, Theme};
use crate::element::Element;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ABI_VERSION: u32 = 4;

/// The moment a component is drawn at, and the room it has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CtxData {
    pub click_step: u32,
    pub time: f32,
    pub slide_width: f32,
    pub slide_height: f32,
    /// The width of the box the tag sits in.
    pub width: f32,
    /// The height of that box, or 0 if it grows with its content.
    pub height: f32,
    pub theme: Theme,
    /// How many items the list between the component's tags has, as `Children::items` gives them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub items: u32,
    /// For each item, how many items its list has, as `Children::sub_items` gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub_items: Vec<u32>,
    /// The size of the text the tag sits in, or 0 if it isn't said: `Ctx::text_size` gives 40.
    #[serde(default, skip_serializing_if = "is_zero_size")]
    pub text_size: f32,
    /// The colour of that text, or none for the theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_colour: Option<Color>,
    /// Whether the tag sits in a line of text.
    #[serde(default, skip_serializing_if = "is_false")]
    pub inline: bool,
}

fn is_zero_size(value: &f32) -> bool {
    *value == 0.0
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RenderInput {
    pub props: BTreeMap<String, String>,
    pub ctx: CtxData,
    /// What an interactive component kept from its last render, while its slide is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<serde_json::Value>,
    /// What reached an interactive component since its last render, first to last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<Event>,
}

/// Something that reached an interactive component in the show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Event {
    /// The pointer, in the component's own units with its box's top-left at 0,0, and the name of
    /// the `Hit` in front under it, if it's over one.
    Pointer { kind: PointerKind, x: f32, y: f32, hit: Option<String> },
    /// A button's `do`, with its `value`, or an empty one.
    Action { name: String, value: String },
}

/// What the pointer did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PointerKind {
    Down,
    Move,
    Up,
    /// The wheel turned, by `dy` lines: down is more.
    Wheel { dy: f32 },
}

/// What a component drew, and what it looked at to do so.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RenderOutput {
    pub element: Element,
    /// The clicks it asked the slide for.
    #[serde(default)]
    pub steps: u32,
    /// Whether it can differ from one click to the next.
    #[serde(default)]
    pub stepped: bool,
    /// Whether it can differ from one moment to the next.
    #[serde(default)]
    pub animated: bool,
    /// What an interactive component keeps for its next render. `None` keeps what it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<serde_json::Value>,
}

/// What a component takes, for whatever shows a form for its tag.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ComponentSchema {
    pub name: String,
    pub props: Vec<PropField>,
    /// Whether content between its tags is used.
    pub children: bool,
    /// Whether it takes presses and actions in the show, and keeps state while its slide is shown.
    #[serde(default, skip_serializing_if = "is_false")]
    pub interactive: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PropField {
    pub name: String,
    pub kind: PropKind,
    pub optional: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PropKind {
    Text,
    Whole,
    Number,
    Flag,
    Color,
    /// A file with one of these extensions.
    File(Vec<String>),
    /// One of these values.
    Choice(Vec<String>),
}

impl CtxData {
    #[allow(clippy::too_many_arguments)]
    pub fn new(click_step: u32, time: f32, slide_width: f32, slide_height: f32, width: f32, height: f32, theme: Theme) -> CtxData {
        CtxData { click_step, time, slide_width, slide_height, width, height, theme, items: 0, sub_items: Vec::new(), text_size: 0.0, text_colour: None, inline: false }
    }

    /// This, in text of `size` and `colour`, in a line of text if `inline`.
    pub fn with_text(mut self, size: f32, colour: Color, inline: bool) -> CtxData {
        self.text_size = size;
        self.text_colour = Some(colour);
        self.inline = inline;
        self
    }
}

impl RenderInput {
    pub fn new(props: BTreeMap<String, String>, ctx: CtxData) -> RenderInput {
        RenderInput { props, ctx, state: None, events: Vec::new() }
    }

    /// This input, for an interactive component that kept `state` and has had `events` since.
    pub fn with_state(mut self, state: Option<serde_json::Value>, events: Vec<Event>) -> RenderInput {
        self.state = state;
        self.events = events;
        self
    }
}

impl RenderOutput {
    /// `element`, with what was looked at to draw it.
    pub fn new(element: Element, steps: u32, stepped: bool, animated: bool) -> RenderOutput {
        RenderOutput { element, steps, stepped, animated, state: None }
    }

    /// This output, with the state the component keeps.
    pub fn with_state(mut self, state: Option<serde_json::Value>) -> RenderOutput {
        self.state = state;
        self
    }
}

impl ComponentSchema {
    pub fn new(name: impl Into<String>, props: Vec<PropField>, children: bool) -> ComponentSchema {
        ComponentSchema { name: name.into(), props, children, interactive: false }
    }

    /// This schema, for a component that is interactive or isn't.
    pub fn with_interactive(mut self, interactive: bool) -> ComponentSchema {
        self.interactive = interactive;
        self
    }
}

impl PropField {
    pub fn new(name: impl Into<String>, kind: PropKind, optional: bool) -> PropField {
        PropField { name: name.into(), kind, optional }
    }
}

/// The names a component's argument can't have, as they're kept for the slide: where it
/// is placed and when it appears, and what a later version may add.
///
/// ```compile_fail
/// use toolkit::prelude::*;
///
/// #[component]
/// fn Badge(x: f32) -> Element {
///     text(x.to_string())
/// }
/// ```
///
/// Any other name is fine:
///
/// ```
/// use toolkit::prelude::*;
///
/// #[component]
/// fn Badge(left: f32) -> Element {
///     text(left.to_string())
/// }
/// ```
pub const RESERVED_NAMES: [&str; 17] = include!("../../toolkit-macros/src/reserved_names.rs");

/// Whether `path` stays inside the talk's `assets` folder.
pub fn asset_path_allowed(path: &str) -> bool {
    path.starts_with("assets/") && !path.contains('\\') && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}
