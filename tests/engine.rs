//! A letter is read by its insides: strokes are thinned before a ring or box fills up.

use bitkodi::engine::{render, Neighbor, Pen, Weights, LAST_RESORT, TERMS, UNREADABLE};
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

#[test]
fn the_dash_of_a_low_part_does_not_lie_on_its_bar() {
    // ㅊ in four rows: a dash touching the bar is ㅈ
    let picture = best("path d=\"M6 0 H10\"\npath d=\"M0 4 H16\"\npath d=\"M8 4 V8 L0 16\"\npath d=\"M8 8 L16 16\"", 10, 4);
    let rows: Vec<&str> = picture.lines().collect();
    assert!(rows[0].contains('#') && rows[1] == "..........", "{picture}");
}

#[test]
fn a_round_ring_and_a_square_box_of_one_size_differ_by_more_than_a_dot() {
    let ring = best("ellipse cx=\"8\" cy=\"8\" rx=\"8\" ry=\"8\"", 9, 14);
    let square = best("path d=\"M0 0 H16 V16 H0 Z\"", 9, 14);
    let apart = ring.chars().zip(square.chars()).filter(|(a, b)| a != b).count();
    assert!(apart > BOLD.tx * BOLD.ty, "{ring}{square}");
}

#[test]
fn a_stem_can_lean_to_either_side_among_the_candidates() {
    // ㅗ in five columns: left and right of the middle are equally far from it
    let shape = parse("t", "width = 16\nheight = 16\nrest = [2, 0, 12, 9]\n---\npath d=\"M8 0 V16\"\npath d=\"M0 16 H16\"\n")
        .unwrap()
        .0;
    let pen = Pen { tx: 1, ty: 1, gap: 1, min_gap: 0 };
    let pictures: Vec<String> = render(&shape, 5, 3, pen, Neighbor::None, &Weights::default(), 6).iter().map(|c| c.bitmap.text()).collect();
    for leaning in [".#...\n.#...\n#####\n", "...#.\n...#.\n#####\n"] {
        assert!(pictures.iter().any(|p| p == leaning), "{leaning} not in {pictures:?}");
    }
}

/// Where no gap is kept, strokes may touch, but not so far that two read as one of double width.
#[test]
fn strokes_touching_over_more_than_half_of_the_longer_one_cannot_be_read() {
    let wide = Pen { tx: 2, ty: 1, gap: 1, min_gap: 0 };
    // two parallel strokes in a box with no room between them, the second a part of the first's length
    let best = |strokes: String, width: usize, height: usize| {
        let text = format!("width = 16\nheight = 16\nrest = [2, 0, 14, 9]\n---\n{strokes}\n");
        let shape = parse("t", &text).unwrap().0;
        let best = render(&shape, width, height, wide, Neighbor::None, &Weights::default(), 1).remove(0);
        assert_eq!(best.invisible, 0, "{}", best.bitmap.text());
        best
    };
    let thin = TERMS.iter().position(|t| *t == "thin").expect("a known term");
    for (end, too_far) in [(7, false), (9, true)] {
        // a horizontal stroke is one pixel high already, so there is nothing else to do
        let bars = best(format!("path d=\"M0 0 H16\"\npath d=\"M0 16 H{end}\""), 10, 2);
        assert_eq!(bars.terms[LAST_RESORT] >= UNREADABLE, too_far, "bars sharing {end}/16:\n{}", bars.bitmap.text());
        // uprights can be thinned to open a blank between them, which beats reading as one
        let uprights = best(format!("path d=\"M0 0 V16\"\npath d=\"M16 0 V{end}\""), 4, 10);
        assert_eq!(uprights.terms[thin] > 0.0, too_far, "uprights sharing {end}/16:\n{}", uprights.bitmap.text());
    }
}
