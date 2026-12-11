use toolkit::prelude::*;
use std::collections::BTreeMap;

#[derive(Prop, Debug, PartialEq)]
enum Kind {
    Bar,
    LineChart,
}

#[component]
fn Score(team: String, points: u32, ready: bool, colour: Color, note: Option<String>, kind: Kind, logo: PictureFile, children: Children, ctx: &Ctx) -> Element {
    let summary = format!("{team} {points} {ready} {} {kind:?} {} {}", note.unwrap_or_default(), logo.0, ctx.click_step());
    col![text(summary).fill(colour), children.into()]
}

fn data(click_step: u32) -> CtxData {
    CtxData::new(click_step, 0.5, 1920.0, 1080.0, 800.0, 0.0, Theme::default())
}

fn no_assets(_: &str) -> Option<Vec<u8>> {
    None
}

fn ctx_at(click_step: u32) -> Ctx<'static> {
    Ctx::new(data(click_step), &no_assets)
}

fn ctx() -> Ctx<'static> {
    ctx_at(2)
}

fn props(pairs: &[(&str, &str)]) -> Props {
    Props(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>())
}

#[test]
fn the_schema_says_what_each_argument_is() {
    let schema = (Score_component().schema)();
    assert_eq!(schema.name, "Score");
    let fields: Vec<_> = schema.props.iter().map(|p| (p.name.as_str(), p.kind.clone(), p.optional)).collect();
    let pictures = ["png", "jpg", "jpeg", "svg", "webp"].map(String::from).to_vec();
    assert_eq!(
        fields,
        [
            ("team", PropKind::Text, false),
            ("points", PropKind::Whole, false),
            ("ready", PropKind::Flag, false),
            ("colour", PropKind::Color, false),
            ("note", PropKind::Text, true),
            ("kind", PropKind::Choice(vec!["bar".into(), "line-chart".into()]), false),
            ("logo", PropKind::File(pictures), false),
        ]
    );
    assert!(schema.children);
}

#[test]
fn the_other_kinds_of_argument() {
    assert_eq!(i32::kind(), PropKind::Whole);
    assert_eq!(f32::kind(), PropKind::Number);
    assert_eq!(DataFile::kind(), PropKind::File(vec!["csv".into()]));
    assert_eq!(i32::from_attr(Some("-4")), -4);
    assert_eq!(i32::from_attr(Some("many")), 0);
    assert_eq!(DataFile::from_attr(Some("assets/a.csv")), DataFile("assets/a.csv".into()));
    const { assert!(<Option<Kind>>::OPTIONAL && !Kind::OPTIONAL) };
}

#[test]
fn a_choice_reads_kebab_case_and_falls_back_to_the_first() {
    assert_eq!(Kind::from_attr(Some("line-chart")), Kind::LineChart);
    assert_eq!(Kind::from_attr(Some("bar")), Kind::Bar);
    assert_eq!(Kind::from_attr(Some("LineChart")), Kind::Bar);
    assert_eq!(Kind::from_attr(Some("nonsense")), Kind::Bar);
    assert_eq!(Kind::from_attr(None), Kind::Bar);
}

#[test]
fn attributes_become_arguments() {
    let attrs = [("team", "Oslo"), ("points", "3"), ("ready", "true"), ("colour", "red"), ("note", "away"), ("kind", "line-chart"), ("logo", "assets/a.png")];
    let element = (Score_component().render)(&props(&attrs), &ctx());
    let Element::Stack { children, .. } = element else { panic!() };
    assert_eq!(children[0], text("Oslo 3 true away LineChart assets/a.png 2").fill(Color::parse("red").unwrap()));
    assert_eq!(children[1], Element::Children);
}

#[test]
fn registry_finds_components_by_tag_name() {
    let mut registry = Registry::default();
    registry.add(Score_component());
    assert!(registry.get("Score").is_some());
    assert!(registry.get("Nope").is_none());
}

#[component]
fn Outlined(outline_width: u32) -> Element {
    text(outline_width.to_string())
}

