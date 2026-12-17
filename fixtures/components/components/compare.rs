use toolkit::prelude::*;

/// Two or more things side by side, such as before and after, each with its own points.
///
/// For example:
/// <Compare w="880" h="320">
///
/// - Before
///   - Deploy by hand
///   - A day to set up
/// - After
///   - One command
///   - Ready in a minute
///
/// </Compare>
#[component]
fn Compare(children: Children, ctx: &Ctx) -> Element {
    let count = children.clone().items().len();
    if count == 0 {
        return problem("Write a list between the Compare tags: an item for each side, with its points in a list under it.");
    }
    let width = (ctx.width() - (count as f32 - 1.0) * 24.0) / count as f32;
    if width < 160.0 {
        return problem("There isn't room here for these sides: each needs 160 units. Make Compare wider, or give it fewer items.");
    }
    row_of((0..count as u32).map(|side| one(&children, side, width, ctx)).collect()).gap(24.0)
}

/// One side in a box `width` wide: its name in the accent colour, then its points.
fn one(children: &Children, side: u32, width: f32, ctx: &Ctx) -> Element {
    let panel = ctx.colour("panel");
    let edge = ctx.colour("text").mix(panel, 0.12);
    // The weight comes first: a part of an item takes a size only once it has a style.
    let mut parts = vec![children.lead(side).weight(600).size(32.0).fill(ctx.colour("accent"))];
    parts.extend(children.sub_items(side).into_iter().map(|point| point.weight(400).size(28.0)));
    shape(ShapeKind::Rounded, width, 0.0).fill(panel).outline(edge).outline_width(2.0).radius(16.0).padding(28.0).child(col_of(parts).gap(14.0))
}
