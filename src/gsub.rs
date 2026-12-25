//! The `GSUB` table, its substitutions for the emoji and the ASCII ligatures, and the `GDEF` carets
//! of the latter.

use std::collections::BTreeMap;

use crate::ttf::{u16be, u32be, words};

/// a ligature subtable is split before its 16-bit offsets run out
const SUBTABLE: usize = 0xF000;

/// First glyph to (the rest, the ligature), in the order they are to be tried.
pub type Ligatures = BTreeMap<u16, Vec<(Vec<u16>, u16)>>;

pub struct Lookup {
    pub kind: u16,
    pub subtables: Vec<Vec<u8>>,
    /// reached through extension subtables, so that it can outgrow 64 KiB
    pub extension: bool,
}

fn coverage(glyphs: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    words(&mut out, &[1, glyphs.len() as i32]);
    for &g in glyphs {
        u16be(&mut out, g);
    }
    out
}

/// SingleSubstFormat2, `pairs` sorted by the glyph replaced.
pub fn single(pairs: &BTreeMap<u16, u16>) -> Lookup {
    let mut out = Vec::new();
    words(&mut out, &[2, 6 + 2 * pairs.len() as i32, pairs.len() as i32]);
    for &to in pairs.values() {
        u16be(&mut out, to);
    }
    out.extend(coverage(&pairs.keys().copied().collect::<Vec<_>>()));
    Lookup {
        kind: 1,
        subtables: vec![out],
        extension: false,
    }
}

/// ChainContextSubstFormat3 around one input glyph or more: coverages before (nearest first), of the
/// input and after, then (input position, lookup) to apply.
pub fn chain(before: &[Vec<u16>], input: &[Vec<u16>], after: &[Vec<u16>], apply: &[(u16, u16)]) -> Vec<u8> {
    let header = 2 + 2 * 4 + 2 * (before.len() + input.len() + after.len()) + 4 * apply.len();
    let mut out = Vec::new();
    let mut tables = Vec::new();
    u16be(&mut out, 3);
    for list in [before, input, after] {
        u16be(&mut out, list.len() as u16);
        for glyphs in list {
            u16be(&mut out, (header + tables.len()) as u16);
            tables.extend(coverage(glyphs));
        }
    }
    u16be(&mut out, apply.len() as u16);
    for &(position, lookup) in apply {
        words(&mut out, &[position as i32, lookup as i32]);
    }
    out.extend(tables);
    out
}

fn ligature_set(set: &[(Vec<u16>, u16)]) -> Vec<u8> {
    let (mut head, mut body) = (Vec::new(), Vec::new());
    u16be(&mut head, set.len() as u16);
    for (rest, glyph) in set {
        u16be(&mut head, (2 + 2 * set.len() + body.len()) as u16);
        words(&mut body, &[*glyph as i32, rest.len() as i32 + 1]);
        for &g in rest {
            u16be(&mut body, g);
        }
    }
    head.extend(body);
    head
}

/// LigatureSubstFormat1 over some first glyphs.
fn subtable(sets: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let header = 6 + 2 * sets.len();
    let coverage_size = 4 + 2 * sets.len();
    let mut out = Vec::new();
    words(&mut out, &[1, header as i32, sets.len() as i32]);
    let mut offset = header + coverage_size;
    for (_, set) in sets {
        u16be(&mut out, offset as u16);
        offset += set.len();
    }
    out.extend(coverage(&sets.iter().map(|s| s.0).collect::<Vec<_>>()));
    out.extend(sets.iter().flat_map(|s| &s.1));
    out
}

pub fn ligature(ligatures: &Ligatures) -> Result<Lookup, String> {
    let mut chunks: Vec<Vec<(u16, Vec<u8>)>> = vec![Vec::new()];
    let mut size = 0;
    for (&first, set) in ligatures {
        let bytes = ligature_set(set);
        // the set, its offset and its coverage entry
        let cost = bytes.len() + 4;
        if cost > SUBTABLE {
            return Err(format!("too many emoji sequences start with glyph {first}"));
        }
        if size + cost > SUBTABLE {
            chunks.push(Vec::new());
            size = 0;
        }
        size += cost;
        chunks.last_mut().unwrap().push((first, bytes));
    }
    Ok(Lookup {
        kind: 4,
        subtables: chunks.iter().map(|c| subtable(c)).collect(),
        extension: true,
    })
}

