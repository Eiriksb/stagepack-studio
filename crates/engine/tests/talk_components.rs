use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slides_components::{BuildEntry, BuildIndex, INDEX_FILE, MEMORY_LIMIT_BYTES, source_hash};
use slides_engine::*;
use toolkit::{Children, Ctx, Element, Registry, component, text};

// Modules, written in WAT, that answer with fixed JSON.

/// Where a module's schema sits in its memory.
const SCHEMA_AT: u32 = 1024;
/// Where its answers sit.
const ANSWER_AT: u32 = 8192;
/// Where what it looks for sits.
const NEEDLE_AT: u32 = 6144;
/// Where `alloc` starts handing out room, past everything else.
const HEAP_AT: u32 = 4 * 65536;
const READ_ASSET: &str = r#"(import "toolkit" "read_asset" (func $read_asset (param i32 i32) (result i64)))"#;

/// Whether `$len` bytes at `$ptr` hold the `$nlen` bytes at `$needle`.
const CONTAINS: &str = r#"
  (func $contains (param $ptr i32) (param $len i32) (param $needle i32) (param $nlen i32) (result i32)
    (local $i i32) (local $j i32)
    (block $absent
      (loop $outer
        (br_if $absent (i32.gt_u (i32.add (local.get $i) (local.get $nlen)) (local.get $len)))
        (local.set $j (i32.const 0))
        (block $differs
          (loop $inner
            (if (i32.eq (local.get $j) (local.get $nlen)) (then (return (i32.const 1))))
            (br_if $differs (i32.ne
              (i32.load8_u (i32.add (local.get $ptr) (i32.add (local.get $i) (local.get $j))))
              (i32.load8_u (i32.add (local.get $needle) (local.get $j)))))
            (local.set $j (i32.add (local.get $j) (i32.const 1)))
            (br $inner)))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $outer)))
    (i32.const 0))"#;

fn data(at: u32, bytes: &[u8]) -> String {
    let escaped: String = bytes.iter().map(|byte| format!("\\{byte:02x}")).collect();
    format!(r#"(data (i32.const {at}) "{escaped}")"#)
}

fn packed(at: u32, len: usize) -> i64 {
    ((u64::from(at) << 32) | len as u64) as i64
}

/// A module that calls itself `name`, with `extra` at its top level and `render` as the
/// body of `render(ptr, len) -> i64`.
fn module(name: &str, imports: &str, extra: &str, render: &str) -> Vec<u8> {
    module_of_pages(name, imports, extra, render, 8, HEAP_AT)
}

/// As `module`, with `pages` of memory and `alloc` starting at `heap`.
fn module_of_pages(name: &str, imports: &str, extra: &str, render: &str, pages: u32, heap: u32) -> Vec<u8> {
    let schema = format!(r#"{{"name":"{name}","props":[],"children":true}}"#);
    module_with_schema(&schema, 1, imports, extra, render, pages, heap)
}

/// As `module_of_pages`, with `schema` for its schema, of interface `version`.
fn module_with_schema(schema: &str, version: u32, imports: &str, extra: &str, render: &str, pages: u32, heap: u32) -> Vec<u8> {
    let schema_data = data(SCHEMA_AT, schema.as_bytes());
    let schema_answer = packed(SCHEMA_AT, schema.len());
    let text = format!(
        r#"(module
  {imports}
  (memory (export "memory") {pages})
  (global $heap (mut i32) (i32.const {heap}))
  {schema_data}
  {extra}
  {CONTAINS}
  (func (export "abi_version") (result i32) (i32.const {version}))
  (func (export "alloc") (param $len i32) (result i32)
    (local $at i32)
    (local.set $at (global.get $heap))
    (global.set $heap (i32.add (global.get $heap) (local.get $len)))
    (local.get $at))
  (func (export "schema") (result i64) (i64.const {schema_answer}))
  (func (export "render") (param $ptr i32) (param $len i32) (result i64) {render}))"#
    );
    wat::parse_str(&text).unwrap_or_else(|error| panic!("{error}\n{text}"))
}

/// A module called `name` whose every render answers `answer`.
/// A module called `name` whose schema says it takes no content, answering `answer`.
fn answering_without_content(name: &str, answer: &str) -> Vec<u8> {
    let wasm = answering(name, answer);
    let (with, without) = (b"\"children\":true}", b"\"children\":false");
    let at = wasm.windows(with.len()).position(|window| window == with).expect("the schema is in the module");
    let mut wasm = wasm;
    wasm[at..at + without.len()].copy_from_slice(without);
    wasm[at + without.len()] = b'}';
    wasm
}

fn answering(name: &str, answer: &str) -> Vec<u8> {
    let extra = data(ANSWER_AT, answer.as_bytes());
    module(name, "", &extra, &format!("(i64.const {})", packed(ANSWER_AT, answer.len())))
}

/// A module called `name` that answers with the text `yes` if its input holds `needle`, and `no` if not.
fn looking_for(name: &str, needle: &str) -> Vec<u8> {
    let (yes, no) = (text_answer("yes"), text_answer("no"));
    let no_at = ANSWER_AT + yes.len() as u32;
    let extra = format!("{}\n{}\n{}", data(NEEDLE_AT, needle.as_bytes()), data(ANSWER_AT, yes.as_bytes()), data(no_at, no.as_bytes()));
    let render = format!(
        "(if (result i64) (call $contains (local.get $ptr) (local.get $len) (i32.const {NEEDLE_AT}) (i32.const {})) (then (i64.const {})) (else (i64.const {})))",
        needle.len(),
        packed(ANSWER_AT, yes.len()),
        packed(no_at, no.len())
    );
    module(name, "", &extra, &render)
}

/// A module called `name` that reads the asset at `path` and answers `yes` if it got it, and `no` if not.
fn reading(name: &str, path: &str) -> Vec<u8> {
    let (yes, no) = (text_answer("yes"), text_answer("no"));
    let no_at = ANSWER_AT + yes.len() as u32;
    let extra = format!("{}\n{}\n{}", data(NEEDLE_AT, path.as_bytes()), data(ANSWER_AT, yes.as_bytes()), data(no_at, no.as_bytes()));
    let render = format!(
        "(if (result i64) (i64.eqz (call $read_asset (i32.const {NEEDLE_AT}) (i32.const {}))) (then (i64.const {})) (else (i64.const {})))",
        path.len(),
        packed(no_at, no.len()),
        packed(ANSWER_AT, yes.len())
    );
    module(name, READ_ASSET, &extra, &render)
}

fn text_answer(text: &str) -> String {
    format!(r#"{{"element":{{"Text":{{"text":"{text}","size":null,"bold":false,"color":null}}}}}}"#)
}

// A talk's files, kept in memory.

#[derive(Clone, Default)]
struct Files(Rc<RefCell<BTreeMap<String, Vec<u8>>>>);

impl Files {
    fn put(&self, path: &str, bytes: impl Into<Vec<u8>>) {
        self.0.borrow_mut().insert(path.to_string(), bytes.into());
    }
}

impl TalkFiles for Files {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.borrow().get(path).cloned()
    }

    fn len(&self, path: &str) -> Option<u64> {
        self.0.borrow().get(path).map(|bytes| bytes.len() as u64)
    }

    fn names_in(&self, folder: &str) -> Vec<String> {
        let prefix = format!("{folder}/");
        let files = self.0.borrow();
        files.keys().filter(|name| name.strip_prefix(&prefix).is_some_and(|rest| !rest.contains('/'))).cloned().collect()
    }
}

/// The source of a component called `tag`.
fn source(tag: &str) -> String {
    format!("use toolkit::prelude::*;\n\n#[component]\nfn {tag}() -> Element {{\n    text(\"{tag}\")\n}}\n")
}

fn index(entries: &[(&str, &str, &str)]) -> Vec<u8> {
    let components = entries
        .iter()
        .map(|(tag, file, built_from)| BuildEntry { tag: tag.to_string(), file: file.to_string(), source_hash: source_hash(built_from.as_bytes()), origin: None })
        .collect();
    serde_json::to_vec(&BuildIndex { format: 1, components }).unwrap()
}

/// A talk of `slides`, with `components/hello.rs` for `Hello` built into `wasm`.
fn talk_with_hello(slides: &str, wasm: Vec<u8>) -> Files {
    let files = Files::default();
    files.put("slides.md", slides);
    files.put("components/hello.rs", source("Hello"));
    files.put("build/hello.wasm", wasm);
    files.put(INDEX_FILE, index(&[("Hello", "hello", &source("Hello"))]));
    files
}

fn open(files: &Files) -> Deck {
    let slides = String::from_utf8(files.read("slides.md").unwrap()).unwrap();
    Deck::open(Box::new(files.clone()), Fonts::bundled_only(), slides)
}

fn open_with(files: &Files, registry: Registry) -> Deck {
    let slides = String::from_utf8(files.read("slides.md").unwrap()).unwrap();
    Deck::with_registry(Box::new(files.clone()), Fonts::bundled_only(), slides, registry)
}

/// Every piece of text drawn on slide `index`, a paragraph at a time.
fn texts(deck: &mut Deck, index: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for spec in deck.specs(index) {
        for item in spec.items.iter() {
            if let DisplayItem::Text { text, .. } = item {
                lines.extend(text.buffer.lines.iter().map(|line| line.text().trim_end().to_string()));
            }
        }
    }
    lines
}

fn shows(deck: &mut Deck, index: usize, wanted: &str) -> bool {
    texts(deck, index).iter().any(|line| line == wanted)
}

fn dashed_outlines(deck: &mut Deck, index: usize) -> usize {
    deck.specs(index).iter().flat_map(|spec| spec.items.iter()).filter(|item| matches!(item, DisplayItem::Stroke { .. })).count()
}

fn info(deck: &Deck, tag: &str) -> ComponentInfo {
    deck.components().iter().find(|info| info.tag == tag).cloned().unwrap_or_else(|| panic!("no {tag} in {:?}", deck.components()))
}

fn has_problem(deck: &Deck, file: &str) -> bool {
    deck.component_problems().iter().any(|problem| problem.file == file)
}

#[test]
fn a_component_from_the_talk_draws_on_its_slide() {
    let files = talk_with_hello("# A slide\n\n<Hello />\n", answering("Hello", &text_answer("Hello from the talk")));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "Hello from the talk"), "{:?}", texts(&mut deck, 0));
    assert_eq!(deck.notices(0), Vec::<String>::new());
    assert_eq!(info(&deck, "Hello"), ComponentInfo { tag: "Hello".into(), file: "components/hello.rs".into(), state: ComponentState::UpToDate });
    assert_eq!(deck.component_problems(), &[]);
}

