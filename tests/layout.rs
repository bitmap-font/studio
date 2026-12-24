//! `rest` alone decides where a part goes, including around the next one.

use bitkodi::source::{parse, Side};
use bitkodi::typeset::{place, Rect};

fn side(rest: &str) -> Option<Side> {
    let text = format!("width = 16\nheight = 16\nrest = {rest}\n---\npath d=\"M0 0 H16\"\n");
    parse("t", &text).unwrap().0.side()
}

#[test]
fn the_rest_rectangle_names_the_side_of_the_part() {
    assert_eq!(side("[0, 0, 10, 16]"), Some(Side::Right));
    assert_eq!(side("[6, 0, 10, 16]"), Some(Side::Left));
    // matching left and right margins are insets; the part is below
    assert_eq!(side("[2, 0, 12, 9]"), Some(Side::Bottom));
    assert_eq!(side("[0, 6, 16, 10]"), Some(Side::Top));
    // 回 = 囗 |+ 口
    assert_eq!(side("[3, 3, 10, 10]"), Some(Side::Around));
    assert_eq!(side("[0, 0, 16, 16]"), None);
}

#[test]
fn a_surrounding_part_keeps_its_box_and_hands_on_the_inside() {
    let whole = Rect { x: 0, y: 0, w: 14, h: 14 };
    let (outer, inner) = place(whole, Side::Around, 2, 1).unwrap();
    assert_eq!(outer, whole);
    assert_eq!(inner, Rect { x: 3, y: 3, w: 8, h: 8 });
    assert_eq!(place(whole, Side::Around, 6, 1), None);
}
