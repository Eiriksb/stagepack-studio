//! A whole `.pptx` from a laid-out talk: what parts there are, how they point at one another,
//! and that PowerPoint's reader (here LibreOffice) opens it.

use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use quick_xml::Reader;
use quick_xml::events::Event;
use slides_engine::{Deck, FolderFiles, Fonts};
use slides_pptx::{PptxOutput, write_pptx};
use zip::ZipArchive;

fn showcase_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/showcase")
}

fn export_from(folder: &Path, source: &str) -> PptxOutput {
    let mut deck = Deck::open(Box::new(FolderFiles::new(folder.to_path_buf())), Fonts::bundled_only(), source.to_string());
    write_pptx(&mut deck, &FolderFiles::new(folder.to_path_buf())).expect("the export succeeds")
}

fn showcase() -> PptxOutput {
    let source = std::fs::read_to_string(showcase_folder().join("slides.md")).unwrap();
    export_from(&showcase_folder(), &source)
}

fn export(source: &str) -> PptxOutput {
    let dir = tempfile::tempdir().unwrap();
    export_from(dir.path(), source)
}

fn archive(bytes: &[u8]) -> ZipArchive<Cursor<&[u8]>> {
    ZipArchive::new(Cursor::new(bytes)).expect("a zip")
}

fn names(bytes: &[u8]) -> Vec<String> {
    archive(bytes).file_names().filter_map(Result::ok).map(|n| n.into_owned()).collect()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut text = String::new();
    archive(bytes).by_name(name).unwrap_or_else(|_| panic!("no part {name}")).read_to_string(&mut text).unwrap();
    text
}

fn has_part(bytes: &[u8], name: &str) -> bool {
    archive(bytes).by_name(name).is_ok()
}

#[test]
fn every_slide_has_a_part() {
    let out = showcase();
    for n in 1..=7 {
        assert!(has_part(&out.bytes, &format!("ppt/slides/slide{n}.xml")), "slide{n}");
    }
    assert!(!has_part(&out.bytes, "ppt/slides/slide8.xml"));
}

#[test]
fn content_types_cover_every_part() {
    let out = showcase();
    let types = part(&out.bytes, "[Content_Types].xml");
    for name in names(&out.bytes) {
        if name == "[Content_Types].xml" {
            continue;
        }
        let ext = name.rsplit('.').next().unwrap();
        let covered = types.contains(&format!("PartName=\"/{name}\"")) || types.contains(&format!("Extension=\"{ext}\""));
        assert!(covered, "{name} has no content type");
    }
}

/// `target` as a part name, resolved from the folder of the part whose `.rels` this is.
fn resolve(rels_name: &str, target: &str) -> String {
    let source_dir = match rels_name.rsplit_once("_rels/") {
        Some((dir, _)) => dir.trim_end_matches('/').to_string(),
        None => String::new(),
    };
    let mut parts: Vec<&str> = if target.starts_with('/') || source_dir.is_empty() {
        Vec::new()
    } else {
        source_dir.split('/').collect()
    };
    for piece in target.trim_start_matches('/').split('/') {
        if piece == ".." {
            parts.pop();
        } else {
            parts.push(piece);
        }
    }
    parts.join("/")
}

