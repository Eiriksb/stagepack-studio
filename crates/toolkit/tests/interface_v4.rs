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
