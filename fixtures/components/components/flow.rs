use toolkit::prelude::*;

/// The items of the list between the tags, side by side in columns of equal width, with an
/// arrow from each to the next. An item with a list of its own makes a box for each sub-item.
#[component]
fn Flow(children: Children, ctx: &Ctx) -> Element {
    let items = children.items();
    if items.is_empty() {
        return problem("Write a list between the Flow tags, one item for each column.");
    }
    // An arrow takes 64 units: 40 and 12 either side. The columns share the rest.
    let n = items.len() as f32;
    let width = (ctx.width() - (n - 1.0) * 64.0) / n;
    // 20 units of padding each side, and 80 for the words: less, and the row runs past its box.
    if width < 120.0 {
        return problem("There isn't room here for these columns: each needs 120 units. Give Flow a wider box, or fewer items.");
    }
    let mut parts = Vec::new();
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 { parts.push(arrow(ctx)); }
        let subs = children.sub_items(i as u32);
        parts.push(if subs.is_empty() { column(item, width, ctx) } else { stacked(children.lead(i as u32), subs, width, ctx) });
    }
    row_of(parts).gap(12.0)
}

/// An item with a list of its own: its words in small capitals, then a box for each sub-item.
fn stacked(lead: Element, subs: Vec<Element>, width: f32, ctx: &Ctx) -> Element {
    let title = lead.size(22.0).weight(650).caps().spacing(0.14).fill(ctx.colour("muted"));
    let boxes = subs.into_iter().map(|sub| column(sub, width, ctx));
    col_of(std::iter::once(title).chain(boxes).collect()).gap(12.0)
}

/// `item` in a box `width` wide, as tall as what's in it, coloured as a card is.
fn column(item: Element, width: f32, ctx: &Ctx) -> Element {
    let panel = ctx.colour("panel");
    let edge = ctx.colour("text").mix(panel, 0.12);
    shape(ShapeKind::Rounded, width, 0.0).fill(panel).outline(edge).outline_width(2.0).radius(16.0).padding(20.0).child(col![item])
}

/// A level arrow, 40 by 24, in the accent colour: its shape has no height, so it runs flat.
fn arrow(ctx: &Ctx) -> Element {
    canvas(40.0, 24.0, vec![at(0.0, 12.0, shape(ShapeKind::Arrow, 40.0, 0.0).fill(ctx.colour("accent")))])
}
