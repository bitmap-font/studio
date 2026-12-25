//! What the ASCII looks like, written to `target/ascii/`: for every variant and width the characters
//! and ligatures as text pictures, the closest pairs, and sample sentences rendered from the TTF
//! (shaped by HarfBuzz, rasterised by FreeType) at 1x and 4x.
//! `cargo run --release --example ascii`

use std::fmt::Write as _;
use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::latin::{Art, Set};
use bitkodi::ttf;
use freetype::face::LoadFlag;
use harfbuzz_sys as hb;

const SENTENCES: [&str; 8] = [
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    "abcdefghijklmnopqrstuvwxyz",
    "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~",
    "The quick brown fox jumps over the lazy dog.",
    "SPHINX OF BLACK QUARTZ, JUDGE MY VOW",
    "0123456789 0O 1lI| 5S 2Z 8B rnm uvw",
    "if (a[i] != b->c && x <= 10) { return \"#%@\"; } // ~^_`$*",
    "한글 Hangul 섞어 쓰기 2026년 12월 26일, 가격 3,900원(VAT 포함)",
];

/// Where ligatures are met: prose, then TypeScript, Rust and HTML.
const LIGATURES: [&str; 8] = [
    "offer office fluffy first fit after fjord city butter",
    "A -> B <- C <-> D => E  잠깐... 그--만",
    "if (a === b && c !== d) f = (x) => x >= 1 || x <= -1; // ok",
    "fn f(v: &[u8]) -> Option<u8> { v.iter().map(|b| b + 1) } /* :: */",
    "let x := y |> f <| z; std::fmt != core == 2",
    "<div id=\"a\"><br/><!-- note --> <></> </div>",
    "===== ----- >>>> ///// :::: .... **** ##### !!=",
    "!== <!-- </> =>> --> <= >= == = != -",
];

/// Rows of the ink of `text`, `height` pixels tall.
/// Without `ligatures`, `calt` and `liga` are switched off.
fn shape(file: &[u8], face: &freetype::Face, height: usize, ascent: i32, text: &str, ligatures: bool) -> Vec<Vec<bool>> {
    let unit = (1024 / height) as i32;
    let mut rows = vec![Vec::new(); height];
    unsafe {
        let blob = hb::hb_blob_create(file.as_ptr().cast(), file.len() as u32, hb::HB_MEMORY_MODE_READONLY, std::ptr::null_mut(), None);
        let hb_face = hb::hb_face_create(blob, 0);
        let font = hb::hb_font_create(hb_face);
        let buffer = hb::hb_buffer_create();
        hb::hb_buffer_add_utf8(buffer, text.as_ptr().cast(), text.len() as i32, 0, text.len() as i32);
        hb::hb_buffer_guess_segment_properties(buffer);
        let off = [b"calt", b"liga"].map(|tag| hb::hb_feature_t {
            tag: u32::from_be_bytes(*tag),
            value: 0,
            start: 0,
            end: u32::MAX,
        });
        hb::hb_shape(font, buffer, off.as_ptr(), if ligatures { 0 } else { off.len() as u32 });
        let mut n = 0;
        let infos = std::slice::from_raw_parts(hb::hb_buffer_get_glyph_infos(buffer, &mut n), n as usize);
        let positions = std::slice::from_raw_parts(hb::hb_buffer_get_glyph_positions(buffer, &mut n), n as usize);
        let mut pen = 0i32;
        for (info, position) in infos.iter().zip(positions) {
            face.load_glyph(info.codepoint, LoadFlag::RENDER | LoadFlag::TARGET_MONO | LoadFlag::NO_HINTING).unwrap();
            let slot = face.glyph();
            let bitmap = slot.bitmap();
            let end = pen + position.x_advance / unit;
            for row in &mut rows {
                row.resize(end.max(0) as usize, false);
            }
            for y in 0..bitmap.rows() {
                for x in 0..bitmap.width() {
                    let byte = bitmap.buffer()[(y * bitmap.pitch() + x / 8) as usize];
                    let (px, py) = (pen + slot.bitmap_left() + x, ascent - slot.bitmap_top() + y);
                    if byte & (0x80 >> (x % 8)) != 0 {
                        rows[py as usize][px as usize] = true;
                    }
                }
            }
            pen = end;
        }
        hb::hb_buffer_destroy(buffer);
        hb::hb_font_destroy(font);
        hb::hb_face_destroy(hb_face);
        hb::hb_blob_destroy(blob);
    }
    rows
}

