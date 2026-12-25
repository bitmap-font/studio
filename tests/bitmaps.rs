//! Readability as the finished syllables show it. Nothing here asks the engine how it drew them:
//! only the pixels, the box each part was given, and how many strokes the source of a jamo has.

use std::collections::HashMap;
use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::project::Project;
use bitkodi::typeset::{decompose, Font};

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

/// Every two syllables that differ in one jamo, in the thick variants. Some are bound to be close
/// (ㅂ and ㅃ in a narrow box); the ceilings keep a change from buying one look-alike with another.
#[test]
fn syllables_one_jamo_apart_stay_told_apart() {
    let (_, fonts) = load();
    let mut report = String::new();
    for (id, most) in [("8x2", 5372), ("16", 2784)] {
        let glyphs = &variant(&fonts, id).glyphs;
        let mut near = Vec::new();
        for (i, a) in glyphs.iter().enumerate() {
            let (o, v, c) = decompose(a.char);
            for (j, b) in glyphs.iter().enumerate().skip(i + 1) {
                let (p, w, d) = decompose(b.char);
                if usize::from(o != p) + usize::from(v != w) + usize::from(c != d) != 1 {
                    continue;
                }
                let apart: u32 = a.bitmap.rows.iter().zip(&glyphs[j].bitmap.rows).map(|(x, y)| (x ^ y).count_ones()).sum();
                if apart <= 8 {
                    near.push((apart, a.char, b.char));
                }
            }
        }
        near.sort_unstable();
        if near.len() > most {
            let worst: Vec<String> = near.iter().take(8).map(|(n, a, b)| format!("{a}{b}:{n}")).collect();
            report += &format!("variant {id}: {} pairs within 8 px (ceiling {most}), e.g. {worst:?}\n", near.len());
        }
    }
    assert!(report.is_empty(), "{report}");
}
