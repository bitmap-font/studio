//! Emoji pictures: `emoji/14x14/*.png` and `emoji/7x7/*.png`, one file per emoji.
//!
//! A file is named after its code points in hex, joined by `-` (`1f600.png`, `1f1f0-1f1f7.png`).
//! U+FE0F says nothing about which emoji it is, so it may be written or left out.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use crate::source::Diag;

/// The picture sizes, each with its own folder.
pub const SIZES: [usize; 2] = [14, 7];
pub const ZWJ: u32 = 0x200D;
pub const VS15: u32 = 0xFE0E;
pub const VS16: u32 = 0xFE0F;

/// Code points that are text unless U+FE0F follows: `Emoji=Yes` without `Emoji_Presentation` in
/// Unicode 18.0 `emoji-data.txt`.
const TEXT_DEFAULT: [(u32, u32); 119] = [
    (0x23, 0x23),
    (0x2A, 0x2A),
    (0x30, 0x39),
    (0xA9, 0xA9),
    (0xAE, 0xAE),
    (0x203C, 0x203C),
    (0x2049, 0x2049),
    (0x2122, 0x2122),
    (0x2139, 0x2139),
    (0x2194, 0x2199),
    (0x21A9, 0x21AA),
    (0x2328, 0x2328),
    (0x23CF, 0x23CF),
    (0x23ED, 0x23EF),
    (0x23F1, 0x23F2),
    (0x23F8, 0x23FA),
    (0x24C2, 0x24C2),
    (0x25AA, 0x25AB),
    (0x25B6, 0x25B6),
    (0x25C0, 0x25C0),
    (0x25FB, 0x25FC),
    (0x2600, 0x2604),
    (0x260E, 0x260E),
    (0x2611, 0x2611),
    (0x2618, 0x2618),
    (0x261D, 0x261D),
    (0x2620, 0x2620),
    (0x2622, 0x2623),
    (0x2626, 0x2626),
    (0x262A, 0x262A),
    (0x262E, 0x262F),
    (0x2638, 0x263A),
    (0x2640, 0x2640),
    (0x2642, 0x2642),
    (0x265F, 0x2660),
    (0x2663, 0x2663),
    (0x2665, 0x2666),
    (0x2668, 0x2668),
    (0x267B, 0x267B),
    (0x267E, 0x267E),
    (0x2692, 0x2692),
    (0x2694, 0x2697),
    (0x2699, 0x2699),
    (0x269B, 0x269C),
    (0x26A0, 0x26A0),
    (0x26A7, 0x26A7),
    (0x26B0, 0x26B1),
    (0x26C8, 0x26C8),
    (0x26CF, 0x26CF),
    (0x26D1, 0x26D1),
    (0x26D3, 0x26D3),
    (0x26E9, 0x26E9),
    (0x26F0, 0x26F1),
    (0x26F4, 0x26F4),
    (0x26F7, 0x26F9),
    (0x2702, 0x2702),
    (0x2708, 0x2709),
    (0x270C, 0x270D),
    (0x270F, 0x270F),
    (0x2712, 0x2712),
    (0x2714, 0x2714),
    (0x2716, 0x2716),
    (0x271D, 0x271D),
    (0x2721, 0x2721),
    (0x2733, 0x2734),
    (0x2744, 0x2744),
    (0x2747, 0x2747),
    (0x2763, 0x2764),
    (0x27A1, 0x27A1),
    (0x2934, 0x2935),
    (0x2B05, 0x2B07),
    (0x3030, 0x3030),
    (0x303D, 0x303D),
    (0x3297, 0x3297),
    (0x3299, 0x3299),
    (0x1F170, 0x1F171),
    (0x1F17E, 0x1F17F),
    (0x1F202, 0x1F202),
    (0x1F237, 0x1F237),
    (0x1F321, 0x1F321),
    (0x1F324, 0x1F32C),
    (0x1F336, 0x1F336),
    (0x1F37D, 0x1F37D),
    (0x1F396, 0x1F397),
    (0x1F399, 0x1F39B),
    (0x1F39E, 0x1F39F),
    (0x1F3CB, 0x1F3CE),
    (0x1F3D4, 0x1F3DF),
    (0x1F3F3, 0x1F3F3),
    (0x1F3F5, 0x1F3F5),
    (0x1F3F7, 0x1F3F7),
    (0x1F43F, 0x1F43F),
    (0x1F441, 0x1F441),
    (0x1F4FD, 0x1F4FD),
    (0x1F549, 0x1F54A),
    (0x1F56F, 0x1F570),
    (0x1F573, 0x1F579),
    (0x1F587, 0x1F587),
    (0x1F58A, 0x1F58D),
    (0x1F590, 0x1F590),
    (0x1F5A5, 0x1F5A5),
    (0x1F5A8, 0x1F5A8),
    (0x1F5B1, 0x1F5B2),
    (0x1F5BC, 0x1F5BC),
    (0x1F5C2, 0x1F5C4),
    (0x1F5D1, 0x1F5D3),
    (0x1F5DC, 0x1F5DE),
    (0x1F5E1, 0x1F5E1),
    (0x1F5E3, 0x1F5E3),
    (0x1F5E8, 0x1F5E8),
    (0x1F5EF, 0x1F5EF),
    (0x1F5F3, 0x1F5F3),
    (0x1F5FA, 0x1F5FA),
    (0x1F6CB, 0x1F6CB),
    (0x1F6CD, 0x1F6CF),
    (0x1F6E0, 0x1F6E5),
    (0x1F6E9, 0x1F6E9),
    (0x1F6F0, 0x1F6F0),
    (0x1F6F3, 0x1F6F3),
];

