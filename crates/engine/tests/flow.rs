mod common;
use slides_engine::*;
use slides_format::parse_talk;

struct NoFiles;
impl TalkFiles for NoFiles { fn read(&self, _: &str) -> Option<Vec<u8>> { None } }

mod probe {
    use toolkit::prelude::*;

    #[component]
    pub fn Aligned() -> Element {
        row_of(vec![text("Hi")])
    }

    #[component]
    pub fn Wide() -> Element {
        // In a row, so that the shape keeps to its words' width.
        row_of(vec![shape(ShapeKind::Rect, 0.0, 0.0).fill(Color::rgb(255, 0, 0)).padding_sides(14.0, 6.0).child(text("Hi"))])
    }

    #[component]
    pub fn Spaced() -> Element {
        row_of(vec![shape(ShapeKind::Rect, 0.0, 0.0).fill(Color::rgb(255, 0, 0)).child(text("ABC").size(40.0).spacing(0.5))])
    }

    /// A few words in a rounded pill, as the starter `Chip` draws them. Not called `Chip`, as
    /// the tests above have a `Chip` that isn't there.
    #[component]
    pub fn Pill(children: Children, ctx: &Ctx) -> Element {
        let size = if ctx.inline() { 0.75 * ctx.text_size() } else { 20.0 };
        let words = Element::from(children).size(size).weight(600);
        row_of(vec![shape(ShapeKind::Rounded, 0.0, 0.0).radius(999.0).padding(0.3 * size).outline(Color::rgb(0, 0, 0)).outline_width(2.0).child(words)])
    }

    /// Its content in a filled box as wide as it.
    #[component]
    pub fn Hug(children: Children) -> Element {
        row_of(vec![shape(ShapeKind::Rect, 0.0, 0.0).fill(Color::rgb(255, 0, 0)).child(children.into())])
    }

    /// A bar `width` wide.
    #[component]
    pub fn Bar(width: f32) -> Element {
        shape(ShapeKind::Rect, width, 10.0).fill(Color::rgb(0, 0, 255))
    }

    #[component]
    pub fn Sees(ctx: &Ctx) -> Element {
        text(format!("{} {}", ctx.text_size(), ctx.inline()))
    }
}

fn lay_out(source: &str) -> (LaidOutSlide, Fonts) {
    let mut fonts = Fonts::bundled_only();
    let talk = parse_talk(source);
    let mut registry = builtin_registry();
    registry.add(probe::Aligned_component());
    registry.add(probe::Wide_component());
    registry.add(probe::Sees_component());
    registry.add(probe::Spaced_component());
    registry.add(probe::Pill_component());
    registry.add(probe::Hug_component());
    registry.add(probe::Bar_component());
    let slide = layout_slide(&talk, 0, &mut LayoutEnv { fonts: &mut fonts, registry: &registry, files: &NoFiles, pictures: &mut PictureCache::default(), components: &mut TalkComponents::none(), moment: Moment::START, asks: ComponentAsks::default(), table: TableLook::default() });
    (slide, fonts)
}

fn source_of<'a>(source: &'a str, layer: &LayerSpec) -> &'a str { &source[layer.source.clone().unwrap()] }

/// `(x, y, height)` of each piece of text in a layer, in drawing order.
fn text_boxes(layer: &LayerSpec) -> Vec<(f32, f32, f32)> {
    layer.items.iter().filter_map(|item| match item {
        DisplayItem::Text { text, x, y } => Some((*x, *y, text.height)),
        _ => None,
    }).collect()
}

fn first_text(layer: &LayerSpec) -> &ShapedText {
    layer.items.iter().find_map(|item| match item {
        DisplayItem::Text { text, .. } => Some(text),
        _ => None,
    }).expect("the layer has text")
}

#[test]
fn first_heading_goes_to_the_title_region() {
    let src = "# Title here\n\nBody text\n";
    let (slide, _) = lay_out(src);
    assert_eq!(slide.layers[0].source, None);          // the background
    assert_eq!(slide.layers[1].rect, Rect { x: 100.0, y: 60.0, w: 1720.0, h: 140.0 });
    assert!(source_of(src, &slide.layers[1]).contains("Title here"));
    assert!(source_of(src, &slide.layers[2]).contains("Body text"));
}

#[test]
fn region_marker_sends_what_follows_to_that_region() {
    let src = "---\nlayout: two-columns\n---\n\n# T\n\nLeft\n\n<Region name=\"right\" />\n\nRight\n";
    let (slide, _) = lay_out(src);
    let right = slide.layers.iter().find(|l| l.rect.x == 980.0).unwrap();
    assert!(source_of(src, right).contains("Right"));
}

#[test]
fn a_moved_region_uses_its_settings_line() {
    let src = "---\nregion.title: x=10 y=20 w=500 h=100 rotate=3\n---\n\n# T\n";
    let (slide, _) = lay_out(src);
    assert_eq!(slide.layers[1].rect, Rect { x: 10.0, y: 20.0, w: 500.0, h: 100.0 });
    assert_eq!(slide.layers[1].rotate, 3.0);
}

#[test]
fn an_unknown_layout_uses_content_and_says_so() {
    let (slide, _) = lay_out("---\nlayout: fancy\n---\n\n# T\n");
    assert_eq!(slide.layers[1].rect.y, 60.0);
    assert!(slide.notices[0].0.contains("fancy"));
}

