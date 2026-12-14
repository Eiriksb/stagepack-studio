//! Export to Slidev: each part of a talk as Slidev's Markdown, compared with an expected file
//! in `tests/export/`. `UPDATE_EXPECTED=1` writes the expected files afresh, to be read
//! through before they're kept.

use std::path::{Path, PathBuf};

use addon_abi::{decode, encode, Bundle, Notice, NoticeKind, Report, ARGS, ERROR, MANIFEST, OP, REPORT};
use slidev_addon::{export, info_json, is_code_name, run, ExportArgs};

fn file(name: &str, data: &[u8]) -> (String, Vec<u8>) {
    (name.to_string(), data.to_vec())
}

fn args() -> ExportArgs {
    ExportArgs { title: "A made-up talk".into() }
}

fn export_with(source: &str, mut files: Bundle) -> (Bundle, Report) {
    files.insert(0, file("slides.md", source.as_bytes()));
    export(&args(), &files).expect("the export finishes")
}

fn slides_md(bundle: &Bundle) -> String {
    let (_, data) = bundle.iter().find(|(name, _)| name == "slides.md").expect("the export has slides.md");
    String::from_utf8(data.clone()).unwrap()
}

fn expected_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/export").join(format!("{name}.md"))
}

/// Holds `actual` to `tests/export/<name>.md`.
fn assert_expected(name: &str, actual: &str) {
    let path = expected_path(name);
    if std::env::var_os("UPDATE_EXPECTED").is_some() {
        std::fs::write(&path, actual).unwrap();
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{} is missing", path.display()));
    assert_eq!(actual, expected, "the export differs from {}", path.display());
}

fn the_slide(source: &str, files: Bundle, name: &str) -> Report {
    let (bundle, report) = export_with(source, files);
    assert_expected(name, &slides_md(&bundle));
    report
}

fn notice(slide: usize, kind: NoticeKind, text: &str) -> Notice {
    Notice { slide: Some(slide), kind, text: text.to_string() }
}

/// A baked index entry, as the app writes it.
fn baked(slide: usize, n: usize, tag: &str, (x, y, w, h): (f32, f32, f32, f32), steps: &[u32], animated: bool) -> serde_json::Value {
    serde_json::json!({ "slide": slide, "n": n, "tag": tag, "x": x, "y": y, "w": w, "h": h, "rotate": 0.0, "steps": steps, "animated": animated })
}

fn index(entries: &[serde_json::Value]) -> (String, Vec<u8>) {
    file("baked/index.json", serde_json::to_vec(entries).unwrap().as_slice())
}

const PNG: &[u8] = b"\x89PNG a picture";

#[test]
fn each_layout_maps() {
    let source = "---\nlayout: title\n---\n\n# A title\n\nA subtitle\n\n---\nlayout: content\n---\n\n# Content\n\nA body.\n\n---\nlayout: two-columns\n---\n\n# Two\n\nLeft words.\n\n<Region name=\"right\" />\n\nRight words.\n\n---\nlayout: section\n---\n\n# A section\n\n---\nlayout: blank\n---\n\nNothing but this.\n\n---\nlayout: nowhere\n---\n\n# Unknown\n";
    let report = the_slide(source, Vec::new(), "each_layout_maps");
    assert_eq!(report.notices, vec![notice(6, NoticeKind::Approximation, "There is no layout called nowhere, so this slide uses content.")]);
}

#[test]
fn a_moved_region_is_a_positioned_div() {
    let source = "---\nlayout: content\nregion.title: y=20\nregion.body: x=200 y=300 w=800 h=400 rotate=5\n---\n\n# Moved\n\nText in the moved body.\n";
    let report = the_slide(source, Vec::new(), "a_moved_region_is_a_positioned_div");
    assert!(report.notices.is_empty(), "{report:?}");
}

#[test]
fn a_back_tag_is_written_under_the_regions() {
    let source = "# Over the box\n\n<Box x=\"0\" y=\"0\" w=\"1920\" h=\"1080\" fill=\"#336699\" layer=\"back\" />\n";
    let (bundle, report) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    let tag = markdown.find("<div style=\"position:absolute;left:0px;top:0px;width:1920px;height:1080px").expect("the box is written");
    let heading = markdown.find("# Over the box").expect("the heading is written");
    assert!(tag < heading, "{markdown}");
    // A positioned element is painted over text that isn't, so the heading is positioned too,
    // and painted after the box, in the order written.
    let wrapper = markdown[tag..heading].rfind("<div style=\"position:relative\">").expect("the heading is in a positioned div") + tag;
    assert!(markdown[wrapper..heading].trim_start_matches("<div style=\"position:relative\">").trim().is_empty(), "{markdown}");
    assert!(report.notices.is_empty(), "{report:?}");
}

#[test]
fn boxes_text_and_shapes() {
    let mut source = String::from("---\nlayout: blank\n---\n\n");
    source += "<Box x=\"100\" y=\"100\" w=\"600\" h=\"300\" fill=\"#dbeafe\" outline=\"#1d4ed8\" outline-width=\"3\" radius=\"24\">\n\nIn a box, <Text color=\"red\" size=\"48\" bold>loud</Text> and <Text underline>marked</Text>, **bold**, *italic* and `code`.\n\n</Box>\n\n";
    source += "<Box padding=\"8\">\n\nA box in the text.\n\n</Box>\n\n";
    source += "<Text x=\"800\" y=\"100\" color=\"#16a34a\" italic>\n\nGreen words.\n\n</Text>\n\n";
    for (i, kind) in ["rect", "rounded", "ellipse", "line", "arrow", "callout"].iter().enumerate() {
        source += &format!("<Shape kind=\"{kind}\" x=\"{}\" y=\"600\" w=\"260\" h=\"180\" fill=\"orange\" outline=\"black\" outline-width=\"4\" />\n\n", 60 + i * 300);
    }
    source += "<Shape kind=\"arrow\" x=\"100\" y=\"900\" w=\"400\" h=\"0\" />\n\n<Shape kind=\"callout\" x=\"600\" y=\"850\" w=\"400\" h=\"200\" fill=\"white\">\n\nHello\n\n</Shape>\n";
    let report = the_slide(&source, Vec::new(), "boxes_text_and_shapes");
    assert!(report.notices.is_empty(), "{report:?}");
}

#[test]
fn a_box_carries_its_words_size_and_colour() {
    let source = "---\nlayout: blank\n---\n\n<Box x=\"100\" y=\"100\" w=\"600\" h=\"100\" size=\"24\" color=\"#ff0000\">\n\nCaption\n\n</Box>\n\n<Box x=\"100\" y=\"300\" w=\"600\" h=\"100\" size=\"0\" color=\"muted\">\n\nOther\n\n</Box>\n";
    let (bundle, report) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    let caption = markdown.lines().find(|line| line.contains("<div") && line.contains("left:100px") && line.contains("top:100px")).expect("the first box");
    assert!(caption.contains("color:#ff0000") && caption.contains("font-size:24px"), "{markdown}");
    let other = markdown.lines().find(|line| line.contains("top:300px")).expect("the second box");
    assert!(other.contains("color:#") && !other.contains("font-size"), "{markdown}");
    assert!(report.notices.is_empty(), "{report:?}");
}

#[test]
fn pictures_are_copied_to_public() {
    let source = "# Pictures\n\n![A pool](assets/pool.png)\n\n<Picture src=\"assets/photos/crab.jpg\" x=\"1000\" y=\"300\" w=\"480\" />\n\n<Picture src=\"assets/missing.png\" />\n\n<Video src=\"assets/waves.mp4\" x=\"100\" y=\"600\" w=\"640\" h=\"360\" loop />\n";
    let files = vec![file("assets/pool.png", PNG), file("assets/photos/crab.jpg", b"jpeg"), file("assets/waves.mp4", b"mp4"), file("assets/unused.png", PNG)];
    let (bundle, report) = export_with(source, files);
    assert_expected("pictures_are_copied_to_public", &slides_md(&bundle));
    let names: Vec<&str> = bundle.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["slides.md", MANIFEST, "public/pool.png", "public/photos/crab.jpg", "public/waves.mp4"]);
    assert_eq!(bundle[2].1, PNG);
    // A video the app drew no still for plays from its own first picture.
    assert_eq!(report.notices, vec![notice(1, NoticeKind::LeftOut, "The picture assets/missing.png isn't in the talk, so it was left out.")]);
}

