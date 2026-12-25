//! A minimal TrueType writer: one simple glyph per syllable, pixel outlines, fixed timestamps.
//! Colour emoji come from [`crate::color`].

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::color;
use crate::emoji::{Picture, Sequence};
use crate::engine::Bitmap;
use crate::typeset::Font;

type Point = (i32, i32);

pub(crate) fn u16be(out: &mut Vec<u8>, v: u16) {
    out.extend(v.to_be_bytes());
}
fn i16be(out: &mut Vec<u8>, v: i16) {
    out.extend(v.to_be_bytes());
}
pub(crate) fn u32be(out: &mut Vec<u8>, v: u32) {
    out.extend(v.to_be_bytes());
}
pub(crate) fn words(out: &mut Vec<u8>, list: &[i32]) {
    for &v in list {
        u16be(out, v as u16);
    }
}

/// Outline of the union of filled pixels, in pixel units with y pointing up from the bottom row.
/// Outer contours run clockwise and holes counter-clockwise, as TrueType expects.
pub fn contours(bitmap: &Bitmap) -> Vec<Vec<Point>> {
    let (w, h) = (bitmap.width as i32, bitmap.height() as i32);
    let filled = |x: i32, y: i32| x >= 0 && x < w && y >= 0 && y < h && bitmap.get(x as usize, (h - 1 - y) as usize);
    // boundary edges with the filled pixel on their right
    let mut edges: Vec<(Point, Point)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if !filled(x, y) {
                continue;
            }
            let sides = [
                (filled(x - 1, y), ((x, y), (x, y + 1))),
                (filled(x, y + 1), ((x, y + 1), (x + 1, y + 1))),
                (filled(x + 1, y), ((x + 1, y + 1), (x + 1, y))),
                (filled(x, y - 1), ((x + 1, y), (x, y))),
            ];
            edges.extend(sides.into_iter().filter(|s| !s.0).map(|s| s.1));
        }
    }
    let mut from: HashMap<Point, Vec<Point>> = HashMap::new();
    for &(a, b) in &edges {
        from.entry(a).or_default().push(b);
    }
    let mut used: HashSet<(Point, Point)> = HashSet::new();
    let mut out = Vec::new();
    for &start in &edges {
        if used.contains(&start) {
            continue;
        }
        let mut path = Vec::new();
        let (mut a, mut b) = start;
        while used.insert((a, b)) {
            path.push(a);
            let heading = (b.0 - a.0, b.1 - a.1);
            // where two pixels touch at a corner, turn right so each keeps its own contour
            let right = (heading.1, -heading.0);
            let next = [right, heading, (-right.0, -right.1)]
                .into_iter()
                .map(|d| (b.0 + d.0, b.1 + d.1))
                .find(|n| from.get(&b).is_some_and(|list| list.contains(n)))
                .expect("a pixel boundary is closed");
            (a, b) = (b, next);
        }
        let n = path.len();
        let corners: Vec<Point> = (0..n)
            .filter(|&i| {
                let (p, q, r) = (path[(i + n - 1) % n], path[i], path[(i + 1) % n]);
                (q.0 - p.0, q.1 - p.1) != (r.0 - q.0, r.1 - q.1)
            })
            .map(|i| path[i])
            .collect();
        out.push(corners);
    }
    out
}

struct Outline {
    data: Vec<u8>,
    points: usize,
    contours: usize,
    x_min: i32,
    y_min: i32,
    x_max: i32,
    y_max: i32,
}