#[test]
fn background_uses_the_talks_colour() {
    let src = "---\ncolor.background: #123456\n---\n\n# T\n";
    let talk = parse_talk(src);
    assert_eq!(talk_theme(&talk).background, toolkit::Color::parse("#123456").unwrap());
}

#[test]
fn rust_keywords_get_their_own_colour() {
    let lines = highlight("fn main() {}\n", Some("rust"));
    let colours: std::collections::HashSet<_> = lines[0].iter().map(|(c, _)| (c.r, c.g, c.b)).collect();
    assert!(colours.len() >= 2);
}

#[test]
fn an_unknown_language_still_comes_back_as_text() {
    let lines = highlight("hello\n", Some("not-a-language"));
    assert_eq!(lines[0].iter().map(|(_, t)| t.as_str()).collect::<String>().trim_end(), "hello");
}

#[test]
fn golden_markdown_slide() {
    let src = "# A heading\n\nA paragraph with **bold**, *italic* and <Text color=\"red\">red</Text> words.\n\n- First\n- Second\n\n| Name | Score |\n|------|-------|\n| Oslo | 3 |\n\n```rust\nfn main() {}\n```\n";
    let (slide, mut fonts) = lay_out(src);
    let layers: Vec<_> = slide.layers.iter().map(|l| render_layer(l, 1.0, &mut fonts)).collect();
    let mut target = tiny_skia::Pixmap::new(1920, 1080).unwrap();
    compose(&mut target, &layers);
    common::assert_golden("markdown", &target);
}

#[test]
fn every_layout_has_the_regions_of_the_table() {
    let places = |name: &str| -> Vec<(&str, f32, f32, f32, f32)> {
        layout_by_name(name).unwrap().regions.iter().map(|r| (r.name, r.rect.x, r.rect.y, r.rect.w, r.rect.h)).collect()
    };
    assert_eq!(places("title"), [("title", 160.0, 340.0, 1600.0, 220.0), ("body", 160.0, 580.0, 1600.0, 180.0)]);
    assert_eq!(places("content"), [("title", 100.0, 60.0, 1720.0, 140.0), ("body", 100.0, 220.0, 1720.0, 780.0)]);
    assert_eq!(places("two-columns"), [("title", 100.0, 60.0, 1720.0, 140.0), ("left", 100.0, 220.0, 840.0, 780.0), ("right", 980.0, 220.0, 840.0, 780.0)]);
    assert_eq!(places("section"), [("title", 160.0, 420.0, 1600.0, 240.0), ("body", 160.0, 680.0, 1600.0, 200.0)]);
    assert_eq!(places("blank"), [("body", 0.0, 0.0, 1920.0, 1080.0)]);
    assert_eq!(layout_by_name("two-columns").unwrap().main, "left");
    assert!(layout_by_name("fancy").is_none());
}

#[test]
fn a_region_with_nothing_in_it_has_no_layer() {
    let (slide, _) = lay_out("# Only a title\n");
    assert_eq!(slide.layers.len(), 2);
}

#[test]
fn a_layer_spans_its_first_to_its_last_block() {
    let src = "# T\n\nOne\n\nTwo\n";
    let (slide, _) = lay_out(src);
    assert_eq!(source_of(src, &slide.layers[2]), "One\n\nTwo");
}

#[test]
fn only_the_first_heading_is_the_title() {
    let src = "# First\n\n## Second\n";
    let (slide, _) = lay_out(src);
    assert_eq!(source_of(src, &slide.layers[1]), "# First");
    assert_eq!(source_of(src, &slide.layers[2]), "## Second");
}

#[test]
fn a_heading_after_a_region_marker_stays_in_that_region() {
    let src = "---\nlayout: two-columns\n---\n\n<Region name=\"right\" />\n\n# Over here\n";
    let (slide, _) = lay_out(src);
    assert_eq!(slide.layers.len(), 2);
    assert_eq!(slide.layers[1].rect.x, 980.0);
}

#[test]
fn an_unknown_region_falls_back_to_the_main_one_and_says_so() {
    let (slide, _) = lay_out("<Region name=\"nope\" />\n\nText\n");
    assert_eq!(slide.layers[1].rect.y, 220.0);
    assert!(slide.notices[0].0.contains("nope"));
}

#[test]
fn a_region_line_keeps_what_it_omits_and_what_it_cannot_read() {
    let (slide, _) = lay_out("---\nregion.title: w=500 x=oops y=NaN\n---\n\n# T\n");
    assert_eq!(slide.layers[1].rect, Rect { x: 100.0, y: 60.0, w: 500.0, h: 140.0 });
}

#[test]
fn region_values_are_clamped_to_sensible_limits() {
    let (slide, _) = lay_out("---\nregion.title: x=99999 w=99999999\n---\n\n# T\n");
    assert_eq!(slide.layers[1].rect.x, 7680.0);
    assert_eq!(slide.layers[1].rect.w, 3840.0);

    let (slide, _) = lay_out("---\nregion.title: x=-99999 y=-99999 h=-5 rotate=9000\n---\n\n# T\n");
    assert_eq!(slide.layers[1].rect, Rect { x: -3840.0, y: -3840.0, w: 1720.0, h: 0.0 });
    assert_eq!(slide.layers[1].rotate, 360.0);
}