#[test]
fn its_tag_attributes_reach_it() {
    let files = talk_with_hello("<Hello name=\"Ada\" />\n\n---\n\n<Hello name=\"Bo\" />\n", looking_for("Hello", r#""name":"Ada""#));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "yes"), "{:?}", texts(&mut deck, 0));
    assert!(shows(&mut deck, 1, "no"), "{:?}", texts(&mut deck, 1));
}

#[test]
fn children_go_where_the_component_puts_them() {
    let answer = r#"{"element":{"Stack":{"horizontal":false,"gap":0.0,"children":[{"Text":{"text":"Before","size":null,"bold":false,"color":null}},"Children"]}}}"#;
    let files = talk_with_hello("<Hello>\n\nInside the tags\n\n</Hello>\n", answering("Hello", answer));
    let mut deck = open(&files);
    assert_eq!(texts(&mut deck, 0), ["Before", "Inside the tags"]);
}

/// A module called `name` that answers with the digits that follow `"items":` in its input,
/// as text, or with empty text if there are none.
fn echoing_items(name: &str) -> Vec<u8> {
    let needle = r#""items":"#;
    let prefix = r#"{"element":{"Text":{"text":""#;
    let suffix = r#"","size":null,"bold":false,"color":null}}}"#;
    let suffix_at = ANSWER_AT + 256;
    let out_at = ANSWER_AT + 1024;
    let extra = format!(
        r#"{}
  {}
  {}
  (func $find (param $ptr i32) (param $len i32) (param $needle i32) (param $nlen i32) (result i32)
    (local $i i32)
    (block $absent
      (loop $next
        (br_if $absent (i32.gt_u (i32.add (local.get $i) (local.get $nlen)) (local.get $len)))
        (if (call $contains (i32.add (local.get $ptr) (local.get $i)) (local.get $nlen) (local.get $needle) (local.get $nlen))
          (then (return (local.get $i))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $next)))
    (i32.const -1))
  (func $copy (param $to i32) (param $from i32) (param $n i32)
    (local $i i32)
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (i32.store8 (i32.add (local.get $to) (local.get $i)) (i32.load8_u (i32.add (local.get $from) (local.get $i))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $next))))"#,
        data(NEEDLE_AT, needle.as_bytes()),
        data(ANSWER_AT, prefix.as_bytes()),
        data(suffix_at, suffix.as_bytes()),
    );
    let render = format!(
        r#"(local $at i32) (local $end i32) (local $byte i32)
    (call $copy (i32.const {out_at}) (i32.const {ANSWER_AT}) (i32.const {prefix_len}))
    (local.set $end (i32.const {digits_at}))
    (local.set $at (call $find (local.get $ptr) (local.get $len) (i32.const {NEEDLE_AT}) (i32.const {needle_len})))
    (if (i32.ge_s (local.get $at) (i32.const 0))
      (then
        (local.set $at (i32.add (local.get $ptr) (i32.add (local.get $at) (i32.const {needle_len}))))
        (block $done
          (loop $next
            (br_if $done (i32.ge_u (local.get $at) (i32.add (local.get $ptr) (local.get $len))))
            (local.set $byte (i32.load8_u (local.get $at)))
            (br_if $done (i32.lt_u (local.get $byte) (i32.const 48)))
            (br_if $done (i32.gt_u (local.get $byte) (i32.const 57)))
            (i32.store8 (local.get $end) (local.get $byte))
            (local.set $end (i32.add (local.get $end) (i32.const 1)))
            (local.set $at (i32.add (local.get $at) (i32.const 1)))
            (br $next)))))
    (call $copy (local.get $end) (i32.const {suffix_at}) (i32.const {suffix_len}))
    (i64.or
      (i64.shl (i64.const {out_at}) (i64.const 32))
      (i64.extend_i32_u (i32.sub (i32.add (local.get $end) (i32.const {suffix_len})) (i32.const {out_at}))))"#,
        prefix_len = prefix.len(),
        digits_at = out_at + prefix.len() as u32,
        needle_len = needle.len(),
        suffix_len = suffix.len(),
    );
    module(name, "", &extra, &render)
}

#[test]
fn a_talk_component_learns_how_many_items_it_has() {
    for (inside, items) in [("- one\n- two\n- three", "3"), ("Just words", "1")] {
        let files = talk_with_hello(&format!("<Hello>\n\n{inside}\n\n</Hello>\n"), echoing_items("Hello"));
        let mut deck = open(&files);
        assert_eq!(texts(&mut deck, 0), [items], "{inside}");
    }
    // With none, it's left out, as the last app's builds were sent.
    let files = talk_with_hello("<Hello />\n", echoing_items("Hello"));
    let mut deck = open(&files);
    assert_eq!(texts(&mut deck, 0), [""]);
}

#[test]
fn words_placed_by_an_item_keep_their_source_range() {
    // The items last first, the second in capitals.
    let answer = r#"{"element":{"Stack":{"horizontal":false,"gap":0.0,"children":[{"Item":{"index":2}},{"Styled":{"style":{"caps":true},"child":{"Item":{"index":1}}}},{"Item":{"index":0}}]}}}"#;
    let source = "# T\n\n<Hello x=\"100\" y=\"300\" w=\"700\" h=\"500\">\n\n- one\n- two\n- three\n\n</Hello>\n";
    let files = talk_with_hello(source, answering("Hello", answer));
    let mut deck = open(&files);
    assert_eq!(texts(&mut deck, 0), ["T", "three", "TWO", "one"]);
    let layout = deck.text_layout(0);
    let flows = slides_format::text_flows_with(&slides_format::parse_talk(source), 0, &|name| deck.takes_content(name));
    let boxed = flows.iter().position(|flow| matches!(flow.place, slides_format::FlowPlace::Tag(_))).expect("its words are a flow");
    assert_eq!(flows[boxed].source[1].inline, source.find("two").unwrap()..source.find("two").unwrap() + 3, "the second paragraph is item two's");
    let tops: Vec<f32> = (0..3).map(|para| layout.caret(boxed, slides_format::Pos { para, offset: 0 }).expect("placed where it's drawn").top).collect();
    assert!(tops[2] < tops[1] && tops[1] < tops[0], "drawn last first: {tops:?}");
    let caret = layout.caret(boxed, slides_format::Pos { para: 1, offset: 1 }).unwrap();
    let hit = hit_in(&mut deck, caret.x + 1.0, caret.top + caret.height / 2.0);
    assert_eq!(hit, Hit::Text { flow: boxed, pos: slides_format::Pos { para: 1, offset: 1 } });
}

#[test]
fn words_placed_by_a_sub_item_keep_their_own_source_range() {
    // The lead last, the sub-items first, the second sub-item before the first.
    let answer = r#"{"element":{"Stack":{"horizontal":false,"gap":0.0,"children":[{"SubItem":{"index":0,"sub":1}},{"SubItem":{"index":0,"sub":0}},{"ItemLead":{"index":0}}]}}}"#;
    let source = "# T\n\n<Hello x=\"100\" y=\"300\" w=\"700\" h=\"500\">\n\n- lead\n  - first\n  - second\n\n</Hello>\n";
    let files = talk_with_hello(source, answering("Hello", answer));
    let mut deck = open(&files);
    assert_eq!(texts(&mut deck, 0), ["T", "second", "first", "lead"]);
    let layout = deck.text_layout(0);
    let flows = slides_format::text_flows_with(&slides_format::parse_talk(source), 0, &|name| deck.takes_content(name));
    let boxed = flows.iter().position(|flow| matches!(flow.place, slides_format::FlowPlace::Tag(_))).expect("its words are a flow");
    for (para, word) in [(0, "lead"), (1, "first"), (2, "second")] {
        let at = source.find(word).unwrap();
        assert_eq!(flows[boxed].source[para].inline, at..at + word.len(), "{word}");
        let caret = layout.caret(boxed, slides_format::Pos { para, offset: 1 }).expect("placed where it's drawn");
        let hit = hit_in(&mut deck, caret.x + 1.0, caret.top + caret.height / 2.0);
        assert_eq!(hit, Hit::Text { flow: boxed, pos: slides_format::Pos { para, offset: 1 } }, "{word}");
    }
}

#[test]
fn a_component_with_no_build_shows_that_it_needs_building() {
    let files = Files::default();
    files.put("slides.md", "<Hello />\n");
    files.put("components/hello.rs", source("Hello"));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "Hello needs building"), "{:?}", texts(&mut deck, 0));
    assert_eq!(dashed_outlines(&mut deck, 0), 1, "the placeholder");
    assert!(deck.notices(0).contains(&"Hello needs building".to_string()));
    assert_eq!(info(&deck, "Hello").state, ComponentState::NeedsBuilding);
}

