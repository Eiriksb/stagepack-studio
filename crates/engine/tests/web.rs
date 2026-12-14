//! A live web page on a slide: read from its tag into a layer with a still picture and notices.

use std::collections::HashMap;

use slides_engine::*;

struct MapFiles(HashMap<String, Vec<u8>>);

impl TalkFiles for MapFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }
}

fn deck_of(source: &str, files: &[(&str, Vec<u8>)]) -> Deck {
    let files = MapFiles(files.iter().map(|(path, bytes)| (path.to_string(), bytes.clone())).collect());
    Deck::open(Box::new(files), Fonts::bundled_only(), source.to_string())
}

fn png() -> Vec<u8> {
    let mut pixmap = Pixmap::new(16, 9).unwrap();
    pixmap.fill(tiny_skia::Color::from_rgba8(30, 90, 160, 255));
    pixmap.encode_png().unwrap()
}

fn tag(attrs: &str) -> String {
    format!("<Web {attrs} x=\"100\" y=\"100\" w=\"1000\" h=\"560\" />\n")
}

/// The one web page of slide 0, and the slide's notices.
fn read(source: &str, files: &[(&str, Vec<u8>)]) -> (WebOn, LayerSpec, Vec<String>) {
    let mut deck = deck_of(source, files);
    let webs = deck.webs_at(0);
    assert_eq!(webs.len(), 1, "{webs:?}");
    let (layer, on) = webs[0].clone();
    let spec = deck.specs(0)[layer].clone();
    (on, spec, deck.notices(0))
}

/// The words the items of `layer` write.
fn words(layer: &LayerSpec) -> Vec<String> {
    layer
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Text { text, .. } => Some(text.buffer.layout_runs().map(|run| run.text.to_string()).collect::<Vec<_>>().join(" ")),
            _ => None,
        })
        .collect()
}

fn has_picture(layer: &LayerSpec) -> bool {
    layer.items.iter().any(|item| matches!(item, DisplayItem::Picture { .. }))
}

const SRC_REFUSED: &str = "A web page's src must be an http or https address on this computer (localhost, 127.0.0.1 or [::1]), not ";

#[test]
fn a_placed_web_tag_is_a_layer_with_its_settings() {
    let source = "<Web src=\"http://127.0.0.1:8765/studio.html\" run=\"make up\" stop=\"make down\" wait=\"30\" poster=\"assets/p.png\" x=\"100\" y=\"100\" w=\"1000\" h=\"560\"/>\n";
    let mut deck = deck_of(source, &[("assets/p.png", png())]);
    let webs = deck.webs_at(0);
    assert_eq!(webs.len(), 1);
    let on = &webs[0].1;
    assert_eq!(on.src, "http://127.0.0.1:8765/studio.html");
    assert_eq!(on.run.as_deref(), Some("make up"));
    assert_eq!(on.stop.as_deref(), Some("make down"));
    assert_eq!(on.wait_secs, 30);
    assert_eq!(on.poster.as_deref(), Some("assets/p.png"));
    assert_eq!(on.rect, Rect { x: 100.0, y: 100.0, w: 1000.0, h: 560.0 });
    assert_eq!(deck.notices(0), Vec::<String>::new());
    assert_eq!(deck.webs(), vec![(0, webs[0].0, on.clone())]);
}

#[test]
fn wait_defaults_to_90_and_a_bad_wait_says_so() {
    let (on, _, notices) = read(&tag("src=\"http://localhost:3000/\""), &[]);
    assert_eq!(on.wait_secs, 90);
    assert_eq!(notices, Vec::<String>::new());
    for value in ["0", "601", "soon"] {
        let (on, _, notices) = read(&tag(&format!("src=\"http://localhost:3000/\" wait=\"{value}\"")), &[]);
        assert_eq!(on.wait_secs, 90, "{value}");
        assert_eq!(notices, [format!("wait={value} isn't a number of seconds from 1 to 600, so it waits 90.")]);
    }
    let (on, _, _) = read(&tag("src=\"http://localhost:3000/\" wait=\"600\""), &[]);
    assert_eq!(on.wait_secs, 600);
}