#[test]
fn a_picture_named_by_a_relative_path_is_found_as_the_app_names_it() {
    // The app gives each file under the name `normalise` gives it, as the engine reads it.
    let source = "# Pictures\n\n![Here](./photo.png)\n\n![There](assets/x/../a.png)\n\n<Picture src=\"./assets//b.png\" />\n\n![Again](photo.png)\n";
    let files = vec![file("photo.png", PNG), file("assets/a.png", b"a"), file("assets/b.png", b"b")];
    let (bundle, report) = export_with(source, files);
    assert!(report.notices.is_empty(), "{report:?}");
    let names: Vec<&str> = bundle.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["slides.md", MANIFEST, "public/photo.png", "public/a.png", "public/b.png"]);
    let markdown = slides_md(&bundle);
    assert!(markdown.contains("![Here](/photo.png)") && markdown.contains("![Again](/photo.png)"), "{markdown}");
    assert!(markdown.contains("![There](/a.png)"), "{markdown}");
}

#[test]
fn baked_parts_are_images_at_their_box() {
    let source = "---\nlayout: content\n---\n\n# Baked\n\n<Icon name=\"star\" />\n\n<Chart src=\"assets/counts.csv\" x=\"900\" y=\"300\" w=\"800\" h=\"500\" click=\"1\" />\n\n<Box x=\"100\" y=\"600\" w=\"600\" h=\"400\" outline=\"black\" outline-width=\"2\">\n\n<TideGauge level=\"3\" />\n\n</Box>\n\n<Video src=\"assets/waves.mp4\" x=\"100\" y=\"100\" />\n\n<Model src=\"assets/shell.glb\" x=\"1200\" y=\"800\" w=\"300\" h=\"200\" />\n";
    let files = vec![
        file("assets/waves.mp4", b"mp4"),
        index(&[
            baked(1, 0, "Icon", (100.0, 220.0, 64.0, 64.0), &[], false),
            baked(1, 1, "Chart", (900.0, 300.0, 800.0, 500.0), &[], false),
            baked(1, 2, "TideGauge", (126.0, 626.0, 300.0, 200.0), &[], false),
            baked(1, 3, "Video", (100.0, 100.0, 960.0, 540.0), &[], false),
        ]),
        file("baked/1/0.png", PNG),
        file("baked/1/1.png", PNG),
        file("baked/1/2.png", PNG),
        file("baked/1/3.png", PNG),
    ];
    let (bundle, report) = export_with(source, files);
    assert_expected("baked_parts_are_images_at_their_box", &slides_md(&bundle));
    let names: Vec<&str> = bundle.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["slides.md", MANIFEST, "public/stagepack-baked/1-0.png", "public/stagepack-baked/1-1.png", "public/stagepack-baked/1-2.png", "public/waves.mp4", "public/stagepack-baked/1-3.png"]);
    assert_eq!(report.notices, vec![notice(1, NoticeKind::LeftOut, "The Model wasn't drawn for the export, so it was left out.")]);
}

#[test]
fn a_stepped_component_switches_on_clicks() {
    let source = "# Steps\n\n<Reveal x=\"100\" y=\"300\" w=\"800\" h=\"400\" />\n\n<Clock x=\"1000\" y=\"300\" w=\"400\" h=\"400\" />\n\n<Bars x=\"100\" y=\"750\" w=\"400\" h=\"300\" click=\"2\" />\n";
    let files = vec![
        index(&[
            baked(1, 0, "Reveal", (100.0, 300.0, 800.0, 400.0), &[0, 1, 2, 3], false),
            baked(1, 1, "Clock", (1000.0, 300.0, 400.0, 400.0), &[], true),
            baked(1, 2, "Bars", (100.0, 750.0, 400.0, 300.0), &[0, 2, 5], false),
        ]),
        file("baked/1/0@0.png", PNG),
        file("baked/1/0@1.png", PNG),
        file("baked/1/0@2.png", PNG),
        file("baked/1/0@3.png", PNG),
        file("baked/1/1.png", PNG),
        file("baked/1/2@0.png", PNG),
        file("baked/1/2@2.png", PNG),
        file("baked/1/2@5.png", PNG),
    ];
    let report = the_slide(source, files, "a_stepped_component_switches_on_clicks");
    assert_eq!(report.notices, vec![notice(1, NoticeKind::Frozen, "The Clock moves on its own, and in Slidev it is a picture of how it starts.")]);
}

