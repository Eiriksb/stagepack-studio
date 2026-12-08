use toolkit::Color;

#[test]
fn see_through_colours_are_read() {
    assert_eq!(Color::parse("#0e1114cc"), Some(Color { r: 14, g: 17, b: 20, a: 204 }));
    assert_eq!(Color::parse("#abcd"), Some(Color { r: 170, g: 187, b: 204, a: 221 }));
    assert_eq!(Color::parse("#0e1114"), Some(Color { r: 14, g: 17, b: 20, a: 255 }));
    for bad in ["#0e1114c", "#0e1114ccdd", "#0e1114zz", "#ab"] {
        assert_eq!(Color::parse(bad), None, "{bad}");
    }
}
