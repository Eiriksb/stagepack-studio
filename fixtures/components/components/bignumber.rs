use toolkit::prelude::*;

/// About how wide a letter in bold is, as a share of its size, and never less than it is.
fn width_of(letter: char) -> f32 {
    match letter {
        '.' | ',' | ':' | '\'' | ' ' => 0.35,
        '0'..='9' | '+' | '-' => 0.7,
        '%' | 'M' | 'm' | 'w' => 1.0,
        'W' => 1.1,
        _ => 0.8,
    }
}

/// One number, large, with a few words under it.
///
/// For example:
/// <BigNumber value="87%" label="of teams ship every week" w="640" h="380" />
#[component]
fn BigNumber(value: String, label: String, ctx: &Ctx) -> Element {
    // As wide as the tag, on one line: widen it, and the number grows. A short one is held to
    // the size of three digits, so that it isn't far taller than it's wide.
    let letters: f32 = value.chars().map(width_of).sum();
    let number = text(value).size(ctx.width() / letters.max(2.1)).weight(700).fill(ctx.colour("accent"));
    col![number, text(label).size(36.0).fill(ctx.colour("muted"))].gap(8.0)
}
