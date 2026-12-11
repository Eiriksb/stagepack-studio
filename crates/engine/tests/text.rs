use slides_engine::*;
use toolkit::Color;

fn run(text: &str) -> TextRun {
    TextRun { text: text.into(), size: 48.0, weight: 400, italic: false, underline: false, color: Color { r: 0, g: 0, b: 0, a: 255 }, family: "Inter".into(), caps: false, spacing: 0.0 }
}

fn sized(text: &str, size: f32) -> TextRun {
    TextRun { size, ..run(text) }
}

/// How many pixels the text covers when drawn into a small target.
fn painted(text: &ShapedText, fonts: &mut Fonts) -> usize {
    let mut target = tiny_skia::Pixmap::new(400, 200).unwrap();
    draw_text(&mut target.as_mut(), text, fonts, tiny_skia::Transform::from_translate(10.0, 10.0));
    target.pixels().iter().filter(|p| p.alpha() > 0).count()
}

#[test]
fn size_zero_is_treated_as_the_minimum() {
    let mut fonts = Fonts::bundled_only();
    let zero = shape_text(&mut fonts, &[sized("hi", 0.0)], None, Align::Left);
    let one = shape_text(&mut fonts, &[sized("hi", 1.0)], None, Align::Left);
    assert!(zero.height <= one.height + 1.0, "height is {}", zero.height);
    let (zero_painted, one_painted) = (painted(&zero, &mut fonts), painted(&one, &mut fonts));
    assert!(zero_painted <= one_painted, "painted {zero_painted} pixels, against {one_painted} at size 1");
}

#[test]
fn a_size_that_is_not_finite_becomes_the_minimum() {
    let mut fonts = Fonts::bundled_only();
    let one = shape_text(&mut fonts, &[sized("hi", 1.0)], None, Align::Left);
    for size in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let odd = shape_text(&mut fonts, &[sized("hi", size)], None, Align::Left);
        assert!(odd.height <= one.height + 1.0, "height is {} for size {size}", odd.height);
        assert!(painted(&odd, &mut fonts) <= painted(&one, &mut fonts));
    }
}

#[test]
fn huge_sizes_are_limited() {
    let mut fonts = Fonts::bundled_only();
    for text in ["hi", "😀"] {
        let huge = shape_text(&mut fonts, &[sized(text, 100000.0)], None, Align::Left);
        let limit = shape_text(&mut fonts, &[sized(text, 512.0)], None, Align::Left);
        assert!(huge.height <= limit.height, "height is {} for {text}", huge.height);
        painted(&huge, &mut fonts);
    }
}

#[test]
fn latin_and_emoji_need_no_notice() {
    let mut fonts = Fonts::bundled_only();
    assert!(shape_text(&mut fonts, &[run("blåbær 🎉 Ж")], None, Align::Left).notices.is_empty());
}

#[test]
fn emoji_are_drawn_in_the_bundled_colour_font_before_any_of_this_computers() {
    // A computer's own fonts, such as DejaVu Sans, may have some emoji in one colour.
    let mut fonts = Fonts::with_system_fallback();
    for text in ["😀", "a 🎉 b", "👍🏽", "❤️", "🇳🇴"] {
        let notices = shape_text(&mut fonts, &[run(text)], None, Align::Left).notices;
        assert!(notices.is_empty(), "{text}: {notices:?}");
    }
}

#[test]
fn characters_nothing_covers_raise_a_notice() {
    let mut fonts = Fonts::bundled_only();
    assert!(shape_text(&mut fonts, &[run("日本語")], None, Align::Left).notices[0].0.contains("日"));
}

#[test]
fn wrapping_respects_the_width() {
    let mut fonts = Fonts::bundled_only();
    let long = run("word ".repeat(40).trim());
    let wrapped = shape_text(&mut fonts, std::slice::from_ref(&long), Some(400.0), Align::Left);
    let single = shape_text(&mut fonts, &[long], None, Align::Left);
    assert!(wrapped.height > single.height * 2.0);
    assert!(wrapped.width <= 400.0);
}