#[test]
fn long_text_is_not_cut_off_at_the_region_edge() {
    let (slide, mut fonts) = lay_out(&format!("# {}\n", "Overflowing title words ".repeat(12)));
    let text_height = first_text(&slide.layers[1]).height;
    assert!(text_height > 140.0, "the heading has to overflow its region");
    let layer = render_layer(&slide.layers[1], 1.0, &mut fonts);
    assert_eq!(layer.y, 60);
    // The pixmap always had 1 spare row, so being taller than 140 alone would prove nothing.
    assert!(layer.pixmap.height() as f32 >= text_height);
}

#[test]
fn blocks_stack_from_the_layers_corner_with_a_gap() {
    let (slide, _) = lay_out("# T\n\nOne\n\nTwo\n\nThree\n");
    let boxes = text_boxes(&slide.layers[2]);
    assert_eq!((boxes[0].0, boxes[0].1), (0.0, 0.0));
    for pair in boxes.windows(2) {
        assert_eq!(pair[1].1, pair[0].1 + pair[0].2 + 24.0);
    }
}

#[test]
fn long_text_wraps_inside_its_column() {
    let (slide, _) = lay_out(&format!("---\nlayout: two-columns\n---\n\n{}\n", "word ".repeat(200)));
    let text = first_text(&slide.layers[1]);
    assert!(text.width <= 840.0);
    assert!(text.height > 50.0);
}

#[test]
fn list_text_sits_past_its_marker() {
    let (slide, _) = lay_out("- One\n- Two\n");
    let boxes = text_boxes(&slide.layers[1]);
    assert_eq!(boxes.len(), 4);
    assert_eq!((boxes[0].0, boxes[1].0), (0.0, 48.0));
    assert_eq!(boxes[0].1, boxes[1].1);
}

#[test]
fn two_digit_markers_do_not_touch_their_text() {
    let list: String = (1..=10).map(|n| format!("{n}. Item\n")).collect();
    let (slide, _) = lay_out(&list);
    let pieces: Vec<(f32, f32)> = slide.layers[1].items.iter().filter_map(|item| match item {
        DisplayItem::Text { text, x, .. } => Some((*x, text.width)),
        _ => None,
    }).collect();
    assert_eq!(pieces.len(), 20);
    let (marker, body) = (pieces[18], pieces[19]);
    assert!(body.0 >= marker.0 + marker.1 + 12.0 - 0.01, "the marker ends at {} and its text starts at {}", marker.0 + marker.1, body.0);
    assert_eq!(pieces[1].0, body.0, "every item in a list has the same indent");

    let (short, _) = lay_out("1. One\n2. Two\n");
    assert_eq!(text_boxes(&short.layers[1])[1].0, 48.0, "a single digit keeps the usual indent");
}

#[test]
fn a_nested_list_indents_again() {
    let (slide, _) = lay_out("- One\n  - Two\n");
    let boxes = text_boxes(&slide.layers[1]);
    assert_eq!(boxes.last().unwrap().0, 96.0);
}

#[test]
fn a_table_outlines_each_cell() {
    let (slide, _) = lay_out("| A | B |\n|---|---|\n| 1 | 2 |\n");
    let outlines = slide.layers[1].items.iter().filter(|i| matches!(i, DisplayItem::Stroke { width: 1.0, .. })).count();
    assert_eq!(outlines, 4);
}

/// The bounds and colour of each stroke in a layer, in drawing order.
fn strokes(layer: &LayerSpec) -> Vec<(tiny_skia::Rect, toolkit::Color)> {
    layer.items.iter().filter_map(|item| match item {
        DisplayItem::Stroke { path, color, width: 1.0 } => Some((path.bounds(), *color)),
        _ => None,
    }).collect()
}

const THREE_ROWS: &str = "| A | B |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n";

#[test]
fn rows_draws_a_line_under_each_row_but_the_last() {
    let (slide, _) = lay_out(&format!("---\ntable.lines: rows\n---\n\n{THREE_ROWS}"));
    let (grid, _) = lay_out(THREE_ROWS);
    let lines = strokes(&slide.layers[1]);
    assert!(!lines.is_empty());
    // Level lines only: none down the sides or between the columns.
    assert!(lines.iter().all(|(b, _)| b.top() == b.bottom() && b.right() > b.left()), "{lines:?}");
    let mut heights: Vec<f32> = lines.iter().map(|(b, _)| b.top()).collect();
    heights.dedup();
    assert_eq!(heights.len(), 2, "{lines:?}");
    // One under row 1 and one under row 2, and none under the last.
    let tops: Vec<f32> = text_boxes(&slide.layers[1]).iter().map(|(_, y, _)| *y).collect();
    let row_tops = [tops[0], tops[2], tops[4]];
    assert!(row_tops[0] < heights[0] && heights[0] < row_tops[1], "{heights:?} {row_tops:?}");
    assert!(row_tops[1] < heights[1] && heights[1] < row_tops[2], "{heights:?} {row_tops:?}");
    // Each spans the table, as the grid's outlines do.
    let grid_lines = strokes(&grid.layers[1]);
    let (left, right) = grid_lines.iter().fold((f32::MAX, f32::MIN), |(l, r), (b, _)| (l.min(b.left()), r.max(b.right())));
    for height in heights {
        let row: Vec<_> = lines.iter().filter(|(b, _)| b.top() == height).collect();
        let (l, r) = row.iter().fold((f32::MAX, f32::MIN), |(l, r), (b, _)| (l.min(b.left()), r.max(b.right())));
        assert!((l - left).abs() <= 1.0 && (r - right).abs() <= 1.0, "{l}..{r} against {left}..{right}");
    }
}