#[test]
fn relationships_point_at_parts_that_exist() {
    let out = showcase();
    let existing: HashSet<String> = names(&out.bytes).into_iter().collect();
    let mut checked = 0;
    for rels in existing.iter().filter(|n| n.ends_with(".rels")) {
        let xml = part(&out.bytes, rels);
        let mut reader = Reader::from_str(&xml);
        loop {
            match reader.read_event().unwrap() {
                Event::Empty(e) | Event::Start(e) if e.name().as_ref() == b"Relationship" => {
                    let attr = |key: &str| {
                        e.attributes().flatten().find(|a| a.key.as_ref() == key.as_bytes()).map(|a| String::from_utf8_lossy(&a.value).into_owned())
                    };
                    if attr("TargetMode").as_deref() == Some("External") {
                        continue;
                    }
                    let target = resolve(rels, &attr("Target").unwrap());
                    assert!(existing.contains(&target), "{rels} points at {target}");
                    checked += 1;
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    assert!(checked > 20, "only {checked} relationships were checked");
}

#[test]
fn every_xml_part_is_well_formed() {
    let out = showcase();
    for name in names(&out.bytes).into_iter().filter(|n| n.ends_with(".xml") || n.ends_with(".rels")) {
        let xml = part(&out.bytes, &name);
        let mut reader = Reader::from_str(&xml);
        loop {
            match reader.read_event() {
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(e) => panic!("{name} is not well formed: {e}"),
            }
        }
    }
}

#[test]
fn shapes_are_native() {
    let xml = part(&showcase().bytes, "ppt/slides/slide6.xml");
    for expected in ["prst=\"ellipse\"", "<a:tbl>", "<p:pic>", "tailEnd type=\"triangle\""] {
        assert!(xml.contains(expected), "{expected}");
    }
}

#[test]
fn a_title_is_a_title_placeholder() {
    let out = showcase();
    let xml = part(&out.bytes, "ppt/slides/slide2.xml");
    assert!(xml.contains("type=\"title\""));
    assert!(xml.contains("The content layout"));
    assert!(part(&out.bytes, "ppt/slides/_rels/slide2.xml.rels").contains("slideLayout1.xml"), "titleOnly");
    // A slide with no title uses the blank layout.
    assert!(part(&out.bytes, "ppt/slides/_rels/slide5.xml.rels").contains("slideLayout2.xml"), "blank");
}

#[test]
fn click_steps_become_animations() {
    let out = export("<Box x=\"0\" y=\"0\" w=\"99\" h=\"99\" fill=\"red\" click=\"1\" enter=\"fade\">\n\nHi\n\n</Box>\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    assert!(xml.contains("presetID=\"10\""));
    assert!(xml.contains("animBg=\"1\""), "a filled box animates with its fill");
}

#[test]
fn a_transition_is_written() {
    let out = export("---\ntransition: fade\n---\n\n# A\n");
    assert!(part(&out.bytes, "ppt/slides/slide1.xml").contains("<p:fade/>"));
}

#[test]
fn notes_become_notes_slides() {
    let out = export("# A\n\n<Notes>\nSay hello.\n</Notes>\n");
    assert!(part(&out.bytes, "ppt/notesSlides/notesSlide1.xml").contains("Say hello."));
    assert!(has_part(&out.bytes, "ppt/notesMasters/notesMaster1.xml"));
}

#[test]
fn a_talk_without_notes_has_no_notes_master() {
    let out = export("# A\n");
    assert!(!has_part(&out.bytes, "ppt/notesMasters/notesMaster1.xml"));
}

fn photo_folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(showcase_folder().join("assets/photo.png"), dir.path().join("a.png")).unwrap();
    dir
}

#[test]
fn identical_pictures_are_stored_once() {
    let dir = photo_folder();
    let out = export_from(dir.path(), "# One\n\n![](a.png)\n\n---\n\n# Two\n\n![](a.png)\n");
    let media: Vec<String> = names(&out.bytes).into_iter().filter(|n| n.starts_with("ppt/media/")).collect();
    assert_eq!(media.len(), 1, "{media:?}");
    for n in 1..=2 {
        assert!(part(&out.bytes, &format!("ppt/slides/_rels/slide{n}.xml.rels")).contains(&media[0][4..]));
    }
}

#[test]
fn a_picture_file_is_stored_as_it_was_read() {
    let dir = photo_folder();
    let out = export_from(dir.path(), "# One\n\n![](a.png)\n");
    let mut stored = Vec::new();
    archive(&out.bytes).by_name("ppt/media/image1.png").unwrap().read_to_end(&mut stored).unwrap();
    assert_eq!(stored, std::fs::read(dir.path().join("a.png")).unwrap());
}

#[test]
fn links_become_hyperlinks() {
    let out = export("# A\n\n[one](https://example.com/x) and [two](https://example.com/x)\n");
    assert!(part(&out.bytes, "ppt/slides/slide1.xml").contains("hlinkClick"));
    let rels = part(&out.bytes, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains("TargetMode=\"External\""));
    assert_eq!(rels.matches("https://example.com/x").count(), 1, "one relationship for one address");
}

fn attr_of(xml: &str, tag: &str, key: &str) -> i64 {
    let start = xml.find(&format!("<{tag}")).unwrap_or_else(|| panic!("no {tag}"));
    let rest = &xml[start..];
    let at = rest.find(&format!("{key}=\"")).unwrap() + key.len() + 2;
    rest[at..].split('"').next().unwrap().parse().unwrap()
}

/// The centre of the `n`th shape of the slide (from 0), in EMU.
fn centre_of_shape(xml: &str, n: usize) -> (i64, i64) {
    let tree = &xml[xml.find("</p:grpSpPr>").unwrap()..];
    let at = tree.match_indices("<a:xfrm").nth(n).expect("a shape").0;
    let rest = &tree[at..];
    let (x, y) = (attr_of(rest, "a:off", "x"), attr_of(rest, "a:off", "y"));
    let (cx, cy) = (attr_of(rest, "a:ext", "cx"), attr_of(rest, "a:ext", "cy"));
    (x + cx / 2, y + cy / 2)
}

const UNIT: i64 = 6350;

#[test]
fn a_rotated_layer_turns_its_elements_around_its_centre() {
    // A layer of 400 x 200 at (100, 100) holding two shapes, turned or not. The outer box fills
    // the layer, so its centre stays; the inner one is off the centre and goes around it.
    let nested = |turn: &str| {
        format!("<Box x=\"100\" y=\"100\" w=\"400\" h=\"200\"{turn} fill=\"blue\">\n\n<Box x=\"0\" y=\"0\" w=\"100\" h=\"60\" fill=\"red\">\n\nHi\n\n</Box>\n\n</Box>\n")
    };
    let flat = part(&export(&nested("")).bytes, "ppt/slides/slide1.xml");
    let turned = part(&export(&nested(" rotate=\"90\"")).bytes, "ppt/slides/slide1.xml");
    assert!(!flat.contains("rot=\""));
    assert_eq!(turned.matches("rot=\"5400000\"").count(), 2, "both shapes take the layer's turn");
    let layer = (300 * UNIT, 200 * UNIT);
    assert_eq!(centre_of_shape(&turned, 0), layer);
    let inner = centre_of_shape(&flat, 1);
    assert_ne!(inner, layer, "the inner box has to be off the centre for this to mean anything");
    // 90 degrees clockwise on a screen with y down: (dx, dy) becomes (-dy, dx).
    let expected = (layer.0 - (inner.1 - layer.1), layer.1 + (inner.0 - layer.0));
    let got = centre_of_shape(&turned, 1);
    assert!((got.0 - expected.0).abs() <= 1 && (got.1 - expected.1).abs() <= 1, "{got:?} vs {expected:?}");
}

/// The first `a:pPr` of the paragraph holding `text`.
fn paragraph_properties<'a>(xml: &'a str, text: &str) -> &'a str {
    let run = xml.find(&format!("<a:t>{text}</a:t>")).unwrap_or_else(|| panic!("no run {text} in {xml}"));
    let start = xml[..run].rfind("<a:p>").expect("the run is in a paragraph");
    &xml[start..run]
}