#[test]
fn an_out_of_date_component_runs_its_last_build_and_says_so() {
    let files = talk_with_hello("<Hello />\n", answering("Hello", &text_answer("The last build")));
    files.put(INDEX_FILE, index(&[("Hello", "hello", "an older source")]));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "The last build"), "{:?}", texts(&mut deck, 0));
    assert_eq!(deck.notices(0), ["Hello is out of date, so this is its last build"]);
    assert_eq!(info(&deck, "Hello").state, ComponentState::OutOfDate);
}

#[test]
fn a_component_that_crashes_leaves_the_rest_of_the_slide_alone() {
    let files = talk_with_hello("# Still here\n\n<Hello />\n", module("Hello", "", "", "unreachable"));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "Still here"), "{:?}", texts(&mut deck, 0));
    assert!(shows(&mut deck, 0, "Hello: stopped working"), "{:?}", texts(&mut deck, 0));
    assert!(deck.notices(0).contains(&"Hello: stopped working".to_string()));
}

#[test]
fn a_slide_of_hanging_components_stays_within_its_budget() {
    let slides = "<Hang />\n\n".repeat(40);
    let files = Files::default();
    files.put("slides.md", slides);
    files.put("components/hang.rs", source("Hang"));
    files.put("build/hang.wasm", module("Hang", "", "", "(loop br 0) (i64.const 0)"));
    files.put(INDEX_FILE, index(&[("Hang", "hang", &source("Hang"))]));
    let mut deck = open(&files);
    let started = Instant::now();
    let lines = texts(&mut deck, 0);
    // Each stopped at its own limit, the 40 would take 10 s; the slide's budget stops them well
    // before that, with room for a loaded machine.
    assert!(started.elapsed() < Duration::from_secs(8), "took {:?}", started.elapsed());
    assert_eq!(lines.iter().filter(|line| line.starts_with("Hang: ")).count(), 40, "{lines:?}");
    assert_eq!(dashed_outlines(&mut deck, 0), 40);
}

#[test]
fn a_build_claiming_another_name_does_not_run() {
    let files = talk_with_hello("<Hello />\n", answering("Other", &text_answer("Should not show")));
    let mut deck = open(&files);
    assert!(!shows(&mut deck, 0, "Should not show"));
    assert!(shows(&mut deck, 0, "Hello: can't be loaded"), "{:?}", texts(&mut deck, 0));
    assert_eq!(deck.component_schema("Hello"), None);
}

#[test]
fn a_component_cannot_take_a_built_ins_name() {
    let files = Files::default();
    files.put("slides.md", "<Box fill=\"#ff0000\">\n\nIn the box\n\n</Box>\n");
    files.put("components/box.rs", source("Box"));
    files.put("build/box.wasm", answering("Box", &text_answer("The talk's own box")));
    files.put(INDEX_FILE, index(&[("Box", "box", &source("Box"))]));
    let mut deck = open(&files);
    assert_eq!(texts(&mut deck, 0), ["In the box"]);
    assert!(deck.components().iter().all(|info| info.tag != "Box"));
    assert!(has_problem(&deck, "components/box.rs"), "{:?}", deck.component_problems());
}

#[test]
fn a_broken_index_counts_as_no_builds() {
    let files = talk_with_hello("<Hello />\n", answering("Hello", &text_answer("Hello from the talk")));
    files.put(INDEX_FILE, "this isn't JSON");
    let mut deck = open(&files);
    assert_eq!(info(&deck, "Hello").state, ComponentState::NeedsBuilding);
    assert!(has_problem(&deck, INDEX_FILE), "{:?}", deck.component_problems());
    assert!(shows(&mut deck, 0, "Hello needs building"), "{:?}", texts(&mut deck, 0));
}

#[test]
fn a_file_with_an_unsafe_name_is_a_problem() {
    let files = Files::default();
    files.put("slides.md", "<Hello />\n");
    files.put("components/hello world.rs", source("Hello"));
    files.put("components/notes.md", "Not a component");
    let deck = open(&files);
    assert_eq!(deck.components(), &[]);
    assert!(has_problem(&deck, "components/hello world.rs"), "{:?}", deck.component_problems());
    assert_eq!(deck.component_problems().len(), 1, "{:?}", deck.component_problems());
}

#[test]
fn a_source_over_the_limit_is_a_problem() {
    let files = Files::default();
    files.put("slides.md", "<Hello />\n");
    files.put("components/hello.rs", format!("{}//{}\n", source("Hello"), "x".repeat(1024 * 1024)));
    let deck = open(&files);
    assert_eq!(deck.components(), &[]);
    assert!(has_problem(&deck, "components/hello.rs"), "{:?}", deck.component_problems());
}

#[test]
fn too_many_sources_stop_at_the_limit() {
    let files = Files::default();
    files.put("slides.md", "# Many\n");
    for n in 0..300 {
        files.put(&format!("components/c{n:03}.rs"), source(&format!("C{n:03}")));
    }
    let deck = open(&files);
    let tags: Vec<&str> = deck.components().iter().map(|info| info.tag.as_str()).collect();
    assert_eq!(tags.len(), 256);
    assert_eq!((tags[0], tags[255]), ("C000", "C255"));
    assert!(has_problem(&deck, "components"), "{:?}", deck.component_problems());
}

#[test]
fn two_sources_claiming_one_tag_are_a_problem() {
    let files = talk_with_hello("<Hello />\n", answering("Hello", &text_answer("Hello from the talk")));
    files.put("components/zzz.rs", source("Hello"));
    let mut deck = open(&files);
    assert_eq!(deck.components().len(), 1);
    assert_eq!(info(&deck, "Hello").file, "components/hello.rs");
    assert!(has_problem(&deck, "components/zzz.rs"), "{:?}", deck.component_problems());
    assert!(shows(&mut deck, 0, "Hello from the talk"));
}

#[test]
fn a_new_build_is_picked_up() {
    let files = Files::default();
    files.put("slides.md", "# One\n\n---\n\n<Hello />\n");
    files.put("components/hello.rs", source("Hello"));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 1, "Hello needs building"));
    assert_eq!(deck.refresh_components(), Vec::<usize>::new(), "nothing changed");

    files.put("build/hello.wasm", answering("Hello", &text_answer("First build")));
    files.put(INDEX_FILE, index(&[("Hello", "hello", &source("Hello"))]));
    assert!(deck.refresh_components().contains(&1));
    assert!(shows(&mut deck, 1, "First build"), "{:?}", texts(&mut deck, 1));
    assert_eq!(info(&deck, "Hello").state, ComponentState::UpToDate);

    // A build replaced with the slides' text just as it was.
    files.put("build/hello.wasm", answering("Hello", &text_answer("Second build")));
    let slides = deck.source().to_string();
    assert!(deck.update(slides).contains(&1));
    assert!(shows(&mut deck, 1, "Second build"), "{:?}", texts(&mut deck, 1));
}

#[test]
fn a_build_with_no_source_still_runs() {
    let files = Files::default();
    files.put("slides.md", "<Hello />\n");
    files.put("build/hello.wasm", answering("Hello", &text_answer("Built elsewhere")));
    files.put(INDEX_FILE, index(&[("Hello", "hello", "a source that isn't here")]));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "Built elsewhere"), "{:?}", texts(&mut deck, 0));
    assert_eq!(info(&deck, "Hello").state, ComponentState::UpToDate);
}

#[test]
fn the_schema_of_a_component_is_there_for_a_form() {
    let files = talk_with_hello("<Hello />\n", answering("Hello", &text_answer("Hello from the talk")));
    let mut deck = open(&files);
    assert_eq!(deck.component_schema("Box").map(|schema| schema.name), Some("Box".to_string()));
    let hello = deck.component_schema("Hello").expect("the talk's own component has a schema");
    assert_eq!((hello.name.as_str(), hello.children), ("Hello", true));
    assert_eq!(deck.component_schema("Nothing"), None);
}

#[test]
fn a_packed_talk_runs_its_components() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("talk");
    std::fs::create_dir_all(folder.join("components")).unwrap();
    std::fs::create_dir_all(folder.join("build")).unwrap();
    std::fs::write(folder.join("slides.md"), "<Hello />\n").unwrap();
    std::fs::write(folder.join("components/hello.rs"), source("Hello")).unwrap();
    std::fs::write(folder.join("build/hello.wasm"), answering("Hello", &text_answer("From the pack"))).unwrap();
    std::fs::write(folder.join(INDEX_FILE), index(&[("Hello", "hello", &source("Hello"))])).unwrap();

    let folder_deck = Deck::open(Box::new(FolderFiles::new(folder.clone())), Fonts::bundled_only(), "<Hello />\n".into());
    assert_eq!(folder_deck.components()[0].state, ComponentState::UpToDate);

    let out = dir.path().join("talk.slides");
    pack_folder(&folder, &out, "0.1.0").unwrap();
    let packed = open_packed(&out).unwrap();
    let slides = packed.slides().unwrap();
    let mut deck = Deck::open(Box::new(packed), Fonts::bundled_only(), slides);
    assert_eq!(info(&deck, "Hello").state, ComponentState::UpToDate);
    assert!(shows(&mut deck, 0, "From the pack"), "{:?}", texts(&mut deck, 0));
}

#[test]
fn a_component_in_the_middle_of_a_line_is_noticed() {
    // A talk's own component goes in the line now, with nothing to say.
    let files = talk_with_hello("Some text <Hello /> and more, <Text bold>bold</Text>\n", answering("Hello", &text_answer("Hi")));
    let mut deck = open(&files);
    assert_eq!(deck.notices(0), Vec::<String>::new());
    assert_eq!(deck.inline_elements(0).len(), 1);
    assert!(shows(&mut deck, 0, "Hi"), "{:?}", texts(&mut deck, 0));
    // A region can't.
    let files = talk_with_hello("Some text <Region>words</Region> and more\n", answering("Hello", &text_answer("Hi")));
    let mut deck = open(&files);
    assert_eq!(deck.notices(0), ["Region is in the middle of a line. A component goes on a line of its own"]);
    assert!(deck.inline_elements(0).is_empty());
}

