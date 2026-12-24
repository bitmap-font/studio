//! Counts syllables where a ring or box of ㅁㅂㅇㅍㅎ has lost its inside.
//! `cargo run --release --example counters`
//!

use std::collections::BTreeMap;
use std::path::Path;

use bitkodi::audit::lost_insides;
use bitkodi::check::check_dir;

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
            for (r, piece) in lost_insides(g) {
                lost.push(format!("{} {} {}x{}", piece.jamo, piece.form.name(), r.w, r.h));
                *kinds.entry((piece.jamo, piece.form.name(), r.w, r.h)).or_default() += 1;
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
