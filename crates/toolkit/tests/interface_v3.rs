//! Version 3 of the interface: what version 2 has, a text style, a component's items and the
//! talk's named colours. What it adds is left out of the text when it holds its default, so
//! that versions 1 and 2 are sent, and give back, exactly what they were before.

use toolkit::prelude::*;

const THEME: &str = r#"{"background":{"r":255,"g":255,"b":255,"a":255},"text":{"r":30,"g":41,"b":59,"a":255},"accent":{"r":37,"g":99,"b":235,"a":255},"font":"Inter","mono_font":"JetBrains Mono"}"#;

#[test]
fn a_version_3_answer_reads_back() {
    assert_eq!(ABI_VERSION, 4);
    let output = r#"{"element":{"Stack":{"horizontal":false,"gap":0.0,"children":[{"Styled":{"style":{"size":20.0,"weight":600,"bold":false,"caps":true,"spacing":0.16,"color":null},"child":"Children"}},{"Item":{"index":2}},{"Text":{"text":"Hi","size":null,"bold":false,"color":null,"weight":700,"caps":true,"spacing":-0.1}}]}},"steps":0,"stepped":false,"animated":false}"#;
    let style = TextStyle { size: Some(20.0), weight: Some(600), caps: true, spacing: Some(0.16), ..TextStyle::default() };
    let element = Element::Stack {
        horizontal: false,
        gap: 0.0,
        children: vec![
            Element::Styled { style, child: Box::new(Element::Children) },
            Element::Item { index: 2 },
            text("Hi").weight(700).caps().spacing(-0.1),
        ],
    };
    let parsed: RenderOutput = serde_json::from_str(output).unwrap();
    assert_eq!(parsed, RenderOutput::new(element, 0, false, false));
    assert_eq!(serde_json::to_string(&parsed).unwrap(), output);
}

#[test]
fn a_version_2_text_reads_with_no_style() {
    let v2 = r#"{"Text":{"text":"Hi","size":48.0,"bold":true,"color":null}}"#;
    let parsed: Element = serde_json::from_str(v2).unwrap();
    let Element::Text { weight, caps, spacing, .. } = &parsed else { panic!("not text: {parsed:?}") };
    assert_eq!((*weight, *caps, *spacing), (None, false, None));
    assert_eq!(serde_json::to_string(&parsed).unwrap(), v2);
}

#[test]
fn a_context_without_items_or_colours_reads_them_empty() {
    let ctx = format!(r#"{{"click_step":0,"time":0.0,"slide_width":1920.0,"slide_height":1080.0,"width":400.0,"height":200.0,"theme":{THEME}}}"#);
    let parsed: CtxData = serde_json::from_str(&ctx).unwrap();
    assert_eq!(parsed.items, 0);
    assert!(parsed.theme.colours.is_empty());
    assert_eq!(serde_json::to_string(&parsed).unwrap(), ctx);
}

#[test]
fn a_context_with_items_and_colours_reads_back() {
    let theme = THEME.replacen(r#""mono_font":"JetBrains Mono""#, r#""mono_font":"JetBrains Mono","colours":[["muted",{"r":1,"g":2,"b":3,"a":255}]]"#, 1);
    let ctx = format!(r#"{{"click_step":0,"time":0.0,"slide_width":1920.0,"slide_height":1080.0,"width":400.0,"height":200.0,"theme":{theme},"items":3}}"#);
    let parsed: CtxData = serde_json::from_str(&ctx).unwrap();
    assert_eq!(parsed.items, 3);
    assert_eq!(parsed.theme.colours, vec![("muted".to_string(), Color::rgb(1, 2, 3))]);
    assert_eq!(serde_json::to_string(&parsed).unwrap(), ctx);
}

fn no_assets(_: &str) -> Option<Vec<u8>> {
    None
}

#[test]
fn a_context_without_text_fields_reads() {
    let ctx = format!(r#"{{"click_step":0,"time":0.0,"slide_width":1920.0,"slide_height":1080.0,"width":400.0,"height":200.0,"theme":{THEME}}}"#);
    let parsed: CtxData = serde_json::from_str(&ctx).unwrap();
    assert_eq!((parsed.text_size, parsed.text_colour, parsed.inline), (0.0, None, false));
    assert_eq!(serde_json::to_string(&parsed).unwrap(), ctx, "left out again while they hold their defaults");
    let theme = parsed.theme.clone();
    let ctx = Ctx::new(parsed, &no_assets);
    assert_eq!(ctx.text_size(), 40.0);
    assert_eq!(ctx.text_colour(), theme.text);
    assert!(!ctx.inline());
}

#[test]
fn a_context_with_text_fields_reads_back() {
    let theme: Theme = serde_json::from_str(THEME).unwrap();
    let data = CtxData::new(0, 0.0, 1920.0, 1080.0, 400.0, 0.0, theme).with_text(28.0, Color::rgb(1, 2, 3), true);
    let json = serde_json::to_string(&data).unwrap();
    assert_eq!(serde_json::from_str::<CtxData>(&json).unwrap(), data);
    let ctx = Ctx::new(data, &no_assets);
    assert_eq!((ctx.text_size(), ctx.text_colour(), ctx.inline()), (28.0, Color::rgb(1, 2, 3), true));
}

#[test]
fn a_shape_without_side_padding_reads() {
    let shape = r#"{"Shape":{"kind":"Rect","width":10.0,"height":10.0,"fill":null,"outline":null,"outline_width":0.0,"radius":0.0,"padding":3.0,"child":null}}"#;
    let parsed: Element = serde_json::from_str(shape).unwrap();
    let Element::Shape { padding_x, padding, .. } = &parsed else { panic!("not a shape: {parsed:?}") };
    assert_eq!((*padding_x, *padding), (None, 3.0));
    assert_eq!(serde_json::to_string(&parsed).unwrap(), shape, "left out again while it is none");
}
