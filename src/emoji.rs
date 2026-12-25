//! Emoji sources: `emoji/*.yaff`, an extension of YAFF with colour.
//!
//! The file starts with `color.palette` (one letter per colour) and `color.canvas`. An emoji is a
//! YAFF character label and either the empty glyph `-` with a `color.shapes` property, drawn down
//! to every picture size, or a label ending in `@7x7` or `@14x14` with a bitmap of palette letters,
//! which is that size's picture as it stands. U+FE0F says nothing about which emoji it is, so it
//! may be written or left out.
//!
//! Every picture has a monochrome one beside it, for where colour is not drawn. The shapes give it
//! too (`color.mono: knockout` inks the colour of the first shape and cuts the others out), and a
//! label ending in `@7x7.mono` or `@14x14.mono` with a bitmap of `@` and `.` replaces it.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use crate::engine::Bitmap;
use crate::raster::{self, Geometry, Shape};
use crate::source::{self, Diag, Point};

/// The picture sizes.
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

/// The other code points that U+FE0E may follow: emoji by default, with a text style entry in
/// Unicode 18.0 `emoji-variation-sequences.txt`.
const EMOJI_WITH_TEXT: [(u32, u32); 85] = [
    (0x231A, 0x231B),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
    (0x1F004, 0x1F004),
    (0x1F21A, 0x1F21A),
    (0x1F22F, 0x1F22F),
    (0x1F30D, 0x1F30F),
    (0x1F315, 0x1F315),
    (0x1F31C, 0x1F31C),
    (0x1F378, 0x1F378),
    (0x1F393, 0x1F393),
    (0x1F3A7, 0x1F3A7),
    (0x1F3AC, 0x1F3AE),
    (0x1F3C2, 0x1F3C2),
    (0x1F3C4, 0x1F3C4),
    (0x1F3C6, 0x1F3C6),
    (0x1F3CA, 0x1F3CA),
    (0x1F3E0, 0x1F3E0),
    (0x1F3ED, 0x1F3ED),
    (0x1F408, 0x1F408),
    (0x1F415, 0x1F415),
    (0x1F41F, 0x1F41F),
    (0x1F426, 0x1F426),
    (0x1F442, 0x1F442),
    (0x1F446, 0x1F449),
    (0x1F44D, 0x1F44E),
    (0x1F453, 0x1F453),
    (0x1F46A, 0x1F46A),
    (0x1F47D, 0x1F47D),
    (0x1F4A3, 0x1F4A3),
    (0x1F4B0, 0x1F4B0),
    (0x1F4B3, 0x1F4B3),
    (0x1F4BB, 0x1F4BB),
    (0x1F4BF, 0x1F4BF),
    (0x1F4CB, 0x1F4CB),
    (0x1F4DA, 0x1F4DA),
    (0x1F4DF, 0x1F4DF),
    (0x1F4E4, 0x1F4E6),
    (0x1F4EA, 0x1F4ED),
    (0x1F4F7, 0x1F4F7),
    (0x1F4F9, 0x1F4FB),
    (0x1F508, 0x1F508),
    (0x1F50D, 0x1F50D),
    (0x1F512, 0x1F513),
    (0x1F550, 0x1F567),
    (0x1F610, 0x1F610),
    (0x1F687, 0x1F687),
    (0x1F68D, 0x1F68D),
    (0x1F691, 0x1F691),
    (0x1F694, 0x1F694),
    (0x1F698, 0x1F698),
    (0x1F6AD, 0x1F6AD),
    (0x1F6B2, 0x1F6B2),
    (0x1F6B9, 0x1F6BA),
    (0x1F6BC, 0x1F6BC),
];

/// Whether U+FE0E asks this emoji-by-default character for its monochrome picture.
pub fn text_on_request(c: u32) -> bool {
    EMOJI_WITH_TEXT.iter().any(|&(a, b)| (a..=b).contains(&c))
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
    pub line: usize,
    pub size: usize,
    pub pixels: Vec<Option<[u8; 3]>>,
    pub mono: Bitmap,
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
            line: self.line,
            size,
            pixels: (0..size * size).map(|i| self.get(i % size / factor, i / size / factor)).collect(),
            mono: self.mono.scaled(factor),
        }
    }
}