pub fn text_default(c: u32) -> bool {
    TEXT_DEFAULT.iter().any(|&(a, b)| (a..=b).contains(&c))
}

/// Characters that are never seen on their own.
pub fn invisible(c: u32) -> bool {
    c == ZWJ || c == VS16 || (0xE0020..=0xE007F).contains(&c)
}

/// The code points of an emoji, without U+FE0F.
pub type Sequence = Vec<u32>;

/// The letters flags are spelled with.
pub fn regional_indicator(c: u32) -> bool {
    (0x1F1E6..=0x1F1FF).contains(&c)
}

/// The visible parts of a sequence that have no glyph of their own, neither a picture nor `text` of
/// the font. A font leaves such a sequence out: to form the ligature it would have to map those
/// characters to empty boxes and so hide them from every font behind it.
///
/// Regional indicators are let through, so that one flag can be drawn without the alphabet: the
/// letters a drawn flag uses are the only characters that may show as a box.
pub fn lacking(sequence: &[u32], pictures: &BTreeMap<Sequence, Picture>, text: impl Fn(u32) -> bool) -> BTreeSet<u32> {
    let parts = sequence.iter().copied().filter(|_| sequence.len() > 1);
    parts
        .filter(|&c| !invisible(c) && !regional_indicator(c) && !pictures.contains_key(&vec![c]) && !text(c))
        .collect()
}

fn code_points(list: &BTreeSet<u32>) -> String {
    list.iter().map(|c| format!("U+{c:04X}")).collect::<Vec<_>>().join(", ")
}

/// `size` rows of `size` pixels, top row first; `None` is transparent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub file: String,
    pub size: usize,
    pub pixels: Vec<Option<[u8; 3]>>,
}

impl Picture {
    pub fn get(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        self.pixels[y * self.size + x]
    }

    /// Every pixel as a `factor` x `factor` block.
    fn scaled(&self, factor: usize) -> Picture {
        let size = self.size * factor;
        Picture {
            file: self.file.clone(),
            size,
            pixels: (0..size * size).map(|i| self.get(i % size / factor, i / size / factor)).collect(),
        }
    }
}

/// Pictures by folder size.
#[derive(Debug, Default)]
pub struct Emoji {
    pub sizes: BTreeMap<usize, BTreeMap<Sequence, Picture>>,
}

