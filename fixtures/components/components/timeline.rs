use toolkit::prelude::*;

/// The items of a list along a line from left to right, such as dates or milestones.
///
/// For example:
/// <Timeline w="960" h="200">
///
/// - **March** First idea
/// - **June** Pilot with two teams
/// - **October** Everyone
///
/// </Timeline>
#[component]
fn Timeline(children: Children, ctx: &Ctx) -> Element {
    let items = children.items();
    if items.is_empty() {
        return problem("Write a list between the Timeline tags, one item for each point on the line.");
    }
    let count = items.len() as f32;
    let each = ctx.width() / count;
    if each < 120.0 {
        return problem("There isn't room here for these points: each needs 120 units. Make Timeline wider, or give it fewer items.");
    }
    let (accent, line) = (ctx.colour("accent"), ctx.colour("text").mix(ctx.colour("background"), 0.25));
    let mut marks = vec![at(0.0, 12.0, shape(ShapeKind::Rect, ctx.width(), 4.0).fill(line))];
    let mut words = Vec::new();
    for (n, item) in items.into_iter().enumerate() {
        marks.push(at(n as f32 * each, 0.0, shape(ShapeKind::Ellipse, 28.0, 28.0).fill(accent)));
        // 24 units at the right keep one point's words off the next one's.
        words.push(shape(ShapeKind::Rect, each - 24.0, 0.0).child(col![item.size(28.0)]));
    }
    col![canvas(ctx.width(), 28.0, marks), row_of(words).gap(24.0)].gap(20.0)
}
