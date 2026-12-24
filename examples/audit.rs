//! Lists the syllables that leave what their variant promises.
//! `cargo run --release --example audit` writes out/audit-<variant>-<kind>.txt.

use std::path::Path;

use bitkodi::audit::audit;
use bitkodi::check::check_dir;
use bitkodi::typeset::{full_strokes_fit, readable_fit, Cache};

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cache = Cache::default();
    let checked = check_dir(&root.join("fonts/bitkodi"), &cache);
    let (project, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    for font in &fonts {
        let a = audit(font);
        let id = &font.variant.id;
        print!("variant {id}:");
        for (kind, list) in [
            ("too_close", &a.too_close),
            ("touching", &a.touching),
            ("thinned", &a.thinned),
            ("unreadable", &a.unreadable),
            ("dropped", &a.dropped),
            ("straddled", &a.straddled),
            ("identical", &a.identical),
            ("closed", &a.closed),
        ] {
            print!(" {kind} {}", list.len());
            std::fs::write(out.join(format!("audit-{id}-{kind}.txt")), list.iter().collect::<String>()).unwrap();
        }
        println!();
        if bitkodi::engine::thick(font.variant.pen) {
            let (fit, shared) = full_strokes_fit(&project, &font.variant, &cache);
            let (by_score, needed): (Vec<char>, Vec<char>) = a.thinned.iter().partition(|c| fit.contains(c));
            println!("    thinned: {} cannot be drawn at full thickness, {} could be", needed.len(), by_score.len());
            let all: std::collections::BTreeSet<char> = fit.iter().copied().collect();
            std::fs::write(out.join(format!("audit-{id}-full-fits.txt")), all.into_iter().collect::<String>()).unwrap();
            println!(
                "    full thickness: {} syllables in some frame, at most {shared} with one frame per vowel and coda",
                fit.len()
            );
            std::fs::write(out.join(format!("audit-{id}-thinned-needed.txt")), needed.iter().collect::<String>()).unwrap();
            std::fs::write(out.join(format!("audit-{id}-thinned-by-score.txt")), by_score.iter().collect::<String>()).unwrap();
            let readable = readable_fit(&project, &font.variant, &cache);
            let fixable: String = a.unreadable.iter().filter(|c| readable.contains(c)).collect();
            println!("    unreadable: {} of {} are readable in some frame", fixable.chars().count(), a.unreadable.len());
            std::fs::write(out.join(format!("audit-{id}-unreadable-fixable.txt")), fixable).unwrap();
        }
    }
}