mod probes {
    use super::*;

    /// A few words in a rounded pill, as the starter `Chip` draws them: in a line, its words are
    /// three quarters of the text's size.
    #[component]
    pub fn Chip(children: Children, ctx: &Ctx) -> Element {
        let size = if ctx.inline() { 0.75 * ctx.text_size() } else { 20.0 };
        let room = if ctx.inline() { 0.3 * size } else { 6.0 };
        let words = Element::from(children).size(size).weight(600);
        let pill = toolkit::shape(toolkit::ShapeKind::Rounded, 0.0, 0.0).radius(999.0).padding(room).outline(toolkit::Color::rgb(0xb4, 0x53, 0x09)).outline_width(2.0).child(words);
        toolkit::row![pill]
    }

    /// What it's told of the text it sits in.
    #[component]
    pub fn Sees(ctx: &Ctx) -> Element {
        text(format!("{} {}", ctx.inline(), ctx.text_size()))
    }

    /// A square whose bottom sits on the baseline.
    #[component]
    pub fn Low() -> Element {
        toolkit::shape(toolkit::ShapeKind::Rect, 30.0, 30.0).fill(toolkit::Color::rgb(0, 0, 255)).on_baseline()
    }

    /// The room it's told it has.
    #[component]
    pub fn Room(ctx: &Ctx) -> Element {
        text(format!("room {}", ctx.width()))
    }

    /// A bar 120 units tall.
    #[component]
    pub fn Tall() -> Element {
        toolkit::shape(toolkit::ShapeKind::Rect, 20.0, 120.0).fill(toolkit::Color::rgb(0, 0, 255))
    }

    /// Places what's between its tags twice.
    #[component]
    pub fn Twice(children: Children) -> Element {
        toolkit::col![Element::from(children.clone()), Element::from(children)]
    }

    /// Shows what `assets/a.txt` says.
    #[component]
    pub fn Echo(ctx: &Ctx) -> Element {
        text(ctx.asset_text("assets/a.txt").unwrap_or_else(|| "nothing".to_string()))
    }

    /// Text at first, and a problem from its first click on.
    #[component]
    pub fn Late(ctx: &Ctx) -> Element {
        if ctx.steps(1) >= 1 { toolkit::problem("Late trouble") } else { text("early") }
    }

    /// Reads a path that differs at every moment, and isn't there.
    #[component]
    pub fn Wanderer(ctx: &Ctx) -> Element {
        let path = format!("assets/missing-{}.txt", ctx.time());
        text(if ctx.asset(&path).is_some() { "found" } else { "missing" })
    }

    /// The slide's time.
    #[component]
    pub fn Ticking(ctx: &Ctx) -> Element {
        text(ctx.time().to_string())
    }

    /// A stack of 20,000 empty shapes.
    #[component]
    pub fn Crowd() -> Element {
        toolkit::stack(false, vec![toolkit::shape(toolkit::ShapeKind::Rect, 1.0, 1.0); 20_000])
    }

    #[component]
    pub fn Measured(ctx: &Ctx) -> Element {
        text(format!("{}x{}", ctx.width(), ctx.height()))
    }

    /// Says which of a few files it could read.
    #[component]
    pub fn Reader(ctx: &Ctx) -> Element {
        let paths = ["assets/a.txt", "slides.md", "build/index.json", "assets/../slides.md", "assets/big.bin"];
        let found: Vec<String> = paths.iter().map(|path| format!("{path}={}", ctx.asset(path).is_some())).collect();
        text(found.join(" "))
    }

    /// Reads five files of the assets folder, and says which it got.
    #[component]
    pub fn Hoarder(ctx: &Ctx) -> Element {
        let got: Vec<&str> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|name| if ctx.asset(&format!("assets/{name}.bin")).is_some() { "yes" } else { "no" })
            .collect();
        text(got.join(" "))
    }
}

fn probe_registry() -> Registry {
    let mut registry = builtin_registry();
    registry.add(probes::Chip_component());
    registry.add(probes::Sees_component());
    registry.add(probes::Low_component());
    registry.add(probes::Tall_component());
    registry.add(probes::Room_component());
    registry.add(probes::Measured_component());
    registry.add(probes::Reader_component());
    registry.add(probes::Hoarder_component());
    registry.add(probes::Twice_component());
    registry.add(probes::Crowd_component());
    registry.add(probes::Echo_component());
    registry.add(probes::Late_component());
    registry.add(probes::Wanderer_component());
    registry.add(probes::Ticking_component());
    registry
}

#[test]
fn a_positioned_component_is_told_its_box() {
    let files = Files::default();
    files.put("slides.md", "<Measured x=\"0\" y=\"0\" w=\"500\" h=\"300\" />\n\n---\n\n<Measured x=\"10\" />\n\n---\n\n<Measured />\n");
    let mut deck = open_with(&files, probe_registry());
    assert_eq!(texts(&mut deck, 0), ["500x300"]);
    assert_eq!(texts(&mut deck, 1), ["1200x0"]);
    assert_eq!(texts(&mut deck, 2), ["1720x0"], "in the flow, the region's width");

    let files = talk_with_hello("<Hello x=\"0\" y=\"0\" w=\"500\" h=\"300\" />\n", looking_for("Hello", r#","width":500.0,"height":300.0,"#));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "yes"), "a talk's component too: {:?}", texts(&mut deck, 0));
}

#[test]
fn a_built_in_reads_only_assets() {
    let files = Files::default();
    files.put("slides.md", "<Reader />\n");
    files.put("assets/a.txt", "a");
    files.put(INDEX_FILE, index(&[]));
    let mut deck = open_with(&files, probe_registry());
    assert_eq!(
        texts(&mut deck, 0).concat(),
        "assets/a.txt=true slides.md=false build/index.json=false assets/../slides.md=false assets/big.bin=false"
    );
}

/// Files that say every file is `len` bytes long, if `len_known`, and count their reads.
struct Sized {
    len: u64,
    len_known: bool,
    reads: Rc<Cell<u32>>,
    talk: Files,
}

impl TalkFiles for Sized {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        if !path.starts_with("assets/") {
            return self.talk.read(path);
        }
        self.reads.set(self.reads.get() + 1);
        Some(vec![0; self.len as usize])
    }

    fn len(&self, path: &str) -> Option<u64> {
        if !path.starts_with("assets/") {
            return self.talk.len(path);
        }
        self.len_known.then_some(self.len)
    }

    fn names_in(&self, folder: &str) -> Vec<String> {
        self.talk.names_in(folder)
    }
}

const LIMIT: u64 = MEMORY_LIMIT_BYTES as u64;

#[test]
fn an_asset_too_large_is_not_read() {
    // On disk, with the length from the file's metadata. The file takes no room.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/a.txt"), "a").unwrap();
    std::fs::File::create(dir.path().join("assets/big.bin")).unwrap().set_len(LIMIT + 1).unwrap();
    let mut deck = Deck::with_registry(Box::new(FolderFiles::new(dir.path().into())), Fonts::bundled_only(), "<Reader />\n".into(), probe_registry());
    let found = texts(&mut deck, 0).concat();
    assert!(found.starts_with("assets/a.txt=true") && found.ends_with("assets/big.bin=false"), "{found}");

    // Never read at all, by a built-in or by a talk's own component.
    let talk = talk_with_hello("<Hoarder />\n\n<Hello />\n", reading("Hello", "assets/big.bin"));
    let reads = Rc::new(Cell::new(0));
    let files = Sized { len: LIMIT + 1, len_known: true, reads: reads.clone(), talk };
    let mut deck = Deck::with_registry(Box::new(files), Fonts::bundled_only(), "<Hoarder />\n\n<Hello />\n".into(), probe_registry());
    assert_eq!(texts(&mut deck, 0), ["no no no no no", "no"]);
    assert_eq!(reads.get(), 0);
}

#[test]
fn a_renders_reads_stop_at_the_budget() {
    let a_third = LIMIT / 3;
    for len_known in [true, false] {
        let talk = Files::default();
        let reads = Rc::new(Cell::new(0));
        let files = Sized { len: a_third, len_known, reads: reads.clone(), talk };
        let mut deck = Deck::with_registry(Box::new(files), Fonts::bundled_only(), "<Hoarder />\n\n<Hoarder />\n".into(), probe_registry());
        assert_eq!(texts(&mut deck, 0), ["yes yes yes no no", "yes yes yes no no"], "each render has a budget of its own");
        let read_past_the_budget = if len_known { 0 } else { 2 };
        assert_eq!(reads.get(), 2 * (3 + read_past_the_budget), "length known: {len_known}");
    }
}

/// Files that count each path's reads, and give no stamp.
struct Counted<T: TalkFiles> {
    inner: T,
    reads: Rc<RefCell<BTreeMap<String, u32>>>,
}

impl<T: TalkFiles> Counted<T> {
    fn new(inner: T) -> (Counted<T>, Rc<RefCell<BTreeMap<String, u32>>>) {
        let reads = Rc::new(RefCell::new(BTreeMap::new()));
        (Counted { inner, reads: reads.clone() }, reads)
    }
}

impl<T: TalkFiles> TalkFiles for Counted<T> {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        *self.reads.borrow_mut().entry(path.to_string()).or_default() += 1;
        self.inner.read(path)
    }

    fn len(&self, path: &str) -> Option<u64> {
        self.inner.len(path)
    }

    fn names_in(&self, folder: &str) -> Vec<String> {
        self.inner.names_in(folder)
    }

    fn never_changes(&self) -> bool {
        self.inner.never_changes()
    }
}