/// Black on white, the lines one under another with a margin of two pixels.
fn save(path: &Path, lines: &[Vec<Vec<bool>>], scale: usize) {
    let width = (lines.iter().map(|l| l[0].len()).max().unwrap() + 4) * scale;
    let height = (lines.iter().map(|l| l.len() + 2).sum::<usize>() + 2) * scale;
    let mut pixels = vec![255u8; width * height];
    let mut top = 2;
    for line in lines {
        for (y, row) in line.iter().enumerate() {
            for (x, _) in row.iter().enumerate().filter(|p| *p.1) {
                for dy in 0..scale {
                    let at = ((top + y) * scale + dy) * width + (x + 2) * scale;
                    pixels[at..at + scale].fill(0);
                }
            }
        }
        top += line.len() + 2;
    }
    let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), width as u32, height as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
}

/// The drawings side by side, `per_line` of them, each under its text.
fn pictures(set: &Set, list: &[Art], per_line: usize) -> String {
    let mut out = String::new();
    for line in list.chunks(per_line) {
        let wide: Vec<usize> = line.iter().map(|a| set.advance(a).max(a.text.len())).collect();
        let names: Vec<String> = line.iter().zip(&wide).map(|(a, &w)| format!("{:w$}", a.text)).collect();
        writeln!(out, "{}", names.join("  ").trim_end()).unwrap();
        for y in 0..line[0].bitmap.height() {
            let row: Vec<String> = line
                .iter()
                .zip(&wide)
                .map(|(a, &w)| {
                    (0..w)
                        .map(|x| {
                            if x < a.bitmap.width && a.bitmap.get(x, y) {
                                '@'
                            } else if x < set.advance(a) {
                                '.'
                            } else {
                                ' '
                            }
                        })
                        .collect()
                })
                .collect();
            writeln!(out, "{}", row.join("  ").trim_end()).unwrap();
        }
        out.push('\n');
    }
    out
}

/// Pixels two drawings differ in, at the sideways offset that brings them closest.
fn apart(a: &Art, b: &Art) -> u32 {
    (0..5)
        .map(|shift| {
            a.bitmap
                .rows
                .iter()
                .zip(&b.bitmap.rows)
                .map(|(x, y)| ((u64::from(*x) << 2) ^ (u64::from(*y) << shift)).count_ones())
                .sum()
        })
        .min()
        .unwrap()
}

fn main() {
    let project_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi");
    let checked = check_dir(&project_dir, &Default::default());
    let (project, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ascii");
    std::fs::create_dir_all(&out).unwrap();
    let library = freetype::Library::init().unwrap();
    for font in &fonts {
        let v = &font.variant;
        let none = Default::default();
        for (width, set, write) in [
            ("half", &font.latin.half, ttf::write as fn(_, _, _, _) -> _),
            ("proportional", &font.latin.proportional, ttf::write_proportional),
        ] {
            let name = format!("{}-{width}", v.id);
            std::fs::write(out.join(format!("{name}.txt")), pictures(set, &set.chars, 16) + &pictures(set, &set.ligatures, 6)).unwrap();

            let mut pairs: Vec<(u32, &str, &str)> = Vec::new();
            for (i, a) in set.chars.iter().enumerate().skip(1) {
                pairs.extend(set.chars[i + 1..].iter().map(|b| (apart(a, b), a.text.as_str(), b.text.as_str())));
            }
            pairs.sort();
            let closest: Vec<String> = pairs.iter().take(10).map(|p| format!("{} {} : {}", p.1, p.2, p.0)).collect();
            println!("== {name}\n{}", closest.join(" | "));
            let look: Vec<Art> = "Aag0O1lImw@".chars().map(|c| set.get(c).clone()).collect();
            println!("{}", pictures(set, &look, 11));

            let file = write(font, &none, &v.name, project.timestamp).unwrap();
            let face = library.new_memory_face(file.clone(), 0).unwrap();
            face.set_pixel_sizes(0, v.cell.1 as u32).unwrap();
            let lines = |texts: &[&str], ligatures| -> Vec<_> { texts.iter().map(|s| shape(&file, &face, v.cell.1, v.draw.1 as i32, s, ligatures)).collect() };
            let scale = if v.cell.1 == 8 { 6 } else { 4 };
            let sentences = lines(&SENTENCES, true);
            save(&out.join(format!("{name}.png")), &sentences, scale);
            save(&out.join(format!("{name}-1x.png")), &sentences, 1);
            save(&out.join(format!("{name}-ligatures.png")), &lines(&LIGATURES, true), scale);
            save(&out.join(format!("{name}-ligatures-off.png")), &lines(&LIGATURES, false), scale);
        }
    }
}
