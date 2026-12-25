//! Side strokes of the thick variants: they show, asking for that moved no frame that already
//! showed them, and no syllable reads or is drawn worse for it, nor do its parts meet more.

use std::path::Path;

use bitkodi::audit::{audit, part_boxes, thin_strokes};
use bitkodi::check::check_dir;
use bitkodi::typeset::{decompose, Font, Form, Glyph, Piece, Rect};

fn load() -> Vec<Font> {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags)).1
}

fn glyph<'a>(fonts: &'a [Font], id: &str, ch: char) -> &'a bitkodi::typeset::Glyph {
    let font = fonts.iter().find(|f| f.variant.id == id).expect("the variant");
    &font.glyphs[ch as usize - '가' as usize]
}

/// The inked columns of the box of the first vowel part.
fn inked(fonts: &[Font], id: &str, ch: char) -> usize {
    let g = glyph(fonts, id, ch);
    let (r, _) = g.parts.iter().find(|(_, p)| p.form == Form::Vowel).expect("a vowel");
    (r.x..r.x + r.w).filter(|&x| (r.y..r.y + r.h).any(|y| g.bitmap.get(x, y))).count()
}

#[test]
fn the_side_stroke_of_neo_is_two_pixels_long() {
    let fonts = load();
    // ㅓ reaches past its stem, two pixels wide
    let columns = inked(&fonts, "8x2", '너');
    assert!(columns >= 4, "너: {} past the stem", columns - 2);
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

/// The part a pixel of the finished picture belongs to, as 0 onset, 1 vertical vowel, 2 horizontal
/// vowel, 3 coda.
fn owner(parts: &[(Rect, &Piece)], x: usize, y: usize) -> Option<usize> {
    // a box holds its part's ink; the serif the paint style adds left of a corner may fall outside
    // every box, next to the one it grew from
    let holding = |x: usize| parts.iter().find(|(r, _)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
    let (_, piece) = holding(x).or_else(|| holding(x + 1))?;
    Some(match piece.form {
        Form::Side | Form::Below => 0,
        Form::Vowel if "ㅗㅛㅜㅠㅡ".contains(piece.jamo) => 2,
        Form::Vowel => 1,
        Form::Coda => 3,
    })
}

/// The pixel edges along which each two parts meet: how many for every pair `(a, b)`, `a < b`.
/// `None` for a drawing whose parts cannot be told apart, see [`part_boxes`].
fn meetings(g: &Glyph) -> Option<[[u32; 4]; 4]> {
    let parts = part_boxes(g)?;
    let mut met = [[0; 4]; 4];
    let inked = |x: usize, y: usize| g.bitmap.get(x, y).then(|| owner(&parts, x, y).expect("ink comes from a part"));
    for y in 0..g.bitmap.height() {
        for x in 0..g.bitmap.width {
            let Some(here) = inked(x, y) else { continue };
            let right = (x + 1 < g.bitmap.width).then(|| inked(x + 1, y)).flatten();
            let below = (y + 1 < g.bitmap.height()).then(|| inked(x, y + 1)).flatten();
            for other in [right, below].into_iter().flatten().filter(|&o| o != here) {
                met[here.min(other)][here.max(other)] += 1;
            }
        }
    }
    Some(met)
}

#[test]
fn no_two_parts_of_a_syllable_meet_more_than_before() {
    let fonts = load();
    for id in ["8x2", "16"] {
        let font = fonts.iter().find(|f| f.variant.id == id).expect("the variant");
        // syllables not listed did not meet
        let mut before = std::collections::HashMap::new();
        for f in measured("meet").filter(|f| f[1] == id) {
            let [_, _, a, b, edges, chars] = f[..] else { panic!("{f:?}") };
            let pair: (usize, usize) = (a.parse().expect("a part"), b.parse().expect("a part"));
            before.extend(chars.chars().map(|c| ((c, pair), edges.parse::<u32>().expect("a count"))));
        }
        let more: String = font
            .glyphs
            .iter()
            .filter(|g| {
                meetings(g).is_none_or(|now| {
                    [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)]
                        .into_iter()
                        .any(|(a, b)| now[a][b] > before.get(&(g.char, (a, b))).copied().unwrap_or(0))
                })
            })
            .map(|g| g.char)
            .collect();
        assert!(
            more.is_empty(),
            "{id}: {} syllables whose parts meet more, e.g. {}",
            more.chars().count(),
            more.chars().take(20).collect::<String>()
        );
    }
}

#[test]
fn no_more_syllables_a_vowel_or_coda_apart_look_alike() {
    let fonts = load();
    for f in measured("elsewhere") {
        let font = fonts.iter().find(|x| x.variant.id == f[1]).expect("the variant");
        let mut near = 0;
        for (i, a) in font.glyphs.iter().enumerate() {
            let (o, v, c) = decompose(a.char);
            for b in &font.glyphs[i + 1..] {
                let (p, w, d) = decompose(b.char);
                if o == p && (v == w) != (c == d) {
                    let apart: u32 = a.bitmap.rows.iter().zip(&b.bitmap.rows).map(|(x, y)| (x ^ y).count_ones()).sum();
                    near += usize::from(apart <= 8);
                }
            }
        }
        let most: usize = f[2].parse().expect("a count");
        assert!(near <= most, "{}: {near} pairs within 8 px, was {most}", f[1]);
    }
}