#[test]
fn a_huge_index_reads_each_build_once_and_is_cut_short() {
    let files = Files::default();
    files.put("slides.md", "<T0 />\n");
    files.put("build/x.wasm", answering("T0", &text_answer("Zero")));
    let tags: Vec<String> = (0..2500).map(|n| format!("T{n}")).collect();
    let mut entries: Vec<(&str, &str, &str)> = tags.iter().map(|tag| (tag.as_str(), "x", "")).collect();
    entries.extend(std::iter::repeat_n(("Box", "x", ""), 2500));
    files.put(INDEX_FILE, index(&entries));
    let (counted, reads) = Counted::new(files);
    let mut deck = Deck::open(Box::new(counted), Fonts::bundled_only(), "<T0 />\n".into());
    assert_eq!(reads.borrow().get("build/x.wasm").copied(), Some(1), "one scan reads a build once");
    assert_eq!(deck.components().len(), 256);
    assert!(has_problem(&deck, INDEX_FILE), "{:?}", deck.component_problems());
    assert!(shows(&mut deck, 0, "Zero"), "{:?}", texts(&mut deck, 0));
}

#[test]
fn a_packed_talks_builds_are_not_read_again_by_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("talk");
    std::fs::create_dir_all(folder.join("components")).unwrap();
    std::fs::create_dir_all(folder.join("build")).unwrap();
    std::fs::write(folder.join("slides.md"), "<Hello />\n").unwrap();
    std::fs::write(folder.join("components/hello.rs"), source("Hello")).unwrap();
    std::fs::write(folder.join("build/hello.wasm"), answering("Hello", &text_answer("From the pack"))).unwrap();
    std::fs::write(folder.join(INDEX_FILE), index(&[("Hello", "hello", &source("Hello"))])).unwrap();
    let out = dir.path().join("talk.slides");
    pack_folder(&folder, &out, "0.1.0").unwrap();

    let (counted, reads) = Counted::new(open_packed(&out).unwrap());
    let mut deck = Deck::open(Box::new(counted), Fonts::bundled_only(), "<Hello />\n".into());
    assert!(shows(&mut deck, 0, "From the pack"));
    let before = reads.borrow().clone();
    assert_eq!(deck.update("<Hello />\n".into()), Vec::<usize>::new());
    assert_eq!(deck.update("<Hello />\n\n# More\n".into()), vec![0]);
    assert!(shows(&mut deck, 0, "From the pack"));
    assert_eq!(*reads.borrow(), before, "nothing of the pack is read again");
}

// What a talk can make the app lay out.

/// Where a large answer sits, past where the input is written.
const FAR_AT: u32 = 6_000_000;

/// A module called `name` whose every render answers `answer`, which can be megabytes long.
fn answering_large(name: &str, answer: &str) -> Vec<u8> {
    let extra = data(FAR_AT, answer.as_bytes());
    module_of_pages(name, "", &extra, &format!("(i64.const {})", packed(FAR_AT, answer.len())), 200, 4 * 65536)
}

/// A talk whose only component is `Fan`, a build with no source that answers `answer`.
fn talk_with_fan(slides: &str, answer: &str) -> Files {
    let files = Files::default();
    files.put("slides.md", slides);
    files.put("build/fan.wasm", answering_large("Fan", answer));
    files.put(INDEX_FILE, index(&[("Fan", "fan", "x")]));
    files
}

/// `<Fan>` nested `levels` deep around `inside`.
fn fans(levels: usize, inside: &str) -> String {
    format!("{}{inside}\n\n{}", "<Fan>\n\n".repeat(levels), "</Fan>\n\n".repeat(levels))
}

#[test]
fn a_component_placing_its_content_many_times_shows_a_box() {
    // From the review: a 2 KB talk with this took 101 s and 12 GB, and the nested one 8 s and 1 GB.
    for (children, levels, words) in [(19_990, 1, 400), (300, 2, 1)] {
        let answer = format!(r#"{{"element":{{"Stack":{{"horizontal":false,"gap":0.0,"children":[{}]}}}}}}"#, vec!["\"Children\""; children].join(","));
        let files = talk_with_fan(&fans(levels, &"word ".repeat(words)), &answer);
        let mut deck = open(&files);
        let started = Instant::now();
        let _ = deck.specs(0);
        // Unbounded, these took 101 s and 8 s; bounded, well under a second, with room for a
        // loaded machine.
        assert!(started.elapsed() < Duration::from_secs(6), "took {:?}", started.elapsed());
        let notices = deck.notices(0);
        assert!(notices.iter().any(|notice| notice == "Fan: gave an answer that can't be read"), "{notices:?}");
    }
}

#[test]
fn a_built_in_places_its_content_once() {
    let files = Files::default();
    files.put("slides.md", "<Twice>\n\nword\n\n</Twice>\n");
    let mut deck = open_with(&files, probe_registry());
    // The second time is the box a talk's component that does so shows, as the rule is the same.
    assert_eq!(texts(&mut deck, 0), ["word", "A component places the tag's content more than once"]);
}

#[test]
fn a_slide_with_too_much_on_it_shows_a_box() {
    let files = Files::default();
    files.put("slides.md", "before\n\n<Crowd />\n\n<Crowd />\n\n<Crowd />\n\nafter\n");
    let mut deck = open_with(&files, probe_registry());
    let started = Instant::now();
    let shown = texts(&mut deck, 0);
    assert!(started.elapsed() < Duration::from_secs(10), "took {:?}", started.elapsed());
    assert!(shown.contains(&"before".to_string()), "{shown:?}");
    assert!(!shown.contains(&"after".to_string()), "nothing more is laid out: {shown:?}");
    assert!(deck.notices(0).iter().any(|notice| notice == "This slide has too much on it to show"), "{:?}", deck.notices(0));
}

#[test]
fn components_nested_deeply_lay_out_on_a_small_stack() {
    // 38 stacks around Children, in a tag nested 15 deep: about 570 levels before the limit.
    let laid_out = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| {
            let mut element = String::from("\"Children\"");
            for _ in 0..38 {
                element = format!(r#"{{"Stack":{{"horizontal":false,"gap":0.0,"children":[{element}]}}}}"#);
            }
            let files = talk_with_fan(&fans(15, "word"), &format!(r#"{{"element":{element}}}"#));
            let mut deck = open(&files);
            let _ = deck.layers(0, 0.5);
            deck.notices(0)
        })
        .unwrap()
        .join()
        .expect("it lays out without overflowing the stack");
    assert!(laid_out.iter().any(|notice| notice == "Some content is nested too deeply to show"), "{laid_out:?}");
}

/// `wasm` with a custom section of `extra` bytes, which loading skips over.
fn padded(mut wasm: Vec<u8>, extra: usize) -> Vec<u8> {
    let name = b"padding";
    let mut body = vec![name.len() as u8];
    body.extend_from_slice(name);
    body.resize(body.len() + extra, 0);
    wasm.push(0);
    let mut size = body.len();
    loop {
        let byte = (size & 0x7f) as u8;
        size >>= 7;
        if size == 0 {
            wasm.push(byte);
            break;
        }
        wasm.push(byte | 0x80);
    }
    wasm.extend(body);
    wasm
}

#[test]
fn a_talk_loads_at_most_16_mib_of_modules() {
    let files = Files::default();
    let tags = ["A", "B", "C", "D", "E"];
    files.put("slides.md", tags.map(|tag| format!("<{tag} />\n\n")).concat());
    for tag in tags {
        files.put(&format!("build/{}.wasm", tag.to_lowercase()), padded(answering(tag, &text_answer(tag)), 3_500_000));
    }
    let entries: Vec<(String, String)> = tags.iter().map(|tag| (tag.to_string(), tag.to_lowercase())).collect();
    let entries: Vec<(&str, &str, &str)> = entries.iter().map(|(tag, file)| (tag.as_str(), file.as_str(), "x")).collect();
    files.put(INDEX_FILE, index(&entries));
    let mut deck = open(&files);
    assert_eq!(texts(&mut deck, 0)[..4], ["A", "B", "C", "D"]);
    assert!(deck.notices(0).iter().any(|notice| notice == "E: too large to run"), "{:?}", deck.notices(0));
}

#[test]
fn a_long_problem_is_shortened_in_its_notice() {
    let answer = format!(r#"{{"element":{{"Problem":{{"message":"{}"}}}}}}"#, "é".repeat(1000));
    let files = talk_with_hello("<Hello />\n", answering_large("Hello", &answer));
    files.put("components/hello.rs", source("Hello"));
    let mut deck = open(&files);
    let notices = deck.notices(0);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].chars().count(), 200);
    assert!(notices[0].ends_with('…'));
}

#[test]
fn modules_that_fail_to_load_still_count_against_the_talks_budget() {
    let files = Files::default();
    let tags = ["A", "B", "C", "D", "E"];
    files.put("slides.md", tags.map(|tag| format!("<{tag} />\n\n")).concat());
    // Each is compiled before it's found to have none of what a component exports.
    for tag in tags {
        files.put(&format!("build/{}.wasm", tag.to_lowercase()), padded(wat::parse_str("(module)").unwrap(), 3_500_000));
    }
    let entries: Vec<(String, String)> = tags.iter().map(|tag| (tag.to_string(), tag.to_lowercase())).collect();
    let entries: Vec<(&str, &str, &str)> = entries.iter().map(|(tag, file)| (tag.as_str(), file.as_str(), "x")).collect();
    files.put(INDEX_FILE, index(&entries));
    let mut deck = open(&files);
    let notices = deck.notices(0);
    for tag in &tags[..4] {
        assert!(notices.iter().any(|notice| *notice == format!("{tag}: can't be loaded")), "{notices:?}");
    }
    assert!(notices.iter().any(|notice| notice == "E: too large to run"), "{notices:?}");
}

// A source that's refused, with a build of it.

#[test]
fn a_source_that_cannot_be_read_for_its_tag_runs_its_last_build_out_of_date() {
    let files = talk_with_hello("<Hello />\n", answering("Hello", &text_answer("Hi")));
    // An unclosed quote on line 5.
    files.put("components/hello.rs", "use toolkit::prelude::*;\n\n#[component]\nfn Hello() -> Element {\n    text(\"Hello)\n}\n");
    let mut deck = open(&files);
    assert_eq!(info(&deck, "Hello").state, ComponentState::OutOfDate);
    assert_eq!(info(&deck, "Hello").file, "components/hello.rs");
    let problem = deck.component_problems().iter().find(|problem| problem.file == "components/hello.rs").cloned().unwrap();
    assert!(problem.line > 0, "{problem:?}");
    assert!(problem.message.contains("unclosed quote"), "{problem:?}");
    assert!(shows(&mut deck, 0, "Hi"), "it still runs its last build");
    assert!(deck.notices(0).iter().any(|notice| notice == "Hello is out of date, so this is its last build"));
}

#[test]
fn a_refused_source_with_a_build_is_out_of_date() {
    let files = talk_with_hello("<Hello />\n", answering("Hello", &text_answer("Hi")));
    files.put("components/hello.rs", vec![0xff, 0xfe, 0x00]);
    let mut deck = open(&files);
    assert_eq!(info(&deck, "Hello").state, ComponentState::OutOfDate);
    assert!(has_problem(&deck, "components/hello.rs"));
    assert!(shows(&mut deck, 0, "Hi"));
}

// An asset a component reads.

#[test]
fn a_changed_asset_draws_a_built_in_again() {
    let files = Files::default();
    files.put("slides.md", "<Echo />\n");
    files.put("assets/a.txt", "first");
    let mut deck = open_with(&files, probe_registry());
    assert_eq!(texts(&mut deck, 0), ["first"]);
    assert!(deck.update("<Echo />\n".to_string()).is_empty(), "nothing has changed yet");
    files.put("assets/a.txt", "second");
    assert_eq!(deck.update("<Echo />\n".to_string()), [0]);
    assert_eq!(texts(&mut deck, 0), ["second"]);
}

#[test]
fn a_changed_asset_is_noticed_though_another_slide_read_it_since() {
    let files = Files::default();
    let slides = "<Echo />\n\n---\n\n<Echo />\n";
    files.put("slides.md", slides);
    files.put("assets/a.txt", "first");
    let mut deck = open_with(&files, probe_registry());
    assert_eq!(texts(&mut deck, 0), ["first"]);
    files.put("assets/a.txt", "second");
    // The second slide is laid out for the first time now, and reads the file as it has become.
    assert_eq!(texts(&mut deck, 1), ["second"]);
    assert!(deck.update(slides.to_string()).contains(&0), "the first slide still shows what the file was");
    assert_eq!(texts(&mut deck, 0), ["second"]);
}

#[test]
fn an_asset_that_appears_draws_a_talks_component_again() {
    let files = talk_with_hello("<Hello />\n", reading("Hello", "assets/a.txt"));
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "no"));
    assert!(deck.refresh_components().is_empty());
    files.put("assets/a.txt", "here");
    assert_eq!(deck.refresh_components(), [0]);
    assert!(shows(&mut deck, 0, "yes"), "{:?}", texts(&mut deck, 0));
}