/// Pictures by size.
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
                    diags.push(Diag::warning(&picture.file, picture.line, message));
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

    /// The pictures of `sequence` in `size`, replacing any there.
    fn put(&mut self, sequence: &Sequence, file: &str, line: usize, size: usize, pixels: Vec<Option<[u8; 3]>>, mono: Bitmap) {
        let picture = Picture {
            file: file.to_string(),
            line,
            size,
            pixels,
            mono,
        };
        self.sizes.entry(size).or_default().insert(sequence.clone(), picture);
    }

    /// What a variant draws: its picture size scaled up to its drawing area.
    pub fn scaled(&self, size: Option<usize>, draw: usize) -> BTreeMap<Sequence, Picture> {
        let pictures = size.and_then(|s| self.sizes.get(&s));
        pictures.into_iter().flatten().map(|(k, p)| (k.clone(), p.scaled(draw / p.size))).collect()
    }
}

/// The emoji a list of code points names.
fn sequence(code_points: &[u32]) -> Result<Sequence, String> {
    let mut sequence = Vec::new();
    for (i, &c) in code_points.iter().enumerate() {
        let keycap = matches!(c, 0x23 | 0x2A | 0x30..=0x39);
        if char::from_u32(c).is_none() {
            return Err(format!("U+{c:04X} is not a character"));
        }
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
            return Err(format!("U+{c:04X} alone is text; its emoji is the keycap, like `u+{c:04x}, u+fe0f, u+20e3`"));
        }
    }
    Ok(sequence)
}

/// The picture a bitmap label stands for: its size, and whether it is the monochrome one.
pub type Label = (usize, bool);

/// A label without its `:`: YAFF character elements (`u+1f600`, `'😀'`) separated by commas,
/// then `@7x7` or `@14x14` for a bitmap, with `.mono` after it for the monochrome one.
pub fn parse_label(label: &str) -> Result<(Sequence, Option<Label>), String> {
    let mut code_points = Vec::new();
    let mut rest = label;
    loop {
        rest = rest.trim_start();
        if let Some(quoted) = rest.strip_prefix('\'') {
            let end = quoted.find('\'').filter(|&e| e > 0).ok_or("a quoted label needs characters and a closing `'`")?;
            code_points.extend(quoted[..end].chars().map(u32::from));
            rest = &quoted[end + 1..];
        } else {
            let hex = rest.strip_prefix("u+").or_else(|| rest.strip_prefix("U+"));
            let hex = hex.ok_or_else(|| format!("`{label}` is not a character label like `u+1f600` or `'😀'`"))?;
            let end = hex.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(hex.len());
            let c = u32::from_str_radix(&hex[..end], 16).map_err(|_| format!("`{label}` needs hex digits after `u+`"))?;
            code_points.push(c);
            rest = &hex[end..];
        }
        rest = rest.trim_start();
        match rest.strip_prefix(',') {
            Some(after) => rest = after,
            None => break,
        }
    }
    let size = match rest.strip_prefix('@') {
        _ if rest.is_empty() => None,
        Some(text) => {
            let (size, mono) = text.strip_suffix(".mono").map_or((text, false), |size| (size, true));
            let size = SIZES.into_iter().find(|&s| size == size_name(s));
            Some((
                size.ok_or_else(|| format!("`@{text}` is not a picture size: use `@14x14` or `@7x7`, with `.mono` for monochrome"))?,
                mono,
            ))
        }
        None => return Err(format!("unexpected `{rest}` in the label `{label}`")),
    };
    Ok((sequence(&code_points)?, size))
}

pub fn size_name(size: usize) -> String {
    format!("{size}x{size}")
}

/// A line that is neither blank nor a comment, with its number and its indent.
struct Line<'a> {
    number: usize,
    indent: &'a str,
    text: &'a str,
    /// a blank line comes before it
    parted: bool,
}

fn lines(text: &str) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let mut parted = false;
    for (index, raw) in text.strip_prefix('\u{feff}').unwrap_or(text).lines().enumerate() {
        let body = raw.trim();
        if body.is_empty() {
            parted = true;
        } else if !raw.starts_with('#') {
            let indent = &raw[..raw.len() - raw.trim_start().len()];
            out.push(Line {
                number: index + 1,
                indent,
                text: body,
                parted,
            });
            parted = false;
        }
    }
    out
}

/// What one label stands for.
enum Drawing {
    Shapes {
        canvas: (f64, f64),
        shapes: Vec<Shape>,
        /// monochrome inks the colour of the first shape and cuts the others out
        knockout: bool,
    },
    Bitmap(Vec<Option<[u8; 3]>>),
    Mono(Bitmap),
}