#[test]
fn clicks_and_entries() {
    let source = "---\nlayout: two-columns\nregion.left: click=each\nregion.right: click=2 enter=fly-up\n---\n\n# Clicks\n\n- One\n- Two\n- Three\n\n<Region name=\"right\" />\n\nOn the second click.\n\n<Box x=\"100\" y=\"800\" w=\"300\" h=\"100\" click=\"1\" enter=\"fade\">\n\nFades in\n\n</Box>\n\n<Box x=\"500\" y=\"800\" w=\"300\" h=\"100\" click=\"3\">\n\nAppears\n\n</Box>\n\n<Box x=\"900\" y=\"800\" w=\"300\" h=\"100\" click=\"4\" enter=\"fly-up\">\n\nFlies up\n\n</Box>\n\n<Box x=\"1300\" y=\"800\" w=\"300\" h=\"100\" click=\"0\" enter=\"zoom\">\n\nAlways there\n\n</Box>\n\n---\n\n# Only a fly-up\n\n<Box x=\"100\" y=\"300\" w=\"300\" h=\"100\" click=\"2\" enter=\"fly-up\">\n\nFlies up\n\n</Box>\n\n---\n\n# No clicks\n";
    let (bundle, report) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    assert_expected("clicks_and_entries", &markdown);
    assert!(report.notices.is_empty(), "{report:?}");
    // Slidev doesn't count a fly-up's click, so every slide with a click says how many it takes.
    let clicks: Vec<Option<String>> = slides_of(&markdown)
        .iter()
        .map(|(keys, _)| keys.lines().find_map(|line| line.strip_prefix("clicks: ")).map(String::from))
        .collect();
    assert_eq!(clicks, [Some("4".to_string()), Some("2".to_string()), None]);
}

#[test]
fn transitions_hidden_and_notes() {
    let source = "---\ntransition: fade\n---\n\n# Fade\n\n<Notes>\nSay hello --> then wait.\nA second line.\n</Notes>\n\n---\ntransition: push\nhidden: true\n---\n\n# Pushed and hidden\n\n---\ntransition: none\n---\n\n# None\n\n---\ntransition: spin\n---\n\n# Spin\n";
    let report = the_slide(source, Vec::new(), "transitions_hidden_and_notes");
    assert_eq!(report.notices, vec![notice(4, NoticeKind::Approximation, "transition: spin isn't none, fade or push, so this slide has none.")]);
}

/// The `clicks:` of each slide of `markdown`, if it has one.
fn clicks(markdown: &str) -> Vec<Option<u32>> {
    slides_of(markdown).iter().map(|(keys, _)| keys.lines().find_map(|line| line.strip_prefix("clicks: ")).map(|n| n.parse().unwrap())).collect()
}

#[test]
fn a_region_shown_a_piece_at_a_time_takes_the_clicks_slidev_counts() {
    // `clicks:` replaces Slidev's own count, so it has to be at least that: for a table alone,
    // each row of its body; for a list alone, each top-level item; otherwise each element.
    let each = "---\nregion.body: click=each\n---\n\n";
    let slides = [
        format!("{each}# A table\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n| 5 | 6 |\n"),
        format!("{each}# A list in a list\n\n- One\n  - One and a half\n  - One and three quarters\n- Two\n"),
        format!("{each}# A Text with no style\n\n<Text>\n\nFirst.\n\nSecond.\n\n</Text>\n\nThird.\n"),
        format!("{each}# A missing picture\n\nWords.\n\n![](assets/none.png)\n\nMore words.\n"),
        // The fly-up's click is the slide's last, and Slidev doesn't count it.
        format!("{each}# A fly-up last\n\n- One\n- Two\n\n<Box x=\"100\" y=\"800\" w=\"300\" h=\"100\" click=\"3\" enter=\"fly-up\">\n\nLast\n\n</Box>\n"),
    ];
    let (bundle, _) = export_with(&slides.join("\n"), Vec::new());
    let markdown = slides_md(&bundle);
    assert_eq!(clicks(&markdown), [Some(1), Some(2), Some(2), Some(2), Some(3)], "{markdown}");
    let bodies = slides_of(&markdown);
    // The unstyled Text is one element, and each region starts at click 1.
    assert!(bodies[2].1.contains("<v-clicks at=\"1\">\n\n<div>\n\nFirst.\n\nSecond.\n\n</div>\n\nThird.\n\n</v-clicks>"), "{}", bodies[2].1);
    // A table alone comes in whole, as the engine shows it, not a row at a time.
    assert!(bodies[0].1.contains("<v-clicks at=\"1\" :handle-special-elements=\"false\">\n\n| A | B |"), "{}", bodies[0].1);
}

#[test]
fn a_list_among_other_blocks_comes_in_an_item_at_a_time_as_the_engine_shows_it() {
    let source = "---\nregion.body: click=each\n---\n\n# Mixed\n\nFirst words.\n\n- One\n- Two\n\nLast words.\n\n1. Uno\n2. Dos\n3. Tres\n";
    let (bundle, _) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    // The engine's pieces: the words, each item of the list, the words, each item of the other.
    assert_eq!(clicks(&markdown), [Some(7)], "{markdown}");
    let body = &slides_of(&markdown)[0].1;
    for part in [
        "<div v-click=\"1\">\n\nFirst words.\n\n</div>",
        "<v-clicks at=\"2\">\n\n- One\n- Two\n\n</v-clicks>",
        "<div v-click=\"4\">\n\nLast words.\n\n</div>",
        "<v-clicks at=\"5\">\n\n1. Uno\n2. Dos\n3. Tres\n\n</v-clicks>",
    ] {
        assert!(body.contains(part), "{part:?} isn't in {body}");
    }
}

#[test]
fn a_turned_region_shown_a_piece_at_a_time_comes_in_whole_on_click_1() {
    let source = "---\nregion.body: click=each rotate=10\n---\n\n# Turned\n\nFirst.\n\n- One\n- Two\n";
    let (bundle, _) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    assert_eq!(clicks(&markdown), [Some(1)], "{markdown}");
    let body = &slides_of(&markdown)[0].1;
    assert!(!body.contains("v-clicks"), "{body}");
    assert!(body.contains("v-click=\"1\""), "{body}");
}

