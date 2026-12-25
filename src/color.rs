//! The colour emoji part of a font: extra glyphs, COLR v0 with CPAL, SVG, ligatures and the code
//! points that reach them.
//!
//! Colours are stacked with each layer also filling what the layers above it cover, so that two
//! colours never merely touch and no renderer can show a seam between them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use crate::emoji::{invisible, lacking, text_default, text_on_request, Picture, Sequence, VS15, VS16};
use crate::engine::Bitmap;
use crate::gsub::Ligatures;
use crate::ttf::{contours, u16be, u32be, words};

/// glyph ids are 16 bits and `maxp` counts them in 16
const MAX_GLYPHS: usize = 0xFFFF;

#[derive(Default)]
pub struct Color {
    /// appended after the glyphs of the text
    pub glyphs: Vec<Bitmap>,
    pub cmap: BTreeMap<u32, u16>,
    /// spelled out sequences, for the `ccmp` feature of `GSUB`
    pub ligatures: Ligatures,
    /// `COLR`, `CPAL`, `SVG `, empty without emoji
    pub tables: Vec<(&'static [u8; 4], Vec<u8>)>,
    /// cmap format 14, empty without a variation sequence
    pub variations: Vec<u8>,
    pub longest_ligature: usize,
    /// glyphs of characters that are never seen: they take no width
    pub zero_width: BTreeSet<u16>,
}

struct Glyphs {
    first: usize,
    list: Vec<Bitmap>,
}

impl Glyphs {
    fn push(&mut self, bitmap: Bitmap) -> Result<u16, String> {
        let id = self.first + self.list.len();
        if id >= MAX_GLYPHS {
            return Err(format!("the emoji need more than the {MAX_GLYPHS} glyphs a font can hold"));
        }
        self.list.push(bitmap);
        Ok(id as u16)
    }
}

fn mask(picture: &Picture, wanted: impl Fn([u8; 3]) -> bool) -> Bitmap {
    let mut bitmap = Bitmap::new(picture.size, picture.size);
    for y in 0..picture.size {
        for x in 0..picture.size {
            if picture.get(x, y).is_some_and(&wanted) {
                bitmap.set(x, y);
            }
        }
    }
    bitmap
}

/// Colours bottom layer first (the most used one), each with the pixels it fills.
fn layers(picture: &Picture) -> Vec<([u8; 3], Bitmap)> {
    let mut count: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    for &colour in picture.pixels.iter().flatten() {
        *count.entry(colour).or_default() += 1;
    }
    let mut order: Vec<[u8; 3]> = count.keys().copied().collect();
    order.sort_by_key(|c| (std::cmp::Reverse(count[c]), *c));
    (0..order.len()).map(|i| (order[i], mask(picture, |c| order[i..].contains(&c)))).collect()
}

fn svg_document(glyph: u16, layers: &[([u8; 3], Bitmap)], unit: i32) -> String {
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\"><g id=\"glyph{glyph}\">");
    for (colour, bitmap) in layers {
        let [r, g, b] = colour;
        write!(out, "<path fill=\"#{r:02x}{g:02x}{b:02x}\" d=\"").unwrap();
        for contour in contours(bitmap) {
            for (i, (x, y)) in contour.into_iter().enumerate() {
                // SVG glyphs have the baseline at y = 0 and y pointing down
                let command = if i == 0 { 'M' } else { 'L' };
                write!(out, "{command}{} {}", x * unit, -y * unit).unwrap();
            }
            out.push('Z');
        }
        out.push_str("\"/>");
    }
    out.push_str("</g></svg>");
    out
}

/// The glyph strings that spell a sequence: where a character is text by default, U+FE0F may follow
/// it, either as its own glyph or already taken into the colour glyph by the cmap.
fn spellings(sequence: &[u32], cmap: &BTreeMap<u32, u16>, presented: &BTreeMap<u32, u16>) -> Vec<Vec<u16>> {
    sequence.iter().fold(vec![Vec::new()], |heads, c| {
        let mut options = vec![vec![cmap[c]]];
        if text_default(*c) {
            options.push(vec![cmap[c], cmap[&VS16]]);
            options.extend(presented.get(c).map(|&g| vec![g]));
        }
        heads.iter().flat_map(|head| options.iter().map(|o| [head.as_slice(), o].concat())).collect()
    })
}