#[test]
fn none_draws_no_lines() {
    let (slide, _) = lay_out(&format!("---\ntable.lines: none\n---\n\n{THREE_ROWS}"));
    assert!(!slide.layers[1].items.iter().any(|item| matches!(item, DisplayItem::Stroke { .. })));
}

#[test]
fn the_lines_and_header_take_their_colours() {
    let (slide, _) = lay_out(&format!("---\ntable.line: #ff0000\ntable.header: muted\n---\n\n{THREE_ROWS}"));
    let layer = &slide.layers[1];
    let lines = strokes(layer);
    assert_eq!(lines.len(), 6);
    assert!(lines.iter().all(|(_, colour)| *colour == toolkit::Color::rgb(255, 0, 0)), "{lines:?}");
    let colour_of = |text: &ShapedText| {
        let colour = text.buffer.layout_runs().next().unwrap().glyphs[0].color_opt.unwrap();
        (colour.r(), colour.g(), colour.b())
    };
    let texts: Vec<&ShapedText> = layer.items.iter().filter_map(|item| match item {
        DisplayItem::Text { text, .. } => Some(text),
        _ => None,
    }).collect();
    let rgb = |colour: toolkit::Color| (colour.r, colour.g, colour.b);
    let muted = toolkit::Theme::default().colour("muted");
    assert_eq!(colour_of(texts[0]), rgb(muted));
    assert_eq!(colour_of(texts[1]), rgb(muted));
    assert_eq!(colour_of(texts[2]), rgb(toolkit::Theme::default().text));
    assert_eq!(colour_of(texts[5]), rgb(toolkit::Theme::default().text));
}

#[test]
fn an_unknown_table_lines_is_grid_and_said() {
    let (slide, _) = lay_out("---\ntable.lines: dotted\n---\n\n| A | B |\n|---|---|\n| 1 | 2 |\n");
    let outlines = slide.layers[1].items.iter().filter(|i| matches!(i, DisplayItem::Stroke { width: 1.0, .. })).count();
    assert_eq!(outlines, 4);
    let said: Vec<&str> = slide.notices.iter().map(|notice| notice.0.as_str()).collect();
    assert!(said.contains(&"table.lines can be grid, rows or none, not dotted, so it's grid."), "{said:?}");
}

#[test]
fn code_sits_on_its_panel_inside_the_padding() {
    let (slide, _) = lay_out("```\nlet a = 1;\n```\n");
    let layer = &slide.layers[1];
    assert!(matches!(layer.items[0], DisplayItem::Fill { .. }));
    let boxes = text_boxes(layer);
    assert_eq!((boxes[0].0, boxes[0].1), (24.0, 24.0));
}

#[test]
fn code_measured_inside_its_padding_wraps_the_way_it_is_drawn() {
    let long_line = "word ".repeat(100);
    let (slide, _) = lay_out(&format!("```\n{long_line}\n```\n\nAfter\n"));
    let boxes = text_boxes(&slide.layers[1]);
    assert_eq!(boxes[1].1, 24.0 + boxes[0].2 + 24.0 + 24.0);
}

#[test]
fn each_line_of_code_comes_back_on_its_own() {
    assert_eq!(highlight("a\n\nb", None).len(), 3);
}

#[test]
fn a_link_is_underlined_in_the_accent_colour() {
    let (slide, _) = lay_out("[site](https://example.test)\n");
    assert_eq!(first_text(&slide.layers[1]).underlines[0].3, toolkit::Theme::default().accent);
}

#[test]
fn a_colour_that_cannot_be_read_falls_back_to_the_text_colour() {
    let (slide, _) = lay_out("<Text color=\"nonsense\">words</Text> here\n");
    let text = first_text(&slide.layers[1]);
    let run = text.buffer.layout_runs().next().unwrap();
    let colour = run.glyphs[0].color_opt.unwrap();
    let expected = toolkit::Theme::default().text;
    assert_eq!((colour.r(), colour.g(), colour.b()), (expected.r, expected.g, expected.b));
}

#[test]
fn a_notice_is_only_given_once_per_slide() {
    let (slide, _) = lay_out("\u{4e2d}\n\n\u{4e2d}\n");
    assert_eq!(slide.notices.len(), 1);
}

#[test]
fn layouts_are_listed_in_order() {
    let names: Vec<&str> = layouts().iter().map(|layout| layout.name).collect();
    assert_eq!(names, ["title", "content", "two-columns", "section", "blank"]);
    for layout in layouts() {
        assert!(std::ptr::eq(layout_by_name(layout.name).unwrap(), layout));
    }
}

#[test]
fn the_engines_layouts_are_the_formats() {
    let engine = slides_engine::layouts();
    assert_eq!(engine.len(), slides_format::LAYOUT_NAMES.len());
    for (ours, theirs) in engine.iter().zip(slides_format::LAYOUT_NAMES.iter()) {
        assert_eq!(ours.name, theirs.name);
        assert_eq!(ours.main, theirs.main);
        let regions: Vec<&str> = ours.regions.iter().map(|region| region.name).collect();
        assert_eq!(regions, theirs.regions, "{}", ours.name);
    }
}

