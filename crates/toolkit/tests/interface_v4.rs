//! Version 4 of the interface: what version 3 has, and a shape that fades to a second colour.
//! What it adds is left out of the text when it holds its default.

use toolkit::prelude::*;

#[test]
fn the_interface_is_version_4() {
    assert_eq!(ABI_VERSION, 4);
}

#[test]
fn a_shape_without_a_fade_is_written_as_in_version_3() {
    let json = serde_json::to_string(&shape(ShapeKind::Rect, 10.0, 10.0)).unwrap();
    assert!(!json.contains("fade"), "{json}");
    assert_eq!(
        json,
        r#"{"Shape":{"kind":"Rect","width":10.0,"height":10.0,"fill":null,"outline":null,"outline_width":0.0,"radius":0.0,"padding":0.0,"child":null}}"#
    );
}

#[test]
fn a_fade_round_trips() {
    let element = shape(ShapeKind::Rect, 10.0, 10.0).fill(Color::rgb(0, 0, 0)).fill_to(Color::rgb(255, 255, 255), FadeDirection::Up);
    let json = serde_json::to_string(&element).unwrap();
    assert!(json.contains(r#""fade":{"to":{"r":255,"g":255,"b":255,"a":255},"direction":"up"}"#), "{json}");
    assert_eq!(serde_json::from_str::<Element>(&json).unwrap(), element);
}

#[test]
fn fill_to_leaves_other_elements_alone() {
    assert_eq!(text("Hi").fill_to(Color::rgb(0, 0, 0), FadeDirection::Left), text("Hi"));
}

#[test]
fn item_parts_round_trip() {
    for element in [Element::ItemLead { index: 1 }, Element::SubItem { index: 1, sub: 2 }] {
        let json = serde_json::to_string(&element).unwrap();
        assert_eq!(serde_json::from_str::<Element>(&json).unwrap(), element, "{json}");
    }
    assert_eq!(serde_json::to_string(&Element::SubItem { index: 1, sub: 2 }).unwrap(), r#"{"SubItem":{"index":1,"sub":2}}"#);
}

#[test]
fn sub_items_are_left_out_when_empty() {
    let theme = Theme::default();
    let data = CtxData::new(0, 0.0, 1920.0, 1080.0, 100.0, 0.0, theme.clone());
    assert!(!serde_json::to_string(&data).unwrap().contains("sub_items"));
    let mut data = data;
    data.sub_items = vec![2, 0];
    let json = serde_json::to_string(&data).unwrap();
    assert!(json.contains(r#""sub_items":[2,0]"#), "{json}");
    assert_eq!(serde_json::from_str::<CtxData>(&json).unwrap().sub_items, vec![2, 0]);
}

#[test]
fn children_give_each_items_parts() {
    let children = Children::new(2).with_sub_items(vec![2, 0]);
    assert_eq!(children.lead(1), Element::ItemLead { index: 1 });
    assert_eq!(children.sub_items(0), vec![Element::SubItem { index: 0, sub: 0 }, Element::SubItem { index: 0, sub: 1 }]);
    assert!(children.sub_items(1).is_empty());
    assert!(children.sub_items(7).is_empty());
}
