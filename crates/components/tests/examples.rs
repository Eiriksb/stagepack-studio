//! The example components in `fixtures/components`, which the guide quotes: each must pass the
//! source check, build, load and render, and the guide may show nothing that isn't in one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slides_components::{check_source, compile, Bundle, WasmComponent};
use toolkit::{asset_path_allowed, Color, CtxData, Element, RenderInput, RenderOutput, ShapeKind, Theme};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn talk() -> PathBuf {
    repo().join("fixtures/components")
}

/// Each example's file name and its text, in order of name.
fn examples() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = std::fs::read_dir(talk().join("components"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&path).unwrap()))
        .collect();
    found.sort();
    found
}

/// An example's file, its tag, the attributes it's drawn with, and how many items the list
/// between its tags has.
struct Case {
    file: &'static str,
    tag: &'static str,
    attrs: &'static [(&'static str, &'static str)],
    items: u32,
}

const CASES: [Case; 10] = [
    Case { file: "bars.rs", tag: "Bars", attrs: &[("data", "assets/sales.csv")], items: 0 },
    Case { file: "callout.rs", tag: "Callout", attrs: &[("title", "Remember")], items: 0 },
    Case { file: "card.rs", tag: "Card", attrs: &[], items: 0 },
    Case { file: "chip.rs", tag: "Chip", attrs: &[("kind", "warn")], items: 0 },
    Case { file: "clock.rs", tag: "Clock", attrs: &[("size", "240")], items: 0 },
    Case { file: "counter.rs", tag: "Counter", attrs: &[], items: 0 },
    Case { file: "kicker.rs", tag: "Kicker", attrs: &[], items: 0 },
    Case { file: "reveal.rs", tag: "Reveal", attrs: &[("first", "One"), ("second", "Two"), ("third", "Three")], items: 0 },
    Case { file: "score.rs", tag: "Score", attrs: &[("team", "Oslo"), ("points", "3"), ("colour", "#2563eb")], items: 0 },
    Case { file: "steps.rs", tag: "Steps", attrs: &[], items: 4 },
];

#[test]
fn every_example_passes_the_source_check() {
    let examples = examples();
    let files: Vec<&str> = examples.iter().map(|(file, _)| file.as_str()).collect();
    assert_eq!(files, CASES.map(|case| case.file));
    for (case, (file, source)) in CASES.iter().zip(&examples) {
        let info = check_source(&format!("components/{file}"), source).unwrap_or_else(|errors| panic!("{file}: {errors:?}"));
        assert_eq!(info.tag, case.tag, "{file}");
    }
}

/// The language and text of each fenced block in `markdown`.
fn code_blocks(markdown: &str) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    let mut current: Option<(String, Vec<&str>)> = None;
    for line in markdown.lines() {
        let fence = line.trim_start().strip_prefix("```");
        match (&mut current, fence) {
            (None, Some(language)) => current = Some((language.trim().to_string(), Vec::new())),
            (None, None) => {}
            (Some(_), Some(_)) => {
                let (language, lines) = current.take().unwrap();
                blocks.push((language, lines.join("\n")));
            }
            (Some((_, lines)), None) => lines.push(line),
        }
    }
    assert!(current.is_none(), "a block in the guide is never closed");
    blocks
}

/// The text of every file in the example talk, other than its components.
fn other_files(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("components") {
                found.extend(other_files(&path));
            }
        } else {
            found.push(std::fs::read_to_string(&path).unwrap());
        }
    }
    found
}

#[test]
fn the_guide_quotes_only_the_examples() {
    let guide = std::fs::read_to_string(repo().join("docs/guide/components.md")).unwrap();
    let blocks = code_blocks(&guide);
    let examples: Vec<String> = examples().into_iter().map(|(_, source)| source).collect();
    let others = other_files(&talk());
    let rust = blocks.iter().filter(|(language, _)| language == "rust").count();
    assert!(rust > 0, "the guide shows no code");
    for (language, block) in &blocks {
        let quoted_from = if language == "rust" { &examples } else { &others };
        assert!(
            quoted_from.iter().any(|text| text.contains(block.as_str())),
            "this {language} block in the guide isn't in the example talk, word for word:\n{block}"
        );
    }
}

fn bundle() -> Bundle {
    Bundle::find().expect("STUDIO_BUNDLE should name a bundle made by scripts/make-bundle.sh")
}