#[test]
fn a_lookalike_address_is_refused() {
    for src in [
        "http://localhost.example.com/",
        "http://127.0.0.1.nip.io/",
        "http://localhost@example.com/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "ftp://127.0.0.1/",
        "http://192.168.1.2/",
    ] {
        assert!(!web_address_ok(src), "{src}");
        let (on, spec, notices) = read(&tag(&format!("src=\"{src}\"")), &[]);
        assert_eq!(on.src, "", "{src}");
        assert_eq!(notices, [format!("{SRC_REFUSED}{src}.")], "{src}");
        assert_eq!(words(&spec).first().map(String::as_str), Some("Web page"), "{src}");
        assert!(!has_picture(&spec));
    }
}

#[test]
fn local_addresses_are_allowed() {
    for src in ["http://localhost:3000/a?b=c#d", "https://127.0.0.1/", "http://[::1]:8765/studio.html", "HTTP://LOCALHOST/"] {
        assert!(web_address_ok(src), "{src}");
        let (on, _, notices) = read(&tag(&format!("src=\"{src}\"")), &[]);
        assert_eq!(on.src, src);
        assert_eq!(notices, Vec::<String>::new(), "{src}");
    }
    // Nothing else sneaks through: ports, user info and stray characters.
    for src in ["http://localhost:abc/", "http://localhost:99999/", "http://localhost\\@evil.com/", "http://local host/", "http://[::2]/", "http://localhost.", "localhost:3000"] {
        assert!(!web_address_ok(src), "{src}");
    }
}

#[test]
fn no_src_says_so() {
    let (on, spec, notices) = read("<Web x=\"100\" y=\"100\" w=\"1000\" h=\"560\" />\n", &[]);
    assert_eq!(on.src, "");
    assert_eq!(notices, ["A <Web> has no src, so it shows nothing."]);
    assert_eq!(words(&spec).first().map(String::as_str), Some("Web page"));
}

#[test]
fn unplaced_web_says_so() {
    let mut deck = deck_of("<Web src=\"http://localhost:3000/\" />\n", &[]);
    assert!(deck.webs_at(0).is_empty());
    assert_eq!(deck.notices(0), ["A <Web> needs a place on the slide: give it x, y, w and h."]);
}

#[test]
fn web_in_a_sentence_says_so() {
    let mut deck = deck_of("Words <Web src=\"http://localhost:3000/\" x=\"10\" y=\"10\" w=\"400\" h=\"300\" /> more\n", &[]);
    assert!(deck.notices(0).contains(&"A Web written inside a sentence can't be placed. Put it on lines of its own, with a blank line before and after.".to_string()), "{:?}", deck.notices(0));
}

#[test]
fn run_without_poster_is_a_notice() {
    let (_, _, notices) = read(&tag("src=\"http://localhost:3000/\" run=\"make up\""), &[]);
    assert_eq!(notices, ["A <Web> with a run needs a poster: it shows until the page answers, and in exports."]);
}

#[test]
fn a_poster_wins_over_the_card() {
    let (_, spec, notices) = read(&tag("src=\"http://localhost:3000/\" run=\"make up\" poster=\"assets/p.png\""), &[("assets/p.png", png())]);
    assert_eq!(notices, Vec::<String>::new());
    assert!(has_picture(&spec));
    assert!(!words(&spec).iter().any(|word| word == "Web page"), "{:?}", words(&spec));
}

