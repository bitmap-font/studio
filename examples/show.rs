//! Prints syllables of every variant side by side.
//! `cargo run --release --example show -- [TEXT | --lowest | --why TEXT]`
//! A TEXT with ASCII in it is set as a line, in half width and in proportional width.
//! `--why` lists, for every part, the frame and the candidates that lost and by which penalties.

use std::path::Path;

use bitkodi::check::{check_dir, lowest};
use bitkodi::engine::TERMS;
use bitkodi::latin::line;

fn main() {
    let text = std::env::args().nth(1).unwrap_or_else(|| "를각한글뷁쀍괜의없읽홍춤".into());
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (_, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    if text == "--why" {
        for c in std::env::args().nth(2).expect("--why needs text").chars() {
            for font in &fonts {
                let g = &font.glyphs[c as usize - 0xAC00];
                println!("== {c} {} frame {:?} total {:.1}", font.variant.id, g.frame.frame, g.frame.total);
                for o in g.frame.others.iter().take(2) {
                    println!("   other frame {:?} total {:.1}", o.0, o.1);
                }
                for (r, p) in &g.parts {
                    println!(" {} {} {}x{}", p.jamo, p.form.name(), r.w, r.h);
                    for k in p.candidates.iter().take(4) {
                        let terms: Vec<String> = TERMS.iter().zip(k.terms).filter(|t| t.1 != 0.0).map(|t| format!("{} {:.1}", t.0, t.1)).collect();
                        println!("   {:5.1} {}  [{}]", k.cost, k.bitmap.text().trim_end().replace('\n', "/"), terms.join(", "));
                    }
                }
            }
        }
        return;
    }
    if text != "--lowest" && text.chars().any(|c| (' '..='~').contains(&c)) {
        for font in &fonts {
            for (width, half) in [("half", true), ("proportional", false)] {
                println!("== {} {width}", font.variant.id);
                println!("{}\n", line(font, half, &text).join("\n"));
            }
        }
        return;
    }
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
