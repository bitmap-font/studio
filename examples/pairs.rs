//! How far apart any two jamo of one position are: the pixels that differ between syllables that
//! share the other two jamo. Catches a jamo drifting toward another, whether or not they look alike
//! on paper.
//! `cargo run --release --example pairs` prints, per variant, a line for every pair:
//! `variant position a b minimum count<=8 example`. A missing coda is written `-`.

use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::project::{CODAS, ONSETS, VOWELS};

const NEAR: u32 = 8;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let checked = check_dir(&root.join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let codas: Vec<char> = std::iter::once('-').chain(CODAS).collect();
    // position, its jamo, and the code point distance between neighbouring ones
    let positions: [(&str, &[char], usize); 3] = [("onset", &ONSETS, 588), ("vowel", &VOWELS, 28), ("coda", &codas, 1)];
    for font in &fonts {
        for (position, jamo, step) in positions {
            for a in 0..jamo.len() {
                for b in a + 1..jamo.len() {
                    let (mut least, mut near, mut example) = (u32::MAX, 0, String::new());
                    // every syllable with `a` in this position
                    for i in (0..font.glyphs.len()).filter(|i| i / step % jamo.len() == a) {
                        let (one, other) = (&font.glyphs[i], &font.glyphs[i + (b - a) * step]);
                        let apart: u32 = one.bitmap.rows.iter().zip(&other.bitmap.rows).map(|(x, y)| (x ^ y).count_ones()).sum();
                        near += u32::from(apart <= NEAR);
                        if apart < least {
                            (least, example) = (apart, format!("{}{}", one.char, other.char));
                        }
                    }
                    println!("{} {position} {} {} {least} {near} {example}", font.variant.id, jamo[a], jamo[b]);
                }
            }
        }
    }
}