/// Lays out the glyphs for `pictures`, the first of them taking id `first`. `text` is the cmap of
/// the glyphs before them, which stay what their characters show as text.
pub fn build(pictures: &BTreeMap<Sequence, Picture>, text: &BTreeMap<u32, u16>, draw: (usize, usize), missing: &Bitmap, unit: i32, first: usize) -> Result<Color, String> {
    let pictures: BTreeMap<&Sequence, &Picture> = pictures.iter().filter(|p| lacking(p.0, pictures, |c| text.contains_key(&c)).is_empty()).collect();
    if pictures.is_empty() {
        return Ok(Color::default());
    }
    let blank = Bitmap::new(draw.0, draw.1);
    let mut glyphs = Glyphs { first, list: Vec::new() };
    let mut cmap = BTreeMap::new();
    // glyph to the picture it shows in colour
    let mut coloured: Vec<(u16, &Picture)> = Vec::new();
    // text-default character to its colour glyph
    let mut presented = BTreeMap::new();
    let (mut as_text, mut as_emoji) = (BTreeSet::new(), BTreeMap::new());
    // emoji-default character to the monochrome glyph U+FE0E asks for
    let mut as_mono: BTreeMap<u32, u16> = BTreeMap::new();

    let characters: BTreeSet<u32> = pictures.keys().copied().flatten().copied().chain([VS16]).collect();
    let mut zero_width = BTreeSet::new();
    for &c in &characters {
        let Some(&picture) = pictures.get(&vec![c]) else {
            let glyph = match text.get(&c) {
                Some(&glyph) => glyph,
                None if invisible(c) => {
                    let glyph = glyphs.push(blank.clone())?;
                    zero_width.insert(glyph);
                    glyph
                }
                // only a regional indicator gets here, see `lacking`
                None => glyphs.push(missing.clone())?,
            };
            cmap.insert(c, glyph);
            continue;
        };
        // the outline of a colour glyph is what shows where the colour tables are not read
        if text_default(c) {
            let mono = match text.get(&c) {
                Some(&glyph) => glyph,
                None => glyphs.push(picture.mono.clone())?,
            };
            cmap.insert(c, mono);
            let colour = glyphs.push(picture.mono.clone())?;
            coloured.push((colour, picture));
            presented.insert(c, colour);
            as_text.insert(c);
            as_emoji.insert(c, Some(colour));
        } else {
            let colour = glyphs.push(picture.mono.clone())?;
            cmap.insert(c, colour);
            coloured.push((colour, picture));
            as_emoji.insert(c, None);
            if text_on_request(c) {
                let mono = match text.get(&c) {
                    Some(&glyph) => glyph,
                    None => glyphs.push(picture.mono.clone())?,
                };
                as_mono.insert(c, mono);
            }
        }
    }
    if !as_mono.is_empty() {
        let selector = glyphs.push(blank.clone())?;
        zero_width.insert(selector);
        cmap.insert(VS15, selector);
    }

    // first glyph to (the rest, the ligature), longest first
    let mut ligatures = Ligatures::new();
    let mut longest = 0;
    for (&sequence, &picture) in pictures.iter().filter(|(s, _)| s.len() > 1) {
        let glyph = glyphs.push(picture.mono.clone())?;
        coloured.push((glyph, picture));
        for spelling in spellings(sequence, &cmap, &presented) {
            longest = longest.max(spelling.len());
            ligatures.entry(spelling[0]).or_default().push((spelling[1..].to_vec(), glyph));
        }
    }
    // CoreText does not take every pair from cmap 14 (not U+00A9 U+FE0F), so it is a ligature too
    for (c, &colour) in &presented {
        longest = longest.max(2);
        ligatures.entry(cmap[c]).or_default().push((vec![cmap[&VS16]], colour));
    }
    for (c, &mono) in &as_mono {
        longest = longest.max(2);
        ligatures.entry(cmap[c]).or_default().push((vec![cmap[&VS15]], mono));
    }
    for set in ligatures.values_mut() {
        set.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    }

    // layer glyphs come last, so the ids above do not depend on the colours
    coloured.sort_by_key(|c| c.0);
    let mut shapes: HashMap<Vec<u32>, u16> = HashMap::new();
    let mut palette: BTreeMap<[u8; 3], u16> = coloured.iter().flat_map(|c| c.1.pixels.iter().flatten()).map(|&c| (c, 0)).collect();
    if palette.len() > 0xFFFF {
        return Err(format!("{} colours do not fit a palette", palette.len()));
    }
    for (i, index) in palette.values_mut().enumerate() {
        *index = i as u16;
    }
    let (mut bases, mut records, mut documents) = (Vec::new(), Vec::new(), Vec::new());
    let mut layer_count = 0usize;
    for &(glyph, picture) in &coloured {
        let layers = layers(picture);
        words(&mut bases, &[glyph as i32, layer_count as i32, layers.len() as i32]);
        for (colour, bitmap) in &layers {
            let layer = match shapes.get(&bitmap.rows) {
                Some(&id) => id,
                None => {
                    let id = glyphs.push(bitmap.clone())?;
                    shapes.insert(bitmap.rows.clone(), id);
                    id
                }
            };
            words(&mut records, &[layer as i32, palette[colour] as i32]);
        }
        layer_count += layers.len();
        if layer_count > 0xFFFF {
            return Err("the emoji need more than the 65535 colour layers COLR can hold".into());
        }
        documents.push((glyph, svg_document(glyph, &layers, unit)));
    }

    let mut colr = Vec::new();
    words(&mut colr, &[0, coloured.len() as i32]);
    u32be(&mut colr, 14);
    u32be(&mut colr, 14 + bases.len() as u32);
    u16be(&mut colr, layer_count as u16);
    colr.extend(bases);
    colr.extend(records);

    let mut cpal = Vec::new();
    words(&mut cpal, &[0, palette.len() as i32, 1, palette.len() as i32]);
    u32be(&mut cpal, 14);
    u16be(&mut cpal, 0);
    cpal.extend(palette.keys().flat_map(|&[r, g, b]| [b, g, r, 255]));

    let mut svg = Vec::new();
    u16be(&mut svg, 0);
    u32be(&mut svg, 10);
    u32be(&mut svg, 0);
    u16be(&mut svg, documents.len() as u16);
    let mut offset = 2 + 12 * documents.len();
    for (glyph, document) in &documents {
        words(&mut svg, &[*glyph as i32, *glyph as i32]);
        u32be(&mut svg, offset as u32);
        u32be(&mut svg, document.len() as u32);
        offset += document.len();
    }
    svg.extend(documents.iter().flat_map(|d| d.1.bytes()));

    let tables = vec![(b"COLR", colr), (b"CPAL", cpal), (b"SVG ", svg)];

    Ok(Color {
        variations: variations(&as_text, &as_mono, &as_emoji),
        glyphs: glyphs.list,
        cmap,
        ligatures,
        tables,
        longest_ligature: longest,
        zero_width,
    })
}

