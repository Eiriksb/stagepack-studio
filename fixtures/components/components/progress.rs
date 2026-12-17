use toolkit::prelude::*;

/// A bar filled as far as you've come, with a few words over it.
///
/// For example:
/// <Progress label="Services moved" percent="60" w="640" h="90" />
#[component]
fn Progress(label: String, percent: f32, ctx: &Ctx) -> Element {
    let (width, done) = (ctx.width(), percent.clamp(0.0, 100.0));
    let track = ctx.colour("text").mix(ctx.colour("background"), 0.15);
    let mut bar = vec![at(0.0, 0.0, shape(ShapeKind::Rounded, width, 24.0).radius(12.0).fill(track))];
    if done > 0.0 {
        // Never narrower than it's high, so that its ends stay round.
        bar.push(at(0.0, 0.0, shape(ShapeKind::Rounded, (width * done / 100.0).max(24.0), 24.0).radius(12.0).fill(ctx.colour("accent"))));
    }
    let words = canvas(
        width,
        44.0,
        vec![at(0.0, 0.0, text(label).size(32.0)), at(0.0, 0.0, text(format!("{done:.0}%")).size(32.0).weight(600)).right_aligned_in(width)],
    );
    col![words, canvas(width, 24.0, bar)].gap(12.0)
}
