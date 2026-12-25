//! Side strokes of the thick variants: they show, asking for that moved no frame that already
//! showed them, and no syllable reads or is drawn worse for it.

use std::path::Path;

use bitkodi::audit::{audit, thin_strokes};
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
    assert!(columns >= 4, "너: {} past the stem", columns - 2);
    // ㅗ and ㅛ rise above their bar, one pixel high
    for ch in ['곪', '굨'] {
        let (_, rows) = inked(&fonts, "16", ch);
        assert!(rows >= 3, "{ch}: {} rows above the bar", rows - 1);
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

/// The fields of every line of `reading_058318d.txt` that starts with `kind`.
fn measured(kind: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    include_str!("reading_058318d.txt")
        .lines()
        .map(|l| l.split(' ').collect::<Vec<_>>())
        .filter(move |f| f[0] == kind)
}

#[test]
fn no_syllable_that_read_is_now_unreadable_or_closed() {
    let fonts = load();
    for id in ["8x2", "16"] {
        let now = audit(fonts.iter().find(|f| f.variant.id == id).expect("the variant"));
        for (kind, now) in [("unreadable", &now.unreadable), ("closed", &now.closed)] {
            let before = measured(kind).find(|f| f[1] == id).expect("measured")[2];
            let new: String = now.iter().filter(|&&c| !before.contains(c)).collect();
            assert!(
                new.is_empty(),
                "{id}: {} newly {kind}, e.g. {}",
                new.chars().count(),
                new.chars().take(20).collect::<String>()
            );
        }
    }
}

#[test]
fn no_vowel_and_coda_tells_its_onsets_apart_worse() {
    let fonts = load();
    let mut worse = Vec::new();
    for f in measured("onsets") {
        let [_, id, vowel, coda, alike, nearest] = f[..] else { panic!("{f:?}") };
        let vowel = vowel.chars().next().expect("a vowel");
        let coda = coda.chars().next().filter(|&c| c != '-');
        let font = fonts.iter().find(|f| f.variant.id == id).expect("the variant");
        let cell: Vec<_> = font
            .glyphs
            .iter()
            .filter(|g| {
                let (_, v, c) = decompose(g.char);
                (v, c) == (vowel, coda)
            })
            .collect();
        let between: Vec<u32> = (cell.iter().enumerate())
            .flat_map(|(i, a)| {
                cell[..i]
                    .iter()
                    .map(move |b| a.bitmap.rows.iter().zip(&b.bitmap.rows).map(|(x, y)| (x ^ y).count_ones()).sum())
            })
            .collect();
        let now_alike = between.iter().filter(|&&d| d <= 8).count();
        let now_nearest = between.iter().copied().min().expect("19 onsets").min(8);
        if now_alike > alike.parse().expect("a count") || now_nearest < nearest.parse().expect("pixels") {
            worse.push(format!("{id} {} {alike}->{now_alike} pairs, {nearest}->{now_nearest} px", cell[0].char));
        }
    }
    assert!(worse.is_empty(), "{} cells, e.g. {:?}", worse.len(), &worse[..worse.len().min(8)]);
}

#[test]
fn no_syllable_has_more_thin_strokes_than_before() {
    let fonts = load();
    for id in ["8x2", "16"] {
        let font = fonts.iter().find(|f| f.variant.id == id).expect("the variant");
        // syllables not listed had none
        let before = |c: char| {
            measured("thin")
                .find(|f| f[1] == id && f[3].contains(c))
                .map_or(0, |f| f[2].parse::<usize>().expect("a count"))
        };
        let more: String = font.glyphs.iter().filter(|g| thin_strokes(&g.parts) > before(g.char)).map(|g| g.char).collect();
        assert!(
            more.is_empty(),
            "{id}: {} syllables with more thin strokes, e.g. {}",
            more.chars().count(),
            more.chars().take(20).collect::<String>()
        );
    }
}
