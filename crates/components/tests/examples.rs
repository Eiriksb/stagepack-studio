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

const CASES: [Case; 16] = [
    Case { file: "bars.rs", tag: "Bars", attrs: &[("data", "assets/sales.csv")], items: 0 },
    Case { file: "bignumber.rs", tag: "BigNumber", attrs: &[("value", "87%"), ("label", "of teams")], items: 0 },
    Case { file: "callout.rs", tag: "Callout", attrs: &[("title", "Remember")], items: 0 },
    Case { file: "card.rs", tag: "Card", attrs: &[], items: 0 },
    Case { file: "chip.rs", tag: "Chip", attrs: &[("kind", "warn")], items: 0 },
    Case { file: "clock.rs", tag: "Clock", attrs: &[("size", "240")], items: 0 },
    Case { file: "compare.rs", tag: "Compare", attrs: &[], items: 2 },
    Case { file: "counter.rs", tag: "Counter", attrs: &[], items: 0 },
    Case { file: "flow.rs", tag: "Flow", attrs: &[], items: 5 },
    Case { file: "kicker.rs", tag: "Kicker", attrs: &[], items: 0 },
    Case { file: "progress.rs", tag: "Progress", attrs: &[("label", "Moved"), ("percent", "60")], items: 0 },
    Case { file: "quote.rs", tag: "Quote", attrs: &[("name", "Kari")], items: 0 },
    Case { file: "reveal.rs", tag: "Reveal", attrs: &[("first", "One"), ("second", "Two"), ("third", "Three")], items: 0 },
    Case { file: "score.rs", tag: "Score", attrs: &[("team", "Oslo"), ("points", "3"), ("colour", "#2563eb")], items: 0 },
    Case { file: "steps.rs", tag: "Steps", attrs: &[], items: 4 },
    Case { file: "timeline.rs", tag: "Timeline", attrs: &[], items: 3 },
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
    render_in(component, case, click_step, time, None)
}

/// As `render`, in a line of text of `size` if it's `Some`.
fn render_in(component: &WasmComponent, case: &Case, click_step: u32, time: f32, line: Option<f32>) -> RenderOutput {
    let props: BTreeMap<String, String> = case.attrs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    let mut ctx = CtxData::new(click_step, time, 1920.0, 1080.0, 1600.0, 0.0, Theme::default());
    ctx.items = case.items;
    if let Some(size) = line {
        ctx = ctx.with_text(size, Color::rgb(30, 41, 59), true);
    }
    let assets = talk();
    let read = Rc::new(move |path: &str| asset_path_allowed(path).then(|| std::fs::read(assets.join(path)).ok()).flatten());
    component.render(&RenderInput::new(props, ctx), read).unwrap()
}

/// As `render`, at click 1, in a box `width` wide.
fn render_at(component: &WasmComponent, case: &Case, width: f32) -> RenderOutput {
    render_with_sub_items(component, case, width, &[])
}

/// As `render_at`, with item `i` told it has `sub_items[i]` items in a list of its own.
fn render_with_sub_items(component: &WasmComponent, case: &Case, width: f32, sub_items: &[u32]) -> RenderOutput {
    let props: BTreeMap<String, String> = case.attrs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    let mut ctx = CtxData::new(1, 15.0, 1920.0, 1080.0, width, 0.0, Theme::default());
    ctx.items = case.items;
    ctx.sub_items = sub_items.to_vec();
    let read = Rc::new(|_: &str| None);
    component.render(&RenderInput::new(props, ctx), read).unwrap()
}