#[test]
fn the_whole_slides_notices_are_those_of_what_it_draws() {
    let files = Files::default();
    files.put("slides.md", "<Late />\n");
    let mut deck = open_with(&files, probe_registry());
    assert!(deck.notices(0).is_empty(), "at the start: {:?}", deck.notices(0));
    assert_eq!(deck.notices_whole(0), ["Late trouble"]);
    assert!(texts(&mut deck, 0).contains(&"Late trouble".to_string()), "the whole slide draws it");
}

#[test]
fn what_components_read_is_remembered_for_at_most_256_paths() {
    let files = Files::default();
    let slides = "<Wanderer />\n\n---\n\n<Chart kind=\"bar\" data=\"assets/sales.csv\" />\n";
    files.put("slides.md", slides);
    files.put("assets/sales.csv", "L,S\nA,1\n");
    let mut deck = open_with(&files, probe_registry());
    for frame in 0..1000 {
        let _ = deck.layers_at(0, Moment::at(0, frame as f32), 0.1);
    }
    assert!(deck.assets_remembered() <= 256, "{}", deck.assets_remembered());
    // The chart's file is read once the record is full, so it isn't in it. Past what it can
    // remember, any change might matter, so the chart still sees its new data.
    assert!(!texts(&mut deck, 1).contains(&"B".to_string()));
    files.put("assets/sales.csv", "L,S\nA,1\nB,2\n");
    assert!(deck.update(slides.to_string()).contains(&1));
    assert!(texts(&mut deck, 1).contains(&"B".to_string()), "{:?}", texts(&mut deck, 1));
}

#[test]
fn a_path_over_256_bytes_is_not_read() {
    let long = format!("assets/{}.txt", "a".repeat(260));
    let files = talk_with_hello("<Hello />\n", reading("Hello", &long));
    files.put(&long, "here");
    let mut deck = open(&files);
    assert!(shows(&mut deck, 0, "no"));
}

#[test]
fn a_show_holds_the_layouts_of_at_most_two_slides_at_a_moment() {
    let files = Files::default();
    let slides = ["<Ticking />\n"; 5].join("\n---\n\n");
    files.put("slides.md", slides);
    let mut deck = open_with(&files, probe_registry());
    let at = |time: f32| Moment::at(0, time);
    for slide in 0..5 {
        let _ = deck.layers_at(slide, at(1.0), 0.1);
        // The next one, as a presenter's thumbnail would.
        let _ = deck.layers_at((slide + 1) % 5, at(0.5), 0.1);
        assert!(deck.moments_held() <= 2, "after slide {slide}: {}", deck.moments_held());
    }
    // Going back and forth between two keeps both.
    let _ = deck.layers_at(2, at(2.0), 0.1);
    let _ = deck.layers_at(3, at(2.0), 0.1);
    let _ = deck.layers_at(2, at(2.0), 0.1);
    assert_eq!(deck.moments_held(), 2);
}

#[test]
fn the_components_available_are_the_built_ins_and_the_talks_own() {
    let files = talk_with_hello("<Hello />\n", answering("Hello", &text_answer("Hi")));
    files.put("components/apple.rs", source("Apple"));
    let deck = open(&files);
    assert_eq!(deck.available_components(), ["Apple", "Box", "Button", "Chart", "Hello", "Icon", "Map", "Model", "Picture", "Shape", "Terminal", "Video", "Web"]);
}

// What a click on a placed component lands on.

/// The source range of the block starting with `start` in `source`, up to the end of its
/// closing tag `</name>`.
fn tag_range(source: &str, start: &str, name: &str) -> std::ops::Range<usize> {
    let at = source.find(start).unwrap();
    let close = format!("</{name}>");
    at..at + source[at..].find(&close).unwrap() + close.len()
}

/// What a click in the middle of `rect` on slide 0 lands on.
fn hit_in(deck: &mut Deck, x: f32, y: f32) -> Hit {
    deck.text_layout(0).hit(x, y).expect("a point on the slide")
}

#[test]
fn a_click_on_a_component_that_does_not_draw_its_words_selects_it() {
    let source = "# T\n\nBody words\n\n<Hello x=\"100\" y=\"300\" w=\"700\" h=\"300\">\n\nHidden words\n\n</Hello>\n\n\
                  <Nope x=\"900\" y=\"300\" w=\"300\" h=\"300\">\n\nUnknown words\n\n</Nope>\n\n\
                  <Later x=\"1300\" y=\"300\" w=\"300\" h=\"300\">\n\nLater words\n\n</Later>\n";
    // Hello takes no content, then takes it but doesn't put it anywhere; Nope is no component;
    // Later has no build.
    for hello in [answering_without_content("Hello", &text_answer("Drawn")), answering("Hello", &text_answer("Drawn"))] {
        let files = talk_with_hello(source, hello);
        files.put("components/later.rs", source_of_later());
        let mut deck = open(&files);
        assert_eq!(info(&deck, "Later").state, ComponentState::NeedsBuilding);
        for (x, y, start, name) in [(450.0, 450.0, "<Hello", "Hello"), (1050.0, 450.0, "<Nope", "Nope"), (1450.0, 450.0, "<Later", "Later")] {
            let hit = hit_in(&mut deck, x, y);
            let Hit::Element(element) = &hit else { panic!("{name}: {hit:?}") };
            assert_eq!(element.source, tag_range(source, start, name), "{name}");
        }
    }
}

fn source_of_later() -> String {
    source("Later")
}

#[test]
fn a_component_that_draws_its_words_takes_typing_there() {
    let answer = r#"{"element":{"Stack":{"horizontal":false,"gap":0.0,"children":[{"Text":{"text":"Before","size":null,"bold":false,"color":null}},"Children"]}}}"#;
    let source = "# T\n\n<Hello x=\"100\" y=\"300\" w=\"700\" h=\"400\">\n\nInside\n\n</Hello>\n";
    let files = talk_with_hello(source, answering("Hello", answer));
    let mut deck = open(&files);
    assert!(!deck.takes_content("Hello"), "not loaded yet");
    assert_eq!(deck.modules_loaded(), 0, "opening loads nothing");
    let layout = deck.text_layout(0);
    assert!(deck.takes_content("Hello"), "loaded as its slide was drawn");
    assert_eq!(deck.modules_loaded(), 1);
    let flows = slides_format::text_flows_with(&slides_format::parse_talk(source), 0, &|name| deck.takes_content(name));
    let boxed = flows.iter().position(|flow| matches!(flow.place, slides_format::FlowPlace::Tag(_))).expect("its words are a flow");
    let caret = layout.caret(boxed, slides_format::Pos { para: 0, offset: 0 }).expect("placed where it's drawn");
    let hit = hit_in(&mut deck, caret.x + 1.0, caret.top + caret.height / 2.0);
    assert_eq!(hit, Hit::Text { flow: boxed, pos: slides_format::Pos { para: 0, offset: 0 } });
    assert!(!deck.takes_content("Nope"));
}