#[test]
fn drawing_twice_gives_the_same_pixels() {
    let mut fonts = Fonts::bundled_only();
    let text = shape_text(&mut fonts, &[run("Same 🎉")], None, Align::Left);
    let mut a = tiny_skia::Pixmap::new(400, 100).unwrap();
    let mut b = tiny_skia::Pixmap::new(400, 100).unwrap();
    draw_text(&mut a.as_mut(), &text, &mut fonts, tiny_skia::Transform::identity());
    draw_text(&mut b.as_mut(), &text, &mut fonts, tiny_skia::Transform::identity());
    assert_eq!(a.data(), b.data());
    assert!(a.pixels().iter().any(|p| p.alpha() > 0));
}

#[test]
fn an_underlined_run_gets_one_underline_per_line() {
    let mut fonts = Fonts::bundled_only();
    let mut under = run("word ".repeat(40).trim());
    under.underline = true;
    let shaped = shape_text(&mut fonts, &[run("plain "), under], Some(400.0), Align::Left);
    let lines = shaped.buffer.layout_runs().count();
    assert!(lines > 2);
    assert_eq!(shaped.underlines.len(), lines);
    assert!(shaped.underlines.iter().all(|u| u.2 > 0.0));
}

/// The weight and style of the face the first glyph of `text` is drawn with, and its family.
fn face_of(fonts: &mut Fonts, text: &ShapedText) -> (u16, bool, String) {
    let id = text.buffer.layout_runs().next().expect("a line").glyphs[0].font_id;
    let face = fonts.system.db().face(id).expect("a face of the fonts");
    (face.weight.0, face.style != cosmic_text::fontdb::Style::Normal, face.families[0].0.clone())
}

#[test]
fn a_weight_is_drawn_with_the_nearest_bundled_inter() {
    let mut fonts = Fonts::bundled_only();
    for (asked, drawn) in [(100, 400), (450, 400), (451, 500), (500, 500), (550, 500), (600, 600), (650, 600), (651, 700), (900, 700)] {
        let text = shape_text(&mut fonts, &[TextRun { weight: asked, ..run("ab") }], None, Align::Left);
        assert_eq!(face_of(&mut fonts, &text), (drawn, false, "Inter".to_string()), "weight {asked}");
    }
}

#[test]
fn an_italic_weight_takes_the_nearest_italic_face() {
    let mut fonts = Fonts::bundled_only();
    for (asked, drawn) in [(400, 400), (500, 400), (600, 700), (700, 700)] {
        let text = shape_text(&mut fonts, &[TextRun { weight: asked, italic: true, ..run("ab") }], None, Align::Left);
        assert_eq!(face_of(&mut fonts, &text), (drawn, true, "Inter".to_string()), "italic weight {asked}");
    }
}

#[test]
fn spacing_widens_each_advance_by_its_em() {
    let mut fonts = Fonts::bundled_only();
    let plain = shape_text(&mut fonts, &[sized("abc", 40.0)], None, Align::Left).width;
    let spaced = shape_text(&mut fonts, &[TextRun { spacing: 0.25, ..sized("abc", 40.0) }], None, Align::Left).width;
    // The spacing is after every glyph but the last: two of the three here.
    assert!(spaced - plain >= 2.0 * 10.0, "{plain} to {spaced}");
    assert!((spaced - plain - 2.0 * 0.25 * 40.0).abs() <= 0.5, "{plain} to {spaced}");
}

#[test]
fn capitals_keep_one_character_for_one() {
    let written = "straße ﬁle ıi";
    let drawn = drawn_caps(written);
    assert_eq!(drawn, "STRAßE ﬁLE II");
    assert_eq!(drawn.chars().count(), written.chars().count());
}

#[test]
fn capitals_are_drawn_from_text_written_in_small_letters() {
    let mut fonts = Fonts::bundled_only();
    let text = shape_text(&mut fonts, &[TextRun { caps: true, ..run("ab") }, run("cd")], None, Align::Left);
    assert_eq!(text.buffer.lines[0].text(), "ABcd");
    let capitals = shape_text(&mut fonts, &[run("ABcd")], None, Align::Left);
    assert!((text.width - capitals.width).abs() < 0.01, "{} against {}", text.width, capitals.width);
}

