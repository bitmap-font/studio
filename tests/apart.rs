//! The syllables of the 16 variant drawn by hand keep their parts apart and read.

use std::path::Path;

use bitkodi::audit::audit;
use bitkodi::check::check_dir;
use bitkodi::typeset::Font;

fn bold() -> Font {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    fonts.into_iter().find(|f| f.variant.id == "16").expect("the variant")
}

fn rows(font: &Font, c: char) -> &[u32] {
    &font.glyphs[c as usize - '가' as usize].bitmap.rows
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
