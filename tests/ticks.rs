//! Side strokes of the thick variants: they show, and asking for that moved no frame that already
//! showed them.

use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::typeset::{decompose, Font, Form};

fn load() -> Vec<Font> {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags)).1
}

fn glyph<'a>(fonts: &'a [Font], id: &str, ch: char) -> &'a bitkodi::typeset::Glyph {
    let font = fonts.iter().find(|f| f.variant.id == id).expect("the variant");
    &font.glyphs[ch as usize - '가' as usize]
}

/// The inked columns and rows of the box of the first vowel part.
fn inked(fonts: &[Font], id: &str, ch: char) -> (usize, usize) {
    let g = glyph(fonts, id, ch);
    let (r, _) = g.parts.iter().find(|(_, p)| p.form == Form::Vowel).expect("a vowel");
    let columns = (r.x..r.x + r.w).filter(|&x| (r.y..r.y + r.h).any(|y| g.bitmap.get(x, y))).count();
    let rows = (r.y..r.y + r.h).filter(|&y| (r.x..r.x + r.w).any(|x| g.bitmap.get(x, y))).count();
    (columns, rows)
}

#[test]
fn the_side_strokes_of_neo_gom_and_gyom_are_two_pixels_long() {
    let fonts = load();
    // ㅓ reaches past its stem, two pixels wide
    let (columns, _) = inked(&fonts, "8x2", '너');
    assert!(columns >= 2 + 2, "너: {} past the stem", columns - 2);
    // ㅗ and ㅛ rise above their bar, one pixel high
    for ch in ['곪', '굨'] {
        let (_, rows) = inked(&fonts, "16", ch);
        assert!(rows >= 1 + 2, "{ch}: {} rows above the bar", rows - 1);
    }
}

#[test]
fn a_frame_that_showed_its_side_strokes_is_kept() {
    let fonts = load();
    let mut moved = Vec::new();
    for line in include_str!("shown_frames.txt").lines().filter(|l| !l.starts_with('#')) {
        let [id, vowel, coda, frame] = line.split(' ').collect::<Vec<_>>()[..] else {
            panic!("{line}")
        };
        let font = fonts.iter().find(|f| f.variant.id == id).expect("the variant");
        let vowel = vowel.chars().next().expect("a vowel");
        let coda = coda.chars().next().filter(|&c| c != '-');
        let g = font
            .glyphs
            .iter()
            .find(|g| {
                let (_, v, c) = decompose(g.char);
                (v, c) == (vowel, coda)
            })
            .expect("a syllable");
        if format!("{:?}", g.frame.frame).replace(' ', "") != frame {
            moved.push(format!("{id} {}", g.char));
        }
    }
    assert!(moved.is_empty(), "{} frames moved, e.g. {:?}", moved.len(), &moved[..moved.len().min(10)]);
}