impl Emoji {
    /// Which sequences a font with the text characters `text` leaves out, size by size, and in one
    /// line what drawing flags costs. `prefix` is prepended to file names.
    pub fn sequence_notices(&self, prefix: &str, text: &HashSet<u32>) -> Vec<Diag> {
        let mut diags = Vec::new();
        let mut letters = BTreeSet::new();
        for pictures in self.sizes.values() {
            for (sequence, picture) in pictures {
                let lacking = lacking(sequence, pictures, |c| text.contains(&c));
                if !lacking.is_empty() {
                    let message = format!("skipped: no picture or text glyph of its own for {}; it is drawn once each has one", code_points(&lacking));
                    diags.push(Diag::warning(&picture.file, 1, message));
                } else if sequence.len() > 1 {
                    letters.extend(sequence.iter().copied().filter(|&c| regional_indicator(c)));
                }
            }
        }
        if !letters.is_empty() {
            let message = format!(
                "flags take these letters from other fonts, so an undrawn flag spelled with two of them shows their pictures or empty boxes: {}",
                code_points(&letters)
            );
            diags.push(Diag::warning(&format!("{prefix}emoji"), 1, message));
        }
        diags
    }

    /// What a variant draws: its picture size scaled up to its drawing area.
    pub fn scaled(&self, size: Option<usize>, draw: usize) -> BTreeMap<Sequence, Picture> {
        let pictures = size.and_then(|s| self.sizes.get(&s));
        pictures.into_iter().flatten().map(|(k, p)| (k.clone(), p.scaled(draw / p.size))).collect()
    }
}

/// The emoji a file stem names.
pub fn parse_name(stem: &str) -> Result<Sequence, String> {
    let mut sequence = Vec::new();
    for (i, part) in stem.split('-').enumerate() {
        let hex = (2..=6).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_hexdigit());
        let c = hex
            .then(|| u32::from_str_radix(part, 16).ok())
            .flatten()
            .and_then(char::from_u32)
            .map(u32::from)
            .ok_or_else(|| format!("`{part}` is not a code point in hex; name the file like `1f600.png` or `1f1f0-1f1f7.png`"))?;
        let keycap = matches!(c, 0x23 | 0x2A | 0x30..=0x39);
        if (0xFDD0..=0xFDEF).contains(&c) || c & 0xFFFE == 0xFFFE {
            return Err(format!("U+{c:04X} is a noncharacter: no text can hold it"));
        }
        if c == VS15 {
            return Err("U+FE0E asks for text, not a picture".into());
        }
        if c < 0x80 && !(keycap && i == 0) || (0xAC00..=0xD7A3).contains(&c) {
            return Err(format!("U+{c:04X} belongs to text, not to an emoji"));
        }
        if c == VS16 {
            if i == 0 {
                return Err("an emoji cannot start with U+FE0F".into());
            }
            continue;
        }
        sequence.push(c);
    }
    let joiners = sequence.first() == Some(&ZWJ) || sequence.last() == Some(&ZWJ) || sequence.windows(2).any(|w| w == [ZWJ, ZWJ]);
    if joiners {
        return Err("U+200D has to stand between two characters".into());
    }
    if let [c] = sequence[..] {
        if c < 0xA9 {
            return Err(format!("U+{c:04X} alone is text; its emoji is the keycap, like `{c:02x}-fe0f-20e3.png`"));
        }
    }
    Ok(sequence)
}

fn unreadable(e: impl std::fmt::Display) -> String {
    format!("not a readable PNG: {e}")
}

/// Columns and rows of the image each Adam7 pass starts at and steps by.
const ADAM7: [(usize, usize, usize, usize); 7] = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

