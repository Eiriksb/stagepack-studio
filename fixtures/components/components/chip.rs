use toolkit::prelude::*;

/// What a chip says about its words: nothing in particular, good, take care, or bad.
#[derive(Prop)]
enum Kind {
    Neutral,
    Ok,
    Warn,
    No,
}

/// A few words in a rounded pill, such as "Done" or "At risk", coloured for their `kind`.
#[component]
fn Chip(kind: Kind, children: Children, ctx: &Ctx) -> Element {
    // The talk's colour for each kind. Its own `color.ok` and the others are used if it sets them.
    let colour = match kind {
        Kind::Neutral => ctx.colour("muted"),
        Kind::Ok => ctx.colour("ok"),
        Kind::Warn => ctx.colour("warn"),
        Kind::No => ctx.colour("no"),
    };
    let words = Element::from(children).size(20.0).weight(600).fill(colour);
    // A width and height of 0 make the pill as big as its words, and 6 more all round.
    let pill = shape(ShapeKind::Rounded, 0.0, 0.0).radius(999.0).padding(6.0).outline(colour).child(words);
    // In a row, so it keeps to its words' width rather than stretching across the slide.
    row![thicker(pill)]
}

/// `pill` with an outline 2 units wide, where `.outline` gives 1.
fn thicker(mut pill: Element) -> Element {
    if let Element::Shape { outline_width, .. } = &mut pill {
        *outline_width = 2.0;
    }
    pill
}