/// What `Flow` says in a box too narrow for its columns.
const FLOW_TOO_NARROW: &str = "There isn't room here for these columns: each needs 120 units. Give Flow a wider box, or fewer items.";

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
            all.iter().any(|element| matches!(element, Element::Shape { kind: ShapeKind::Rounded, radius, outline, outline_width, padding, .. }
                if *radius == 999.0 && *outline == Color::parse("#ea580c") && *outline_width == 2.0 && *padding == 6.0)),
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
        "Flow" => check_flow(element, 5, 1600.0),
        // A part of each item, or the item itself, is placed once and in order.
        "Compare" | "Timeline" => {
            let placed: Vec<u32> = all
                .iter()
                .filter_map(|element| match element {
                    Element::Item { index } | Element::ItemLead { index } => Some(*index),
                    _ => None,
                })
                .collect();
            assert_eq!(placed, if tag == "Compare" { vec![0, 1] } else { vec![0, 1, 2] }, "{element:?}");
        }
        "Quote" => assert_eq!(all.iter().filter(|element| matches!(element, Element::Children)).count(), 1, "{element:?}"),
        _ => {}
    }
}

/// A flow of `items` boxes in a box `width` wide: the boxes in the panel colour, of equal width,
/// with an arrow in a 64-unit slot between each two, items and arrows taking turns.
fn check_flow(element: &Element, items: u32, width: f32) {
    let all = every(element);
    let panel = Theme::default().colour("panel");
    let boxes: Vec<f32> = all
        .iter()
        .filter_map(|element| match element {
            Element::Shape { kind: ShapeKind::Rounded, fill, width, .. } if *fill == Some(panel) => Some(*width),
            _ => None,
        })
        .collect();
    let each = (width - (items - 1) as f32 * 64.0) / items as f32;
    assert_eq!(boxes.len(), items as usize, "{element:?}");
    assert!(boxes.iter().all(|w| (w - each).abs() < 0.01), "{boxes:?} against {each}");
    let order: Vec<String> = all
        .iter()
        .filter_map(|element| match element {
            Element::Path { .. } => Some("arrow".to_string()),
            Element::Item { index } => Some(format!("item {index}")),
            _ => None,
        })
        .collect();
    let expected: Vec<String> = (0..items).flat_map(|index| [format!("item {index}"), "arrow".to_string()]).take(items as usize * 2 - 1).collect();
    assert_eq!(order, expected, "{element:?}");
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
            "BigNumber" => {
                // The number grows with the width of its tag, at any width, with no height given.
                let size_at = |width: f32| {
                    let drawn = render_at(&component, case, width).element;
                    let sizes = every(&drawn).into_iter().filter_map(|element| match element {
                        Element::Text { text, size, .. } if text == "87%" => *size,
                        _ => None,
                    });
                    sizes.max_by(f32::total_cmp).expect("the number has a size")
                };
                let sizes = [200.0, 400.0, 640.0, 1200.0].map(size_at);
                assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]), "{sizes:?}");
            }
            "Kicker" | "Chip" | "Card" | "Steps" | "Flow" | "Compare" | "Timeline" | "Quote" => {
                assert!(component.schema().children, "{file}");
                assert!(!output.stepped && !output.animated, "{file}");
                check_starter(case.tag, &output.element);
                if case.tag == "Flow" {
                    // One item is one box the full width; eight fit the same width.
                    for items in [1, 8] {
                        let more = Case { file: case.file, tag: case.tag, attrs: case.attrs, items };
                        check_flow(&render(&component, &more, 1, 15.0).element, items, 1600.0);
                    }
                    // Each box needs 120 units: five fit in 4 * 64 + 5 * 120 = 856, and not in less.
                    let at_floor = render_at(&component, case, 856.0).element;
                    assert!(!has_problem(&at_floor), "{at_floor:?}");
                    check_flow(&at_floor, 5, 856.0);
                    for width in [855.9, 760.0, 0.0] {
                        let narrow = render_at(&component, case, width).element;
                        assert_eq!(narrow, Element::Problem { message: FLOW_TOO_NARROW.to_string() }, "at {width}");
                    }
                }
                if case.tag == "Chip" {
                    // In a line of 40-unit text, the words are 30 units, and the padding 9.
                    let inline = render_in(&component, case, 1, 15.0, Some(40.0)).element;
                    assert!(every(&inline).iter().any(|element| matches!(element, Element::Shape { padding, outline_width, .. } if *padding == 9.0 && *outline_width == 2.0)), "{inline:?}");
                    assert!(every(&inline).iter().any(|element| matches!(element, Element::Styled { style, .. } if style.size == Some(30.0))), "{inline:?}");
                }
            }
            _ => assert!(!output.stepped && !output.animated, "{file}"),
        }
    }
}