/// Damage the decoder reads past, giving other pixels than the file was saved with: it blackens an
/// index outside the palette (checked in `check_indices`), drops a `tRNS` it cannot use, does not
/// verify checksums and stops at the last pixel whatever the zlib stream does next. It also panics on
/// a palette that is not made of triples. The header has passed the decoder already.
fn check_chunks(file: &[u8]) -> Result<(), String> {
    let number = |b: &[u8]| b.iter().fold(0usize, |n, &v| n << 8 | usize::from(v));
    let (mut header, mut palette, mut transparency, mut data) = (None, None, false, Vec::new());
    let (mut rest, mut previous) = (file.get(8..).unwrap_or_default(), *b"    ");
    loop {
        let length = rest.get(..4).map(number).ok_or_else(|| unreadable("it ends before IEND"))?;
        let chunk = rest.get(4..length + 12).ok_or_else(|| unreadable("it ends inside a chunk"))?;
        let (body, sum) = chunk.split_at(length + 4);
        let (kind, body_data) = body.split_at(4);
        let kind: [u8; 4] = kind.try_into().expect("four bytes");
        let name = String::from_utf8_lossy(&kind).into_owned();
        // lower case first: a chunk a reader may skip; of those only tRNS changes pixels
        let matters = kind[0].is_ascii_uppercase() || &kind == b"tRNS";
        let mut crc = flate2::Crc::new();
        crc.update(body);
        if matters && crc.sum() as usize != number(sum) {
            return Err(unreadable(format!("the checksum of its {name} chunk is wrong")));
        }
        match &kind {
            b"IHDR" => header = Some(body_data),
            b"PLTE" => {
                if length == 0 || length > 768 || length % 3 != 0 || palette.is_some() || transparency || !data.is_empty() {
                    return Err(unreadable("its PLTE chunk is malformed or misplaced"));
                }
                palette = Some(length / 3);
            }
            b"tRNS" => {
                let header: &[u8] = header.ok_or_else(|| unreadable("tRNS before IHDR"))?;
                let below = |sample: &[u8]| number(sample) < 1 << header[8];
                let fits = match header[9] {
                    0 => length == 2 && below(body_data),
                    2 => length == 6 && body_data.chunks(2).all(below),
                    3 => palette.is_some_and(|entries| (1..=entries).contains(&length)),
                    _ => false,
                };
                if !fits || transparency || !data.is_empty() {
                    return Err(unreadable("its tRNS chunk is malformed or misplaced"));
                }
                transparency = true;
            }
            b"IDAT" => {
                if !data.is_empty() && &previous != b"IDAT" {
                    return Err(unreadable("its IDAT chunks are apart"));
                }
                data.extend_from_slice(body_data);
            }
            b"IEND" => break,
            _ if matters => return Err(unreadable(format!("unknown critical chunk {name}"))),
            _ => {}
        }
        previous = kind;
        rest = &rest[length + 12..];
    }

    let header = header.ok_or_else(|| unreadable("no IHDR chunk"))?;
    let (width, height) = (number(&header[..4]), number(&header[4..8]));
    let channels = match header[9] {
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 1,
    };
    // each row is a filter byte and its samples
    let rows = |w: usize, h: usize| if w == 0 { 0 } else { h * (1 + (w * channels * usize::from(header[8])).div_ceil(8)) };
    let expected = match header[12] {
        0 => rows(width, height),
        _ => ADAM7.iter().map(|&(x, y, dx, dy)| rows((width + dx - 1 - x) / dx, (height + dy - 1 - y) / dy)).sum(),
    };
    let mut inflate = flate2::Decompress::new(true);
    let mut pixels = Vec::with_capacity(expected + 1);
    let status = inflate.decompress_vec(&data, &mut pixels, flate2::FlushDecompress::Finish).map_err(unreadable)?;
    if status != flate2::Status::StreamEnd || pixels.len() != expected || inflate.total_in() != data.len() as u64 {
        return Err(unreadable("its compressed data is cut off or does not match its size"));
    }
    Ok(())
}

/// Every pixel of a palette image has to name an entry of the palette.
fn check_indices(file: &[u8]) -> Result<(), String> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file)).read_info().map_err(unreadable)?;
    let info = reader.info();
    if info.color_type != png::ColorType::Indexed {
        return Ok(());
    }
    let (width, depth) = (info.width as usize, info.bit_depth as usize);
    let entries = info.palette.as_ref().ok_or_else(|| unreadable("a palette image without a PLTE chunk"))?.len() / 3;
    let mut packed = vec![0; reader.output_buffer_size().ok_or("image is too large")?];
    reader.next_frame(&mut packed).map_err(unreadable)?;
    for (y, row) in packed.chunks((width * depth).div_ceil(8)).enumerate() {
        for x in 0..width {
            let index = usize::from(row[x * depth / 8]) >> (8 - depth - x * depth % 8) & ((1 << depth) - 1);
            if index >= entries {
                return Err(format!("pixel ({x}, {y}) has colour {index}, the palette has {entries}"));
            }
        }
    }
    Ok(())
}