struct Entry {
    sequence: Sequence,
    size: Option<Label>,
    line: usize,
    drawing: std::rc::Rc<Drawing>,
}

#[derive(Default)]
struct Header {
    palette: BTreeMap<char, [u8; 3]>,
    canvas: Option<(f64, f64)>,
}

impl Header {
    fn colour(&self, letter: char) -> Result<[u8; 3], String> {
        self.palette.get(&letter).copied().ok_or_else(|| format!("no colour `{letter}` in color.palette"))
    }
}

/// Whether `v` has at most 3 decimals: the rasteriser compares coordinates in thousandths.
fn thousandths(v: f64) -> bool {
    (v * 1000.0 - (v * 1000.0).round()).abs() < 1e-6
}

/// One `colour fill|line path|ellipse ...` line.
fn shape(header: &Header, canvas: (f64, f64), number: usize, text: &str) -> Result<Shape, String> {
    let form = "a shape is `COLOUR fill|line path d=\"...\"` or `COLOUR fill|line ellipse cx= cy= rx= ry=`";
    let (letter, rest) = text.split_once(char::is_whitespace).ok_or(form)?;
    let mut chars = letter.chars();
    let letter = chars.next().filter(|_| chars.next().is_none()).ok_or(form)?;
    let colour = header.colour(letter)?;
    let (paint, rest) = rest.trim_start().split_once(char::is_whitespace).ok_or(form)?;
    let fill = match paint {
        "fill" => true,
        "line" => false,
        _ => return Err(form.into()),
    };
    let (width, height) = canvas;
    let mut point = |x: f64, y: f64| -> Result<Point, String> {
        if !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y) {
            return Err(format!("point ({x}, {y}) is outside the {width}x{height} canvas"));
        }
        if !thousandths(x) || !thousandths(y) {
            return Err(format!("point ({x}, {y}) has more than 3 decimals"));
        }
        Ok((x, y))
    };
    let rest = rest.trim_start();
    let geometry = if let Some(attrs) = rest.strip_prefix("path ") {
        let runs = source::path(attrs, &mut point)?;
        if let Some(lone) = runs.iter().find(|r| r.len() < 2) {
            return Err(format!("`M{} {}` draws nothing", lone[0].0, lone[0].1));
        }
        Geometry::Path(runs)
    } else if let Some(attrs) = rest.strip_prefix("ellipse ") {
        let (a, b) = source::ellipse(attrs, &mut point)?;
        Geometry::Ellipse(a, b)
    } else {
        return Err(form.into());
    };
    Ok(Shape {
        colour,
        fill,
        geometry,
        line: number,
    })
}

