//! Counts syllables that differ only by one look-alike jamo and whose pictures are almost the same.
//! `cargo run --release --example pairs`
//!
//! Almost the same: at most one stroke width squared of pixels differ per pen dot, two dots in all
//! (`2 * tx * ty`). Each look-alike differs by a tick, a bar or a dash, which is at least that big
//! when it can be seen.

use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::typeset::{decompose, Font};

const PAIRS: [(char, char); 9] = [
    ('ㅈ', 'ㅊ'),
    ('ㅅ', 'ㅈ'),
    ('ㅇ', 'ㅎ'),
    ('ㄱ', 'ㅋ'),
    ('ㄷ', 'ㅌ'),
    ('ㄴ', 'ㄷ'),
    ('ㄷ', 'ㄹ'),
    ('ㅁ', 'ㅂ'),
    ('ㅁ', 'ㅇ'),
];

fn differing(font: &Font, a: usize, b: usize) -> u32 {
    font.glyphs[a].bitmap.rows.iter().zip(&font.glyphs[b].bitmap.rows).map(|(x, y)| (x ^ y).count_ones()).sum()
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let checked = check_dir(&root.join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    for font in &fonts {
        let limit = 2 * (font.variant.pen.tx * font.variant.pen.ty) as u32;
        let mut list = String::new();
        println!("== {} (at most {limit} pixels apart)", font.variant.id);
        for (a, b) in PAIRS {
            for onset in [true, false] {
                let (mut close, mut total, mut example) = (0, 0, String::new());
                for (i, glyph) in font.glyphs.iter().enumerate() {
                    let (o, v, c) = decompose(glyph.char);
                    if (if onset { Some(o) } else { c }) != Some(a) {
                        continue;
                    }
                    let Some(j) = font.glyphs.iter().position(|g| decompose(g.char) == if onset { (b, v, c) } else { (o, v, Some(b)) }) else {
                        continue;
                    };
                    total += 1;
                    let apart = differing(font, i, j);
                    if apart <= limit {
                        close += 1;
                        let pair = format!("{}{}:{apart}", glyph.char, font.glyphs[j].char);
                        list += &format!("{pair}\n");
                        if example.is_empty() {
                            example = pair;
                        }
                    }
                }
                println!("  {a}/{b} {}: {close}/{total} {example}", if onset { "onset" } else { "coda" });
            }
        }
        std::fs::write(out.join(format!("pairs-{}.txt", font.variant.id)), list).unwrap();
    }
}