#[test]
fn underscored_arguments_read_hyphenated_attributes() {
    assert_eq!((Outlined_component().render)(&props(&[("outline-width", "4")]), &ctx()), text("4"));
    assert_eq!((Outlined_component().schema)().props[0].name, "outline-width");
}

#[test]
fn a_missing_or_bad_number_is_zero_not_a_crash() {
    assert_eq!((Outlined_component().render)(&props(&[("outline-width", "many")]), &ctx()), text("0"));
    assert_eq!((Outlined_component().render)(&props(&[]), &ctx()), text("0"));
}

#[test]
fn a_component_with_no_children_argument_says_so() {
    assert!(!(Outlined_component().schema)().children);
}

#[component]
fn Measured(ctx: &Ctx<'_>) -> Element {
    text(ctx.width().to_string())
}

#[test]
fn a_ctx_can_be_written_with_its_lifetime() {
    assert_eq!((Measured_component().render)(&props(&[]), &ctx()), text("800"));
    assert!((Measured_component().schema)().props.is_empty());
}

#[test]
fn a_ctx_gives_back_what_it_was_made_with() {
    let ctx = ctx();
    assert_eq!((ctx.slide_width(), ctx.slide_height(), ctx.width(), ctx.height()), (1920.0, 1080.0, 800.0, 0.0));
    assert_eq!(*ctx.theme(), Theme::default());
}

#[test]
fn a_component_that_asks_for_nothing_varies_by_nothing() {
    let output = ctx().finish(Element::Empty);
    assert_eq!(output, RenderOutput::new(Element::Empty, 0, false, false));
}

#[test]
fn asking_for_steps_is_recorded() {
    let ctx = ctx();
    ctx.steps(3);
    ctx.steps(2);
    let output = ctx.finish(Element::Empty);
    assert_eq!((output.steps, output.stepped, output.animated), (3, true, false));
}

#[test]
fn steps_holds_the_step_to_the_count() {
    assert_eq!(ctx_at(9).steps(3), 3);
    assert_eq!(ctx_at(1).steps(3), 1);
}

#[test]
fn reading_the_click_step_marks_it_stepped_and_adds_no_steps() {
    let ctx = ctx();
    assert_eq!(ctx.click_step(), 2);
    let output = ctx.finish(Element::Empty);
    assert_eq!((output.steps, output.stepped, output.animated), (0, true, false));
}

#[test]
fn asking_for_the_time_marks_it_animated() {
    let ctx = ctx();
    assert_eq!(ctx.time(), 0.5);
    let output = ctx.finish(Element::Empty);
    assert_eq!((output.steps, output.stepped, output.animated), (0, false, true));
}

#[test]
fn an_asset_comes_from_what_the_app_gave() {
    let assets = |path: &str| match path {
        "assets/a.csv" => Some(b"1,2".to_vec()),
        "assets/a.png" => Some(vec![0xff, 0xfe]),
        _ => None,
    };
    let ctx = Ctx::new(data(0), &assets);
    assert_eq!(ctx.asset("assets/a.csv"), Some(b"1,2".to_vec()));
    assert_eq!(ctx.asset_text("assets/a.csv"), Some("1,2".to_string()));
    assert_eq!(ctx.asset("assets/none.csv"), None);
    assert_eq!(ctx.asset_text("assets/none.csv"), None);
    assert_eq!(ctx.asset_text("assets/a.png"), None, "these bytes aren't text");
}

#[test]
fn an_asset_path_is_held_to_the_assets_folder() {
    for path in ["assets/a.csv", "assets/x/a.png"] {
        assert!(asset_path_allowed(path), "{path}");
    }
    for path in ["slides.md", "assets/../slides.md", "assets//a", "assets/./a", "/assets/a", "assets\\a", "build/a.wasm", ""] {
        assert!(!asset_path_allowed(path), "{path}");
    }
}