fn decode(path: &Path, size: usize) -> Result<Vec<Option<[u8; 3]>>, String> {
    let file = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file.as_slice()));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(unreadable)?;
    let info = reader.info();
    if (info.width as usize, info.height as usize) != (size, size) {
        return Err(format!("is {}x{}, the {size}x{size} folder takes {size}x{size}", info.width, info.height));
    }
    if info.bit_depth == png::BitDepth::Sixteen {
        return Err("has 16 bits per channel; save it with 8".into());
    }
    check_chunks(&file)?;
    check_indices(&file)?;
    let channels = reader.output_color_type().0.samples();
    let mut data = vec![0; reader.output_buffer_size().ok_or("image is too large")?];
    reader.next_frame(&mut data).map_err(unreadable)?;
    let pixels = data[..size * size * channels]
        .chunks(channels)
        .enumerate()
        .map(|(i, p)| {
            // grey or RGB, each with alpha last
            let (colour, alpha) = (if channels == 2 { [p[0]; 3] } else { [p[0], p[1], p[2]] }, p[channels - 1]);
            match alpha {
                0 => Ok(None),
                255 => Ok(Some(colour)),
                _ => Err(format!("pixel ({}, {}) has alpha {alpha}; only 0 and 255 are allowed", i % size, i / size)),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    if pixels.iter().all(Option::is_none) {
        return Err("every pixel is transparent".into());
    }
    Ok(pixels)
}

/// Entries of a directory in name order, without hidden files.
fn entries(dir: &Path) -> std::io::Result<Vec<(String, std::path::PathBuf)>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !name.starts_with('.') {
            out.push((name, path));
        }
    }
    out.sort();
    Ok(out)
}

fn folder(size: usize) -> String {
    format!("{size}x{size}")
}

/// Reads `project/emoji`, which a project need not have. `prefix` is prepended to file names.
pub fn load(project: &Path, prefix: &str) -> (Emoji, Vec<Diag>) {
    let mut emoji = Emoji::default();
    let mut diags = Vec::new();
    let root = project.join("emoji");
    if !root.exists() {
        return (emoji, diags);
    }
    let io = |at: &str, e: std::io::Error| Diag::error(at, 1, e.to_string());
    let top = match entries(&root) {
        Ok(top) => top,
        Err(e) => return (emoji, vec![io(&format!("{prefix}emoji"), e)]),
    };
    for (name, path) in top {
        let at = format!("{prefix}emoji/{name}");
        let Some(size) = SIZES.into_iter().find(|&s| folder(s) == name) else {
            diags.push(Diag::error(&at, 1, "only the folders `14x14` and `7x7` belong in emoji/"));
            continue;
        };
        let files = match entries(&path) {
            Ok(files) => files,
            Err(e) => {
                diags.push(io(&at, e));
                continue;
            }
        };
        let pictures = emoji.sizes.entry(size).or_default();
        for (name, path) in files {
            let file = format!("{at}/{name}");
            let Some(stem) = name.strip_suffix(".png") else {
                diags.push(Diag::error(&file, 1, "not a `.png` file"));
                continue;
            };
            let read = parse_name(stem).and_then(|sequence| Ok((sequence, decode(&path, size)?)));
            match read {
                Ok((sequence, pixels)) => {
                    if let Some(first) = pictures.insert(sequence, Picture { file: file.clone(), size, pixels }) {
                        diags.push(Diag::error(&file, 1, format!("is the same emoji as {}", first.file)));
                    }
                }
                Err(reason) => diags.push(Diag::error(&file, 1, reason)),
            }
        }
    }
    if diags.is_empty() {
        diags = notices(&emoji);
    }
    (emoji, diags)
}

/// What is drawn in one size only.
fn notices(emoji: &Emoji) -> Vec<Diag> {
    let mut diags = Vec::new();
    for (&size, pictures) in &emoji.sizes {
        for (sequence, picture) in pictures {
            for other in SIZES.into_iter().filter(|&s| s != size) {
                if !emoji.sizes.get(&other).is_some_and(|p| p.contains_key(sequence)) {
                    let other = folder(other);
                    let message = format!("no {other} picture of this emoji: variants that draw {other} leave it out");
                    diags.push(Diag::warning(&picture.file, 1, message));
                }
            }
        }
    }
    diags
}
