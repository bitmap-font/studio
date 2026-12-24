//! What each variant promises, over all 11,172 syllables of the shipped project.

use std::path::Path;

use bitkodi::audit::audit;
use bitkodi::check::check_dir;

#[test]
fn no_two_parts_of_a_syllable_are_closer_than_the_smallest_gap() {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    for font in &fonts {
        let close = audit(font).too_close;
        assert!(
            close.is_empty(),
            "variant {}: {} syllables, e.g. {:?}",
            font.variant.id,
            close.len(),
            &close[..close.len().min(10)]
        );
    }
}

/// Keeping the gap must not be paid for by two syllables reading the same.
#[test]
fn no_two_syllables_of_the_bold_variant_look_alike() {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let font = fonts.iter().find(|f| f.variant.id == "8x2").expect("the bold variant");
    let same = audit(font).identical;
    assert!(same.is_empty(), "{} syllables, e.g. {:?}", same.len(), &same[..same.len().min(10)]);
}

/// The one picture fixed by hand: seven strokes of two pixels do not fit in fourteen rows even a
/// pixel apart, so the two bars facing the vowel are thinned and both middle bars straddle.
#[test]
fn the_bold_reul_is_the_picture_that_was_fixed() {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let font = fonts.iter().find(|f| f.variant.id == "8x2").expect("the bold variant");
    let reul = font.glyphs.iter().find(|g| g.char == '를').expect("를");
    let expected = [
        "..##########",
        "..##########",
        ".......#####",
        "..######....",
        "..##########",
        "............",
        "############",
        "############",
        "............",
        "..##########",
        ".......#####",
        "..######....",
        "..##########",
        "..##########",
    ];
    let drawn = reul.bitmap.text();
    let rows: Vec<&str> = drawn.lines().collect();
    assert_eq!(rows.len(), 14, "{drawn}");
    for (row, want) in rows.iter().zip(expected) {
        // the fixed picture is listed without the right margin of the middle rows
        let want = if want.starts_with('#') { format!("{want}##") } else { format!("{want}..") };
        assert_eq!(*row, want, "{drawn}");
    }
}

/// Letting strokes touch where no gap is kept buys the coda of 를 its full height: with a shorter
/// box the middle bar of ㄹ is bent over two rows.
#[test]
fn the_coda_of_the_wide_reul_has_five_rows_and_a_straight_middle_bar() {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let font = fonts.iter().find(|f| f.variant.id == "16").expect("the wide variant");
    let reul = font.glyphs.iter().find(|g| g.char == '를').expect("를");
    let (coda, _) = reul.parts.iter().max_by_key(|(r, _)| r.y).expect("parts");
    let drawn = reul.bitmap.text();
    assert_eq!(coda.h, 5, "{drawn}");
    let ink: Vec<usize> = drawn.lines().skip(coda.y).take(5).map(|row| row.matches('#').count()).collect();
    // three bars with an upright of two pixels between each pair
    assert!(ink[0] >= 9 && ink[2] >= 9 && ink[4] >= 9 && ink[1] == 2 && ink[3] == 2, "{drawn}");
}
