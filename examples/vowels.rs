//! Compares the vowels we draw in variant 8 with dalmoori's hand drawn vowel pieces. A report only:
//! the vowels are not part of the answer key, and dalmoori is read from where it lies.
//! `cargo run --release --example vowels -- <dalmoori-font directory>`

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bitkodi::check::check_dir;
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

fn main() {
    let source = PathBuf::from(std::env::args().nth(1).expect("usage: vowels <dalmoori-font directory>"));
    let base = source.join("generator/glyph/hangul-phoneme/vowel");
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi");
    let checked = check_dir(&project, &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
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
                None => row[4] += 1,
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
}