/// The glyph under the labels, starting at `lines[*at]`.
fn drawing(file: &str, header: &Header, lines: &[Line], at: &mut usize, size: Option<Label>, label: usize) -> Result<Drawing, Diag> {
    let err = |line: usize, m: String| Diag::error(file, line, m);
    let indent = match lines.get(*at) {
        Some(l) if !l.indent.is_empty() => l.indent,
        _ => return Err(err(label, "label without a glyph".into())),
    };
    let mut rows: Vec<&Line> = Vec::new();
    while let Some(line) = lines
        .get(*at)
        .filter(|l| !l.indent.is_empty() && (rows.is_empty() || !l.parted && !l.text.starts_with("color.")))
    {
        if line.indent != indent {
            return Err(err(line.number, "the lines of one glyph need the same indent".into()));
        }
        rows.push(line);
        *at += 1;
    }
    let empty = rows.len() == 1 && rows[0].text == "-";
    match size {
        Some((size, mono)) => {
            let at_size = if mono { format!("{}.mono", size_name(size)) } else { size_name(size) };
            if let Some(extra) = lines.get(*at).filter(|l| !l.indent.is_empty()) {
                return Err(err(extra.number, format!("a `@{at_size}` glyph is its bitmap alone, without properties")));
            }
            if rows.len() != size {
                return Err(err(label, format!("a `@{at_size}` bitmap has {size} rows, this one {}", rows.len())));
            }
            let mut pixels = Vec::new();
            for row in rows {
                let length = row.text.chars().count();
                if length != size {
                    return Err(err(row.number, format!("this row is {length} long, a `@{at_size}` row is {size}")));
                }
                for c in row.text.chars() {
                    pixels.push(match c {
                        '.' => None,
                        '@' if mono => Some([0; 3]),
                        _ if mono => return Err(err(row.number, format!("a `@{at_size}` bitmap is made of `@` and `.`, got `{c}`"))),
                        _ => Some(header.colour(c).map_err(|m| err(row.number, m))?),
                    });
                }
            }
            if pixels.iter().all(Option::is_none) {
                return Err(err(label, "every pixel is transparent".into()));
            }
            if !mono {
                return Ok(Drawing::Bitmap(pixels));
            }
            let mut bitmap = Bitmap::new(size, size);
            for (i, _) in pixels.iter().enumerate().filter(|p| p.1.is_some()) {
                bitmap.set(i % size, i / size);
            }
            Ok(Drawing::Mono(bitmap))
        }
        None => {
            if !empty {
                let message = "a bitmap needs its size in the label (`@14x14` or `@7x7`); shapes go under the empty glyph `-`";
                return Err(err(rows[0].number, message.into()));
            }
            let (mut knockout, mut shapes, mut after) = (None, None, label);
            while let Some(property) = lines.get(*at).filter(|l| l.indent == indent && l.text.starts_with("color.")) {
                if !property.parted && *at > 0 && lines[*at - 1].text == "-" {
                    return Err(err(property.number, "a blank line parts the glyph from its properties".into()));
                }
                *at += 1;
                after = property.number;
                match property.text.split_once(':').map(|(k, v)| (k, v.trim())) {
                    Some(("color.mono", "knockout")) if knockout.is_none() => knockout = Some(property.number),
                    Some(("color.shapes", "")) if shapes.is_none() => shapes = Some(shape_lines(file, header, lines, at, property)?),
                    _ => return Err(err(property.number, "a glyph takes `color.shapes:` once, and may take `color.mono: knockout` once".into())),
                }
            }
            let Some((canvas, shapes)) = shapes else {
                let line = lines.get(*at).filter(|l| !l.indent.is_empty()).map_or(after, |l| l.number);
                return Err(err(line, "expected a blank line and `color.shapes:` after `-`".into()));
            };
            if let Some(line) = knockout.filter(|_| !shapes[0].fill) {
                return Err(err(line, "`knockout` inks the colour of the first shape, which has to be a `fill`".into()));
            }
            Ok(Drawing::Shapes {
                canvas,
                shapes,
                knockout: knockout.is_some(),
            })
        }
    }
}

/// The shape lines under `color.shapes:`, starting at `lines[*at]`, and the canvas they are on.
fn shape_lines(file: &str, header: &Header, lines: &[Line], at: &mut usize, property: &Line) -> Result<((f64, f64), Vec<Shape>), Diag> {
    let err = |line: usize, m: String| Diag::error(file, line, m);
    let canvas = header
        .canvas
        .ok_or_else(|| err(property.number, "shapes need `color.canvas: WIDTH HEIGHT` at the top of the file".into()))?;
    let mut shapes = Vec::new();
    let mut inner = None;
    while let Some(line) = lines.get(*at).filter(|l| !l.indent.is_empty()) {
        if line.indent == property.indent && line.text.starts_with("color.") {
            break;
        }
        let deeper = line.indent.len() > property.indent.len() && line.indent.starts_with(property.indent);
        if !deeper || *inner.get_or_insert(line.indent) != line.indent {
            return Err(err(line.number, "shapes are indented alike, further than `color.shapes:`".into()));
        }
        if line.text.starts_with('#') {
            return Err(err(line.number, "a comment starts in the first column".into()));
        }
        shapes.push(shape(header, canvas, line.number, line.text).map_err(|m| err(line.number, m))?);
        *at += 1;
    }
    if shapes.is_empty() {
        return Err(err(property.number, "no shapes under `color.shapes:`".into()));
    }
    Ok((canvas, shapes))
}

