use toolkit::prelude::*;

/// A short line above a title, such as "Part two", in small spaced capitals. Its words are in
/// the talk's `muted` colour, after a small square in its accent colour.
///
/// For example:
/// <Kicker w="640" h="40">
///
/// Part two
///
/// </Kicker>
#[component]
fn Kicker(children: Children, ctx: &Ctx) -> Element {
    // A 10-unit square with slightly rounded corners.
    let square = shape(ShapeKind::Rounded, 10.0, 10.0).fill(ctx.colour("accent")).radius(2.0);
    // A line of 24-unit words is 30 units high, so 10 down puts the square level with them.
    let marker = canvas(10.0, 30.0, vec![at(0.0, 10.0, square)]);
    // The words between the tags, 24 units high, semibold, in capitals, spaced 0.16 of their size.
    let words = Element::from(children).size(24.0).weight(600).caps().spacing(0.16).fill(ctx.colour("muted"));
    row![marker, words].gap(12.0)
}
