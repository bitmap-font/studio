//! Compares the vowels we draw in variant 8 with dalmoori's hand drawn vowel pieces. A report only:
//! the vowels are not part of the answer key, and dalmoori is read from where it lies.
//!
//! For a piece whose size we never draw, it also says why: it does not fit the 7x7 drawing area, or
//! the engine can make the picture when handed boxes (then frame selection never asks for them), or
//! it cannot. A compound vowel counts as makeable when some candidate of each half, at any box size
//! and any offset, adds up to it: an upper bound on what any frame could do.
//! `cargo run --release --example vowels -- <dalmoori-font directory>`

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bitkodi::check::check_dir;
use bitkodi::engine::{render, Neighbor, Pen, Weights};
use bitkodi::project::Project;
use bitkodi::typeset::decompose;

const COMPOUND: &str = "ㅘㅙㅚㅝㅞㅟㅢ";

/// Ink cropped to its bounding box.
fn trim(ink: &BTreeSet<(usize, usize)>) -> Vec<String> {
    let range = |list: Vec<usize>| *list.iter().min().expect("ink")..=*list.iter().max().expect("ink");
    let (xs, ys) = (range(ink.iter().map(|p| p.0).collect()), range(ink.iter().map(|p| p.1).collect()));
    ys.map(|y| xs.clone().map(|x| if ink.contains(&(x, y)) { '#' } else { '.' }).collect()).collect()
}

/// A dalmoori piece: eight by eight cells after the second `---`, of which `#` is ink.
fn piece(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let body = text.splitn(3, "---").nth(2).unwrap_or_else(|| panic!("{}: no body", path.display()));
    let cells = body.chars().filter(|c| "#.xm".contains(*c));
    trim(&cells.enumerate().filter(|c| c.1 == '#').map(|(i, _)| (i % 8, i / 8)).collect())
}

type Ink = BTreeSet<(usize, usize)>;

fn ink(picture: &[String]) -> Ink {
    picture.iter().enumerate().flat_map(|(y, l)| l.match_indices('#').map(move |(x, _)| (x, y))).collect()
}

/// Every way to lay a candidate picture of `vowel`, from any box, wholly on the ink of `want`.
fn placements(project: &Project, pen: Pen, vowel: char, want: &[String]) -> BTreeSet<Ink> {
    let (w, h, on) = (want[0].len(), want.len(), ink(want));
    let shape = &project.jamo[&vowel.to_string()].shape;
    let mut out = BTreeSet::new();
    for (bw, bh) in (1..=7).flat_map(|bw| (1..=7).map(move |bh| (bw, bh))) {
        for c in render(shape, bw, bh, pen, Neighbor::None, &Weights::default(), 6) {
            let drawn = ink(&c.bitmap.text().lines().map(str::to_string).collect::<Vec<_>>());
            if drawn.is_empty() {
                continue;
            }
            let picture = trim(&drawn);
            if picture[0].len() > w || picture.len() > h {
                continue;
            }
            for (dx, dy) in (0..=w - picture[0].len()).flat_map(|dx| (0..=h - picture.len()).map(move |dy| (dx, dy))) {
                let placed: Ink = ink(&picture).iter().map(|&(x, y)| (x + dx, y + dy)).collect();
                if placed.is_subset(&on) {
                    out.insert(placed);
                }
            }
        }
    }
    out
}

fn makeable(project: &Project, pen: Pen, vowel: char, want: &[String]) -> bool {
    let all = ink(want);
    match project.compound.get(&vowel) {
        None => placements(project, pen, vowel, want).contains(&all),
        Some(&parts) => {
            let (a, b) = (placements(project, pen, parts.0, want), placements(project, pen, parts.1, want));
            a.iter().any(|a| b.iter().any(|b| a.union(b).count() == all.len()))
        }
    }
}

fn main() {
    let source = PathBuf::from(std::env::args().nth(1).expect("usage: vowels <dalmoori-font directory>"));
    let base = source.join("generator/glyph/hangul-phoneme/vowel");
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi");
    let checked = check_dir(&project, &Default::default());
    let (project, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let font = fonts.iter().find(|f| f.variant.id == "8").expect("variant 8");

    // every picture each vowel takes, both halves of a compound vowel together
    let mut ours: BTreeMap<char, BTreeSet<Vec<String>>> = BTreeMap::new();
    for glyph in &font.glyphs {
        let mut ink = BTreeSet::new();
        for (r, p) in glyph.parts.iter().filter(|(_, p)| p.form.name() == "vowel") {
            let bitmap = p.bitmap().expect("a placed piece has a picture");
            for y in 0..bitmap.height() {
                ink.extend((0..bitmap.width).filter(|&x| bitmap.get(x, y)).map(|x| (r.x + x, r.y + y)));
            }
        }
        ours.entry(decompose(glyph.char).1).or_default().insert(trim(&ink));
    }

    // (identical, pieces, equal pixels, pixels compared, pieces with no picture of that size)
    let mut totals = [[0usize; 5]; 2];
    // (compound, why a size is missing) -> the pieces
    let mut reasons: BTreeMap<(bool, &str), Vec<String>> = BTreeMap::new();
    println!("vowel | identical pieces | equal pixels in the same size | no picture of that size");
    for (&vowel, drawn) in &ours {
        let dir = base.join(vowel.to_string());
        let wanted: BTreeSet<Vec<String>> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|f| piece(&f.expect("directory entry").path()))
            .collect();
        let mut row = [0, wanted.len(), 0, 0, 0];
        for want in &wanted {
            row[0] += usize::from(drawn.contains(want));
            let area = want.len() * want[0].len();
            let best = drawn
                .iter()
                .filter(|got| got.len() == want.len() && got[0].len() == want[0].len())
                .map(|got| got.concat().chars().zip(want.concat().chars()).filter(|(a, b)| a == b).count())
                .max();
            match best {
                Some(equal) => (row[2], row[3]) = (row[2] + equal, row[3] + area),
                None => {
                    row[4] += 1;
                    let (w, h) = (want[0].len(), want.len());
                    let reason = if w > 7 || h > 7 {
                        "does not fit 7x7"
                    } else if makeable(&project, font.variant.pen, vowel, want) {
                        "fits, the engine can make it, no frame asks for those boxes"
                    } else {
                        "fits, no candidates make this picture"
                    };
                    reasons.entry((COMPOUND.contains(vowel), reason)).or_default().push(format!("{vowel}{w}x{h}"));
                }
            }
        }
        let group = &mut totals[usize::from(COMPOUND.contains(vowel))];
        group.iter_mut().zip(row).for_each(|(t, v)| *t += v);
        println!("{vowel} | {}/{} | {}/{} | {}", row[0], row[1], row[2], row[3], row[4]);
    }
    for (name, t) in ["simple vowels", "compound vowels"].iter().zip(totals) {
        println!(
            "{name}: {}/{} identical, {:.0}% of pixels equal, {} without a picture of that size",
            t[0],
            t[1],
            100.0 * t[2] as f64 / t[3] as f64,
            t[4]
        );
    }
    println!("\nwhy a size is missing:");
    for ((compound, reason), pieces) in reasons {
        println!("{}, {reason}: {}", if compound { "compound" } else { "simple" }, pieces.len());
        if !reason.starts_with("does not") {
            println!("    {}", pieces.join(" "));
        }
    }
}