/// Reads the `color.` property starting at `lines[*at]` into `header`.
fn property(file: &str, header: &mut Header, lines: &[Line], at: &mut usize) -> Result<(), Diag> {
    let first = &lines[*at];
    let err = |line: usize, m: String| Diag::error(file, line, m);
    let (key, inline) = first.text.split_once(':').expect("checked by the caller");
    *at += 1;
    let mut values: Vec<(usize, &str)> = Vec::new();
    match inline.trim() {
        "" => {
            while let Some(line) = lines.get(*at).filter(|l| !l.indent.is_empty()) {
                values.push((line.number, line.text));
                *at += 1;
            }
        }
        value => values.push((first.number, value)),
    }
    match key.trim_end() {
        "color.palette" => {
            for (number, value) in values {
                let parsed = value.split_once(char::is_whitespace).and_then(|(letter, hex)| {
                    let mut chars = letter.chars();
                    let letter = chars.next().filter(|c| chars.next().is_none() && c.is_ascii_alphanumeric())?;
                    let hex = hex.trim().strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
                    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
                    Some((letter, [r, g, b]))
                });
                let (letter, colour) = parsed.ok_or_else(|| err(number, format!("a colour is a letter or digit and `#rrggbb`, got `{value}`")))?;
                if header.palette.insert(letter, colour).is_some() {
                    return Err(err(number, format!("colour `{letter}` is defined twice")));
                }
            }
        }
        "color.canvas" => {
            if header.canvas.is_some() {
                return Err(err(first.number, "color.canvas is declared twice".into()));
            }
            let words: Vec<&str> = values.iter().flat_map(|v| v.1.split_whitespace()).collect();
            // bounded so that thousandths of a coordinate stay small
            let side = |w: &str| w.parse::<f64>().ok().filter(|&v| (1.0..=1000.0).contains(&v) && thousandths(v));
            let sides: Option<Vec<f64>> = words.iter().map(|w| side(w)).collect();
            match sides.as_deref() {
                Some(&[w, h]) => header.canvas = Some((w, h)),
                _ => {
                    return Err(err(
                        first.number,
                        "color.canvas is `WIDTH HEIGHT`, two numbers from 1 to 1000 with at most 3 decimals".into(),
                    ))
                }
            }
        }
        other => return Err(err(first.number, format!("unknown property `{other}` (color.palette, color.canvas)"))),
    }
    Ok(())
}

/// The labelled glyphs of one file.
fn parse(file: &str, text: &str) -> Result<Vec<Entry>, Diag> {
    let err = |line: usize, m: String| Diag::error(file, line, m);
    let lines = lines(text);
    let mut header = Header::default();
    let mut entries: Vec<Entry> = Vec::new();
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        if !line.indent.is_empty() {
            return Err(err(line.number, "indented line without a label".into()));
        }
        if line.text.starts_with("color.") && line.text.contains(':') {
            if !entries.is_empty() {
                return Err(err(line.number, "file properties come before the first glyph".into()));
            }
            property(file, &mut header, &lines, &mut at)?;
            continue;
        }
        // YAFF lets several labels stand over one glyph
        let mut labels = Vec::new();
        while let Some(line) = lines.get(at).filter(|l| l.indent.is_empty()) {
            let label = line
                .text
                .strip_suffix(':')
                .ok_or_else(|| err(line.number, format!("expected a label ending in `:`, got `{}`", line.text)))?;
            let (sequence, size) = parse_label(label).map_err(|m| err(line.number, m))?;
            labels.push((sequence, size, line.number));
            at += 1;
        }
        let (size, first) = (labels[0].1, labels[0].2);
        if let Some(other) = labels.iter().find(|l| l.1 != size) {
            return Err(err(other.2, "labels over one glyph name the same size".into()));
        }
        let drawing = std::rc::Rc::new(drawing(file, &header, &lines, &mut at, size, first)?);
        entries.extend(labels.into_iter().map(|(sequence, size, line)| Entry {
            sequence,
            size,
            line,
            drawing: drawing.clone(),
        }));
    }
    Ok(entries)
}

