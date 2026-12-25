//! The 16 variant keeps the strokes of different parts apart, and stays readable doing so.

use std::path::Path;

use bitkodi::audit::{audit, part_boxes};
use bitkodi::check::check_dir;
use bitkodi::typeset::{Font, Form};

fn bold() -> Font {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    fonts.into_iter().find(|f| f.variant.id == "16").expect("the variant")
}

fn rows(font: &Font, c: char) -> &[u32] {
    &font.glyphs[c as usize - '가' as usize].bitmap.rows
}

#[test]
fn a_blank_row_parts_the_final_consonant() {
    let font = bold();
    // above the final ㅁ
    for c in ['겜', '넴'] {
        assert_eq!(rows(&font, c)[9], 0, "{c}");
    }
}

#[test]
fn no_final_consonant_loses_the_blank_row_above_it() {
    let font = bold();
    let before = include_str!("unparted_01666e2.txt").lines().nth(1).expect("the syllables");
    let lost: String = font
        .glyphs
        .iter()
        .filter(|g| {
            let parts = part_boxes(g).unwrap_or_else(|| panic!("{}: parts not told apart", g.char));
            parts.iter().filter(|(_, p)| p.form == Form::Coda).any(|(r, _)| {
                let columns = (((1u64 << r.w) - 1) << r.x) as u32;
                let first = (r.y..r.y + r.h).find(|&y| g.bitmap.rows[y] & columns != 0).expect("a final consonant");
                first == 0 || g.bitmap.rows[first - 1] != 0
            })
        })
        .map(|g| g.char)
        .filter(|&c| !before.contains(c))
        .collect();
    assert!(lost.is_empty(), "{} syllables, e.g. {}", lost.chars().count(), lost.chars().take(40).collect::<String>());
}

/// A stem that ends right over the open top of ㅂ does not touch it, yet makes it look like ㅁ.
#[test]
fn a_blank_row_stays_between_a_vowel_stem_and_an_open_coda() {
    let font = bold();
    for c in "뭅숩줍춥눕붑꿉룹풉쭙윱큡".chars() {
        // onset on six rows, blank, bar, stem, blank, final consonant
        let own = rows(&font, c);
        assert_eq!((own[6], own[9]), (0, 0), "{c}");
        assert!([5, 7, 8, 10].iter().all(|&y| own[y] != 0), "{c}");
    }
}

/// The engine's frames cannot hold ㅌ or ㅎ over ㅡ and these finals with blank rows between.
#[test]
fn the_ten_syllables_drawn_by_hand_read() {
    let font = bold();
    let unreadable = audit(&font).unreadable;
    assert!(unreadable.is_empty(), "{unreadable:?}");
    for c in "튾틅틇틑틓흖흝흟흩흫".chars() {
        let own = rows(&font, c);
        assert_eq!((own[5], own[7]), (0, 0), "{c} has a blank row on both sides of ㅡ");
        for other in font.glyphs.iter().filter(|g| g.char != c) {
            let apart: u32 = own.iter().zip(&other.bitmap.rows).map(|(a, b)| (a ^ b).count_ones()).sum();
            assert!(apart > 8, "{c} reads as {}: {apart} px", other.char);
        }
    }
}
