//! What each variant promises, over all 11,172 syllables of the shipped project.

use std::path::Path;

use bitkodi::audit::audit;
use bitkodi::check::check_dir;
use bitkodi::typeset::decompose;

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

/// Syllables of one variant that differ only in `from` against `to` and by at most `most` pixels.
fn alike(id: &str, from: (char, char), most: u32, swap: impl Fn((char, char, Option<char>)) -> Option<(char, char, Option<char>)>) -> Vec<String> {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let font = fonts.iter().find(|f| f.variant.id == id).expect("the variant");
    let by_parts: std::collections::HashMap<_, _> = font.glyphs.iter().map(|g| (decompose(g.char), g)).collect();
    let pairs: Vec<String> = font
        .glyphs
        .iter()
        .filter_map(|g| {
            let other = by_parts[&swap(decompose(g.char))?];
            let apart: u32 = g.bitmap.rows.iter().zip(&other.bitmap.rows).map(|(a, b)| (a ^ b).count_ones()).sum();
            (apart <= most).then(|| format!("{}{}:{apart}", g.char, other.char))
        })
        .collect();
    println!("{id} {from:?}: {} alike", pairs.len());
    pairs
}

/// ㅈ is ㅅ under a bar, and the bar must not be thinned away into looking like ㅅ: the upright head
/// of its slant lies inside the bar, which hides nothing.
#[test]
fn the_bold_codas_siot_and_jieut_stay_apart() {
    let near = alike("8x2", ('ㅅ', 'ㅈ'), 8, |(o, v, c)| (c == Some('ㅅ')).then_some((o, v, Some('ㅈ'))));
    assert!(near.is_empty(), "{} pairs, e.g. {:?}", near.len(), &near[..near.len().min(10)]);
}

/// A second tick is all that tells these vowels apart, so a frame must leave room to see it.
/// (ㅓ and ㅕ of the wide variant are left out: the ticks of 너 and 녀 are one pixel long there,
/// seven pixels apart.)
#[test]
fn one_tick_and_two_stay_apart_in_the_thick_variants() {
    for (id, one, two) in [("8x2", 'ㅏ', 'ㅑ'), ("8x2", 'ㅓ', 'ㅕ'), ("16", 'ㅏ', 'ㅑ')] {
        let near = alike(id, (one, two), 8, |(o, v, c)| (v == one).then_some((o, two, c)));
        assert!(near.is_empty(), "{id} {one}/{two}: {} pairs, e.g. {:?}", near.len(), &near[..near.len().min(10)]);
    }
}

/// Rings and boxes filled in or opened, as counted from the pixels. The bold variant's are all ㅂ
/// or ㅃ in three rows, which no frame avoids; none of the numbers may grow. (Variant 8 went from
/// 3135 to 3141 with the four-row codas ㄹㅊㅎ drawn by hand, which leave the ㅂ of 빌 three rows,
/// to 3144 with 걺공굶굻금, whose insides are drawn that way by hand, and to 3193 with the ㅎ of 후훅훈합
/// and the ㅣ and ㅕ of 친힙년, which leave the ㅂ and ㅃ of 빋볃 the three rows that 받 has,
/// and to 3210 with 낭냉닒힘 and their like, drawn by hand, and 왜웨뾔쀠, which follow 홰훼 and 뀌.)
#[test]
fn no_more_syllables_lose_an_inside() {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    for (id, most) in [("8", 3210), ("8x2", 72), ("16", 0)] {
        let closed = audit(fonts.iter().find(|f| f.variant.id == id).expect("the variant")).closed;
        assert!(closed.len() <= most, "variant {id}: {} syllables, e.g. {:?}", closed.len(), &closed[..closed.len().min(10)]);
    }
}

/// Less than one dot of the pen apart is the same letter to the eye.
#[test]
fn no_vowel_of_the_bold_variant_is_within_a_dot_of_its_two_tick_form() {
    for (one, two) in [('ㅐ', 'ㅒ'), ('ㅔ', 'ㅖ')] {
        let near = alike("8x2", (one, two), 3, |(o, v, c)| (v == one).then_some((o, two, c)));
        assert!(near.is_empty(), "{one}/{two}: {} pairs, e.g. {:?}", near.len(), &near[..near.len().min(10)]);
    }
}

/// Two syllables with one picture are worse than a stroke that cannot be seen: no trade may add any.
#[test]
fn no_more_syllables_look_alike() {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    for (id, most) in [("8", 1188), ("8x2", 0), ("16", 0)] {
        let same = audit(fonts.iter().find(|f| f.variant.id == id).expect("the variant")).identical;
        assert!(same.len() <= most, "variant {id}: {} syllables, e.g. {:?}", same.len(), &same[..same.len().min(10)]);
    }
}
