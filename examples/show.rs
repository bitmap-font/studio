//! Prints syllables of every variant side by side.
//! `cargo run --release --example show -- [TEXT | --lowest]`

use std::path::Path;

use bitkodi::check::{check_dir, lowest};

fn main() {
    let text = std::env::args().nth(1).unwrap_or_else(|| "를각한글뷁쀍괜의없읽홍춤".into());
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    for font in &fonts {
        let glyphs: Vec<_> = if text == "--lowest" {
            lowest(font, 10).into_iter().map(|i| &font.glyphs[i]).collect()
        } else {
            text.chars().filter(|c| ('가'..='힣').contains(c)).map(|c| &font.glyphs[c as usize - 0xAC00]).collect()
        };
        println!("== {}", font.variant.id);
        for row in glyphs.chunks(if font.variant.draw.0 > 8 { 6 } else { 12 }) {
            let wide = font.variant.cell.0 + 1;
            let names: Vec<String> = row
                .iter()
                .map(|g| {
                    let label = if text == "--lowest" { format!("{} {:.0}", g.char, g.score) } else { g.char.to_string() };
                    // Hangul is two columns wide in a terminal
                    format!("{label}{}", " ".repeat(wide - label.chars().count() - 1))
                })
                .collect();
            println!("{}", names.join(" "));
            let pictures: Vec<Vec<String>> = row.iter().map(|g| g.bitmap.text().lines().map(str::to_string).collect()).collect();
            for y in 0..pictures[0].len() {
                println!(
                    "{}",
                    pictures.iter().map(|p| format!("{}{}", p[y], " ".repeat(wide - p[y].len()))).collect::<Vec<_>>().join(" ")
                );
            }
            println!();
        }
    }
}