#[test]
fn something_placed_has_its_own_width_until_it_is_given_one() {
    let placed = at(1.0, 2.0, text("a"));
    assert_eq!((placed.x, placed.y, placed.width, placed.align, placed.element), (1.0, 2.0, 0.0, TextAlign::Left, text("a")));
    let centered = at(1.0, 2.0, text("a")).centered_in(40.0);
    assert_eq!((centered.width, centered.align), (40.0, TextAlign::Center));
    let right = at(1.0, 2.0, text("a")).right_aligned_in(40.0);
    assert_eq!((right.width, right.align), (40.0, TextAlign::Right));
}

#[test]
fn a_canvas_and_a_problem_are_made_by_their_helpers() {
    assert_eq!(canvas(10.0, 20.0, vec![at(0.0, 0.0, Element::Empty)]), Element::Canvas { width: 10.0, height: 20.0, items: vec![at(0.0, 0.0, Element::Empty)] });
    assert_eq!(problem("No data"), Element::Problem { message: "No data".into() });
}

#[test]
fn only_a_path_takes_a_stroke() {
    let red = Color::parse("red").unwrap();
    let stroked = path("M0 0", 5.0, 6.0).stroke(red, 2.0);
    assert_eq!(stroked, Element::Path { data: "M0 0".into(), width: 5.0, height: 6.0, fill: None, stroke: Some(red), stroke_width: 2.0 });
    assert_eq!(text("a").stroke(red, 2.0), text("a"));
}

#[test]
fn colours_parse() {
    assert_eq!(Color::parse("red"), Some(Color { r: 255, g: 0, b: 0, a: 255 }));
    assert_eq!(Color::parse("#ff0000"), Color::parse("red"));
    assert_eq!(Color::parse("#0f0"), Some(Color { r: 0, g: 255, b: 0, a: 255 }));
    assert_eq!(Color::parse("nonsense"), None);
}

#[test]
fn a_number_that_is_not_finite_is_zero() {
    for written in ["inf", "-inf", "NaN", "infinity", "1e999"] {
        assert_eq!(f32::from_attr(Some(written)), 0.0, "{written}");
    }
    assert_eq!(f32::from_attr(Some("2.5")), 2.5);
}

#[test]
fn a_shape_is_built_without_naming_its_fields() {
    let built = shape(ShapeKind::Rounded, 120.0, 80.0).padding(8.0).radius(12.0).child(text("3"));
    let mut expected = shape(ShapeKind::Rounded, 120.0, 80.0);
    if let Element::Shape { padding, radius, child, .. } = &mut expected {
        *padding = 8.0;
        *radius = 12.0;
        *child = Some(Box::new(text("3")));
    }
    assert_eq!(built, expected);
    // Anything else is left as it is.
    assert_eq!(text("a").padding(8.0).radius(2.0).child(text("b")), text("a"));
}

#[test]
fn the_names_kept_for_the_slide_cover_its_placement() {
    for name in ["x", "y", "w", "h", "rotate", "click", "enter", "align", "z", "opacity", "id", "class", "style", "exit", "key", "ref", "slot", "layer"] {
        assert!(toolkit::RESERVED_NAMES.contains(&name), "{name}");
    }
}