#[test]
fn a_backtick_line_in_a_pre_fence_doesnt_open_a_fence_for_slidev() {
    let source = "# Fenced\n\n````markdown\n<!-- a comment -->\n```html\n  ```\n````\n\n---\n\n# Second\n\n---\n\n# Third\n";
    let (bundle, _) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    let slides = slides_of(&markdown);
    assert_eq!(slides.len(), 3, "{markdown}");
    assert!(slides[0].1.contains("<pre v-pre><code>&lt;!-- a comment --&gt;\n&#96;``html\n  &#96;``</code></pre>"), "{}", slides[0].1);
    // No line, after any white space, starts with backticks, as Slidev's splitter reads them.
    assert!(!markdown.lines().any(|line| line.trim_start().starts_with("```")), "{markdown}");
    // An inline span fenced with three backticks is HTML too, as it could start a line.
    let (bundle, _) = export_with("`` a ``` b ``\n\n---\n\n# Second\n", Vec::new());
    let markdown = slides_md(&bundle);
    assert_eq!(slides_of(&markdown).len(), 2, "{markdown}");
    assert!(markdown.contains("<code v-pre>a \\`\\`\\` b</code>"), "{markdown}");
    // A byte-order mark is white space to JavaScript's trimStart, so backticks after one too.
    let (bundle, _) = export_with("# Fenced\n\n````markdown\n<!-- a comment -->\n\u{feff}```html\n````\n\n---\n\n# Second\n", Vec::new());
    let markdown = slides_md(&bundle);
    assert_eq!(slides_of(&markdown).len(), 2, "{markdown}");
    assert!(markdown.contains("\u{feff}&#96;``html"), "{markdown}");
}

#[test]
fn a_font_name_cant_break_out_of_its_quotes() {
    let source = "---\nfont: Evil\"; color: red; x: {a} [b]\nfont.mono: Mono, \"Other\"\n---\n\n# Fonts\n";
    let (bundle, _) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    let keys = headmatter(&markdown);
    assert!(keys.contains(&("fonts.sans".into(), "\"Evil color: red x: a b\"".into())), "{keys:?}");
    assert!(keys.contains(&("fonts.mono".into(), "\"Mono Other\"".into())), "{keys:?}");
    assert!(markdown.contains("font-family: \"Evil color: red x: a b\", sans-serif;"));
    assert!(markdown.contains("--slidev-code-font-family: \"Mono Other\", monospace;"));
}

fn transitions(markdown: &str) -> Vec<String> {
    slides_of(markdown).iter().map(|(keys, _)| keys.lines().find_map(|line| line.strip_prefix("transition: ")).expect("every slide has its transition").to_string()).collect()
}

#[test]
fn the_transition_sits_on_the_slide_before() {
    // Slidev plays a slide's transition on leaving it, so each slide has the next one's way in.
    let source = "# One\n\n---\ntransition: fade\n---\n\n# Two fades in\n\n---\ntransition: push\n---\n\n# Three is pushed in\n\n---\n\n# Four just appears\n";
    let (bundle, _) = export_with(source, Vec::new());
    assert_eq!(transitions(&slides_md(&bundle)), ["fade", "slide-left", "none", "none"]);

    // Slides Slidev never shows, hidden ones and those left out, are passed over.
    let source = "# One\n\n---\nhidden: true\ntransition: fade\n---\n\n# Hidden\n\n---\n\n<Box>\n\nnever closed\n\n---\ntransition: push\n---\n\n# Pushed in\n";
    let (bundle, _) = export_with(source, Vec::new());
    assert_eq!(transitions(&slides_md(&bundle)), ["slide-left", "slide-left", "none"]);
}

#[test]
fn notes_hold_no_html_and_cant_end_their_comment() {
    let source = "# A\n\n<Notes>\nEnds --!> early? Not --> this.\n<script>alert(1)</script> & <b>bold</b>\n{{ x }} stays as written. [click] too.\n</Notes>\n";
    let (bundle, _) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    let notes = &markdown[markdown.rfind("<!--").unwrap()..];
    assert_eq!(notes, "<!--\nEnds --!&gt; early? Not --&gt; this.\n&lt;script&gt;alert(1)&lt;/script&gt; &amp; &lt;b&gt;bold&lt;/b&gt;\n{{ x }} stays as written. &#91;click] too.\n-->\n");
    assert_eq!(notes.matches("-->").count(), 1);
    assert!(!notes.contains("--!>") && !notes.contains("<script") && !notes.contains("<b>"));
}

#[test]
fn talk_colours_become_one_style_block() {
    let source = "---\ncolor.background: #0f172a\ncolor.text: #f8fafc\ncolor.accent: #f59e0b\nfont: Inter\nfont.mono: Fira Code\n---\n\n# Dark\n\n---\n\n# Second\n\n---\nlayout: blank\n---\n\nA blank slide.\n";
    let font = include_bytes!("../../engine/assets/fonts/Inter-Bold.ttf");
    let files = vec![file("assets/fonts/Inter-Bold.ttf", font), file("assets/fonts/odd.woff2", b"woff2"), file("assets/fonts/deeper/x.ttf", b"x")];
    let (bundle, report) = export_with(source, files);
    let markdown = slides_md(&bundle);
    assert_expected("talk_colours_become_one_style_block", &markdown);
    // On every slide, as Slidev loads a slide only near it. The style is all the same.
    let slides = slides_of(&markdown);
    assert_eq!(slides.len(), 3);
    let style = |body: &str| body[body.find("<style>").expect("the slide has the style")..body.find("</style>").unwrap()].to_string();
    assert!(slides.iter().all(|(_, body)| style(body) == style(&slides[0].1)));
    // The look is the page's, as a blank slide has no layout of Slidev's to hang it on.
    assert!(markdown.contains(":global(.slidev-page) {\n  height: 100%;\n  background: #0f172a;\n  color: #f8fafc;\n  font-family: \"Inter\", sans-serif;\n  font-size: 40px;\n  line-height: 1.25;\n}"));
    // Each size has the engine's line height, over the theme's fixed ones.
    for rule in [":global(.slidev-page p), :global(.slidev-page li) {\n  line-height: 1.25;", ":global(.slidev-page h1) {\n  font-size: 64px;\n  line-height: 1.25;", ":global(.slidev-page h2) {\n  font-size: 48px;\n  line-height: 1.25;", "--slidev-code-line-height: 1.25;", "--slidev-code-font-size: 32px;"] {
        assert!(markdown.contains(rule), "{rule}");
    }
    let keys = headmatter(&markdown);
    assert!(keys.contains(&("colorSchema".into(), "dark".into())));
    assert!(keys.contains(&("fonts.sans".into(), "\"Inter\"".into())));
    assert!(keys.contains(&("fonts.mono".into(), "\"Fira Code\"".into())));
    let names: Vec<&str> = bundle.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["slides.md", MANIFEST, "public/fonts/Inter-Bold.ttf", "public/fonts/odd.woff2"]);
    assert!(report.notices.is_empty(), "{report:?}");
}