/// The `Flow` example, built and loaded, and its case.
fn flow() -> (WasmComponent, &'static Case) {
    let (file, source) = examples().into_iter().find(|(name, _)| name == "flow.rs").unwrap();
    let wasm = compile(&bundle(), &format!("components/{file}"), &source).unwrap_or_else(|errors| panic!("{file}: {errors:?}"));
    (WasmComponent::load(&wasm).unwrap(), CASES.iter().find(|case| case.tag == "Flow").unwrap())
}

#[test]
#[ignore = "needs the compiler bundle"]
fn flow_arrows_are_level() {
    let (component, case) = flow();
    let element = render_at(&component, case, 1600.0).element;
    let arrows: Vec<&Element> = every(&element).into_iter().filter(|element| matches!(element, Element::Path { .. })).collect();
    assert_eq!(arrows.len(), 4, "{element:?}");
    for arrow in arrows {
        let Element::Path { width, height, fill, .. } = arrow else { unreachable!() };
        assert_eq!((*width, *height), (40.0, 24.0), "{arrow:?}");
        assert_eq!(*fill, Some(Theme::default().colour("accent")), "{arrow:?}");
    }
    assert!(!every(&element).iter().any(|element| matches!(element, Element::Shape { kind: ShapeKind::Arrow, .. })));
}

#[test]
#[ignore = "needs the compiler bundle"]
fn flow_columns_hold_a_box_for_each_sub_item() {
    let (component, case) = flow();
    let element = render_with_sub_items(&component, case, 1720.0, &[4, 4, 2, 2, 3]).element;
    assert!(!has_problem(&element), "{element:?}");
    let panel = Theme::default().colour("panel");
    let share = (1720.0 - 4.0 * 64.0) / 5.0;
    let all = every(&element);
    let boxes: Vec<f32> = all
        .iter()
        .filter_map(|element| match element {
            Element::Shape { kind: ShapeKind::Rounded, fill, width, .. } if *fill == Some(panel) => Some(*width),
            _ => None,
        })
        .collect();
    assert_eq!(boxes.len(), 15, "{element:?}");
    assert!(boxes.iter().all(|w| (w - share).abs() < 0.01), "{boxes:?} against {share}");
    // Each column is held to its share by a shape with no fill, so a long heading can't widen it.
    let columns: Vec<f32> = all
        .iter()
        .filter_map(|element| match element {
            Element::Shape { kind: ShapeKind::Rect, fill: None, outline: None, width, .. } => Some(*width),
            _ => None,
        })
        .collect();
    assert_eq!(columns.len(), 5, "{element:?}");
    assert!(columns.iter().all(|w| (w - share).abs() < 0.01), "{columns:?} against {share}");
    let order: Vec<String> = all
        .iter()
        .filter_map(|element| match element {
            Element::ItemLead { index } => Some(format!("lead {index}")),
            Element::SubItem { index, sub } => Some(format!("sub {index}.{sub}")),
            Element::Item { index } => Some(format!("item {index}")),
            _ => None,
        })
        .collect();
    let counts = [4, 4, 2, 2, 3];
    let expected: Vec<String> = (0..5u32).flat_map(|i| std::iter::once(format!("lead {i}")).chain((0..counts[i as usize]).map(move |s| format!("sub {i}.{s}")))).collect();
    assert_eq!(order, expected, "{element:?}");
}

#[test]
fn the_starters_use_the_toolkits_makers() {
    let source = |file: &str| examples().into_iter().find(|(name, _)| name == file).unwrap().1;
    assert!(!source("chip.rs").contains("thicker") && source("chip.rs").contains(".outline_width(2.0)"));
    assert!(!source("card.rs").contains("thicker") && source("card.rs").contains(".outline_width(2.0)"));
    assert!(source("steps.rs").contains("col_of") && !source("steps.rs").contains("toolkit::stack"));
    for (file, text) in examples() {
        assert!(text.lines().count() <= 45, "{file} is over 45 lines");
    }
}