/// Every picture the entries give, a warning for each shape a size does not show, and an error for
/// a monochrome bitmap without a colour picture to go with.
fn draw(entries: BTreeMap<(Sequence, Option<Label>), (String, Entry)>) -> (Emoji, Vec<Diag>) {
    let mut emoji = Emoji::default();
    let mut diags = Vec::new();
    // several labels may share one glyph; it is warned about once
    let mut warned = HashSet::new();
    // shapes first (no size sorts first), then the bitmaps over them, colour before monochrome
    for ((sequence, size), (file, entry)) in &entries {
        match (&*entry.drawing, *size) {
            (Drawing::Bitmap(pixels), Some((size, _))) => {
                // shapes, where there are some, still give the monochrome picture
                let drawn = emoji.sizes.get(&size).and_then(|p| p.get(sequence));
                let mono = drawn.map_or_else(|| raster::outline_of(pixels, size), |p| p.mono.clone());
                emoji.put(sequence, file, entry.line, size, pixels.clone(), mono);
            }
            (Drawing::Mono(mono), Some((size, _))) => match emoji.sizes.get_mut(&size).and_then(|p| p.get_mut(sequence)) {
                Some(picture) => picture.mono = mono.clone(),
                None => {
                    let size = size_name(size);
                    let message = format!("a `@{size}.mono` bitmap goes with a colour picture: draw shapes or a `@{size}` bitmap too");
                    diags.push(Diag::error(file, entry.line, message));
                }
            },
            (Drawing::Shapes { canvas, shapes, knockout }, _) => {
                let visible = [raster::shown(*canvas, shapes), raster::shown_mono(*canvas, shapes, *knockout)];
                for size in SIZES {
                    let (pixels, hidden) = raster::render(*canvas, shapes, size);
                    let (mono, hidden_mono) = raster::render_mono(*canvas, shapes, *knockout, size);
                    let empty = mono.rows.iter().all(|&r| r == 0);
                    emoji.put(sequence, file, entry.line, size, pixels, mono);
                    for (mono, hidden) in [(false, hidden), (true, hidden_mono)] {
                        if entries.contains_key(&(sequence.clone(), Some((size, mono)))) {
                            continue;
                        }
                        let at_size = size_name(size) + if mono { ".mono" } else { "" };
                        let name = if mono { format!("the monochrome {}", size_name(size)) } else { size_name(size) };
                        if mono && empty && warned.insert((file.clone(), entry.line, size, mono)) {
                            diags.push(Diag::warning(file, entry.line, format!("{name} picture is empty; draw a `@{at_size}` bitmap")));
                        }
                        for i in hidden.into_iter().filter(|i| visible[usize::from(mono)].contains(i)) {
                            let line = shapes[i].line;
                            if warned.insert((file.clone(), line, size, mono)) {
                                let message = format!("this shape does not show at {name}; change it or draw a `@{at_size}` bitmap");
                                diags.push(Diag::warning(file, line, message));
                            }
                        }
                    }
                }
            }
            (Drawing::Bitmap(_) | Drawing::Mono(_), None) => unreachable!("a bitmap has a size"),
        }
    }
    (emoji, diags)
}

/// Reads `project/emoji`, which a project need not have. `prefix` is prepended to file names.
pub fn load(project: &Path, prefix: &str) -> (Emoji, Vec<Diag>) {
    let root = project.join("emoji");
    if !root.exists() {
        return (Emoji::default(), Vec::new());
    }
    let at = format!("{prefix}emoji");
    let listed = std::fs::read_dir(&root).and_then(|entries| entries.map(|e| Ok(e?.path())).collect::<std::io::Result<Vec<_>>>());
    let mut paths = match listed {
        Ok(paths) => paths,
        Err(e) => return (Emoji::default(), vec![Diag::error(&at, 1, e.to_string())]),
    };
    paths.sort();
    let mut diags = Vec::new();
    let mut entries: BTreeMap<(Sequence, Option<Label>), (String, Entry)> = BTreeMap::new();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let file = format!("{at}/{name}");
        if !name.ends_with(".yaff") {
            diags.push(Diag::error(&file, 1, "only `.yaff` files belong in emoji/"));
            continue;
        }
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| Diag::error(&file, 1, e.to_string()))
            .and_then(|text| parse(&file, &text));
        match parsed {
            Ok(list) => {
                for entry in list {
                    let line = entry.line;
                    if let Some((first, old)) = entries.insert((entry.sequence.clone(), entry.size), (file.clone(), entry)) {
                        diags.push(Diag::error(&file, line, format!("is the same emoji as {first}:{}", old.line)));
                    }
                }
            }
            Err(d) => diags.push(d),
        }
    }
    if !diags.is_empty() {
        return (Emoji::default(), diags);
    }
    let (emoji, mut diags) = draw(entries);
    if diags.iter().any(|d| !d.warning) {
        return (Emoji::default(), diags);
    }
    diags.extend(notices(&emoji));
    (emoji, diags)
}

/// What is drawn in one size only.
fn notices(emoji: &Emoji) -> Vec<Diag> {
    let mut diags = Vec::new();
    for (&size, pictures) in &emoji.sizes {
        for (sequence, picture) in pictures {
            for other in SIZES.into_iter().filter(|&s| s != size) {
                if !emoji.sizes.get(&other).is_some_and(|p| p.contains_key(sequence)) {
                    let other = size_name(other);
                    let message = format!("no {other} picture of this emoji: variants that draw {other} leave it out");
                    diags.push(Diag::warning(&picture.file, picture.line, message));
                }
            }
        }
    }
    diags
}