fn render(component: &WasmComponent, case: &Case, click_step: u32, time: f32) -> RenderOutput {
    let props: BTreeMap<String, String> = case.attrs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    let mut ctx = CtxData::new(click_step, time, 1920.0, 1080.0, 1600.0, 0.0, Theme::default());
    ctx.items = case.items;
    let assets = talk();
    let read = Rc::new(move |path: &str| asset_path_allowed(path).then(|| std::fs::read(assets.join(path)).ok()).flatten());
    component.render(&RenderInput::new(props, ctx), read).unwrap()
}

/// Whether anything in `element` is a labelled box saying what's wrong.
fn has_problem(element: &Element) -> bool {
    match element {
        Element::Problem { .. } => true,
        Element::Stack { children, .. } => children.iter().any(has_problem),
        Element::Shape { child, .. } => child.as_deref().is_some_and(has_problem),
        Element::Canvas { items, .. } => items.iter().any(|item| has_problem(&item.element)),
        Element::Styled { child, .. } | Element::Hit { child, .. } => has_problem(child),
        _ => false,
    }
}

/// Every element in `element`, itself first, then what it holds, first to last.
fn every(element: &Element) -> Vec<&Element> {
    let mut found = vec![element];
    match element {
        Element::Stack { children, .. } => children.iter().for_each(|child| found.extend(every(child))),
        Element::Shape { child: Some(child), .. } | Element::Styled { child, .. } | Element::Hit { child, .. } => found.extend(every(child)),
        Element::Canvas { items, .. } => items.iter().for_each(|item| found.extend(every(&item.element))),
        _ => {}
    }
    found
}

/// What the starter set's elements must be, under the default theme.
fn check_starter(tag: &str, element: &Element) {
    let all = every(element);
    match tag {
        "Kicker" => assert!(
            all.iter().any(|element| matches!(element, Element::Styled { style, child }
                if style.caps && style.weight == Some(600) && style.spacing == Some(0.16) && **child == Element::Children)),
            "{element:?}"
        ),
        "Chip" => assert!(
            all.iter().any(|element| matches!(element, Element::Shape { kind: ShapeKind::Rounded, radius, outline, .. }
                if *radius == 999.0 && *outline == Color::parse("#ea580c"))),
            "{element:?}"
        ),
        "Card" => {
            let panel = Theme::default().colour("panel");
            assert!(all.iter().any(|element| matches!(element, Element::Shape { fill, .. } if *fill == Some(panel))), "{element:?}");
        }
        "Steps" => {
            // Each circle's number, then the item it goes before, in the order they're drawn.
            let order: Vec<String> = all
                .iter()
                .filter_map(|element| match element {
                    Element::Shape { kind: ShapeKind::Ellipse, child: Some(child), .. } => every(child).iter().find_map(|inside| match inside {
                        Element::Text { text, .. } => Some(format!("circle {text}")),
                        _ => None,
                    }),
                    Element::Item { index } => Some(format!("item {index}")),
                    _ => None,
                })
                .collect();
            let expected: Vec<String> = (0..4).flat_map(|index| [format!("circle {}", index + 1), format!("item {index}")]).collect();
            assert_eq!(order, expected, "{element:?}");
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the compiler bundle"]
fn every_example_builds_and_runs() {
    let bundle = bundle();
    for (case, (file, source)) in CASES.iter().zip(examples()) {
        let wasm = compile(&bundle, &format!("components/{file}"), &source).unwrap_or_else(|errors| panic!("{file}: {errors:?}"));
        let component = WasmComponent::load(&wasm).unwrap_or_else(|error| panic!("{file}: {error}"));
        assert_eq!(component.schema().name, case.tag);

        let output = render(&component, case, 1, 15.0);
        assert!(!has_problem(&output.element), "{file}: {:?}", output.element);
        assert_ne!(output.element, Element::Empty, "{file}");
        match case.tag {
            "Reveal" => {
                assert_eq!(output.steps, 3);
                assert_ne!(render(&component, case, 0, 0.0).element, render(&component, case, 3, 0.0).element);
            }
            "Clock" => {
                assert!(output.animated);
                assert_ne!(render(&component, case, 0, 0.0).element, output.element);
            }
            "Callout" => assert!(component.schema().children),
            "Kicker" | "Chip" | "Card" | "Steps" => {
                assert!(component.schema().children, "{file}");
                assert!(!output.stepped && !output.animated, "{file}");
                check_starter(case.tag, &output.element);
            }
            _ => assert!(!output.stepped && !output.animated, "{file}"),
        }
    }
}