#[test]
fn paragraphs_keep_the_line_height_and_gaps_of_the_slide() {
    let out = export("# T\n\nFirst\n\nSecond\n\n- item\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    let lines = "<a:lnSpc><a:spcPts val=\"2500\"/></a:lnSpc>";
    let gap = "<a:spcBef><a:spcPts val=\"1200\"/></a:spcBef>";
    let first = paragraph_properties(&xml, "First");
    assert!(first.contains(lines) && !first.contains("spcBef"), "{first}");
    let second = paragraph_properties(&xml, "Second");
    assert!(second.contains(&format!("{lines}{gap}")), "{second}");
    let item = paragraph_properties(&xml, "item");
    assert!(item.contains(&format!("{lines}{gap}<a:buClr>")), "{item}");
}

#[test]
fn a_bullet_is_the_colour_the_slide_draws_it_in() {
    let out = export("---\ncolor.text: #112233\ncolor.accent: #445566\n---\n\n# T\n\n- item\n\n<Text color=\"#778899\">\n\n- tinted\n\n</Text>\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    let item = paragraph_properties(&xml, "item");
    assert!(item.contains("<a:buClr><a:srgbClr val=\"112233\"/></a:buClr>"), "{item}");
    let tinted = paragraph_properties(&xml, "tinted");
    assert!(tinted.contains("<a:buClr><a:srgbClr val=\"778899\"/></a:buClr>"), "{tinted}");
}

#[test]
fn a_link_with_a_space_in_its_path_is_written_encoded() {
    let out = export("# A\n\n[a](<https://example.com/a b>)\n");
    let rels = part(&out.bytes, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains("Target=\"https://example.com/a%20b\""), "{rels}");
    assert!(out.notices.is_empty(), "{:?}", out.notices);
}

#[test]
fn a_link_with_leading_spaces_is_written_without_them() {
    let out = export("# A\n\n[a](<  https://example.com/a>)\n");
    let rels = part(&out.bytes, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains("Target=\"https://example.com/a\""), "{rels}");
}

#[test]
fn a_link_with_a_space_in_its_host_is_left_out_and_said_so() {
    let out = export("# A\n\n[a](<https://exa mple.com/a>)\n");
    assert!(!part(&out.bytes, "ppt/slides/slide1.xml").contains("hlinkClick"));
    assert!(!part(&out.bytes, "ppt/slides/_rels/slide1.xml.rels").contains("exa mple"));
    assert_eq!(out.notices.len(), 1, "{:?}", out.notices);
    assert!(out.notices[0].contains("exa mple.com"), "{:?}", out.notices);
}

#[test]
fn exporting_twice_gives_identical_bytes() {
    assert!(showcase().bytes == showcase().bytes);
}

#[test]
fn a_slide_with_an_error_still_exports() {
    let out = export("# One\n\n---\n\n<Box>\n\nnever closed\n\n---\n\n# Three\n");
    for n in 1..=3 {
        assert!(has_part(&out.bytes, &format!("ppt/slides/slide{n}.xml")), "slide{n}");
    }
    assert!(!has_part(&out.bytes, "ppt/slides/slide4.xml"));
}

#[test]
fn an_empty_talk_exports_one_slide() {
    let out = export("");
    assert!(has_part(&out.bytes, "ppt/slides/slide1.xml"));
    assert!(!has_part(&out.bytes, "ppt/slides/slide2.xml"));
}

#[test]
fn the_slide_is_sixteen_nine_in_exact_units() {
    let xml = part(&showcase().bytes, "ppt/presentation.xml");
    assert!(xml.contains("<p:sldSz cx=\"12192000\" cy=\"6858000\"/>"));
}

#[test]
fn the_title_of_the_talk_is_the_document_title() {
    let xml = part(&showcase().bytes, "docProps/core.xml");
    assert!(xml.contains("<dc:title>Showcase</dc:title>"));
}

fn tool_installed(name: &str, probe: &str) -> bool {
    let found = Command::new(name).arg(probe).output().is_ok();
    if !found {
        eprintln!("skipped: {name} is not installed");
    }
    found
}

#[test]
fn it_opens_in_libreoffice() {
    if !tool_installed("soffice", "--version") || !tool_installed("pdfinfo", "-v") || !tool_installed("pdftotext", "-v") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pptx = dir.path().join("showcase.pptx");
    std::fs::write(&pptx, showcase().bytes).unwrap();
    let profile = dir.path().join("profile");
    let converted = Command::new("soffice")
        .arg("--headless")
        .arg(format!("-env:UserInstallation=file://{}", profile.display()))
        .args(["--convert-to", "pdf", "--outdir"])
        .arg(dir.path())
        .arg(&pptx)
        .output()
        .expect("soffice runs");
    assert!(converted.status.success(), "{}", String::from_utf8_lossy(&converted.stderr));
    let pdf = dir.path().join("showcase.pdf");
    let info = Command::new("pdfinfo").arg(&pdf).output().unwrap();
    let info = String::from_utf8_lossy(&info.stdout);
    assert!(info.lines().any(|l| l.starts_with("Pages:") && l.trim_end().ends_with(" 7")), "{info}");
    let text = Command::new("pdftotext").arg(&pdf).arg("-").output().unwrap();
    assert!(String::from_utf8_lossy(&text.stdout).contains("Stagepack Showcase"));
}

fn title_shape(xml: &str) -> &str {
    let at = xml.find("type=\"title\"").expect("a title placeholder");
    let start = xml[..at].rfind("<p:sp>").unwrap();
    &xml[start..at + xml[at..].find("</p:sp>").unwrap()]
}

#[test]
fn a_shape_with_no_text_has_no_text_build() {
    let out = export("<Shape kind=\"ellipse\" x=\"0\" y=\"0\" w=\"99\" h=\"99\" fill=\"red\" click=\"1\" />\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    assert!(xml.contains("presetID=\"1\""), "it still comes in on the click");
    assert!(!xml.contains("grpId") && !xml.contains("bldP"), "{xml}");
}

#[test]
fn a_title_is_placed_as_the_app_draws_it() {
    let xml = part(&export("# A title\n").bytes, "ppt/slides/slide1.xml");
    let title = title_shape(&xml);
    assert!(title.contains("anchor=\"t\""), "{title}");
    assert!(title.contains("lIns=\"0\"") && title.contains("tIns=\"0\""), "{title}");
    assert!(title.contains("<a:noAutofit/>") && !title.contains("normAutofit"), "{title}");
}

#[test]
fn a_rotated_title_is_still_a_placeholder() {
    let xml = part(&export("---\nregion.title: x=100 y=100 w=500 h=100 rotate=30\n---\n\n# T\n").bytes, "ppt/slides/slide1.xml");
    let title = title_shape(&xml);
    assert!(title.contains("rot=\"1800000\""), "{title}");
}

#[test]
fn only_web_and_mail_links_are_written() {
    let out = export(concat!(
        "# A\n\n[a](file:///etc/passwd) [b](javascript:alert(1)) [c](\\\\server\\share\\x) [d]() ",
        "[e](https://example.com/ok) [f](  MAILTO:me@example.com)\n"
    ));
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    let rels = part(&out.bytes, "ppt/slides/_rels/slide1.xml.rels");
    assert_eq!(xml.matches("hlinkClick").count(), 2, "{xml}");
    assert!(rels.contains("https://example.com/ok") && rels.to_lowercase().contains("mailto:me@example.com"), "{rels}");
    for bad in ["file:", "javascript:", "server"] {
        assert!(!rels.contains(bad), "{rels}");
    }
    for word in ["a", "b", "c", "d"] {
        assert!(xml.contains(&format!("<a:t>{word}</a:t>")), "the text of {word} stays");
    }
    assert!(out.notices.iter().any(|n| n.contains("file:///etc/passwd")), "{:?}", out.notices);
    assert!(out.notices.iter().any(|n| n.contains("javascript:")), "{:?}", out.notices);
}

mod probes {
    use toolkit::prelude::*;

    #[component]
    pub fn Count(ctx: &Ctx) -> Element {
        text(ctx.steps(3).to_string())
    }

    #[component]
    pub fn Wedge() -> Element {
        path("M0 0 L100 0 L100 100 Z", 100.0, 100.0).fill(Color::parse("red").unwrap())
    }
}

fn export_with_probes(source: &str) -> PptxOutput {
    let dir = tempfile::tempdir().unwrap();
    let mut registry = slides_engine::builtin_registry();
    registry.add(probes::Count_component());
    registry.add(probes::Wedge_component());
    let files = || FolderFiles::new(dir.path().to_path_buf());
    let mut deck = Deck::with_registry(Box::new(files()), Fonts::bundled_only(), source.to_string(), registry);
    write_pptx(&mut deck, &files()).expect("the export succeeds")
}

#[test]
fn a_component_that_varies_is_noted_when_exported() {
    let out = export_with_probes("# Steps\n\n<Count />\n\n<Count />\n\n---\n\n# Still\n");
    let wanted = "Slide 1: Count changes as the talk plays, so PowerPoint shows it in its last state";
    assert_eq!(out.notices.iter().filter(|n| *n == wanted).count(), 1, "{:?}", out.notices);
    assert!(!out.notices.iter().any(|n| n.starts_with("Slide 2:")), "{:?}", out.notices);
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    assert!(xml.contains(">3<"), "the last step: {xml}");
}

#[test]
fn a_slide_with_a_path_exports_a_freeform_through_write_pptx() {
    let out = export_with_probes("<Wedge />\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    assert!(xml.contains("<a:custGeom>") && !xml.contains("<p:pic>"), "{xml}");
}

const ONE_HIDDEN: &str = "# One\n\n---\nhidden: true\n---\n\n# Two\n\n---\n\n# Three\n";

#[test]
fn a_hidden_slide_is_hidden_in_powerpoint_too() {
    let out = export(ONE_HIDDEN);
    assert!(has_part(&out.bytes, "ppt/slides/slide2.xml"), "the slide is kept");
    assert!(part(&out.bytes, "ppt/slides/slide2.xml").contains("<p:sld show=\"0\" "));
    for shown in [1, 3] {
        assert!(!part(&out.bytes, &format!("ppt/slides/slide{shown}.xml")).contains("show="), "slide {shown}");
    }
    assert!(part(&out.bytes, "ppt/presentation.xml").matches("<p:sldId ").count() == 3);
}

#[test]
fn an_empty_line_exports_the_same_in_either_spelling() {
    let slide = |line: &str| part(&export(&format!("# T\n\nFirst\n\n{line}\n\nThird\n")).bytes, "ppt/slides/slide1.xml");
    let new = slide("&nbsp;");
    assert_eq!(new, slide("**<Text></Text>**"));
    assert!(!new.contains('\u{a0}') && !new.contains("&#160;") && !new.contains("nbsp"), "no space is written for it: {new}");
}

#[test]
fn a_terminal_recording_is_a_picture_of_its_last_screen() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    let cast = slides_terminal::make_test_cast(40, 6, &[(0.1, "o", "$ echo hi\r\nhi\r\n$ ")]);
    std::fs::write(dir.path().join("assets/run.cast"), cast).unwrap();
    let out = export_from(dir.path(), "# One\n\n<Terminal src=\"assets/run.cast\" x=\"100\" y=\"200\" w=\"960\" h=\"540\" rotate=\"10\" click=\"1\" />\n");
    let slide = part(&out.bytes, "ppt/slides/slide1.xml");
    assert_eq!(slide.matches("<p:pic>").count(), 1, "{slide}");
    assert!(slide.contains(r#"<a:xfrm rot="600000">"#) && slide.contains("<p:par>"), "turned as the slide turns it, and on its click: {slide}");
    let media: Vec<String> = names(&out.bytes).into_iter().filter(|n| n.starts_with("ppt/media/")).collect();
    assert_eq!(media.len(), 1, "{media:?}");
    let mut png = Vec::new();
    archive(&out.bytes).by_name(&media[0]).unwrap().read_to_end(&mut png).unwrap();
    let picture = tiny_skia::Pixmap::decode_png(&png).unwrap();
    assert!((1920..=1921).contains(&picture.width()) && (1080..=1081).contains(&picture.height()), "drawn at twice its size: {} by {}", picture.width(), picture.height());
    let corner = picture.pixel(4, 4).unwrap();
    assert_eq!((corner.red(), corner.green(), corner.blue()), (0x18, 0x18, 0x18), "the screen's own dark background");
    // One that can't be read is a picture of its panel.
    std::fs::write(dir.path().join("assets/run.cast"), b"just some words").unwrap();
    let out = export_from(dir.path(), "# One\n\n<Terminal src=\"assets/run.cast\" x=\"100\" y=\"200\" w=\"960\" h=\"540\" />\n");
    assert_eq!(part(&out.bytes, "ppt/slides/slide1.xml").matches("<p:pic>").count(), 1);
    assert!(out.notices.iter().any(|notice| notice.contains("This file isn't a terminal recording.")), "{:?}", out.notices);
}

#[test]
fn a_web_page_is_a_picture_in_powerpoint() {
    let out = export("# One\n\n<Web src=\"http://127.0.0.1:8765/\" x=\"100\" y=\"200\" w=\"960\" h=\"540\" />\n");
    let slide = part(&out.bytes, "ppt/slides/slide1.xml");
    assert_eq!(slide.matches("<p:pic>").count(), 1, "{slide}");
    assert!(slide.contains(r#"descr="Web page: http://127.0.0.1:8765/""#), "{slide}");
}

#[test]
fn a_linked_word_in_a_pictured_title_draws_nothing() {
    let out = export("# See [the spec](https://example.org) <Box>new</Box>\n\nBody words.\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    assert_eq!(xml.matches("<p:pic>").count(), 1, "{xml}");
    let title = title_shape(&xml);
    assert!(title.contains("the spec"), "{title}");
    // PowerPoint draws a link in the theme's link colour, whatever the run's own, so the unseen
    // title has none.
    assert!(!title.contains("hlinkClick"), "{title}");
}

#[test]
fn a_title_with_a_chip_is_a_picture_and_still_the_title() {
    let out = export("# Plan <Box>new</Box>\n\nBody words.\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    // It looks as it did: the title box is one picture.
    assert_eq!(xml.matches("<p:pic>").count(), 1, "{xml}");
    // And the title's words are in the title placeholder, for the outline and for readers.
    let title = title_shape(&xml);
    let words: String = title.split("<a:t>").skip(1).filter_map(|piece| piece.split("</a:t>").next()).collect();
    assert_eq!(words, "Plan new", "{title}");
    for hidden in ['\u{FFF9}', '\u{FFFB}', '\u{FFFC}', '\u{2063}'] {
        assert!(!title.contains(hidden), "{hidden:?} in {title}");
    }
    // It draws nothing: no fill, and its text fully transparent.
    assert!(title.contains("<a:noFill/>"), "{title}");
    assert!(title.contains("<a:alpha val=\"0\"/>"), "{title}");
    // It's under the picture.
    assert!(xml.find("type=\"title\"").unwrap() < xml.find("<p:pic>").unwrap());
}

#[test]
fn a_see_through_fill_keeps_its_alpha() {
    let out = export("# T\n\n<Box x=\"100\" y=\"100\" w=\"400\" h=\"300\" fill=\"#00000080\" />\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    assert!(xml.contains("<a:alpha val=\"50196\"/>"), "{xml}");
}

#[test]
fn a_fading_box_is_a_gradient_fill() {
    let box_with = |attrs: &str| format!("<Box x=\"100\" y=\"100\" w=\"600\" h=\"300\" fill=\"#ff0000\" fill-to=\"#0000ff80\" {attrs} />\n");
    let out = export(&box_with(""));
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    assert!(xml.contains("<a:gradFill"), "{xml}");
    assert_eq!(xml.matches("<a:gs ").count(), 2, "{xml}");
    assert!(xml.contains("<a:gs pos=\"0\">") && xml.contains("<a:gs pos=\"100000\">"), "{xml}");
    assert!(xml.contains("<a:lin ang=\"0\""), "{xml}");
    assert!(xml.contains("<a:alpha val=\"50196\"/>"), "{xml}");
    let down = part(&export(&box_with("fill-direction=\"down\"")).bytes, "ppt/slides/slide1.xml");
    assert!(down.contains("<a:lin ang=\"5400000\""), "{down}");
}

#[test]
fn the_footer_is_text_in_powerpoint() {
    let out = export("---\nfooter: Example talk\n---\n\n# One\n\n---\n\n# Two\n");
    for (n, page) in [(1, "1 / 2"), (2, "2 / 2")] {
        let xml = part(&out.bytes, &format!("ppt/slides/slide{n}.xml"));
        assert!(xml.contains("<a:t>Example talk</a:t>"), "slide {n}: {xml}");
        assert!(xml.contains(&format!("<a:t>{page}</a:t>")), "slide {n}");
    }
}

#[test]
fn the_page_number_box_is_wide_enough_not_to_wrap() {
    let out = export("---\nfooter: Example talk\n---\n\n# One\n\n---\n\n# Two\n");
    let xml = part(&out.bytes, "ppt/slides/slide1.xml");
    let at = xml.find("<a:t>1 / 2</a:t>").expect("the page number");
    let start = xml[..at].rfind("<p:sp>").expect("its shape");
    let shape = &xml[start..at];
    let ext = shape.split("<a:ext cx=\"").nth(1).expect("its size");
    let cx: f64 = ext.split('"').next().unwrap().parse().unwrap();
    // The band is 1728 of the slide's 1920 across, 6350 EMU to a pixel; at least half of it.
    assert!(cx >= 864.0 * 6350.0, "the page number's box is {} EMU wide: {shape}", cx);
}