/// The runs of the paragraphs of a layer's text boxes, as they're exported.
fn native_runs(layer: &LayerSpec) -> Vec<NativeRun> {
    layer.native.iter().flat_map(|element| match &element.content {
        NativeContent::Text { paragraphs, .. } => paragraphs.iter().flat_map(|p| p.runs.clone()).collect(),
        _ => Vec::new(),
    }).collect()
}

/// The weight of the face each glyph of the layer's first text is drawn with.
fn glyph_weights(layer: &LayerSpec, fonts: &mut Fonts) -> Vec<u16> {
    let text = first_text(layer);
    text.buffer.layout_runs().flat_map(|run| run.glyphs.iter().map(|g| g.font_id).collect::<Vec<_>>())
        .map(|id| fonts.system.db().face(id).unwrap().weight.0).collect()
}

#[test]
fn a_text_tag_sets_weight_capitals_and_spacing() {
    for src in ["<Text weight=\"600\" caps=\"true\" spacing=\"0.1\">ab</Text>\n", "go <Text weight=\"600\" caps=\"true\" spacing=\"0.1\">ab</Text>\n"] {
        let (slide, mut fonts) = lay_out(src);
        let layer = &slide.layers[1];
        let runs = native_runs(layer);
        let run = runs.iter().find(|run| run.text == "ab").unwrap_or_else(|| panic!("{src}: {runs:?}"));
        assert_eq!((run.weight, run.caps, run.spacing), (600, true, 0.1), "{src}");
        let drawn: String = first_text(layer).buffer.lines.iter().map(|line| line.text()).collect();
        assert!(drawn.ends_with("AB"), "{src}: drawn {drawn}");
        assert_eq!(*glyph_weights(layer, &mut fonts).last().unwrap(), 600, "{src}");
        // What's drawn is the paragraph's own text, from its own place in the source.
        assert!(source_of(src, layer).contains(">ab<"), "{src}");
    }
}

#[test]
fn the_spacing_of_a_text_tag_widens_its_text() {
    let width = |src: &str| first_text(&lay_out(src).0.layers[1]).width;
    let plain = width("<Text caps=\"true\">ab</Text>\n");
    let spaced = width("<Text caps=\"true\" spacing=\"0.1\">ab</Text>\n");
    // Two glyphs at the body's size of 40, each 0.1 em wider, but the spacing after the last isn't measured.
    assert!((spaced - plain - 0.1 * 40.0).abs() <= 0.5, "{plain} to {spaced}");
}

#[test]
fn a_bold_span_inside_a_weighted_text_tag_is_700() {
    for src in ["<Text weight=\"500\">a **b**</Text>\n", "<Text weight=\"500\">\n\na **b**\n\n</Text>\n"] {
        let (slide, _) = lay_out(src);
        let runs: Vec<(String, u16)> = native_runs(&slide.layers[1]).into_iter().map(|run| (run.text, run.weight)).collect();
        assert_eq!(runs, [("a ".to_string(), 500), ("b".to_string(), 700)], "{src}");
    }
}

#[test]
fn a_heading_is_700_unless_its_text_says_otherwise() {
    let (slide, _) = lay_out("# T\n\n## Sub <Text weight=\"500\">lighter</Text>\n");
    let runs: Vec<(String, u16)> = native_runs(slide.layers.last().unwrap()).into_iter().map(|run| (run.text, run.weight)).collect();
    assert_eq!(runs, [("Sub ".to_string(), 700), ("lighter".to_string(), 500)]);
}

#[test]
fn a_text_tags_weight_and_spacing_are_held_to_the_toolkits_limits() {
    for (attrs, weight, spacing) in [("weight=\"50\" spacing=\"-3\"", 100, -0.5), ("weight=\"2000\" spacing=\"9\"", 900, 2.0), ("weight=\"x\" spacing=\"NaN\"", 400, 0.0)] {
        let (slide, _) = lay_out(&format!("<Text {attrs}>ab</Text>\n"));
        let run = native_runs(&slide.layers[1]).into_iter().next().unwrap();
        assert_eq!((run.weight, run.spacing), (weight, spacing), "{attrs}");
    }
}

#[test]
fn a_row_follows_the_align_of_its_column() {
    let (slide, _) = lay_out("---\nregion.body: align=center\n---\n\n# T\n\n<Aligned />\n");
    let layer = slide.layers.iter().find(|layer| layer.rect.h > 0.0 && !layer.is_title && layer.items.iter().any(|item| matches!(item, DisplayItem::Text { .. }))).unwrap();
    let (x, width) = layer.items.iter().find_map(|item| match item { DisplayItem::Text { text, x, .. } => Some((*x, text.width)), _ => None }).unwrap();
    assert!((x + width / 2.0 - layer.rect.w / 2.0).abs() <= 1.0, "text from {x} for {width} in {}", layer.rect.w);

    let (slide, _) = lay_out("# T\n\n<Aligned />\n");
    let layer = slide.layers.last().unwrap();
    let (x, _, _) = text_boxes(layer)[0];
    assert_eq!(x, 0.0, "a left region starts at its left");
}

#[test]
fn side_padding_widens_a_shape() {
    let (slide, _) = lay_out("# T\n\n<Wide />\n");
    let layer = slide.layers.last().unwrap();
    let text = first_text(layer);
    let rect = layer.items.iter().find_map(|item| match item { DisplayItem::Fill { path, .. } => Some(path.bounds()), _ => None }).unwrap();
    assert!((rect.width() - (text.width + 28.0)).abs() < 0.01, "{} around {}", rect.width(), text.width);
    assert!((rect.height() - (text.height + 12.0)).abs() < 0.01, "{} around {}", rect.height(), text.height);
}

