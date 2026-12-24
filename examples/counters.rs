//! Counts syllables where a ring or box of ㅁㅂㅇㅍㅎ has lost its inside.
//! `cargo run --release --example counters`
//!
//! Independent of the engine's scoring: it only looks at the finished pixels inside the box each
//! jamo was drawn into. A jamo keeps its inside when the box holds, for every closed shape in it,
//! a blank region that no 4-connected path leads out of. A filled and an opened shape both fail.

use std::collections::BTreeMap;
use std::path::Path;

use bitkodi::check::check_dir;

/// How many closed shapes a jamo has (ㅂ counts its lower box).
fn closed_shapes(jamo: char) -> usize {
    match jamo {
        'ㅁ' | 'ㅂ' | 'ㅇ' | 'ㅍ' | 'ㅎ' | 'ㄻ' | 'ㄼ' | 'ㄿ' | 'ㄶ' | 'ㅀ' | 'ㅄ' => 1,
        'ㅃ' => 2,
        _ => 0,
    }
}

/// Blank regions of the box that do not reach its edge. With `eared`, only regions that sit in a
/// lower box count: some row above the ceiling has both walls inked and a blank between them.
/// Without it a ㅂ drawn as ㅁ would pass.
fn holes(filled: &dyn Fn(usize, usize) -> bool, w: usize, h: usize, eared: bool) -> usize {
    let mut seen = vec![false; w * h];
    let mut count = 0;
    for start in 0..w * h {
        if seen[start] || filled(start % w, start / w) {
            continue;
        }
        let (mut stack, mut outside) = (vec![start], false);
        let (mut left, mut right, mut top) = (w, 0, h);
        seen[start] = true;
        while let Some(at) = stack.pop() {
            let (x, y) = (at % w, at / w);
            outside |= x == 0 || y == 0 || x == w - 1 || y == h - 1;
            (left, right, top) = (left.min(x), right.max(x), top.min(y));
            let around = [(x > 0).then(|| at - 1), (x + 1 < w).then(|| at + 1), (y > 0).then(|| at - w), (y + 1 < h).then(|| at + w)];
            for next in around.into_iter().flatten() {
                if !seen[next] && !filled(next % w, next / w) {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        let ears = || (0..top.saturating_sub(1)).any(|y| filled(left - 1, y) && filled(right + 1, y) && (left..=right).any(|x| !filled(x, y)));
        count += usize::from(!outside && (!eared || ears()));
    }
    count
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let checked = check_dir(&root.join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    for font in &fonts {
        let mut list = String::new();
        let mut syllables = 0;
        // (jamo, role, box) -> occurrences
        let mut kinds: BTreeMap<(char, &str, usize, usize), usize> = BTreeMap::new();
        for g in &font.glyphs {
            let mut lost = Vec::new();
            for (r, piece) in &g.parts {
                let filled = |x: usize, y: usize| g.bitmap.get(r.x + x, r.y + y);
                let eared = matches!(piece.jamo, 'ㅂ' | 'ㅃ' | 'ㄼ' | 'ㅄ');
                if holes(&filled, r.w, r.h, eared) < closed_shapes(piece.jamo) {
                    lost.push(format!("{} {} {}x{}", piece.jamo, piece.form.name(), r.w, r.h));
                    *kinds.entry((piece.jamo, piece.form.name(), r.w, r.h)).or_default() += 1;
                }
            }
            if !lost.is_empty() {
                syllables += 1;
                list += &format!("{} {}\n", g.char, lost.join(", "));
            }
        }
        std::fs::write(out.join(format!("closed-{}.txt", font.variant.id)), list).unwrap();
        println!("variant {}: {syllables} syllables lost an inside (out/closed-{}.txt)", font.variant.id, font.variant.id);
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
        for ((jamo, form, w, h), n) in kinds.iter().take(14) {
            println!("    {jamo} {form} {w}x{h}: {n}");
        }
    }
}