fn u24be(out: &mut Vec<u8>, v: u32) {
    out.extend(&v.to_be_bytes()[1..]);
}

/// cmap format 14. Before U+FE0E `as_text` characters keep their cmap glyph and `as_mono` ones
/// take the given one. Before U+FE0F a character takes the given glyph, or keeps its cmap one.
fn variations(as_text: &BTreeSet<u32>, as_mono: &BTreeMap<u32, u16>, as_emoji: &BTreeMap<u32, Option<u16>>) -> Vec<u8> {
    let defaults = |list: Vec<u32>| {
        let mut out = Vec::new();
        u32be(&mut out, list.len() as u32);
        for c in list {
            u24be(&mut out, c);
            out.push(0); // one code point per range
        }
        out
    };
    let mapped = |list: Vec<(u32, u16)>| {
        let mut out = Vec::new();
        if !list.is_empty() {
            u32be(&mut out, list.len() as u32);
            for (c, glyph) in list {
                u24be(&mut out, c);
                u16be(&mut out, glyph);
            }
        }
        out
    };
    let others = mapped(as_emoji.iter().filter_map(|(&c, g)| Some((c, (*g)?))).collect());
    let monochrome = mapped(as_mono.iter().map(|(&c, &g)| (c, g)).collect());
    let kept: Vec<u32> = as_emoji.iter().filter(|e| e.1.is_none()).map(|e| *e.0).collect();
    let text = if as_text.is_empty() { Vec::new() } else { defaults(as_text.iter().copied().collect()) };
    let emoji = if kept.is_empty() { Vec::new() } else { defaults(kept) };
    let selectors: Vec<(u32, Vec<u8>, Vec<u8>)> = [(VS15, text, monochrome), (VS16, emoji, others)]
        .into_iter()
        .filter(|s| !s.1.is_empty() || !s.2.is_empty())
        .collect();
    if selectors.is_empty() {
        return Vec::new();
    }
    let header = 10 + 11 * selectors.len();
    let (mut records, mut data) = (Vec::new(), Vec::<u8>::new());
    for (selector, default, mapped) in &selectors {
        u24be(&mut records, *selector);
        for table in [default, mapped] {
            u32be(&mut records, if table.is_empty() { 0 } else { (header + data.len()) as u32 });
            data.extend(table);
        }
    }
    let mut out = Vec::new();
    u16be(&mut out, 14);
    u32be(&mut out, (header + data.len()) as u32);
    u32be(&mut out, selectors.len() as u32);
    out.extend(records);
    out.extend(data);
    out
}