/// A talk in a folder holding `Hello`'s source and build, and `index` as its build index if
/// it's given, whose files are read with those added to it in `added`.
fn hello_with_added(index: Option<Vec<u8>>) -> (tempfile::TempDir, std::sync::Arc<AddedSet>, Deck) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("components")).unwrap();
    std::fs::create_dir_all(dir.path().join("build")).unwrap();
    std::fs::write(dir.path().join("components/hello.rs"), source("Hello")).unwrap();
    std::fs::write(dir.path().join("build/hello.wasm"), answering("Hello", &text_answer("Entered"))).unwrap();
    if let Some(index) = index {
        std::fs::write(dir.path().join(INDEX_FILE), index).unwrap();
    }
    let added = std::sync::Arc::new(AddedSet::new());
    let under: std::sync::Arc<dyn TalkFiles + Send + Sync> = std::sync::Arc::new(FolderFiles::new(dir.path().to_path_buf()));
    let files: std::sync::Arc<dyn TalkFiles + Send + Sync> = std::sync::Arc::new(WithAdded::new(under, added.clone()));
    let deck = Deck::open(Box::new(files), Fonts::bundled_only(), "<Hello />\n".into());
    (dir, added, deck)
}

fn entry(tag: &str, file: &str, built_from: &str) -> BuildEntry {
    BuildEntry { tag: tag.to_string(), file: file.to_string(), source_hash: source_hash(built_from.as_bytes()), origin: None }
}

#[test]
fn a_build_entered_with_the_added_files_pairs_as_the_index_would() {
    let (_dir, added, mut deck) = hello_with_added(None);
    assert_eq!(info(&deck, "Hello").state, ComponentState::NeedsBuilding);
    added.enter_build(entry("Hello", "hello", &source("Hello")));
    deck.files_added();
    assert_eq!(info(&deck, "Hello").state, ComponentState::UpToDate);
    assert!(shows(&mut deck, 0, "Entered"), "{:?}", texts(&mut deck, 0));
    // Entered again from another source, it's out of date, though the index is as long.
    added.enter_build(entry("Hello", "hello", &source("Other")));
    deck.files_added();
    assert_eq!(info(&deck, "Hello").state, ComponentState::OutOfDate);
    assert_eq!(added.builds_entered().len(), 1, "one entry for a component");
    // Forgotten, the talk's own index is read as it is.
    added.forget_builds(&added.builds_entered());
    deck.files_added();
    assert_eq!(info(&deck, "Hello").state, ComponentState::NeedsBuilding);
}

#[test]
fn a_build_entered_never_replaces_the_talks_own_entries_and_an_unreadable_index_is_left_as_it_is() {
    let (_dir, added, mut deck) = hello_with_added(Some(index(&[("Other", "other", "x"), ("Hello", "hello", "older")])));
    assert_eq!(info(&deck, "Hello").state, ComponentState::OutOfDate);
    // The talk's own entry for Hello is never replaced; one for a new component is added.
    added.enter_build(entry("Hello", "hello", &source("Hello")));
    added.enter_build(entry("Hi", "hi", "y"));
    deck.files_added();
    assert_eq!(info(&deck, "Hello").state, ComponentState::OutOfDate);
    let files = WithAdded::new(std::sync::Arc::new(FolderFiles::new(_dir.path().to_path_buf())), added.clone());
    let read: BuildIndex = serde_json::from_slice(&files.read(INDEX_FILE).unwrap()).unwrap();
    assert_eq!(read.components, [entry("Other", "other", "x"), entry("Hello", "hello", "older"), entry("Hi", "hi", "y")]);
    assert_eq!(files.len(INDEX_FILE), Some(files.read(INDEX_FILE).unwrap().len() as u64));

    let (_dir, added, mut deck) = hello_with_added(Some(b"this isn't JSON".to_vec()));
    added.enter_build(entry("Hello", "hello", &source("Hello")));
    deck.files_added();
    assert_eq!(info(&deck, "Hello").state, ComponentState::NeedsBuilding, "nothing counts as built");
    assert!(has_problem(&deck, INDEX_FILE));
}

// Components in a line of text.

fn probe_deck(slides: &str) -> Deck {
    let files = Files::default();
    files.put("slides.md", slides);
    open_with(&files, probe_registry())
}

/// The layer whose text holds `words`, and that text with where it's drawn in the layer.
fn text_holding<'a>(specs: &'a [LayerSpec], words: &str) -> (&'a LayerSpec, &'a ShapedText, f32, f32) {
    specs
        .iter()
        .find_map(|layer| {
            layer.items.iter().find_map(|item| match item {
                DisplayItem::Text { text, x, y } if text.buffer.lines.iter().any(|line| line.text().contains(words)) => Some((layer, text, *x, *y)),
                _ => None,
            })
        })
        .unwrap_or_else(|| panic!("no text holds {words}"))
}

/// Body text, 40 units high.
fn body_run(text: &str) -> TextRun {
    TextRun { text: text.into(), size: 40.0, weight: 400, italic: false, underline: false, color: toolkit::Color::rgb(0, 0, 0), family: "Inter".into(), caps: false, spacing: 0.0 }
}

/// Where `Uses ` ends, measured alone.
fn end_of_uses() -> f32 {
    let mut fonts = Fonts::bundled_only();
    let text = shape_text(&mut fonts, &[body_run("Uses x")], None, Align::Left);
    let line = text.buffer.layout_runs().next().unwrap();
    line.glyphs.iter().find(|glyph| glyph.start == 5).unwrap().x
}

/// Each line drawn, with the markers' and placeholders' invisible separators taken out.
fn plain_texts(deck: &mut Deck, index: usize) -> Vec<String> {
    texts(deck, index).into_iter().map(|line| line.replace(['\u{2063}', '\u{34F}'], "")).collect()
}

#[test]
fn a_chip_in_a_sentence_is_drawn_on_its_line() {
    let source = "# T\n\nUses <Chip kind=\"warn\">AGPL</Chip> here.\n";
    let mut deck = probe_deck(source);
    assert_eq!(deck.notices(0), Vec::<String>::new());
    let inline = deck.inline_elements(0);
    assert_eq!(inline.len(), 1);
    assert_eq!(&source[inline[0].source.clone()], "<Chip kind=\"warn\">AGPL</Chip>");
    // In the paragraph's text, `Uses ` and then the chip's markers around its words.
    assert_eq!(inline[0].para_range, 5..15);
    let chip = inline[0].rect;
    let specs = deck.specs(0).to_vec();
    let (layer, text, x, y) = text_holding(&specs, "here.");
    let (left, top) = (layer.rect.x + x, layer.rect.y + y);
    assert!((chip.x - (left + end_of_uses())).abs() <= 2.0, "the chip starts at {} after `Uses ` at {}", chip.x, left + end_of_uses());
    let line = text.buffer.layout_runs().next().unwrap();
    let baseline = top + line.line_y;
    assert!((chip.y + chip.h / 2.0 - (baseline - 0.3 * 40.0)).abs() <= 1.0, "its middle at {} for a baseline at {baseline}", chip.y + chip.h / 2.0);
    // What follows it, ` here.`, starts where it ends.
    let after = line.glyphs.iter().find(|glyph| glyph.start == 15).expect("a glyph just past the chip");
    assert!((left + after.x - (chip.x + chip.w)).abs() <= 2.0, "` here.` at {} for a chip ending at {}", left + after.x, chip.x + chip.w);
    // Its words are drawn in it, as text.
    let words = inline[0].words_rect().expect("the chip has words");
    assert!(words.x >= chip.x && words.x + words.w <= chip.x + chip.w + 0.01, "{words:?} in {chip:?}");
    assert!(plain_texts(&mut deck, 0).contains(&"AGPL".to_string()), "{:?}", plain_texts(&mut deck, 0));
}

#[test]
fn a_chip_takes_the_texts_size() {
    let mut body = probe_deck("# T\n\nUses <Chip>AGPL</Chip> here.\n");
    let mut heading = probe_deck("# T\n\n# Uses <Chip>AGPL</Chip> here\n");
    let (small, big) = (body.inline_elements(0)[0].rect, heading.inline_elements(0)[0].rect);
    assert!(big.w > small.w && big.h > small.h, "{big:?} against {small:?}");
    assert_eq!(heading.notices(0), Vec::<String>::new());
    let mut seen = probe_deck("# T\n\nIt sees <Sees /> here.\n\n# And <Sees /> here\n");
    let shown = plain_texts(&mut seen, 0);
    assert!(shown.contains(&"true 40".to_string()) && shown.contains(&"true 64".to_string()), "{shown:?}");
}

#[test]
fn on_baseline_puts_the_bottom_on_the_baseline() {
    let mut deck = probe_deck("# T\n\nA square <Low /> on the line.\n");
    let square = deck.inline_elements(0)[0].rect;
    assert_eq!((square.w, square.h), (30.0, 30.0));
    let specs = deck.specs(0).to_vec();
    let (layer, text, _, y) = text_holding(&specs, "on the line.");
    let baseline = layer.rect.y + y + text.buffer.layout_runs().next().unwrap().line_y;
    assert!((square.y + square.h - baseline).abs() <= 0.5, "its bottom at {} for a baseline at {baseline}", square.y + square.h);
}

