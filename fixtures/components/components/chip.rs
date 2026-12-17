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
///
/// For example:
/// <Chip kind="ok" w="160" h="40">
///
/// Done
///
/// </Chip>
#[component]
fn Chip(kind: Kind, children: Children, ctx: &Ctx) -> Element {
    // The talk's colour for each kind. Its own `color.ok` and the others are used if it sets them.
    let colour = match kind {
        Kind::Neutral => ctx.colour("muted"),
        Kind::Ok => ctx.colour("ok"),
        Kind::Warn => ctx.colour("warn"),
        Kind::No => ctx.colour("no"),
    };
    // On a line of its own, the words are 20 units high. In a line of text, they are three
    // quarters of that text's size.
    let size = if ctx.inline() { 0.75 * ctx.text_size() } else { 20.0 };
    let words = Element::from(children).size(size).weight(600).fill(colour);
    // A width and height of 0 make the pill as big as its words, and some more all round.
    let room = if ctx.inline() { 0.3 * size } else { 6.0 };
    let pill = shape(ShapeKind::Rounded, 0.0, 0.0).radius(999.0).padding(room).outline(colour).outline_width(2.0).child(words);
    // In a row, so it keeps to its words' width rather than stretching across the slide.
    row![pill]
}
