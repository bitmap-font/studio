//! Fonts that tell which colour table an application draws, in `target/emoji-probe-v2/`:
//! COLR only, SVG only, both (red against blue) and an emoji-only sbix font, with `probe.html` and
//! `probe.txt`. The pictures are throwaway shapes drawn here.

use std::collections::BTreeMap;
use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::emoji::{parse_label, text_default, Picture, Sequence};
use bitkodi::engine::Bitmap;
use bitkodi::typeset::{Font, Glyph};
use harfbuzz_sys as hb;

const SIDE: usize = 14;

type Rgb = [u8; 3];
type Pictures = BTreeMap<Sequence, Picture>;
type Tables = Vec<([u8; 4], Vec<u8>)>;
type Shape = Box<dyn Fn(usize, usize) -> Option<Rgb>>;

const YELLOW: Rgb = [255, 204, 51];
const TONE: Rgb = [175, 126, 87];
const DARK: Rgb = [60, 40, 30];
const WHITE: Rgb = [255, 255, 255];
const RED: Rgb = [220, 30, 50];
const BLUE: Rgb = [30, 80, 220];
const PINK: Rgb = [255, 150, 160];
const GREEN: Rgb = [40, 160, 90];
const BLACK: Rgb = [20, 20, 20];

fn disc(x: f64, y: f64, cx: f64, cy: f64, r: f64) -> bool {
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

fn within(x: usize, y: usize, (left, top, w, h): (usize, usize, usize, usize)) -> bool {
    x >= left && x < left + w && y >= top && y < top + h
}

fn face(x: usize, y: usize) -> Option<Rgb> {
    let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
    let mouth = within(x, y, (3, 8, 8, 1)) || within(x, y, (4, 9, 6, 2)) || within(x, y, (5, 11, 4, 1));
    match () {
        _ if !disc(fx, fy, 7.0, 7.0, 7.0) => None,
        _ if within(x, y, (4, 3, 2, 3)) || within(x, y, (8, 3, 2, 3)) => Some(DARK),
        _ if mouth && y == 8 => Some(WHITE),
        _ if mouth => Some(DARK),
        _ => Some(YELLOW),
    }
}

fn heart(x: usize, y: usize) -> Option<Rgb> {
    let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
    let lobes = disc(fx, fy, 4.0, 4.5, 3.8) || disc(fx, fy, 10.0, 4.5, 3.8);
    let point = (5.0..13.5).contains(&fy) && (fx - 7.0).abs() <= (13.5 - fy) * 0.85;
    match () {
        _ if within(x, y, (2, 3, 2, 2)) => Some(PINK),
        _ if lobes || point => Some(RED),
        _ => None,
    }
}

fn thumb(x: usize, y: usize, skin: Rgb) -> Option<Rgb> {
    match () {
        _ if within(x, y, (0, 6, 3, 8)) => Some(BLUE),
        _ if within(x, y, (4, 8, 9, 1)) || within(x, y, (4, 10, 9, 1)) || within(x, y, (4, 12, 8, 1)) => Some(DARK),
        _ if within(x, y, (3, 6, 11, 7)) || within(x, y, (4, 3, 4, 3)) || within(x, y, (5, 0, 3, 3)) => Some(skin),
        _ => None,
    }
}

fn korea(x: usize, y: usize) -> Option<Rgb> {
    let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
    let bars = [(1, 3), (11, 3), (1, 9), (11, 9)].iter().any(|&(l, t)| within(x, y, (l, t, 2, 2)));
    match () {
        _ if !within(x, y, (0, 2, 14, 10)) => None,
        _ if disc(fx, fy, 7.0, 7.0, 3.2) => Some(if fy < 7.0 { RED } else { BLUE }),
        _ if bars => Some(BLACK),
        _ => Some(WHITE),
    }
}

/// A blue tile with a letter from rows of a 5x5 shape.
fn letter(x: usize, y: usize, rows: [u8; 5]) -> Option<Rgb> {
    let on = within(x, y, (2, 2, 10, 10)) && rows[(y - 2) / 2] & (16 >> ((x - 2) / 2)) != 0;
    Some(if on { WHITE } else { BLUE })
}

/// Head and shoulders, `scale` pixels wide in half widths.
fn person(x: usize, y: usize, cx: f64, top: f64, scale: f64, hair: Rgb, shirt: Rgb) -> Option<Rgb> {
    let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
    let head = disc(fx, fy, cx, top + scale, scale);
    match () {
        _ if head && fy < top + scale * 0.7 => Some(hair),
        _ if head => Some(YELLOW),
        _ if fy > top + 2.0 * scale && disc(fx, fy, cx, top + 3.6 * scale, 1.5 * scale) => Some(shirt),
        _ => None,
    }
}

fn keycap(x: usize, y: usize) -> Option<Rgb> {
    let corner = (x == 0 || x == 13) && (y == 0 || y == 13);
    let one = within(x, y, (6, 3, 2, 8)) || within(x, y, (4, 4, 2, 2)) || within(x, y, (4, 10, 6, 2));
    (!corner).then_some(if one { WHITE } else { [90, 110, 130] })
}

fn art() -> Vec<(&'static str, Shape)> {
    let family = |x, y| {
        person(x, y, 3.5, 0.0, 2.7, DARK, BLUE)
            .or_else(|| person(x, y, 10.5, 0.0, 2.7, RED, GREEN))
            .or_else(|| person(x, y, 7.0, 6.0, 2.2, TONE, PINK))
    };
    vec![
        ("1f600", Box::new(face)),
        ("2764-fe0f", Box::new(heart)),
        ("1f44d", Box::new(|x, y| thumb(x, y, YELLOW))),
        ("1f44d-1f3fd", Box::new(|x, y| thumb(x, y, TONE))),
        ("1f3fd", Box::new(|x, y| within(x, y, (2, 2, 10, 10)).then_some(TONE))),
        ("1f1f0-1f1f7", Box::new(korea)),
        ("1f1f0", Box::new(|x, y| letter(x, y, [0b10010, 0b10100, 0b11000, 0b10100, 0b10010]))),
        ("1f1f7", Box::new(|x, y| letter(x, y, [0b11100, 0b10010, 0b11100, 0b10100, 0b10010]))),
        ("1f468-200d-1f469-200d-1f467", Box::new(family)),
        ("1f468", Box::new(|x, y| person(x, y, 7.0, 1.0, 4.0, DARK, BLUE))),
        ("1f469", Box::new(|x, y| person(x, y, 7.0, 1.0, 4.0, RED, GREEN))),
        ("1f467", Box::new(|x, y| person(x, y, 7.0, 3.0, 3.2, TONE, PINK))),
        ("31-fe0f-20e3", Box::new(keycap)),
        ("20e3", Box::new(|x, y| (within(x, y, (1, 1, 12, 12)) && !within(x, y, (3, 3, 8, 8))).then_some(BLACK))),
    ]
}

fn draw() -> Pictures {
    art()
        .into_iter()
        .map(|(name, shape)| {
            let pixels: Vec<_> = (0..SIDE * SIDE).map(|i| shape(i % SIDE, i / SIDE)).collect();
            let label: Vec<String> = name.split('-').map(|c| format!("u+{c}")).collect();
            // the silhouette, which shows black where neither colour table is drawn
            let mut mono = Bitmap::new(SIDE, SIDE);
            for (i, _) in pixels.iter().enumerate().filter(|p: &(usize, &Option<Rgb>)| p.1.is_some()) {
                mono.set(i % SIDE, i / SIDE);
            }
            let picture = Picture {
                file: name.to_string(),
                line: 1,
                size: SIDE,
                pixels,
                mono,
            };
            (parse_label(&label.join(", ")).expect("an emoji label").0, picture)
        })
        .collect()
}

/// The most used colour of each picture replaced by `colour`.
fn recoloured(pictures: &Pictures, colour: Rgb) -> Pictures {
    let mut out = pictures.clone();
    for picture in out.values_mut() {
        let mut count: BTreeMap<Rgb, usize> = BTreeMap::new();
        for &c in picture.pixels.iter().flatten() {
            *count.entry(c).or_default() += 1;
        }
        let main = *count.iter().max_by_key(|c| c.1).expect("a picture").0;
        for pixel in picture.pixels.iter_mut().filter(|p| **p == Some(main)) {
            *pixel = Some(colour);
        }
    }
    out
}

fn png(picture: &Picture, factor: usize) -> Vec<u8> {
    let side = SIDE * factor;
    let data: Vec<u8> = (0..side * side)
        .flat_map(|i| picture.get(i % side / factor, i / side / factor).map_or([0; 4], |[r, g, b]| [r, g, b, 255]))
        .collect();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, side as u32, side as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().expect("header").write_image_data(&data).expect("data");
    out
}

fn u16_at(data: &[u8], at: usize) -> usize {
    u16::from_be_bytes([data[at], data[at + 1]]) as usize
}
fn u32_at(data: &[u8], at: usize) -> usize {
    u32::from_be_bytes(data[at..at + 4].try_into().expect("four bytes")) as usize
}

fn tables(font: &[u8]) -> Tables {
    font[12..12 + 16 * u16_at(font, 4)]
        .chunks(16)
        .map(|r| (r[..4].try_into().expect("tag"), font[u32_at(r, 8)..][..u32_at(r, 12)].to_vec()))
        .collect()
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, c| {
        let mut word = [0; 4];
        word[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn sfnt(mut tables: Tables) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let n = tables.len() as u16;
    let selector = n.ilog2() as u16;
    let mut file = 0x0001_0000u32.to_be_bytes().to_vec();
    for v in [n, 16 << selector, selector, 16 * n - (16 << selector)] {
        file.extend(v.to_be_bytes());
    }
    let mut offset = 12 + 16 * tables.len();
    let mut head = 0;
    for (tag, data) in &mut tables {
        if tag == b"head" {
            data[8..12].fill(0);
            head = offset;
        }
        file.extend(*tag);
        for v in [checksum(data), offset as u32, data.len() as u32] {
            file.extend(v.to_be_bytes());
        }
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        file.extend(data);
        file.resize(file.len().next_multiple_of(4), 0);
    }
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&file));
    file[head + 8..head + 12].copy_from_slice(&adjustment.to_be_bytes());
    file
}

fn without(font: &[u8], dropped: &[&[u8; 4]]) -> Tables {
    tables(font).into_iter().filter(|t| !dropped.contains(&&t.0)).collect()
}

/// The glyph HarfBuzz makes of an emoji.
fn glyph_of(font: &[u8], sequence: &[u32]) -> usize {
    let text: String = sequence
        .iter()
        .flat_map(|&c| [Some(c), text_default(c).then_some(0xFE0F)])
        .flatten()
        .map(|c| char::from_u32(c).expect("a scalar value"))
        .collect();
    unsafe {
        let blob = hb::hb_blob_create(font.as_ptr().cast(), font.len() as u32, hb::HB_MEMORY_MODE_READONLY, std::ptr::null_mut(), None);
        let face = hb::hb_face_create(blob, 0);
        let hb_font = hb::hb_font_create(face);
        let buffer = hb::hb_buffer_create();
        hb::hb_buffer_add_utf8(buffer, text.as_ptr().cast(), text.len() as i32, 0, text.len() as i32);
        hb::hb_buffer_guess_segment_properties(buffer);
        hb::hb_shape(hb_font, buffer, std::ptr::null(), 0);
        let mut n = 0;
        let infos = hb::hb_buffer_get_glyph_infos(buffer, &mut n);
        assert_eq!(n, 1, "{text:?} is not one glyph");
        let glyph = (*infos).codepoint as usize;
        hb::hb_buffer_destroy(buffer);
        hb::hb_font_destroy(hb_font);
        hb::hb_face_destroy(face);
        hb::hb_blob_destroy(blob);
        glyph
    }
}

/// `font` with its colour tables replaced by an sbix table. The colour glyphs lose their outlines,
/// so that the bitmaps sit at the glyph origin.
fn sbix(font: &[u8], pictures: &Pictures) -> Vec<u8> {
    let coloured: BTreeMap<usize, &Picture> = pictures.iter().map(|(s, p)| (glyph_of(font, s), p)).collect();
    let mut tables = without(font, &[b"COLR", b"CPAL", b"SVG "]);
    let table = |tag: &[u8; 4]| tables.iter().position(|t| &t.0 == tag).expect("a table");
    let (glyf, loca, maxp) = (table(b"glyf"), table(b"loca"), table(b"maxp"));
    let count = u16_at(&tables[maxp].1, 4);

    let (mut new_glyf, mut new_loca) = (Vec::new(), Vec::new());
    for g in 0..count {
        new_loca.extend((new_glyf.len() as u32).to_be_bytes());
        if !coloured.contains_key(&g) {
            let range = u32_at(&tables[loca].1, 4 * g)..u32_at(&tables[loca].1, 4 * g + 4);
            new_glyf.extend_from_slice(&tables[glyf].1[range]);
        }
    }
    new_loca.extend((new_glyf.len() as u32).to_be_bytes());
    tables[glyf].1 = new_glyf;
    tables[loca].1 = new_loca;

    // ppem 16 shows a picture pixel as one pixel
    let strikes: Vec<Vec<u8>> = [1usize, 2, 3, 4, 6, 10]
        .iter()
        .map(|&factor| {
            let mut head = Vec::new();
            head.extend((16 * factor as u16).to_be_bytes());
            head.extend(72u16.to_be_bytes());
            let start = 4 + 4 * (count + 1);
            let mut data = Vec::new();
            for g in 0..count {
                head.extend(((start + data.len()) as u32).to_be_bytes());
                if let Some(picture) = coloured.get(&g) {
                    data.extend([0; 4]); // origin offset
                    data.extend(*b"png ");
                    data.extend(png(picture, factor));
                }
            }
            head.extend(((start + data.len()) as u32).to_be_bytes());
            head.extend(data);
            head
        })
        .collect();
    let mut table = Vec::new();
    table.extend(1u16.to_be_bytes());
    table.extend(1u16.to_be_bytes());
    table.extend((strikes.len() as u32).to_be_bytes());
    let mut offset = 8 + 4 * strikes.len();
    for strike in &strikes {
        table.extend((offset as u32).to_be_bytes());
        offset += strike.len();
    }
    table.extend(strikes.concat());
    tables.push((*b"sbix", table));
    sfnt(tables)
}

const SAMPLES: [(&str, &str); 8] = [
    ("한글", "한글 비트코디 각꽉"),
    ("이모지", "😀 ❤️ 👍"),
    ("❤ VS16 / VS15 / 없음", "❤\u{FE0F} ❤\u{FE0E} ❤"),
    ("피부색", "👍🏽 👍 🏽"),
    ("국기", "🇰🇷 🇰 🇷"),
    ("ZWJ", "👨‍👩‍👧 👨 👩 👧"),
    ("키캡", "1️⃣"),
    ("섞어 쓰기", "좋아요👍🏽 사랑❤️ 🇰🇷한글😀"),
];

fn html(fonts: &[(&str, String)]) -> String {
    let mut out = String::from("<!doctype html>\n<meta charset=\"utf-8\">\n<title>Bitkodi emoji probe</title>\n<style>\n");
    for (family, file) in fonts {
        out += &format!("@font-face {{ font-family: \"{family}\"; src: url(\"{file}\"); }}\n");
    }
    out += "body { font: 14px sans-serif; background: #ccc; color: #000; }\ntd { padding: 2px 16px 2px 0; white-space: pre; line-height: 1.3; }\n</style>\n\
            <p>Both: red = COLR was drawn, blue = SVG. A black silhouette = neither. The Sbix font has no Hangul.</p>\n";
    for (family, _) in fonts {
        out += &format!("<h2>{family}</h2>\n<table>\n<tr><th></th><th>16px</th><th>32px</th><th>48px</th></tr>\n");
        for (label, text) in SAMPLES {
            out += &format!("<tr><th>{label}</th>");
            for size in [16, 32, 48] {
                out += &format!("<td style=\"font-family: '{family}'; font-size: {size}px\">{text}</td>");
            }
            out += "</tr>\n";
        }
        out += "</table>\n";
    }
    out
}

/// The keycap needs a `1` of this font's own, which Bitkodi does not draw yet.
fn with_one(mut font: Font, like: Glyph) -> Font {
    let mut bitmap = Bitmap::new(font.variant.draw.0, font.variant.draw.1);
    for y in 0..SIDE {
        for x in 0..SIDE {
            if keycap(x, y) == Some(WHITE) {
                bitmap.set(x, y);
            }
        }
    }
    font.glyphs.insert(0, Glyph { char: '1', bitmap, ..like });
    font
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("target/emoji-probe-v2");
    std::fs::create_dir_all(&out)?;

    let checked = check_dir(&root.join("fonts/bitkodi"), &Default::default());
    let (project, fonts) = checked.result.ok_or("fonts/bitkodi does not pass check")?;
    let font = fonts.into_iter().find(|f| f.variant.id == "16").ok_or("no variant 16")?;
    let like = font.glyphs.first().ok_or("no syllable")?.clone();
    let empty = Font {
        variant: font.variant.clone(),
        glyphs: Vec::new(),
    };
    let empty = with_one(empty, like.clone());
    let font = with_one(font, like);
    let pictures = draw();
    let write = |font: &Font, pictures: &Pictures, family: &str| bitkodi::ttf::write(font, pictures, family, project.timestamp);

    let mut built = Vec::new();
    let mut save = |family: &'static str, bytes: Vec<u8>| -> std::io::Result<()> {
        let file = family.replace(' ', "") + ".ttf";
        std::fs::write(out.join(&file), bytes)?;
        println!("{}", out.join(&file).display());
        built.push((family, file));
        Ok(())
    };
    let family = "Bitkodi Probe COLR";
    save(family, sfnt(without(&write(&font, &pictures, family)?, &[b"SVG "])))?;
    let family = "Bitkodi Probe SVG";
    save(family, sfnt(without(&write(&font, &pictures, family)?, &[b"COLR", b"CPAL"])))?;
    let family = "Bitkodi Probe Both";
    // glyph ids do not depend on colours, so the SVG table of a blue build fits the red one
    let mut both = without(&write(&font, &recoloured(&pictures, RED), family)?, &[b"SVG "]);
    let blue = write(&font, &recoloured(&pictures, BLUE), family)?;
    both.extend(tables(&blue).into_iter().filter(|t| &t.0 == b"SVG "));
    save(family, sfnt(both))?;
    let family = "Bitkodi Probe Sbix";
    save(family, sbix(&write(&empty, &pictures, family)?, &pictures))?;

    let page = out.join("probe.html");
    std::fs::write(&page, html(&built))?;
    let text: String = SAMPLES.iter().map(|(label, text)| format!("{label}: {text}\n")).collect();
    let cat = out.join("probe.txt");
    std::fs::write(&cat, text)?;
    println!("{}\n{}", page.display(), cat.display());
    Ok(())
}