#[test]
fn an_unreadable_poster_says_so_and_shows_the_card() {
    let (on, spec, notices) = read(&tag("src=\"http://localhost:3000/\" run=\"make up\" poster=\"assets/gone.png\""), &[]);
    assert_eq!(notices, ["The poster assets/gone.png can't be read, so the box shows the address."]);
    assert_eq!(on.poster.as_deref(), Some("assets/gone.png"));
    assert!(!has_picture(&spec));
    assert_eq!(words(&spec), ["Web page", "http://localhost:3000/"]);
}

#[test]
fn a_web_box_covers_text() {
    let mut deck = deck_of("# Example talk\n\n<Web src=\"http://localhost:3000/\" x=\"0\" y=\"0\" w=\"1920\" h=\"1080\" />\n", &[]);
    assert_eq!(deck.notices(0), ["Region title's text is under the Web at 0, 0."]);
}

#[test]
fn a_web_tag_has_a_form_and_a_default_size() {
    let mut deck = deck_of("", &[]);
    let schema = deck.component_schema("Web").expect("a built-in");
    let names: Vec<&str> = schema.props.iter().map(|field| field.name.as_str()).collect();
    assert_eq!(names, ["src", "run", "stop", "wait", "poster"]);
    assert_eq!(deck.default_size("Web", &[]), (1280.0, 720.0));
}

#[test]
fn web_problem_says_why_a_page_cannot_be_shown() {
    let source = "<Web src=\"file:///etc/passwd\" x=\"100\" y=\"100\" w=\"1000\" h=\"560\" />\n";
    let mut deck = deck_of(source, &[]);
    let range = 0..source.trim_end().len();
    assert_eq!(deck.web_problem(0, &range), Some(format!("{SRC_REFUSED}file:///etc/passwd.")));
    let source = "<Web src=\"http://localhost/\" x=\"100\" y=\"100\" w=\"1000\" h=\"560\" />\n";
    let mut deck = deck_of(source, &[]);
    assert_eq!(deck.web_problem(0, &(0..source.trim_end().len())), None);
}

#[test]
fn each_web_page_has_its_own_problem() {
    let place = "x=\"100\" y=\"100\" w=\"400\" h=\"300\"";
    let tags = [
        format!("<Web src=\"file:///a\" {place} />"),
        format!("<Web src=\"http://localhost/\" {place} />"),
        format!("<Web src=\"ftp://b/\" {place} />"),
        format!("<Web {place} />"),
    ];
    let source = tags.join("\n\n") + "\n";
    let mut deck = deck_of(&source, &[]);
    let problem = |deck: &mut Deck, tag: &str| {
        let at = source.find(tag).unwrap();
        deck.web_problem(0, &(at..at + tag.len()))
    };
    assert_eq!(problem(&mut deck, &tags[0]), Some(format!("{SRC_REFUSED}file:///a.")));
    assert_eq!(problem(&mut deck, &tags[1]), None);
    assert_eq!(problem(&mut deck, &tags[2]), Some(format!("{SRC_REFUSED}ftp://b/.")));
    assert_eq!(problem(&mut deck, &tags[3]), Some("A <Web> has no src, so it shows nothing.".to_string()));
}

#[test]
fn a_web_layer_at_a_moment_has_its_source_click_and_id() {
    let source = "<Web id=\"demo\" click=\"1\" src=\"http://localhost:3000/\" x=\"100\" y=\"100\" w=\"1000\" h=\"560\" />\n";
    let mut deck = deck_of(source, &[]);
    let webs = deck.web_layers_at(0, Moment::at(1, 0.0));
    assert_eq!(webs.len(), 1, "{webs:?}");
    let web = &webs[0];
    assert_eq!(web.layer, deck.webs_at(0)[0].0);
    assert_eq!(web.click, Some(1));
    assert_eq!(web.id.as_deref(), Some("demo"));
    let written = web.source.clone().expect("where its tag is written");
    assert!(source[written].starts_with("<Web"));
    assert_eq!(web.on, deck.webs_at(0)[0].1);
    assert!(deck.web_layers_at(1, Moment::at(0, 0.0)).is_empty());
}
