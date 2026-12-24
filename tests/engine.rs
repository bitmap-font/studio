//! A letter is read by its insides: strokes are thinned before a ring or box fills up.

use bitkodi::engine::{render, Neighbor, Pen, Weights};
use bitkodi::source::parse;

const BOLD: Pen = Pen { tx: 2, ty: 2, gap: 2, min_gap: 1 };

fn best(strokes: &str, width: usize, height: usize) -> String {
    let text = format!("width = 16\nheight = 16\nrest = [2, 0, 14, 9]\n---\n{strokes}\n");
    let shape = parse("t", &text).unwrap().0;
    render(&shape, width, height, BOLD, Neighbor::None, &Weights::default(), 1)[0].bitmap.text()
}

#[test]
fn a_box_too_low_for_two_full_strokes_keeps_its_inside() {
    // four rows of a two pixel pen are solid unless a horizontal stroke is thinned
    let picture = best("path d=\"M0 0 H16 V16 H0 Z\"", 10, 4);
    let inside_is_blank = picture.lines().skip(1).take(2).any(|row| &row[2..8] == "......");
    assert!(inside_is_blank, "{picture}");
}

#[test]
fn rounding_a_ring_leaves_the_bar_lying_on_it_whole() {
    // ㅎ in four rows: the long bar shares a row with the top of the ring
    let picture = best("path d=\"M6 0 H10\"\npath d=\"M0 4 H16\"\nellipse cx=\"8\" cy=\"12\" rx=\"6\" ry=\"4\"", 10, 4);
    assert!(picture.lines().any(|row| row == "##########"), "{picture}");
}
