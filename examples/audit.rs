//! Lists the syllables that leave what their variant promises.
//! `cargo run --release --example audit` writes out/audit-<variant>-<kind>.txt.

use std::path::Path;

use bitkodi::audit::audit;
use bitkodi::check::check_dir;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let checked = check_dir(&root.join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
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
            ("dropped", &a.dropped),
            ("straddled", &a.straddled),
            ("identical", &a.identical),
        ] {
            print!(" {kind} {}", list.len());
            std::fs::write(out.join(format!("audit-{id}-{kind}.txt")), list.iter().collect::<String>()).unwrap();
        }
        println!();
    }
}