/// The first frontmatter block of `markdown`, as `key: value` pairs. A key under another,
/// indented, is named `outer.inner`.
fn headmatter(markdown: &str) -> Vec<(String, String)> {
    let rest = markdown.strip_prefix("---\n").expect("slides.md starts with its headmatter");
    let end = rest.find("\n---\n").expect("the headmatter is closed");
    let mut outer = String::new();
    let mut keys = Vec::new();
    for line in rest[..end].lines() {
        let (key, value) = line.trim_start().split_once(':').expect("a key and a value");
        let value = value.trim().to_string();
        if line.starts_with(' ') {
            keys.push((format!("{outer}.{key}"), value));
        } else {
            outer = key.to_string();
            keys.push((key.to_string(), value));
        }
    }
    keys
}

/// The frontmatter of each slide of `markdown`, as Slidev splits them, and its body.
fn slides_of(markdown: &str) -> Vec<(String, String)> {
    let mut slides = Vec::new();
    let mut rest = markdown;
    while let Some(after) = rest.strip_prefix("---\n") {
        let end = after.find("\n---\n").expect("a frontmatter is closed");
        let keys = after[..end + 1].to_string();
        let body = &after[end + 5..];
        let next = body.find("\n---\n").map_or(body.len(), |at| at + 1);
        slides.push((keys, body[..next].to_string()));
        rest = &body[next..];
    }
    slides
}

/// Holds an export to Global Constraints' list, so that Stagepack asks no code question of it.
fn assert_no_code_reasons(bundle: &Bundle) {
    for (name, _) in bundle {
        assert!(name == "slides.md" || name == MANIFEST || name.starts_with("public/"), "{name} isn't one of the files an export holds");
        assert!(!is_code_name(name), "{name} would be taken for code");
        for code in [".vue", ".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".jsx", ".tsx", ".node", ".wasm"] {
            assert!(!name.to_ascii_lowercase().ends_with(code), "{name}");
        }
        let base = name.rsplit('/').next().unwrap();
        for prefix in ["vite.config", "uno.config", "unocss.config", "postcss.config", ".postcssrc"] {
            assert!(!base.starts_with(prefix), "{name}");
        }
        assert!(!["index.html", "package.json"].contains(&base), "{name}");
        assert!(!name.split('/').any(|part| part == "setup"), "{name}");
    }
    let markdown = slides_md(bundle);
    let keys = headmatter(&markdown);
    let value = |key: &str| keys.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str());
    assert_eq!(value("theme"), Some("default"));
    assert_eq!(value("canvasWidth"), Some("1920"));
    assert_eq!(value("aspectRatio"), Some("16/9"));
    assert_eq!(value("addons"), None);
    assert_eq!(value("pwa"), None);
    // theme-default's fonts would otherwise be fetched from Google.
    assert_eq!(value("fonts"), Some(""));
    assert_eq!(value("fonts.provider"), Some("none"));
    assert!(!markdown.contains("<script"), "slides.md holds a script");
    let (_, manifest) = bundle.iter().find(|(name, _)| name == MANIFEST).expect("the export says its title");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(manifest).unwrap(), serde_json::json!({ "title": "A made-up talk" }));
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/slidev-export")
}

fn fixture_files() -> Bundle {
    let folder = fixture();
    let mut files = vec![file("slides.md", &std::fs::read(folder.join("slides.md")).unwrap()), file("assets/photo.png", &std::fs::read(folder.join("assets/photo.png")).unwrap())];
    files.push(index(&[
        baked(7, 0, "Icon", (100.0, 840.0, 96.0, 96.0), &[], false),
        baked(7, 1, "TideGauge", (700.0, 560.0, 400.0, 300.0), &[0, 1], false),
    ]));
    files.extend([file("baked/7/0.png", PNG), file("baked/7/1@0.png", PNG), file("baked/7/1@1.png", PNG)]);
    files
}

#[test]
fn the_fixture_exports_with_no_code_reasons() {
    let (bundle, report) = export(&args(), &fixture_files()).unwrap();
    assert_no_code_reasons(&bundle);
    assert_expected("the_fixture", &slides_md(&bundle));
    let names: Vec<&str> = bundle.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["slides.md", MANIFEST, "public/stagepack-baked/7-0.png", "public/photo.png", "public/stagepack-baked/7-1-0.png", "public/stagepack-baked/7-1-1.png"]);
    assert!(report.notices.is_empty(), "{report:?}");
}

#[test]
fn a_hidden_first_slide_leaves_the_style_on_the_others() {
    let (bundle, _) = export_with("---\nhidden: true\n---\n\n# Hidden\n\n---\n\n# Shown\n", Vec::new());
    let slides = slides_of(&slides_md(&bundle));
    assert!(slides[0].0.contains("hide: true"));
    assert!(slides[1].1.trim_start().starts_with("<style>\n"));
}

#[test]
fn names_are_taken_for_code_as_stagepack_folds_them() {
    for name in ["a.ts", "a.TS", "a.tſ", "public/vİte.config.png", "public/unocss.conf\u{130}g.png", "public/poſtcss.config.png", "public/PostCSS.config.png", "public/\u{212A}.vue", "setup/x.png", "public/Index.HTML"] {
        assert!(is_code_name(name), "{name}");
    }
    for name in ["a.png", "public/postcss.png", "public/settings.png"] {
        assert!(!is_code_name(name), "{name}");
    }
    let (bundle, report) = export_with("<Picture src=\"assets/poſtcss.config.png\" />\n\n<Picture src=\"assets/a.tſ\" />\n", vec![file("assets/poſtcss.config.png", PNG), file("assets/a.tſ", PNG)]);
    assert_no_code_reasons(&bundle);
    assert_eq!(bundle.len(), 2, "only slides.md and the title");
    assert_eq!(report.notices.len(), 2);
}