#[test]
fn a_block_component_sees_the_regions_text() {
    let (slide, _) = lay_out("# T\n\n<Sees />\n");
    let layer = slide.layers.last().unwrap();
    assert_eq!(first_text(layer).buffer.lines[0].text(), "40 false");
}

#[test]
fn spaced_text_in_a_shrink_wrapped_box_stays_on_one_line() {
    let (slide, _) = lay_out("# T\n\n<Spaced />\n");
    let text = first_text(slide.layers.last().unwrap());
    assert_eq!(text.buffer.layout_runs().count(), 1, "the last letter wrapped");
    assert_eq!(text.buffer.lines[0].text(), "ABC");
}

#[test]
fn the_markers_of_a_component_in_a_line_are_never_drawn() {
    // An invisible separator takes each marker's place: no glyph, no width, and the same bytes.
    let drawn = |source: &str| {
        let (slide, _) = lay_out(source);
        let layer = slide.layers.iter().find(|layer| layer.items.iter().any(|item| matches!(item, DisplayItem::Text { .. }))).expect("a layer with text");
        let text = first_text(layer);
        let lines: Vec<String> = text.buffer.lines.iter().map(|line| line.text().to_string()).collect();
        let glyphs: Vec<(f32, f32)> = text.buffer.layout_runs().flat_map(|run| run.glyphs.iter().map(|glyph| (glyph.x, glyph.w)).collect::<Vec<_>>()).collect();
        (lines, glyphs, text.width, text.height)
    };
    let (lines, glyphs, width, height) = drawn("Uses <Chip>AGPL</Chip> here.\n");
    assert!(lines.iter().all(|line| !line.contains(['\u{FFF9}', '\u{FFFA}', '\u{FFFB}', '\u{FFFC}'])), "{lines:?}");
    let (_, plain_glyphs, plain_width, plain_height) = drawn("Uses AGPL here.\n");
    assert_eq!((width, height), (plain_width, plain_height));
    let positions = |glyphs: &[(f32, f32)]| glyphs.iter().filter(|(_, w)| *w > 0.0).copied().collect::<Vec<_>>();
    assert_eq!(positions(&glyphs), positions(&plain_glyphs));
    let (lines, ..) = drawn("a <Icon name=\"star\" /> b\n");
    assert!(lines.iter().all(|line| !line.contains('\u{FFFC}')), "{lines:?}");
}

/// Per drawn line, the visible glyphs' `(x, width)`, of the first text of a slide made of `source`.
fn wrapped(source: &str) -> Vec<Vec<(f32, f32)>> {
    let (slide, _) = lay_out(source);
    let layer = slide.layers.iter().find(|layer| layer.items.iter().any(|item| matches!(item, DisplayItem::Text { .. }))).expect("a layer with text");
    first_text(layer).buffer.layout_runs().map(|run| run.glyphs.iter().filter(|glyph| glyph.w > 0.0).map(|glyph| (glyph.x, glyph.w)).collect()).collect()
}

#[test]
fn a_component_in_a_line_does_not_change_where_the_line_wraps() {
    let words: Vec<&str> = "Uses AGPL licensed parts of the tool in every release that ships, including the older ones people still run".split(' ').collect();
    // A narrow box, so that the paragraph wraps in several places.
    let boxed = |text: &str| format!("<Box x=\"100\" y=\"100\" w=\"420\">\n\n{text}\n\n</Box>\n");
    let plain = wrapped(&boxed(&words.join(" ")));
    assert!(plain.len() >= 4, "the box is narrow enough to wrap: {}", plain.len());
    for at in 0..words.len() {
        // The element around one word, around two, empty between two, and inside a word.
        let mut variants = Vec::new();
        let mut around = words.clone();
        let wrapped_word = format!("<Chip>{}</Chip>", words[at]);
        around[at] = &wrapped_word;
        variants.push(around.join(" "));
        if at + 1 < words.len() {
            let two = format!("<Chip>{} {}</Chip>", words[at], words[at + 1]);
            let mut around = words.clone();
            around[at] = &two;
            around.remove(at + 1);
            variants.push(around.join(" "));
        }
        let mut around = words.clone();
        // One that has no words and isn't drawn, as there's no such component.
        let empty = format!("{}<Nobody />", words[at]);
        around[at] = &empty;
        variants.push(around.join(" "));
        let split = words[at].len() / 2;
        let mut around = words.clone();
        let inside = format!("<Chip>{}</Chip>{}", &words[at][..split], &words[at][split..]);
        around[at] = &inside;
        variants.push(around.join(" "));
        for variant in variants {
            let (same, with_elements) = (plain.clone(), wrapped(&boxed(&variant)));
            // The same words give the same lines, the same widths and the same places.
            let counts = |lines: &[Vec<(f32, f32)>]| lines.iter().map(Vec::len).collect::<Vec<_>>();
            assert_eq!(counts(&with_elements), counts(&same), "{variant}");
            assert_eq!(with_elements, same, "{variant}");
        }
    }
}

/// The body's layer of a slide with text in its body.
fn body_layer(slide: &LaidOutSlide) -> &LayerSpec {
    slide.layers.iter().rev().find(|layer| layer.items.iter().any(|item| matches!(item, DisplayItem::Text { .. }))).expect("a layer with text")
}

