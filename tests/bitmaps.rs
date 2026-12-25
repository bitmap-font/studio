//! Readability as the finished syllables show it. Nothing here asks the engine how it drew them:
//! only the pixels, the box each part was given, and how many strokes the source of a jamo has.

use std::collections::HashMap;
use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::likeness;
use bitkodi::project::Project;
use bitkodi::typeset::{decompose, Font, Form};

fn load() -> (Project, Vec<Font>) {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags))
}

fn variant<'a>(fonts: &'a [Font], id: &str) -> &'a Font {
    fonts.iter().find(|f| f.variant.id == id).expect("the variant")
}

/// A part of several strokes (a pair of consonants has those of both) drawn as a filled box shows
/// none of them. A jamo of one stroke, like ㅣ, is a filled box by design.
#[test]
fn no_part_of_several_strokes_is_a_solid_block() {
    let (project, fonts) = load();
    let strokes = |jamo: char| {
        let halves = project.cluster.get(&jamo).map_or(vec![jamo], |p| vec![p.0, p.1]);
        halves.iter().map(|c| project.jamo[&c.to_string()].shape.strokes.len()).sum::<usize>()
    };
    for id in ["8x2", "16"] {
        let solid: String = variant(&fonts, id)
            .glyphs
            .iter()
            .filter(|g| {
                g.parts
                    .iter()
                    .any(|(r, p)| strokes(p.jamo) > 1 && (r.y..r.y + r.h).all(|y| (r.x..r.x + r.w).all(|x| g.bitmap.get(x, y))))
            })
            .map(|g| g.char)
            .collect();
        assert!(
            solid.is_empty(),
            "variant {id}: {} syllables, e.g. {}",
            solid.chars().count(),
            solid.chars().take(20).collect::<String>()
        );
    }
}

/// A vowel with a tick must not pass for the vowel without it, however the boxes came out.
#[test]
fn vowels_of_the_wide_variant_stay_more_than_eight_pixels_apart() {
    let (_, fonts) = load();
    let font = variant(&fonts, "16");
    let by_parts: HashMap<_, _> = font.glyphs.iter().map(|g| (decompose(g.char), g)).collect();
    let mut report = String::new();
    for (one, two) in [('ㅓ', 'ㅣ'), ('ㅐ', 'ㅣ'), ('ㅑ', 'ㅒ'), ('ㅕ', 'ㅣ')] {
        let near: Vec<String> = font
            .glyphs
            .iter()
            .filter_map(|g| {
                let (o, v, c) = decompose(g.char);
                let other = by_parts[&(o, (v == one).then_some(two)?, c)];
                let apart: u32 = g.bitmap.rows.iter().zip(&other.bitmap.rows).map(|(a, b)| (a ^ b).count_ones()).sum();
                (apart <= 8).then(|| format!("{}{}:{apart}", g.char, other.char))
            })
            .collect();
        if !near.is_empty() {
            report += &format!("{one}/{two}: {} pairs, e.g. {:?}\n", near.len(), &near[..near.len().min(5)]);
        }
    }
    assert!(report.is_empty(), "{report}");
}

/// ㄸ drawn as one shape with ticks reads as ㄷ: the two must stay apart by more than a few pixels.
#[test]
fn the_initial_pair_of_digeut_stays_apart_from_the_single_one() {
    let (_, fonts) = load();
    let font = variant(&fonts, "8x2");
    let by_parts: HashMap<_, _> = font.glyphs.iter().map(|g| (decompose(g.char), g)).collect();
    let near: Vec<String> = font
        .glyphs
        .iter()
        .filter_map(|g| {
            let (o, v, c) = decompose(g.char);
            let pair = by_parts[&((o == 'ㄷ').then_some('ㄸ')?, v, c)];
            let apart: u32 = g.bitmap.rows.iter().zip(&pair.bitmap.rows).map(|(a, b)| (a ^ b).count_ones()).sum();
            (apart < 5).then(|| format!("{}{}:{apart}", g.char, pair.char))
        })
        .collect();
    assert!(near.is_empty(), "ㄷ/ㄸ: {} pairs, e.g. {:?}", near.len(), &near[..near.len().min(8)]);
}


/// Pairs of jamo pictures judged by eye: `true` where one syllable alone cannot be told from the
/// other. The pictures are the changed jamo of the two syllables as some earlier build drew them.
#[rustfmt::skip]
const JUDGED: [(bool, &[u32], &[u32]); 9] = [
    // 8x2 너/니 at 058318d
    (true, &[0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0x7, 0x7, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6], &[0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3]),
    // 8x2 눱/뉩 at 244be9c
    (true, &[0x3000, 0x3000, 0x3000, 0x3800, 0x3800, 0x3000, 0x33ff, 0x3030], &[0x3000, 0x3000, 0x3000, 0x3000, 0x3000, 0x3000, 0x37ff, 0x3030]),
    // 8x2 됂/퇞 at 244be9c
    (true, &[0xff, 0x3, 0xff], &[0xff, 0xf, 0xff]),
    // 16 곪/긂 at 058318d
    (true, &[0xc0, 0x3fff], &[0x3fff]),
    // 16 굨/긐 at 058318d
    (true, &[0x330, 0x3fff], &[0x3fff]),
    // 16 넉/닉 at e579b8a
    (true, &[0x6, 0x6, 0x6, 0x7, 0x6, 0x6, 0x6], &[0x3, 0x3, 0x3, 0x3, 0x3, 0x3, 0x3]),
    // 8x2 곋/곔 at 244be9c
    (false, &[0xfff, 0xfff, 0x3, 0x3, 0xfff, 0xfff], &[0xfff, 0xfff, 0xc03, 0xc03, 0xfff, 0xfff]),
    // 8x2 첃/첖 at 244be9c
    (false, &[0xfff, 0xfff, 0x3, 0xfff, 0xfff], &[0xfff, 0xfff, 0x30c, 0xfff, 0xfff]),
    // 8x2 낺/녢 at 244be9c
    (false, &[0x1b, 0x1f, 0x1f, 0x1b, 0x1b, 0x1b], &[0x36, 0x37, 0x36, 0x36, 0x37, 0x36]),
];

#[test]
fn likeness_agrees_with_the_eye() {
    for (same, a, b) in JUDGED {
        let residual = likeness::residual(a, b);
        assert_eq!(residual <= likeness::SAME, same, "residual {residual} of {a:x?} and {b:x?}");
    }
}

/// The pictures of the vowel of `ch`, laid where they stand.
fn vowel(font: &Font, ch: char) -> likeness::Shape {
    let glyph = &font.glyphs[ch as usize - '가' as usize];
    let mut all = [0u32; 32];
    for (r, piece) in glyph.parts.iter().filter(|(_, p)| p.form == Form::Vowel) {
        for (y, row) in piece.bitmap().expect("drawn").rows.iter().enumerate() {
            all[r.y + y] |= row << r.x;
        }
    }
    likeness::shape(&all)
}

#[test]
fn the_side_strokes_of_neo_and_gom_are_two_pixels_long() {
    let (_, fonts) = load();
    // ㅓ: how far the picture reaches past its two-pixel stem
    let neo = vowel(variant(&fonts, "8x2"), '너');
    let width = 32 - neo.iter().fold(0, |a, r| a | r).leading_zeros();
    assert!(width >= 4, "너 {neo:x?}");
    // ㅗ: rows above the one-pixel bar
    let gom = vowel(variant(&fonts, "16"), '곪');
    assert!(gom.len() >= 3, "곪 {gom:x?}");
}