#[test]
fn caps_spacing_and_weight_set_text_and_wrap_the_rest() {
    let styled = text("a").caps().spacing(0.16).weight(600);
    let Element::Text { caps, spacing, weight, .. } = &styled else { panic!("not text: {styled:?}") };
    assert!(*caps);
    assert_eq!(*spacing, Some(0.16));
    assert_eq!(*weight, Some(600));

    let wrapped = Element::from(Children::new(0)).caps().size(20.0);
    let expected = TextStyle { caps: true, size: Some(20.0), ..TextStyle::default() };
    assert_eq!(wrapped, Element::Styled { style: expected, child: Box::new(Element::Children) });

    let weight_of = |element: Element| match element {
        Element::Text { weight, .. } => weight,
        other => panic!("not text: {other:?}"),
    };
    let spacing_of = |element: Element| match element {
        Element::Text { spacing, .. } => spacing,
        other => panic!("not text: {other:?}"),
    };
    assert_eq!(weight_of(text("a").weight(1200)), Some(900));
    assert_eq!(weight_of(text("a").weight(20)), Some(100));
    assert_eq!(spacing_of(text("a").spacing(f32::NAN)), None);
    assert_eq!(spacing_of(text("a").spacing(5.0)), Some(2.0));
    assert_eq!(spacing_of(text("a").spacing(-3.0)), Some(-0.5));

    // A wrapper merges what is set on it after, rather than wrapping again.
    let merged = Element::from(Children::new(0)).bold().weight(500).fill(Color::rgb(1, 2, 3)).spacing(0.1);
    let style = TextStyle { bold: true, weight: Some(500), color: Some(Color::rgb(1, 2, 3)), spacing: Some(0.1), ..TextStyle::default() };
    assert_eq!(merged, Element::Styled { style, child: Box::new(Element::Children) });

    // Size, bold and fill keep their meaning where they had one.
    assert_eq!(icon("star", 10.0).size(20.0), icon("star", 20.0));
    assert!(matches!(shape(ShapeKind::Rect, 1.0, 1.0).fill(Color::rgb(1, 2, 3)), Element::Shape { fill: Some(_), .. }));
    assert!(matches!(shape(ShapeKind::Rect, 1.0, 1.0).caps(), Element::Styled { .. }));
    assert!(matches!(Element::Item { index: 1 }.bold(), Element::Styled { style: TextStyle { bold: true, .. }, .. }));
    assert!(matches!(col![text("a")].size(30.0), Element::Styled { style: TextStyle { size: Some(30.0), .. }, .. }));
}

#[test]
fn items_are_one_element_an_item() {
    assert_eq!(Children::new(3).items(), vec![Element::Item { index: 0 }, Element::Item { index: 1 }, Element::Item { index: 2 }]);
    assert!(Children::new(0).items().is_empty());
}

#[component]
fn Listed(children: Children) -> Element {
    text(children.items().len().to_string())
}

#[test]
fn the_macro_gives_a_component_its_items() {
    let mut data = data(0);
    data.items = 4;
    let ctx = Ctx::new(data, &no_assets);
    assert_eq!((Listed_component().render)(&props(&[]), &ctx), text("4"));
}

fn named_theme(background: Color) -> Theme {
    Theme {
        background,
        text: Color::rgb(0xee, 0xf0, 0xf2),
        accent: Color::rgb(0x5b, 0x93, 0xff),
        colours: vec![("ok".into(), Color::rgb(0x4c, 0xc3, 0x8a))],
        ..Theme::default()
    }
}

#[test]
fn named_colours_fall_back() {
    let background = Color::rgb(0x0e, 0x11, 0x14);
    let theme = named_theme(background);
    assert_eq!(theme.colour("ok"), Color::rgb(0x4c, 0xc3, 0x8a));
    assert_eq!(theme.colour("muted"), Color::mix(theme.text, background, 0.65));
    // Each channel c + (255 - c) * 0.04, rounded.
    assert_eq!(theme.colour("panel"), Color::rgb(24, 27, 29));
    assert_eq!(named_theme(Color::rgb(255, 255, 255)).colour("panel"), Color::rgb(0xf5, 0xf5, 0xf5));
    assert_eq!(theme.colour("warn"), Color::rgb(0xea, 0x58, 0x0c));
    assert_eq!(theme.colour("no"), Color::rgb(0xdc, 0x26, 0x26));
    assert_eq!(Theme::default().colour("ok"), Color::rgb(0x16, 0xa3, 0x4a));
    assert_eq!(theme.colour("brand"), theme.accent);
    assert_eq!(theme.colour("background"), background);
    assert_eq!(theme.colour("text"), theme.text);
    assert_eq!(theme.colour("accent"), theme.accent);

    let mut data = data(0);
    data.theme = theme.clone();
    assert_eq!(Ctx::new(data, &no_assets).colour("muted"), theme.colour("muted"));
}