#[test]
fn a_talks_pictures_never_take_the_names_of_others() {
    let source = "![](assets/photo.png)\n\n![](photo.png)\n\n![](PHOTO.png)\n\n![](assets/stagepack-baked/1-0.png)\n\n<Icon name=\"star\" />\n";
    let files = vec![
        file("assets/photo.png", b"one"),
        file("photo.png", b"two"),
        file("PHOTO.png", b"three"),
        file("assets/stagepack-baked/1-0.png", b"talk's"),
        index(&[baked(1, 0, "Icon", (0.0, 0.0, 64.0, 64.0), &[], false)]),
        file("baked/1/0.png", PNG),
    ];
    let (bundle, report) = export_with(source, files);
    assert!(report.notices.is_empty(), "{report:?}");
    let names: Vec<(&str, &[u8])> = bundle.iter().skip(2).map(|(name, data)| (name.as_str(), data.as_slice())).collect();
    assert_eq!(
        names,
        [
            ("public/photo.png", &b"one"[..]),
            ("public/photo-2.png", b"two"),
            ("public/PHOTO-3.png", b"three"),
            ("public/assets/stagepack-baked/1-0.png", b"talk's"),
            ("public/stagepack-baked/1-0.png", PNG),
        ]
    );
    let markdown = slides_md(&bundle);
    for url in ["(/photo.png)", "(/photo-2.png)", "(/PHOTO-3.png)", "(/assets/stagepack-baked/1-0.png)", "src=\"/stagepack-baked/1-0.png\""] {
        assert!(markdown.contains(url), "{url}");
    }
}

#[test]
fn every_export_here_has_no_code_reasons() {
    let sources = ["# One\n", "", "---\nlayout: blank\n---\n\n<Box>\n\nnever closed\n"];
    for source in sources {
        let (bundle, _) = export_with(source, vec![file("assets/run.js", b"alert(1)"), file("assets/package.json", b"{}")]);
        assert_no_code_reasons(&bundle);
    }
    // A picture whose name is on the code list is left out rather than written.
    let (bundle, report) = export_with("<Picture src=\"assets/setup/a.png\" />\n\n<Picture src=\"assets/index.html\" />\n", vec![file("assets/setup/a.png", PNG), file("assets/index.html", b"x")]);
    assert_no_code_reasons(&bundle);
    assert_eq!(report.notices.len(), 2);
    assert!(report.notices.iter().all(|notice| notice.kind == NoticeKind::LeftOut));
}

/// The lines of the export's last slide that come from its body, past its frontmatter.
fn body_of(markdown: &str) -> String {
    markdown.rsplit_once("\n---\n\n").map(|(_, body)| body.to_string()).unwrap()
}

#[test]
fn text_that_slidev_would_read_is_escaped() {
    let source = "# First\n\n---\n\n\\---\n\nA \\< sign, and \\<!-- not a note.\n\n{{ x }} is not code.\n\n::right::\n\n- \\---\n- a `{{ y }}` in code\n";
    let (bundle, _) = export_with(source, Vec::new());
    let body = body_of(&slides_md(&bundle));
    assert_expected("text_that_slidev_would_read_is_escaped", &body);
    let lines: Vec<&str> = body.lines().collect();
    // None of Slidev's own lines is left: no slide break, no slot, no comment.
    assert!(!lines.iter().any(|line| line.trim() == "---"), "{body}");
    assert!(!lines.iter().any(|line| line.trim().starts_with("::")), "{body}");
    assert!(!body.contains("<!--"), "{body}");
    assert!(body.contains("\\---"));
    assert!(body.contains("A &lt; sign, and &lt;\\!-- not a note."));
    assert!(body.contains("\\:\\:right\\:\\:"));
    // Vue's `{{` only stays text inside `v-pre`.
    for (at, _) in body.match_indices("{{") {
        let before = &body[..at];
        let opened = before.matches("<div v-pre>").count();
        let closed = before.matches("</div>").count();
        assert_eq!(opened, closed + 1, "the {{{{ at {at} isn't inside v-pre: {body}");
    }
}

#[test]
fn a_comment_opened_in_code_reads_as_code() {
    // Inline: Slidev's splitter would take every later `---` as inside the comment.
    // Fenced: its notes would run from the code's `<!--` to the notes' end.
    let source = "# Inline\n\nType `<!-- x` to start one.\n\n---\n\n# Fenced\n\n```html\n<!-- opened\n---\n::right::\n{{ y }}\n```\n\n<Notes>\nThe notes.\n</Notes>\n\n---\n\n# After\n";
    let (bundle, report) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    assert_expected("a_comment_opened_in_code_reads_as_code", &markdown);
    let slides = slides_of(&markdown);
    assert_eq!(slides.len(), 3, "{markdown}");
    assert!(slides[0].1.contains("Type <code v-pre>&lt;\\!-- x</code> to start one."), "{}", slides[0].1);
    assert!(slides[1].1.contains("<pre v-pre><code>&lt;!-- opened\n&#45;--\n&#58;:right::\n&#123;&#123; y &#125;&#125;</code></pre>"), "{}", slides[1].1);
    // The only `<!--` left is the notes' own, at the slide's end.
    for (_, body) in &slides {
        assert!(body.matches("<!--").count() <= 1);
    }
    assert!(slides[1].1.trim_end().ends_with("<!--\nThe notes.\n-->"));
    assert_eq!(report.notices, vec![notice(2, NoticeKind::Approximation, "A code block holds <!--, so in Slidev it is shown without its colours.")]);
}

#[test]
fn a_slide_with_an_error_is_left_out_with_a_notice() {
    let source = "# One\n\n---\n\n<Box>\n\nnever closed\n\n---\n\n# Three\n";
    let (bundle, report) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    assert_expected("a_slide_with_an_error_is_left_out_with_a_notice", &markdown);
    assert!(!markdown.contains("never closed"));
    assert_eq!(report.notices.len(), 1, "{report:?}");
    assert_eq!(report.notices[0].slide, Some(2));
    assert_eq!(report.notices[0].kind, NoticeKind::LeftOut);
    assert!(report.notices[0].text.starts_with("This slide can't be read ("), "{}", report.notices[0].text);
    assert!(report.notices[0].text.ends_with("), so it was left out."));
}

#[test]
fn a_talk_with_only_errors_still_has_its_headmatter() {
    let (bundle, report) = export_with("<Box>\n\nnever closed\n", Vec::new());
    assert_no_code_reasons(&bundle);
    assert_eq!(report.notices.len(), 1);
}

#[test]
fn a_talk_without_slides_md_is_refused() {
    assert_eq!(export(&args(), &Vec::new()).unwrap_err(), "The talk has no slides.md to export.");
    let not_text = vec![file("slides.md", &[0xff, 0xfe])];
    assert_eq!(export(&args(), &not_text).unwrap_err(), "The talk's slides.md isn't UTF-8 text.");
    let bad_index = vec![file("slides.md", b"# A\n"), file("baked/index.json", b"[{")];
    assert!(export(&args(), &bad_index).unwrap_err().starts_with("The list of parts drawn for the export, baked/index.json, can't be read: "));
}