#[test]
fn a_chip_that_doesnt_fit_wraps_whole() {
    // In a narrow column, the chip goes to the next line, whole.
    let mut deck = probe_deck("# T\n\n<Box x=\"100\" y=\"100\" w=\"300\">\n\nUses many <Chip>AGPL licence</Chip> here.\n\n</Box>\n");
    let inline = deck.inline_elements(0);
    assert_eq!(inline.len(), 1);
    let chip = inline[0].rect;
    let specs = deck.specs(0).to_vec();
    let (layer, text, _, y) = text_holding(&specs, "here.");
    let first = text.buffer.layout_runs().next().unwrap();
    assert!(chip.y >= layer.rect.y + y + first.line_top + first.line_height - 0.5, "on the second line: {chip:?}");
    assert!((chip.x - 100.0).abs() <= 1.0, "at the start of its line: {chip:?}");
    let words = inline[0].words_rect().unwrap();
    assert!(words.h < 1.25 * 30.0 + 1.0, "its words on one line: {words:?}");

    // One wider than the column is the column's width, with its words wrapped inside.
    let mut deck = probe_deck("# T\n\n<Box x=\"100\" y=\"100\" w=\"300\">\n\nSee <Chip>AGPL licence for every part</Chip>\n\n</Box>\n");
    let inline = deck.inline_elements(0);
    let chip = inline[0].rect;
    assert!(chip.w <= 300.01 && chip.w >= 299.0, "{chip:?}");
    assert!(inline[0].words_rect().unwrap().h > 1.25 * 30.0 + 1.0, "its words wrapped: {:?}", inline[0].words_rect());

    // A tall one makes its line taller, and the next line starts below it.
    let mut deck = probe_deck("# T\n\n<Box x=\"100\" y=\"100\" w=\"600\">\n\nUses <Tall /> here and then a few more words that go on\n\n</Box>\n");
    let bar = deck.inline_elements(0)[0].rect;
    assert_eq!(bar.h, 120.0);
    let specs = deck.specs(0).to_vec();
    let (layer, text, _, y) = text_holding(&specs, "here");
    let lines: Vec<_> = text.buffer.layout_runs().collect();
    assert!(lines.len() >= 2, "it wraps");
    assert!(lines[0].line_height >= 1.1 * 120.0, "{}", lines[0].line_height);
    assert!(layer.rect.y + y + lines[1].line_top >= bar.y + bar.h, "the next line at {} for a bar ending at {}", layer.rect.y + y + lines[1].line_top, bar.y + bar.h);
    assert!(bar.y >= layer.rect.y + y + lines[0].line_top, "the bar below its line's top");
}

/// An interactive module called `name` whose every render answers `answer`.
fn interactive(name: &str, answer: &str) -> Vec<u8> {
    let schema = format!(r#"{{"name":"{name}","props":[],"children":true,"interactive":true}}"#);
    // Only a module of version 2 on keeps state, so only it can be interactive.
    module_with_schema(&schema, 2, "", &data(ANSWER_AT, answer.as_bytes()), &format!("(i64.const {})", packed(ANSWER_AT, answer.len())), 8, HEAP_AT)
}

#[test]
fn what_cant_go_inline_shows_its_words() {
    let in_text = |slides: &str| format!("# T\n\n{slides}\n");
    let hello = || answering("Hello", &text_answer("Hi"));
    let not_built = || {
        let files = Files::default();
        files.put("slides.md", in_text("a <Hello>plain words</Hello> b"));
        files.put("components/hello.rs", source("Hello"));
        files
    };
    let with_pad = || {
        let files = talk_with_hello(&in_text("a <Pad>plain words</Pad> b"), hello());
        files.put("components/pad.rs", source("Pad"));
        files.put("build/pad.wasm", interactive("Pad", &text_answer("pad")));
        files.put(INDEX_FILE, index(&[("Hello", "hello", &source("Hello")), ("Pad", "pad", &source("Pad"))]));
        files
    };
    let cases: Vec<(&str, Files, &str, String)> = vec![
        ("unknown", talk_with_hello(&in_text("a <Nobody>plain words</Nobody> b"), hello()), "a plain words b", "There is no component called Nobody".into()),
        ("not built", not_built(), "a plain words b", "Hello needs building".into()),
        ("failing", talk_with_hello(&in_text("a <Hello>plain words</Hello> b"), module("Hello", "", "", "unreachable")), "a plain words b", "Hello: stopped working".into()),
        ("interactive", with_pad(), "a plain words b", INTERACTIVE_NOT_PLACED.into()),
        ("video", talk_with_hello(&in_text("a <Video src=\"a.mp4\">plain words</Video> b"), hello()), "a plain words b", VIDEO_IN_TEXT.into()),
        ("region", talk_with_hello(&in_text("a <Region>plain words</Region> b"), hello()), "a plain words b", "Region is in the middle of a line. A component goes on a line of its own".into()),
        ("cell", talk_with_hello(&in_text("| A | B |\n|---|---|\n| a <Chip>plain words</Chip> b | c |"), hello()), "a plain words b", "Chip can't go in a table cell, so its words are shown as they are.".into()),
        ("nested", talk_with_hello(&in_text("a <Chip>plain <Icon name=\"star\" />words</Chip> b"), hello()), "plain words", "Icon can't go inside Chip's words, so its words are shown as they are.".into()),
    ];
    for (case, files, words, notice) in cases {
        let mut deck = open_with(&files, probe_registry());
        assert_eq!(deck.notices(0), [notice], "{case}");
        assert!(plain_texts(&mut deck, 0).iter().any(|line| line == words), "{case}: {:?}", plain_texts(&mut deck, 0));
        // Only the chip around the icon is drawn.
        assert_eq!(deck.inline_elements(0).len(), usize::from(case == "nested"), "{case}");
        let flows = slides_format::text_flows(deck.talk(), 0);
        let in_a_flow = flows.iter().flat_map(|flow| &flow.paras).any(|para| para.spans.iter().any(|span| span.text.contains("plain")));
        // A tag in a component's words can't be written back from them, so that paragraph isn't
        // one to type in either.
        assert_eq!(in_a_flow, case != "cell" && case != "nested", "{case}: the paragraph is a flow, except in a cell");
    }
}

#[test]
fn a_chip_is_held_to_its_own_column() {
    // A list item's column is the box's width less the indent: 300 − 48.
    let mut deck = probe_deck("# T\n\n<Box x=\"100\" y=\"100\" w=\"300\" h=\"600\">\n\n- See <Chip>AGPL licence for every part</Chip>\n- It has <Room /> here\n\n</Box>\n");
    let chip = deck.inline_elements(0)[0].rect;
    assert!(chip.w <= 252.01 && chip.w >= 251.0, "{chip:?}");
    assert!(chip.x + chip.w <= 400.01 && chip.y >= 100.0, "within the box: {chip:?}");
    assert!(plain_texts(&mut deck, 0).contains(&"room 252".to_string()), "{:?}", plain_texts(&mut deck, 0));
    // A component's content inside its padding: 300 − 2 × 20.
    let mut deck = probe_deck("# T\n\n<Box x=\"100\" y=\"100\" w=\"300\" fill=\"#eeeeee\" padding=\"20\">\n\nSee <Chip>AGPL licence for every part</Chip>\n\nIt has <Room /> here\n\n</Box>\n");
    let chip = deck.inline_elements(0)[0].rect;
    assert!(chip.w <= 260.01 && chip.w >= 259.0, "{chip:?}");
    assert!(plain_texts(&mut deck, 0).contains(&"room 260".to_string()), "{:?}", plain_texts(&mut deck, 0));
}

#[test]
fn a_paragraph_draws_at_most_64_components_in_good_time() {
    // A paragraph filling a slide's 32 KiB with boxes in a line, about 2,500 of them.
    let line = "<Box>x</Box> ".repeat((32 * 1024 - 64) / 13);
    let files = Files::default();
    // Tall enough that the paragraph isn't also reported as running past its region.
    files.put("slides.md", format!("---\nregion.body: h=10000\n---\n{line}\n"));
    let mut deck = open(&files);
    let started = Instant::now();
    let notices = deck.notices(0);
    let drawn = deck.inline_elements(0);
    let took = started.elapsed();
    assert_eq!(drawn.len(), MOST_INLINE_IN_A_PARAGRAPH, "{notices:?}");
    assert_eq!(notices, [TOO_MANY_INLINE], "the rest show their words");
    // About 0.12 s in a release build and 2 s in a debug one, on a 16-core laptop; the bound
    // leaves room for a loaded machine. Without the cap this took over 3 minutes in a debug build.
    assert!(took < Duration::from_secs(5), "took {took:?}");
}

#[test]
fn components_after_a_long_paragraph_are_drawn_in_good_time() {
    // The 64 drawn are as far into the paragraph as they can go: each one's words are the
    // furthest from its start.
    let boxes = "<Box>x</Box> ".repeat(MOST_INLINE_IN_A_PARAGRAPH);
    let words = "word ".repeat((32 * 1024 - boxes.len() - 64) / 5);
    let files = Files::default();
    files.put("slides.md", format!("{words}{boxes}\n"));
    let mut deck = open(&files);
    let started = Instant::now();
    let notices = deck.notices(0);
    let drawn = deck.inline_elements(0);
    let took = started.elapsed();
    assert_eq!(drawn.len(), MOST_INLINE_IN_A_PARAGRAPH, "{notices:?}");
    // About 0.07 s in a release build and 1.2 s in a debug one. When each component's words were
    // laid out after text as long as the paragraph before them, this took 15 s in a debug build.
    assert!(took < Duration::from_secs(5), "took {took:?}");
}
