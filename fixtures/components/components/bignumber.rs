use toolkit::prelude::*;

/// One number, large, with a few words under it.
///
/// For example:
/// <BigNumber value="87%" label="of teams ship every week" w="640" h="340" />
#[component]
fn BigNumber(value: String, label: String, ctx: &Ctx) -> Element {
    // As big as fits: a figure is about 0.62 of its size wide, and it's never over 200.
    let letters = value.chars().count().max(1) as f32;
    let size = (ctx.width() / (0.62 * letters)).clamp(48.0, 200.0);
    let number = text(value).size(size).weight(700).fill(ctx.colour("accent"));
    col![number, text(label).size(36.0).fill(ctx.colour("muted"))].gap(8.0)
}