fn offset16(out: &mut Vec<u8>, at: usize) -> Result<(), String> {
    u16be(out, u16::try_from(at).map_err(|_| "the substitutions outgrow the 16-bit offsets of GSUB".to_string())?);
    Ok(())
}

/// `features` in tag order, each with the lookups it switches on, and `scripts` in tag order, each
/// with the indices of the features it uses.
pub fn table(lookups: &[Lookup], features: &[(&[u8; 4], Vec<u16>)], scripts: &[(&[u8; 4], Vec<u16>)]) -> Result<Vec<u8>, String> {
    let n = features.len();
    // ScriptList: every script has a default LangSys only
    let (mut records, mut systems) = (Vec::new(), Vec::new());
    u16be(&mut records, scripts.len() as u16);
    for (tag, used) in scripts {
        records.extend(*tag);
        u16be(&mut records, (2 + 6 * scripts.len() + systems.len()) as u16);
        words(&mut systems, &[4, 0, 0, 0xFFFF, used.len() as i32]);
        for &f in used {
            u16be(&mut systems, f);
        }
    }
    let scripts = [records, systems].concat();

    let mut list = Vec::new();
    let mut bodies = Vec::new();
    u16be(&mut list, n as u16);
    for (tag, used) in features {
        list.extend(*tag);
        u16be(&mut list, (2 + 6 * n + bodies.len()) as u16);
        words(&mut bodies, &[0, used.len() as i32]);
        for &l in used {
            u16be(&mut bodies, l);
        }
    }
    list.extend(bodies);

    // subtables reached through extensions go last, behind 32-bit offsets
    let header = 2 + 2 * lookups.len();
    let size = |l: &Lookup| 6 + 2 * l.subtables.len() + l.subtables.iter().map(|s| if l.extension { 8 } else { s.len() }).sum::<usize>();
    let mut far = header + lookups.iter().map(size).sum::<usize>();
    let (mut lookup_list, mut at, mut near, mut distant) = (Vec::new(), header, Vec::new(), Vec::<u8>::new());
    u16be(&mut lookup_list, lookups.len() as u16);
    for lookup in lookups {
        offset16(&mut lookup_list, at)?;
        let count = lookup.subtables.len();
        words(&mut near, &[if lookup.extension { 7 } else { lookup.kind as i32 }, 0, count as i32]);
        let mut within = 6 + 2 * count;
        for sub in &lookup.subtables {
            offset16(&mut near, within)?;
            within += if lookup.extension { 8 } else { sub.len() };
        }
        let mut record = at + 6 + 2 * count;
        for sub in &lookup.subtables {
            if lookup.extension {
                words(&mut near, &[1, lookup.kind as i32]);
                u32be(&mut near, (far - record) as u32);
                record += 8;
                far += sub.len();
                distant.extend(sub);
            } else {
                near.extend(sub);
            }
        }
        at += size(lookup);
    }
    lookup_list.extend(near);
    lookup_list.extend(distant);

    let mut out = Vec::new();
    words(&mut out, &[1, 0, 10]);
    offset16(&mut out, 10 + scripts.len())?;
    offset16(&mut out, 10 + scripts.len() + list.len())?;
    out.extend(scripts);
    out.extend(list);
    out.extend(lookup_list);
    Ok(out)
}

/// `GDEF` with nothing but the places of the caret inside ligature glyphs.
pub fn carets(list: &BTreeMap<u16, Vec<i32>>) -> Vec<u8> {
    let n = list.len();
    let header = 4 + 2 * n;
    let cover = coverage(&list.keys().copied().collect::<Vec<_>>());
    let mut glyphs = Vec::new();
    let mut offsets = Vec::new();
    for carets in list.values() {
        u16be(&mut offsets, (header + cover.len() + glyphs.len()) as u16);
        let count = carets.len();
        u16be(&mut glyphs, count as u16);
        for i in 0..count {
            u16be(&mut glyphs, (2 + 2 * count + 4 * i) as u16);
        }
        for &x in carets {
            words(&mut glyphs, &[1, x]);
        }
    }
    let mut out = Vec::new();
    words(&mut out, &[1, 0, 0, 0, 12, 0]);
    words(&mut out, &[header as i32, n as i32]);
    out.extend(offsets);
    out.extend(cover);
    out.extend(glyphs);
    out
}