#[test]
fn a_chip_at_the_end_of_a_line_keeps_its_width() {
    // Last on its line, the text is measured to its right edge.
    let (slide, _) = lay_out("# T\n\nUses <Pill>AGPL</Pill>\n");
    let chip = slide.inline_elements()[0].rect;
    let layer = body_layer(&slide);
    let text = first_text(layer);
    assert!((layer.rect.x + text.width - (chip.x + chip.w)).abs() < 0.01, "measured {} for a chip ending at {}", layer.rect.x + text.width, chip.x + chip.w);

    // Last in a box that hugs its text, it stays on the line, and the box holds it.
    let (slide, _) = lay_out("# T\n\n<Hug>\n\nUses <Pill>AGPL</Pill>\n\n</Hug>\n");
    let chip = slide.inline_elements()[0].rect;
    let layer = body_layer(&slide);
    let paragraph = layer.items.iter().find_map(|item| match item {
        DisplayItem::Text { text, .. } if text.buffer.lines[0].text().starts_with("Uses") => Some(text),
        _ => None,
    }).unwrap();
    assert_eq!(paragraph.buffer.layout_runs().count(), 1, "the chip wrapped");
    let hug = layer.items.iter().find_map(|item| match item { DisplayItem::Fill { path, color } if *color == toolkit::Color::rgb(255, 0, 0) => Some(path.bounds()), _ => None }).unwrap();
    assert!((layer.rect.x + hug.right() - (chip.x + chip.w)).abs() < 0.01, "the box ends at {} for a chip ending at {}", layer.rect.x + hug.right(), chip.x + chip.w);
}

#[test]
fn a_paragraph_with_an_element_wraps_where_one_with_a_word_as_wide_would() {
    let words: Vec<&str> = "Uses AGPL licensed parts of the tool in every release that ships, including the older ones people still run".split(' ').collect();
    let boxed = |text: &str| format!("<Box x=\"100\" y=\"100\" w=\"420\">\n\n{text}\n\n</Box>\n");
    let mut fonts = Fonts::bundled_only();
    let run = |text: &str| TextRun { text: text.into(), size: 40.0, weight: 400, italic: false, underline: false, color: toolkit::Color::rgb(0, 0, 0), family: "Inter".into(), caps: false, spacing: 0.0 };
    let lines = |source: &str| {
        let (slide, _) = lay_out(source);
        first_text(body_layer(&slide)).buffer.layout_runs().map(|run| run.line_w).collect::<Vec<f32>>()
    };
    let plain = lines(&boxed(&words.join(" ")));
    assert!(plain.len() >= 4, "the box is narrow enough to wrap: {}", plain.len());
    for at in 0..words.len() {
        let width = shape_text(&mut fonts, &[run(words[at])], None, Align::Left).width;
        let mut with_bar = words.clone();
        let bar = format!("<Bar width=\"{width}\" />");
        with_bar[at] = &bar;
        let with_bar = lines(&boxed(&with_bar.join(" ")));
        assert_eq!(with_bar.len(), plain.len(), "{} as a bar: {with_bar:?} against {plain:?}", words[at]);
        for (a, b) in with_bar.iter().zip(&plain) {
            assert!((a - b).abs() < 0.01, "{} as a bar: {with_bar:?} against {plain:?}", words[at]);
        }
    }
}

/// A slide of two columns whose `left` region has the settings `line`.
fn sized_left(line: &str, body: &str) -> String {
    format!("---\nlayout: two-columns\nregion.left: {line}\n---\n# T\n\n<Region name=\"left\" />\n\n{body}\n")
}

/// The sizes of every native run of the layer whose text starts with `first`.
fn run_sizes(source: &str, first: &str) -> Vec<f32> {
    let (slide, _) = lay_out(source);
    let layer = slide.layers.iter().find(|layer| layer.source.as_ref().is_some_and(|range| source[range.clone()].starts_with(first))).expect("a layer");
    let cells = layer.native.iter().flat_map(|element| match &element.content {
        NativeContent::Table { rows, .. } => rows.iter().flatten().flatten().flat_map(|p| p.runs.clone()).collect(),
        _ => Vec::new(),
    });
    native_runs(layer).into_iter().chain(cells).map(|run| run.size).collect()
}

#[test]
fn a_regions_size_sets_its_table() {
    let source = sized_left("size=24", "| A | B |\n|---|---|\n| 1 | 2 |");
    let sizes = run_sizes(&source, "| A");
    assert_eq!(sizes.len(), 4);
    assert!(sizes.iter().all(|size| *size == 24.0), "{sizes:?}");
}

#[test]
fn a_regions_size_sets_its_words_and_headings() {
    let body = "words here\n\n## Sub";
    let at = |line: &str| run_sizes(&sized_left(line, body), "words");
    let (plain, sized) = (at("click=1"), at("size=24"));
    assert_eq!(plain, [40.0, 48.0]);
    assert_eq!(sized[0], 24.0);
    assert!((sized[1] / sized[0] - 48.0 / 40.0).abs() < 1e-4, "{sized:?}");
}

