//! The address rule and the baked-set rule are written three times: in the engine, in the Slidev
//! add-on, which can't use the engine, and in the app's bake. They must agree.


use slides_engine::{Deck, FolderFiles, Fonts};
use slides_format::{Block, Tag, parse_talk};
use stagepack_studio::addons;

const ADDRESSES: &[&str] = &[
    "http://127.0.0.1:8765/studio.html",
    "http://localhost:8000/",
    "http://[::1]:3000/x",
    "https://localhost/",
    "HTTP://LOCALHOST:3000/a",
    "http://[::1]:8080",
    "http://localhost:",
    "http://127.0.0.1.evil.com",
    "http://localhost@evil.com",
    "http://user:pw@localhost/",
    "http://[::1]x",
    "http://localhost:99999/",
    "http://localhost:65536/",
    "http://localhost:65535/",
    "http://example.com/",
    "http://localhost\\evil/",
    "http://local host/",
    "file:///tmp/x",
    "javascript:alert(1)",
    "",
];

#[test]
fn the_engines_and_the_addons_address_rules_agree() {
    for src in ADDRESSES {
        assert_eq!(slides_engine::web_address_ok(src), slidev_addon::export::web_address_ok(src), "{src:?}");
    }
    // The table holds both kinds.
    assert!(ADDRESSES.iter().any(|src| slides_engine::web_address_ok(src)) && ADDRESSES.iter().any(|src| !slides_engine::web_address_ok(src)));
}

fn web_tags(blocks: &[Block], found: &mut Vec<Tag>) {
    for block in blocks {
        if let Block::Tag(tag) = block {
            if tag.name == "Web" {
                found.push(tag.clone());
            }
            web_tags(&tag.children, found);
        }
    }
}

/// A talk of one slide, with a placed `<Web>` for each address.
fn talk_of(addresses: &[&str]) -> String {
    let webs: String = addresses.iter().enumerate().map(|(at, src)| format!("<Web src=\"{src}\" x=\"100\" y=\"{}\" w=\"96\" h=\"54\" />\n\n", 100 + at * 60)).collect();
    format!("# Page\n\n{webs}")
}

fn baked_names(source: &str) -> Vec<(usize, String)> {
    let mut deck = Deck::open(Box::new(FolderFiles::new(std::env::temp_dir())), Fonts::with_system_fallback(), source.to_string());
    let bundle = addons::bake::bake(&mut deck);
    let (_, index) = bundle.iter().find(|(name, _)| name == "baked/index.json").expect("an index");
    let index: Vec<serde_json::Value> = serde_json::from_slice(index).unwrap();
    index.iter().map(|entry| (entry["n"].as_u64().unwrap() as usize, entry["tag"].as_str().unwrap().to_string())).collect()
}

#[test]
fn the_app_bakes_what_the_addon_says_is_baked() {
    // Only the addresses that read as an attribute value can be placed in a tag here.
    let addresses: Vec<&str> = ADDRESSES.iter().copied().filter(|src| !src.is_empty() && !src.contains('\\') && !src.contains(' ')).collect();
    let source = talk_of(&addresses);
    let talk = parse_talk(&source);
    let mut tags = Vec::new();
    web_tags(&talk.slides[0].blocks, &mut tags);
    assert_eq!(tags.len(), addresses.len());
    // The add-on numbers the baked tags in order, so the app must have drawn exactly those.
    let expected: Vec<(usize, String)> = tags.iter().filter(|tag| slidev_addon::is_baked_tag(tag)).enumerate().map(|(n, tag)| (n, tag.name.clone())).collect();
    assert_eq!(baked_names(&source), expected);
    assert!(!expected.is_empty() && expected.len() < tags.len());
}

#[test]
fn bake_skips_an_allowed_page_and_the_export_lines_up() {
    let source = "# Page\n\n<Web src=\"http://127.0.0.1:8765/\" x=\"100\" y=\"150\" w=\"400\" h=\"225\" />\n\n<Web src=\"http://example.com/\" x=\"600\" y=\"150\" w=\"400\" h=\"225\" />\n\n<Icon name=\"star\" x=\"100\" y=\"500\" w=\"64\" h=\"64\" />\n";
    // The refused page is the first part drawn, and the icon the second.
    assert_eq!(baked_names(source), [(0, "Web".to_string()), (1, "Icon".to_string())]);
    let mut deck = Deck::open(Box::new(FolderFiles::new(std::env::temp_dir())), Fonts::with_system_fallback(), source.to_string());
    let mut files = addons::bake::bake(&mut deck);
    files.insert(0, ("slides.md".to_string(), source.as_bytes().to_vec()));
    let (out, report) = slidev_addon::export(&slidev_addon::ExportArgs { title: "Example talk".into() }, &files).expect("the export finishes");
    let markdown = String::from_utf8(out.iter().find(|(name, _)| name == "slides.md").unwrap().1.clone()).unwrap();
    assert_eq!(markdown.matches("<iframe").count(), 1, "{markdown}");
    assert!(markdown.contains("src=\"http://127.0.0.1:8765/\""), "{markdown}");
    assert!(markdown.contains("stagepack-baked/1-0.png") && markdown.contains("stagepack-baked/1-1.png"), "{markdown}");
    assert!(report.notices.is_empty(), "{:?}", report.notices);
}
