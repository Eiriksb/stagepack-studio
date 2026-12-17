use toolkit::prelude::*;

/// The items of a list, one under the other, each after its number in a circle.
///
/// For example:
/// <Steps w="640" h="320">
///
/// - First, do this
/// - Then this
/// - And you're done
///
/// </Steps>
#[component]
fn Steps(children: Children, ctx: &Ctx) -> Element {
    let mut rows = Vec::new();
    // `items()` gives one element for each item of the list, first to last, and `(1..)` counts
    // them from 1.
    for (n, item) in (1..).zip(children.items()) {
        rows.push(row![number(n, ctx), item].gap(20.0));
    }
    // A column made from a list, for when you don't know how many there will be.
    col_of(rows).gap(16.0)
}

/// `n` in the slide's background colour, on a 44-unit circle in its accent colour.
fn number(n: u32, ctx: &Ctx) -> Element {
    let digits = text(n.to_string()).size(22.0).weight(700).fill(ctx.colour("background"));
    shape(ShapeKind::Ellipse, 44.0, 44.0).fill(ctx.colour("accent")).child(digits)
}
