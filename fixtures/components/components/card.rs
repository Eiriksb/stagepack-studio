use toolkit::prelude::*;

/// Some words in a box a little lighter or darker than the slide, with a faint edge and rounded
/// corners.
///
/// For example:
/// <Card w="640" h="240">
///
/// **A heading**
///
/// What you want to say about it.
///
/// </Card>
#[component]
fn Card(children: Children, ctx: &Ctx) -> Element {
    let panel = ctx.colour("panel");
    // The edge: 12% of the text colour, mixed over the box's own colour.
    let edge = ctx.colour("text").mix(panel, 0.12);
    // A width and height of 0 make the box as big as what's in it, and 28 more all round.
    let card = shape(ShapeKind::Rounded, 0.0, 0.0).fill(panel).outline(edge).outline_width(2.0).radius(20.0).padding(28.0);
    // In a column, the content starts at the top left, where on its own it would be centred.
    card.child(col![children.into()])
}
