use toolkit::prelude::*;

/// What someone said, after a line in the accent colour, with their name under it.
///
/// For example:
/// <Quote name="Kari, platform team" w="640" h="240">
///
/// We stopped being afraid of Fridays.
///
/// </Quote>
#[component]
fn Quote(name: Option<String>, children: Children, ctx: &Ctx) -> Element {
    let mut parts = vec![Element::from(children).size(44.0).weight(500)];
    if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
        parts.push(text(name).size(28.0).fill(ctx.colour("muted")));
    }
    // The line is as tall as the words: a box in the accent colour, 8 units of which show to the
    // left of one in the slide's own colour.
    let accent = ctx.colour("accent");
    let words = shape(ShapeKind::Rect, ctx.width() - 8.0, 0.0).fill(ctx.colour("background")).padding_sides(32.0, 4.0).child(col_of(parts).gap(16.0));
    let line = shape(ShapeKind::Rect, 8.0, 1.0).fill(accent);
    // In a column, it starts at the top and isn't stretched to the height of the tag's box.
    col![shape(ShapeKind::Rect, ctx.width(), 0.0).fill(accent).child(row![line, words])]
}
