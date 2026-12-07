use toolkit::prelude::*;

/// The items of the list between the tags, side by side in boxes of equal width, with an
/// arrow from each box to the next.
#[component]
fn Flow(children: Children, ctx: &Ctx) -> Element {
    let items = children.items();
    if items.is_empty() {
        return problem("Write a list between the Flow tags, one item for each column.");
    }
    // Each arrow takes 64 units: 40 for itself and 12 on either side. The boxes share the rest.
    let n = items.len() as f32;
    let width = (ctx.width() - (n - 1.0) * 64.0) / n;
    // 20 units of padding each side, and 80 for the words: any less, and the row runs past its box.
    if width < 120.0 {
        return problem("There isn't room here for these columns: each needs 120 units. Give Flow a wider box, or fewer items.");
    }
    let mut parts = Vec::new();
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            parts.push(arrow(ctx));
        }
        parts.push(column(item, width, ctx));
    }
    row_of(parts).gap(12.0)
}

/// `item` in a box `width` wide, as tall as what's in it, coloured as a card is.
fn column(item: Element, width: f32, ctx: &Ctx) -> Element {
    let panel = ctx.colour("panel");
    let edge = ctx.colour("text").mix(panel, 0.12);
    let card = shape(ShapeKind::Rounded, width, 0.0).fill(panel).outline(edge).outline_width(2.0).radius(16.0).padding(20.0);
    // In a column, the item starts at the top left.
    card.child(col![item])
}

/// An arrow pointing right, 40 by 24, in the accent colour.
fn arrow(ctx: &Ctx) -> Element {
    shape(ShapeKind::Arrow, 40.0, 24.0).fill(ctx.colour("accent"))
}