#[test]
fn mixing_rounds_each_channel_and_is_opaque() {
    let a = Color { r: 255, g: 0, b: 100, a: 10 };
    let b = Color::rgb(0, 255, 0);
    assert_eq!(Color::mix(a, b, 0.5), Color::rgb(128, 128, 50));
    assert_eq!(Color::mix(a, b, 1.0), Color::rgb(255, 0, 100));
    assert_eq!(Color::mix(a, b, 0.0), b);
}

#[test]
fn colour_names_follow_the_rule() {
    for name in ["muted", "brand-2", "a", "z9-"] {
        assert!(is_colour_name(name), "{name}");
    }
    let long = "a".repeat(33);
    for name in ["Muted", "2nd", "red", "gray", long.as_str(), "", "-a", "a_b"] {
        assert!(!is_colour_name(name), "{name}");
    }
    assert!(is_colour_name(&"a".repeat(32)));
}

#[test]
fn layout_modifiers_reach_through_a_style() {
    let style = TextStyle { size: Some(20.0), ..TextStyle::default() };
    let stack = col![text("a")].size(20.0).gap(8.0);
    assert_eq!(stack, Element::Styled { style, child: Box::new(col![text("a")].gap(8.0)) });
    assert_eq!(stack, col![text("a")].gap(8.0).size(20.0));

    let blue = Color::rgb(0, 0, 255);
    let plain = shape(ShapeKind::Rounded, 10.0, 10.0);
    let styled = plain.clone().caps().padding(6.0).radius(4.0).outline(blue).child(text("x"));
    let caps = TextStyle { caps: true, ..TextStyle::default() };
    let inner = plain.padding(6.0).radius(4.0).outline(blue).child(text("x"));
    assert_eq!(styled, Element::Styled { style: caps, child: Box::new(inner) });

    let line = path("M0 0", 1.0, 1.0);
    assert_eq!(line.clone().weight(500).stroke(blue, 2.0), line.stroke(blue, 2.0).weight(500));
}

fn width_of(element: &Element) -> f32 {
    match element {
        Element::Shape { outline_width, .. } => *outline_width,
        Element::Styled { child, .. } => width_of(child),
        other => panic!("not a shape: {other:?}"),
    }
}

#[test]
fn outline_width_is_held_and_passes_through_style() {
    let red = Color::rgb(255, 0, 0);
    let shaped = || shape(ShapeKind::Rect, 10.0, 10.0).outline(red);
    assert_eq!(width_of(&shaped().outline_width(2.0)), 2.0);
    assert_eq!(width_of(&shaped().outline_width(100.0)), 64.0);
    assert_eq!(width_of(&shaped().outline_width(f32::NAN)), 1.0);
    assert_eq!(width_of(&shaped().outline_width(-3.0)), 0.0);
    let styled = shaped().caps().outline_width(2.0);
    assert!(matches!(styled, Element::Styled { .. }));
    assert_eq!(width_of(&styled), 2.0);
}

#[test]
fn col_of_and_row_of_are_stacks() {
    let items = vec![text("a"), text("b")];
    assert_eq!(col_of(items.clone()), Element::Stack { horizontal: false, gap: 0.0, children: items.clone() });
    assert_eq!(row_of(items.clone()), Element::Stack { horizontal: true, gap: 0.0, children: items });
}

#[test]
fn padding_sides_then_padding_clears_it() {
    let sides = |element: &Element| match element {
        Element::Shape { padding_x, padding, .. } => (*padding_x, *padding),
        other => panic!("not a shape: {other:?}"),
    };
    let wide = shape(ShapeKind::Rect, 0.0, 0.0).padding_sides(14.0, 6.0);
    assert_eq!(sides(&wide), (Some(14.0), 6.0));
    assert_eq!(sides(&wide.padding(8.0)), (None, 8.0));
}