fn outline(bitmap: &Bitmap, unit: i32) -> Outline {
    let shapes: Vec<Vec<Point>> = contours(bitmap).into_iter().map(|c| c.into_iter().map(|p| (p.0 * unit, p.1 * unit)).collect()).collect();
    let all: Vec<Point> = shapes.iter().flatten().copied().collect();
    let mut g = Outline {
        data: Vec::new(),
        points: all.len(),
        contours: shapes.len(),
        x_min: 0,
        y_min: 0,
        x_max: 0,
        y_max: 0,
    };
    if all.is_empty() {
        return g;
    }
    g.x_min = all.iter().map(|p| p.0).min().unwrap();
    g.x_max = all.iter().map(|p| p.0).max().unwrap();
    g.y_min = all.iter().map(|p| p.1).min().unwrap();
    g.y_max = all.iter().map(|p| p.1).max().unwrap();
    let d = &mut g.data;
    i16be(d, shapes.len() as i16);
    words(d, &[g.x_min, g.y_min, g.x_max, g.y_max]);
    let mut end = 0;
    for shape in &shapes {
        end += shape.len();
        u16be(d, (end - 1) as u16);
    }
    u16be(d, 0); // no instructions
    let mut last = (0, 0);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for p in &all {
        let (dx, dy) = (p.0 - last.0, p.1 - last.1);
        // on-curve, plus "same as previous" for an unchanged coordinate
        d.push(1 | if dx == 0 { 0x10 } else { 0 } | if dy == 0 { 0x20 } else { 0 });
        if dx != 0 {
            i16be(&mut xs, dx as i16);
        }
        if dy != 0 {
            i16be(&mut ys, dy as i16);
        }
        last = *p;
    }
    d.extend(xs);
    d.extend(ys);
    while !d.len().is_multiple_of(4) {
        d.push(0);
    }
    g
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, c| {
        let mut word = [0; 4];
        word[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn notdef(draw: (usize, usize)) -> Bitmap {
    let mut b = Bitmap::new(draw.0, draw.1);
    for x in 0..draw.0 {
        b.set(x, 0);
        b.set(x, draw.1 - 1);
    }
    for y in 0..draw.1 {
        b.set(0, y);
        b.set(draw.0 - 1, y);
    }
    b
}

/// cmap format 4: runs of BMP characters whose glyphs follow each other, then the terminator.
fn format4(map: &BTreeMap<u32, u16>) -> Result<Vec<u8>, String> {
    // (first code, last code, delta from code to glyph)
    let mut segments: Vec<(u32, u32, i32)> = Vec::new();
    for (&code, &glyph) in map.range(..0xFFFF) {
        let delta = glyph as i32 - code as i32;
        match segments.last_mut() {
            Some(last) if last.1 + 1 == code && last.2 == delta => last.1 = code,
            _ => segments.push((code, code, delta)),
        }
    }
    segments.push((0xFFFF, 0xFFFF, 1));
    // 16 bytes and 8 a segment, counted in 16 bits
    let length = 16 + 8 * segments.len();
    if length > 0xFFFF {
        return Err(format!("the characters of the BMP make {} runs, more than cmap format 4 can hold", segments.len()));
    }
    let n = segments.len() as i32;
    let search = 2 << n.ilog2();
    let mut out = Vec::new();
    words(&mut out, &[4, length as i32, 0, 2 * n, search, n.ilog2() as i32, 2 * n - search]);
    words(&mut out, &segments.iter().map(|s| s.1 as i32).collect::<Vec<_>>());
    u16be(&mut out, 0);
    words(&mut out, &segments.iter().map(|s| s.0 as i32).collect::<Vec<_>>());
    words(&mut out, &segments.iter().map(|s| s.2).collect::<Vec<_>>());
    out.resize(out.len() + 2 * segments.len(), 0); // no glyph id array
    Ok(out)
}

/// cmap format 12: every character, those beyond the BMP included.
fn format12(map: &BTreeMap<u32, u16>) -> Vec<u8> {
    let mut groups: Vec<(u32, u32, u32)> = Vec::new();
    for (&code, &glyph) in map {
        match groups.last_mut() {
            Some(last) if last.1 + 1 == code && last.2 + (code - last.0) == glyph as u32 => last.1 = code,
            _ => groups.push((code, code, glyph as u32)),
        }
    }
    let mut out = Vec::new();
    words(&mut out, &[12, 0]);
    for v in [16 + 12 * groups.len(), 0, groups.len()] {
        u32be(&mut out, v as u32);
    }
    for (first, last, glyph) in groups {
        for v in [first, last, glyph] {
            u32be(&mut out, v);
        }
    }
    out
}

/// The encoding records, sorted by platform and encoding, then the subtables they point to.
fn cmap(map: &BTreeMap<u32, u16>, variations: Vec<u8>) -> Result<Vec<u8>, String> {
    // (platform and encoding records, subtable): format 4 serves both platforms
    let mut subtables = vec![(vec![(0, 3), (3, 1)], format4(map)?)];
    if !variations.is_empty() {
        subtables.push((vec![(0, 5)], variations));
    }
    if map.keys().any(|&c| c > 0xFFFF) {
        subtables.push((vec![(3, 10)], format12(map)));
    }
    let mut offset = 4 + 8 * subtables.iter().map(|s| s.0.len()).sum::<usize>();
    let mut records = Vec::new();
    for (encodings, data) in &subtables {
        records.extend(encodings.iter().map(|&e| (e, offset)));
        offset += data.len();
    }
    records.sort();
    let mut out = Vec::new();
    words(&mut out, &[0, records.len() as i32]);
    for ((platform, encoding), offset) in records {
        words(&mut out, &[platform, encoding]);
        u32be(&mut out, offset as u32);
    }
    out.extend(subtables.into_iter().flat_map(|s| s.1));
    Ok(out)
}

/// Serialises one variant. `emoji` are pictures the size of its drawing area. `timestamp` is in
/// seconds since 1904-01-01.
pub fn write(font: &Font, emoji: &BTreeMap<Sequence, Picture>, family: &str, timestamp: i64) -> Result<Vec<u8>, String> {
    let v = &font.variant;
    let unit = (1024 / v.cell.1) as i32;
    let upem = unit * v.cell.1 as i32;
    let advance = unit * v.cell.0 as i32;
    let ascent = unit * v.draw.1 as i32;
    let descent = upem - ascent;

    // .notdef, the syllables, an empty glyph for the space, then the emoji
    let space_id = font.glyphs.len() as u16 + 1;
    let mut map: BTreeMap<u32, u16> = font.glyphs.iter().zip(1..).map(|(g, id)| (g.char as u32, id)).collect();
    map.insert(0x20, space_id);
    let missing = notdef(v.draw);
    let color = color::build(emoji, &map, v.draw, &missing, unit, font.glyphs.len() + 2)?;
    map.extend(&color.cmap);
    let space = Bitmap::new(v.draw.0, v.draw.1);
    let outlines: Vec<Outline> = std::iter::once(&missing)
        .chain(font.glyphs.iter().map(|g| &g.bitmap))
        .chain([&space])
        .chain(&color.glyphs)
        .map(|b| outline(b, unit))
        .collect();
    let count = outlines.len() as u16;
    let inked = || outlines.iter().filter(|o| o.points > 0);
    let x_min = inked().map(|o| o.x_min).min().unwrap_or(0);
    let y_min = inked().map(|o| o.y_min).min().unwrap_or(0);
    let x_max = inked().map(|o| o.x_max).max().unwrap_or(0);
    let y_max = inked().map(|o| o.y_max).max().unwrap_or(0);
    let first = map.keys().next().map_or(0, |&c| c.min(0xFFFF) as i32);
    let last = map.keys().next_back().map_or(0, |&c| c.min(0xFFFF) as i32);
    let beyond_bmp = map.keys().any(|&c| c > 0xFFFF);

    let (mut glyf, mut loca, mut hmtx) = (Vec::new(), Vec::new(), Vec::new());
    for (id, o) in (0u16..).zip(&outlines) {
        u32be(&mut loca, glyf.len() as u32);
        glyf.extend(&o.data);
        let width = if color.zero_width.contains(&id) { 0 } else { advance };
        words(&mut hmtx, &[width, o.x_min]);
    }
    u32be(&mut loca, glyf.len() as u32);

    let mut head = Vec::new();
    u32be(&mut head, 0x0001_0000);
    u32be(&mut head, 0x0001_0000); // font revision
    u32be(&mut head, 0); // checksum adjustment, patched below
    u32be(&mut head, 0x5F0F_3CF5);
    words(&mut head, &[0x000B, upem]);
    head.extend(timestamp.to_be_bytes());
    head.extend(timestamp.to_be_bytes());
    words(&mut head, &[x_min, y_min, x_max, y_max, 0, v.cell.1 as i32, 2, 1, 0]);

    let mut hhea = Vec::new();
    u32be(&mut hhea, 0x0001_0000);
    let min_rsb = inked().map(|o| advance - o.x_max).min().unwrap_or(0);
    words(&mut hhea, &[ascent, -descent, 0, advance, x_min, min_rsb, x_max, 1, 0, 0, 0, 0, 0, 0, 0, count as i32]);

    let mut maxp = Vec::new();
    u32be(&mut maxp, 0x0001_0000);
    let max_points = outlines.iter().map(|o| o.points).max().unwrap_or(0) as i32;
    let max_contours = outlines.iter().map(|o| o.contours).max().unwrap_or(0) as i32;
    words(&mut maxp, &[count as i32, max_points, max_contours, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);

    let mut os2 = Vec::new();
    words(&mut os2, &[4, advance, 400, 5, 0]);
    let half = upem / 2;
    words(&mut os2, &[half, half, 0, descent, half, half, 0, ascent / 2, unit, ascent / 2, 0]);
    os2.extend([0; 10]); // panose
                         // Hangul Syllables, and Non-Plane 0
    for bits in [0u32, 1 << (56 - 32) | u32::from(beyond_bmp) << (57 - 32), 0, 0] {
        u32be(&mut os2, bits);
    }
    os2.extend(*b"BTKD");
    words(&mut os2, &[0x00C0, first, last, ascent, -descent, 0, ascent, descent]);
    u32be(&mut os2, 1 << 19); // code page 949
    u32be(&mut os2, 0);
    words(&mut os2, &[ascent / 2, ascent, 0, 0x20, color.longest_ligature as i32]);

    let style = "Regular";
    let postscript: String = family.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>() + "-" + style;
    let names = [
        (1, family.to_string()),
        (2, style.to_string()),
        (3, format!("{postscript};1.0")),
        (4, family.to_string()),
        (5, "Version 1.0".to_string()),
        (6, postscript),
    ];
    let mut name = Vec::new();
    words(&mut name, &[0, names.len() as i32, 6 + 12 * names.len() as i32]);
    let mut strings = Vec::new();
    for (id, value) in &names {
        let encoded: Vec<u8> = value.encode_utf16().flat_map(u16::to_be_bytes).collect();
        words(&mut name, &[3, 1, 0x409, *id, encoded.len() as i32, strings.len() as i32]);
        strings.extend(encoded);
    }
    name.extend(strings);

    let mut post = Vec::new();
    u32be(&mut post, 0x0003_0000);
    u32be(&mut post, 0);
    words(&mut post, &[-unit, unit]);
    u32be(&mut post, 1); // monospaced
    post.extend([0; 16]);

    let mut tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"OS/2", os2),
        (b"cmap", cmap(&map, color.variations)?),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", loca),
        (b"maxp", maxp),
        (b"name", name),
        (b"post", post),
    ];
    tables.extend(color.tables);
    // tables must be listed in tag order
    tables.sort_by_key(|t| t.0);
    let mut file = Vec::new();
    u32be(&mut file, 0x0001_0000);
    words(&mut file, &[tables.len() as i32, 128, 3, tables.len() as i32 * 16 - 128]);
    let mut offset = 12 + 16 * tables.len();
    let mut head_at = 0;
    for (tag, data) in &tables {
        file.extend(*tag);
        u32be(&mut file, checksum(data));
        u32be(&mut file, offset as u32);
        u32be(&mut file, data.len() as u32);
        if *tag == b"head" {
            head_at = offset;
        }
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        file.extend(data);
        file.resize(file.len().next_multiple_of(4), 0);
    }
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&file));
    file[head_at + 8..head_at + 12].copy_from_slice(&adjustment.to_be_bytes());
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Characters two apart, so that each is a segment of its own, before the terminator.
    fn scattered(count: u32) -> BTreeMap<u32, u16> {
        (0..count).map(|i| (2 * i, 1)).collect()
    }

    #[test]
    fn format4_past_its_16_bit_length_is_an_error() {
        let most = format4(&scattered(8188)).unwrap();
        assert_eq!(usize::from(u16::from_be_bytes([most[2], most[3]])), most.len());
        let error = format4(&scattered(8189)).unwrap_err();
        assert!(error.contains("8190 runs"), "{error}");
    }
}