#[test]
fn the_info_names_the_add_on_and_its_operations() {
    let info: serde_json::Value = serde_json::from_str(&info_json()).unwrap();
    assert_eq!(info, serde_json::json!({ "name": "slidev", "version": "0.1.0", "operations": ["export", "import"] }));
}

#[test]
fn run_answers_an_export_with_its_files_and_a_report() {
    let input = encode(&vec![file(OP, b"export"), file(ARGS, br#"{"title":"A made-up talk"}"#), file("slides.md", b"# A\n\n<Picture src=\"assets/none.png\" />\n")]);
    let output = decode(&run(input)).unwrap();
    let names: Vec<&str> = output.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["slides.md", MANIFEST, REPORT]);
    let report: Report = serde_json::from_slice(&output[2].1).unwrap();
    assert_eq!(report.notices.len(), 1);
}

#[test]
fn run_answers_what_it_cant_do_with_an_error() {
    let cases: [(Vec<u8>, &str); 4] = [
        (b"not a bundle".to_vec(), "The bundle doesn't start with the bundle magic `SPB1`."),
        (encode(&vec![file("slides.md", b"# A\n")]), "The add-on was given no operation to do."),
        (encode(&vec![file(OP, b"export"), file(ARGS, b"{}"), file("slides.md", b"# A\n")]), "The export's arguments can't be read: missing field `title` at line 1 column 2."),
        (encode(&vec![file(OP, b"dance"), file(ARGS, b"{}")]), "The add-on has no operation called \"dance\"."),
    ];
    for (input, sentence) in cases {
        let output = decode(&run(input)).unwrap();
        assert_eq!(output, vec![file(ERROR, sentence.as_bytes())]);
    }
}

#[test]
fn touching_marks_extra_cells_and_alt_text() {
    let source = "**foo***bar* and **apart** *too*\n\n| A |\n| --- |\n| 1 | 2 |\n\n<Picture src=\"assets/p.png\" alt=\"A pool & a \u{201c}crab\u{201d}\" />\n\nUse v-drag here.\n";
    let (bundle, report) = export_with(source, vec![file("assets/p.png", PNG)]);
    let body = body_of(&slides_md(&bundle));
    assert!(body.contains("<strong>foo</strong><em>bar</em> and **apart** *too*"), "{body}");
    assert!(body.contains("| A |\n| --- |\n| 1 |\n"), "{body}");
    assert!(body.contains("alt=\"A pool &amp; a \u{201c}crab\u{201d}\""), "{body}");
    assert!(body.contains("Use v&#45;drag here."), "{body}");
    assert_eq!(report.notices, vec![notice(1, NoticeKind::LeftOut, "A table row has more cells than its header, and a Markdown table shows only as many, so the rest were left out.")]);
}

#[test]
fn named_colours_are_written_as_the_talk_resolves_them() {
    let mut source = String::from("---\nlayout: blank\ncolor.accent: #f59e0b\ncolor.brand: #7c3aed\n---\n\n");
    source += "<Box x=\"100\" y=\"100\" w=\"400\" h=\"200\" fill=\"muted\" outline=\"panel\">\n\nIn a box.\n\n</Box>\n\n";
    source += "<Text x=\"600\" y=\"100\" color=\"accent\">\n\nAccent words.\n\n</Text>\n\n";
    source += "Some <Text color=\"brand\" underline>branded</Text> words.\n\n";
    source += "<Shape kind=\"rect\" x=\"100\" y=\"600\" w=\"200\" h=\"100\" fill=\"ok\" />\n\n";
    source += "<Box x=\"600\" y=\"600\" w=\"200\" h=\"100\" fill=\"mutd\">\n\nMisspelt.\n\n</Box>\n";
    let (bundle, report) = export_with(&source, Vec::new());
    let markdown = slides_md(&bundle);
    // muted is the text over the background at 65%; panel is the white background darkened by 4%.
    assert!(markdown.contains("background:#6d7480"), "{markdown}");
    assert!(markdown.contains("solid #f5f5f5"), "{markdown}");
    assert!(markdown.contains("color:#f59e0b"), "{markdown}");
    assert!(markdown.contains("color:#7c3aed"), "{markdown}");
    assert!(markdown.contains("#16a34a"), "{markdown}");
    assert!(!markdown.contains("mutd"), "{markdown}");
    assert_eq!(report.notices, vec![notice(1, NoticeKind::Approximation, "The colour mutd isn't a colour or one of the talk's colour names, so it was left out.")]);
}

#[test]
fn the_table_look_is_written_as_css() {
    let table = "# A table\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n";
    let (bundle, report) = export_with(&format!("---\ntable.lines: rows\ntable.line: #cbd5e1\ntable.header: muted\n---\n\n{table}"), Vec::new());
    let markdown = slides_md(&bundle);
    let style = &markdown[markdown.find("<style>").unwrap()..markdown.find("</style>").unwrap()];
    // A line under each row in the line's colour, and the header in its own; muted is #6d7480.
    assert!(style.contains("border-bottom: 1px solid #cbd5e1;"), "{style}");
    assert!(style.contains("color: #6d7480;"), "{style}");
    // Nothing down the sides or between the columns.
    assert!(!style.contains("border-left") && !style.contains("border-right") && !style.contains("border: 1px"), "{style}");
    assert_eq!(report.notices, Vec::new());
    // With none of the settings, the talk's style says nothing of tables.
    let (plain, _) = export_with(table, Vec::new());
    let plain = slides_md(&plain);
    let style = &plain[plain.find("<style>").unwrap()..plain.find("</style>").unwrap()];
    assert!(!style.contains("table") && !style.contains("border"), "{style}");
}

#[test]
fn a_text_style_slidev_cant_show_is_a_notice() {
    let source = "---\nlayout: blank\n---\n\nSome <Text weight=\"600\" caps>heavy</Text> words.\n";
    let (_, report) = export_with(source, Vec::new());
    assert_eq!(
        report.notices,
        vec![notice(1, NoticeKind::Approximation, "Text with a weight, capitals or letter spacing is shown in Slidev without them.")]
    );
}

#[test]
fn see_through_colours_are_written_with_their_alpha() {
    let mut source = String::from("---\nlayout: blank\ncolor.background: #ffffff80\ncolor.shade: #0e1114cc\n---\n\n");
    source += "<Box x=\"100\" y=\"100\" w=\"400\" h=\"200\" fill=\"#00000080\" outline=\"shade\" />\n";
    let (bundle, report) = export_with(&source, Vec::new());
    let markdown = slides_md(&bundle);
    assert!(markdown.contains("#00000080"), "{markdown}");
    assert!(markdown.contains("#0e1114cc"), "{markdown}");
    assert!(!markdown.contains("#ffffff80"), "{markdown}");
    assert_eq!(report.notices, Vec::new());
}

#[test]
fn a_fading_box_is_a_css_gradient() {
    let source = "---\nlayout: blank\n---\n\n<Box x=\"100\" y=\"100\" w=\"600\" h=\"300\" fill=\"#ff0000\" fill-to=\"#0000ff\" />\n\n<Box x=\"100\" y=\"500\" w=\"600\" h=\"300\" fill=\"#ff0000\" fill-to=\"#0000ff\" fill-direction=\"up\" />\n\n<Shape kind=\"ellipse\" x=\"100\" y=\"100\" w=\"200\" h=\"200\" fill=\"#ff0000\" fill-to=\"#0000ff\" fill-direction=\"down\" />\n";
    let (bundle, _) = export_with(source, Vec::new());
    let md = slides_md(&bundle);
    assert!(md.contains("background:linear-gradient(to right,#ff0000,#0000ff)"), "{md}");
    assert!(md.contains("background:linear-gradient(to top,#ff0000,#0000ff)"), "{md}");
    assert!(md.contains("<linearGradient") && md.contains("x2=\"0\" y2=\"1\"") && md.contains("fill=\"url(#fade-1)\""), "{md}");
}

#[test]
fn a_footer_is_said_to_be_left_out() {
    let (_, report) = export_with("---\nfooter: Example talk\n---\n\n# One\n\n---\n\n# Two\n", Vec::new());
    assert_eq!(report.notices, vec![Notice { slide: None, kind: NoticeKind::Approximation, text: "The talk's footer, its name and page numbers, isn't carried into Slidev.".to_string() }]);
    let (_, report) = export_with("# One\n", Vec::new());
    assert!(report.notices.is_empty(), "{report:?}");
}

#[test]
fn a_regions_text_size_is_said_to_be_left_out() {
    let (_, report) = export_with("---\nregion.body: size=30\n---\n\n# One\n\nWords.\n", Vec::new());
    assert_eq!(report.notices, vec![notice(1, NoticeKind::Approximation, "The body region's text size isn't carried into Slidev, which shows its text at its own size.")]);
}

#[test]
fn slidev_writes_an_iframe_for_a_local_page() {
    let source = "# Page\n\n<Web src=\"http://127.0.0.1:8765/\" x=\"100\" y=\"200\" w=\"960\" h=\"540\" />\n\n<Icon name=\"star\" />\n";
    // The page is no baked part, so the icon after it is the first.
    let files = vec![index(&[baked(1, 0, "Icon", (100.0, 800.0, 64.0, 64.0), &[], false)]), file("baked/1/0.png", PNG)];
    let (bundle, report) = export_with(source, files);
    let markdown = slides_md(&bundle);
    assert!(
        markdown.contains("<iframe style=\"position:absolute;left:100px;top:200px;width:960px;height:540px;border:0\" src=\"http://127.0.0.1:8765/\"></iframe>"),
        "{markdown}"
    );
    assert!(markdown.contains("stagepack-baked/1-0.png"), "{markdown}");
    assert!(report.notices.is_empty(), "{:?}", report.notices);
}

#[test]
fn slidev_bakes_a_refused_page() {
    let source = "# Page\n\n<Web src=\"https://example.org/\" x=\"100\" y=\"200\" w=\"960\" h=\"540\" />\n\n<Web x=\"100\" y=\"800\" w=\"96\" h=\"54\" />\n";
    let files = vec![
        index(&[baked(1, 0, "Web", (100.0, 200.0, 960.0, 540.0), &[], false), baked(1, 1, "Web", (100.0, 800.0, 96.0, 54.0), &[], false)]),
        file("baked/1/0.png", PNG),
        file("baked/1/1.png", PNG),
    ];
    let (bundle, report) = export_with(source, files);
    let markdown = slides_md(&bundle);
    assert!(!markdown.contains("<iframe"), "{markdown}");
    assert!(markdown.contains("stagepack-baked/1-0.png") && markdown.contains("stagepack-baked/1-1.png"), "{markdown}");
    assert!(report.notices.is_empty(), "{:?}", report.notices);
}

#[test]
fn an_address_with_marks_stays_inside_the_iframes_attribute() {
    let source = "# Page\n\n<Web src=\"http://localhost/<script>&x=1\" x=\"100\" y=\"200\" w=\"960\" h=\"540\" />\n\n<Web src=\"HTTP://LOCALHOST:3000/a\" x=\"100\" y=\"800\" w=\"96\" h=\"54\" />\n";
    let (bundle, _) = export_with(source, Vec::new());
    let markdown = slides_md(&bundle);
    assert_eq!(markdown.matches("<iframe").count(), 2, "{markdown}");
    assert!(!markdown.contains("<script") && markdown.contains("&lt;script&gt;"), "{markdown}");
    assert!(markdown.contains("src=\"HTTP://LOCALHOST:3000/a\""), "{markdown}");
}

#[test]
fn a_lookalike_address_is_baked_not_an_iframe() {
    let lookalikes = ["http://127.0.0.1.evil.com/", "http://localhost@evil.com/", "http://[::1]x/", "http://localhost:99999/"];
    let source: String = std::iter::once("# Page\n\n".to_string()).chain(lookalikes.iter().enumerate().map(|(at, src)| format!("<Web src=\"{src}\" x=\"100\" y=\"{}\" w=\"96\" h=\"54\" />\n\n", 100 + at * 100))).collect();
    let mut files = vec![index(&(0..lookalikes.len()).map(|n| baked(1, n, "Web", (100.0, 100.0, 96.0, 54.0), &[], false)).collect::<Vec<_>>())];
    files.extend((0..lookalikes.len()).map(|n| file(&format!("baked/1/{n}.png"), PNG)));
    let (bundle, report) = export_with(&source, files);
    let markdown = slides_md(&bundle);
    assert!(!markdown.contains("<iframe"), "{markdown}");
    for n in 0..lookalikes.len() {
        assert!(markdown.contains(&format!("stagepack-baked/1-{n}.png")), "{markdown}");
    }
    assert!(report.notices.is_empty(), "{:?}", report.notices);
}