#[test]
fn a_bad_region_size_is_said() {
    for word in ["0", "-3", "abc", "600"] {
        let source = sized_left(&format!("size={word}"), "words");
        assert_eq!(run_sizes(&source, "words"), [40.0], "size={word}");
        let (slide, _) = lay_out(&source);
        assert_eq!(slide.notices.len(), 1, "size={word}: {:?}", slide.notices);
        assert_eq!(slide.notices[0].0, format!("size={word} isn't a text size; it needs a number from 1 to 512."));
    }
}

#[test]
fn a_fractional_region_size_is_fine() {
    let source = sized_left("size=12.5", "words");
    assert_eq!(run_sizes(&source, "words"), [12.5]);
    let (slide, _) = lay_out(&source);
    assert!(slide.notices.is_empty(), "{:?}", slide.notices);
}

#[test]
fn the_title_regions_size_can_be_set() {
    let source = "---\nregion.title: size=48\n---\n# Big\n";
    assert_eq!(run_sizes(source, "# Big"), [48.0]);
}

const LONG_TITLE: &str = "What the rebuild found and what we did about it when the talk grew a good deal longer than before";

/// The notices a slide in `layout` with `title` as its heading and `body` under it has.
fn notices_of(layout: &str, title: &str, body: &str) -> Vec<String> {
    let (slide, _) = lay_out(&format!("---\nlayout: {layout}\n---\n# {title}\n\n{body}\n"));
    slide.notices.into_iter().map(|notice| notice.0).collect()
}

#[test]
fn a_two_line_title_is_not_reported() {
    for layout in ["content", "two-columns", "title"] {
        let title = if layout == "title" { "What the rebuild found and what we did about it" } else { LONG_TITLE };
        assert_eq!(notices_of(layout, title, "A line under it"), Vec::<String>::new(), "{layout}");
    }
}

#[test]
fn a_title_that_runs_into_the_body_is_reported() {
    let long = format!("{LONG_TITLE} {LONG_TITLE} {LONG_TITLE}");
    for layout in ["content", "two-columns", "title"] {
        let notices = notices_of(layout, &long, "A line under it");
        assert!(notices.iter().any(|notice| notice.starts_with("The text in region title runs ")), "{layout}: {notices:?}");
    }
}

#[test]
fn body_text_past_the_slide_bottom_is_reported() {
    let many = (1..=30).map(|n| format!("Line {n}")).collect::<Vec<_>>().join("\n\n");
    let notices = notices_of("content", "Short", &many);
    assert!(notices.iter().any(|notice| notice.starts_with("The text in region body runs ")), "{notices:?}");
}

#[test]
fn text_with_room_under_its_box_is_not_reported() {
    let notices = notices_of("content", "Short", "One\n\nTwo\n\nThree");
    assert!(notices.is_empty(), "{notices:?}");
}

const FIVE_PARAGRAPHS: &str = "One one one\n\nTwo two two\n\nThree three three\n\nFour four four\n\nFive five five";

/// How far down the text of the layer that starts with `first` goes, from its top.
fn drawn_height(source: &str, first: &str) -> f32 {
    let (slide, _) = lay_out(source);
    let layer = slide.layers.iter().find(|layer| layer.source.as_ref().is_some_and(|range| source[range.clone()].starts_with(first))).expect("a layer");
    text_boxes(layer).iter().map(|(_, y, height)| y + height).fold(0.0, f32::max)
}

#[test]
fn a_region_that_runs_over_is_reported() {
    let drawn = drawn_height(&sized_left("h=2000", FIVE_PARAGRAPHS), "One");
    let (slide, _) = lay_out(&sized_left("y=900 h=100", FIVE_PARAGRAPHS));
    let n = (drawn - 180.0).round();
    assert!(n > 1.0, "{drawn}");
    assert_eq!(slide.notices.len(), 1, "{:?}", slide.notices);
    assert_eq!(slide.notices[0].0, format!("The text in region left runs {n} units past its height."));
}

#[test]
fn a_region_that_fits_says_nothing() {
    let (slide, _) = lay_out(&sized_left("y=900 h=100", "One short line"));
    assert!(slide.notices.is_empty(), "{:?}", slide.notices);
}

#[test]
fn a_region_within_a_unit_says_nothing() {
    let drawn = drawn_height(&sized_left("h=2000", FIVE_PARAGRAPHS), "One");
    let (slide, _) = lay_out(&sized_left(&format!("y={} h=10", 1080.0 - drawn + 0.5), FIVE_PARAGRAPHS));
    assert!(slide.notices.is_empty(), "{:?}", slide.notices);
}

#[test]
fn a_click_each_region_that_runs_over_is_reported() {
    // The pieces are drawn on their own, so the region's drawn height is the last one's bottom.
    let (tall, _) = lay_out(&sized_left("h=2000 click=each", FIVE_PARAGRAPHS));
    let pieces: Vec<&LayerSpec> = tall.layers.iter().filter(|layer| layer.click.is_some()).collect();
    let top = pieces.iter().map(|layer| layer.rect.y).fold(f32::MAX, f32::min);
    let drawn = pieces.iter().map(|layer| layer.rect.y + layer.rect.h).fold(0.0, f32::max) - top;
    let (slide, _) = lay_out(&sized_left("y=900 h=100 click=each", FIVE_PARAGRAPHS));
    let n = (drawn - 180.0).round();
    assert!(n > 1.0, "{drawn}");
    assert_eq!(slide.notices.len(), 1, "{:?}", slide.notices);
    assert_eq!(slide.notices[0].0, format!("The text in region left runs {n} units past its height."));
}
