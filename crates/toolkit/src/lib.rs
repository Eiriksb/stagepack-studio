//! What components are built from: elements, props and the `#[component]` macro.

mod color;
mod element;
mod interface;
mod props;
#[cfg(target_arch = "wasm32")]
mod wasm;

pub use color::{is_colour_name, Color, Theme};
pub use element::{at, canvas, col_of, hit, icon, path, picture, problem, row_of, shape, text, Children, Element, Fade, FadeDirection, Placed, ShapeKind, TextAlign, TextStyle};
#[doc(hidden)]
pub use element::stack;
pub use interface::{
    asset_path_allowed, ComponentSchema, CtxData, Event, PointerKind, PropField, PropKind, RenderInput, RenderOutput, ABI_VERSION,
    RESERVED_NAMES,
};
pub use props::{Ctx, DataFile, NativeComponent, PictureFile, Prop, Props, Registry};
pub use toolkit_macros::{component, Prop};

/// For the code `#[component]` generates. A component is one file that can only name
/// this crate, so everything that code needs is reached from here.
#[doc(hidden)]
pub mod __private {
    pub use crate::props::children_of;
    #[cfg(target_arch = "wasm32")]
    pub use crate::wasm::{alloc, render, schema};
}

pub mod prelude {
    pub use crate::{
        asset_path_allowed, at, canvas, col, col_of, component, hit, icon, is_colour_name, path, picture, problem, row, row_of, shape, text, Children, Color,
        ComponentSchema, Ctx, CtxData, DataFile, Element, Event, Fade, FadeDirection, NativeComponent, PictureFile, Placed, PointerKind, Prop,
        PropField, PropKind, Props, Registry, RenderInput, RenderOutput, ShapeKind, TextAlign, TextStyle, Theme, ABI_VERSION,
    };
}