#[test]
fn the_last_letters_spacing_is_not_measured() {
    let mut fonts = Fonts::bundled_only();
    let plain = shape_text(&mut fonts, &[sized("AB", 20.0)], None, Align::Left).width;
    let spaced = shape_text(&mut fonts, &[TextRun { spacing: 0.5, ..sized("AB", 20.0) }], None, Align::Left).width;
    // Spacing of 0.5 em at size 20 is 10 after each letter but the last.
    assert!((spaced - (plain + 10.0)).abs() < 0.01, "{plain} to {spaced}");
}

/// The words drawn in the native text of slide `index`'s last layer, with each run's size and colour.
fn footer_runs(source: &str, index: usize) -> Vec<(String, f32, Color)> {
    let mut deck = Deck::open(Box::new(NoFiles), Fonts::bundled_only(), source.to_string());
    let specs = deck.specs(index).to_vec();
    let Some(layer) = specs.last().filter(|layer| layer.source.is_none() && layer.rect.y == 1024.0) else { return Vec::new() };
    assert_eq!((layer.rect.x, layer.rect.w, layer.rect.h), (96.0, 1728.0, 32.0));
    layer
        .native
        .iter()
        .flat_map(|element| match &element.content {
            NativeContent::Text { paragraphs, .. } => paragraphs.iter().flat_map(|p| p.runs.iter().map(|r| (r.text.clone(), r.size, r.color))).collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect()
}

struct NoFiles;
impl TalkFiles for NoFiles { fn read(&self, _: &str) -> Option<Vec<u8>> { None } }

fn words(runs: &[(String, f32, Color)]) -> Vec<&str> { runs.iter().map(|(text, _, _)| text.as_str()).collect() }

#[test]
fn the_footer_says_the_name_and_the_page() {
    let talk = "---\nfooter: Example talk\n---\n# One\n\n---\n\n# Two\n\n---\n\n# Three\n";
    assert_eq!(words(&footer_runs(talk, 1)), ["Example talk", "2 / 3"]);
    let hidden = "---\nfooter: Example talk\nfooter.hidden: true\n---\n# One\n\n---\n\n# Two\n";
    assert!(footer_runs(hidden, 0).is_empty());
    assert_eq!(words(&footer_runs(hidden, 1)), ["Example talk", "2 / 2"]);
    assert!(footer_runs("# One\n\n---\n\n# Two\n", 0).is_empty());
}

#[test]
fn a_hidden_slide_is_not_counted() {
    let talk = "---\nfooter: Example talk\n---\n# One\n\n---\nhidden: true\n---\n\n# Two\n\n---\n\n# Three\n\n---\n\n# Four\n";
    assert_eq!(words(&footer_runs(talk, 2)), ["Example talk", "2 / 3"]);
    assert_eq!(words(&footer_runs(talk, 1)), ["Example talk"]);
    assert_eq!(words(&footer_runs(talk, 3)), ["Example talk", "3 / 3"]);
}

#[test]
fn every_slide_hidden_still_numbers_the_pages() {
    let talk = "---\nfooter: Example talk\nhidden: true\n---\n# One\n\n---\nhidden: true\n---\n\n# Two\n";
    assert_eq!(words(&footer_runs(talk, 0)), ["Example talk", "1 / 2"]);
    assert_eq!(words(&footer_runs(talk, 1)), ["Example talk", "2 / 2"]);
}

#[test]
fn the_footer_is_faint_or_muted() {
    let plain = footer_runs("---\nfooter: Example talk\n---\n# One\n", 0);
    let muted = toolkit::Theme::default().colour("muted");
    assert!(plain.iter().all(|(_, size, color)| *size == 20.0 && *color == muted), "{plain:?}");
    let faint = footer_runs("---\nfooter: Example talk\ncolor.faint: #123456\n---\n# One\n", 0);
    assert!(!faint.is_empty() && faint.iter().all(|(_, size, color)| *size == 20.0 && *color == Color::rgb(0x12, 0x34, 0x56)), "{faint:?}");
}
