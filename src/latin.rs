//! ASCII, hand drawn twice for every variant: `latin/<variant>/half.yaff` (a cell half as wide as a
//! syllable) and `proportional.yaff` (as wide as its ink). Neither is derived from the other.
//!
//! A label is the text the picture stands for between quotes, `'a':` or `'->':`; more than one
//! character makes a ligature. A half-width bitmap is its cell, or as many cells as the ligature has
//! characters; a proportional one is its ink, and the gap follows it. Both are as tall as the cell.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::engine::Bitmap;
use crate::overrides::blocks;
use crate::project::{Files, Variant};
use crate::source::Diag;
use crate::typeset::Font;

/// Every printable character of ASCII, the space included.
pub fn characters() -> impl Iterator<Item = char> + Clone {
    ' '..='~'
}

/// Ligatures of punctuation, in both widths.
pub const SYMBOL_LIGATURES: &[&str] = &[
    "->", "<-", "<->", "=>", "-->", "<!--", "==", "===", "!=", "!==", "<=", ">=", "::", ":=", "//", "/*", "*/", "|>", "<|", "--", "...",
];
/// Ligatures of letters, in the proportional family only: half width keeps one letter a cell.
pub const LETTER_LIGATURES: &[&str] = &["ff", "fi", "fl", "ffi", "ffl"];

/// The characters that, right before or right after a symbol ligature, make it part of a longer run
/// which is left as typed: `=====`, `>>>>`, `<==`.
pub fn neighbours(ligature: &str) -> (BTreeSet<char>, BTreeSet<char>) {
    let own: BTreeSet<char> = ligature.chars().collect();
    let (mut before, mut after) = (own.clone(), own.clone());
    let (first, last) = (ligature.chars().next(), ligature.chars().last());
    let is = |c: Option<char>, set: &str| c.is_some_and(|c| set.contains(c));
    // a line meets an arrow head, and an arrow head a line
    if is(first, "=-") {
        before.extend(['<', '>']);
    }
    if first == Some('=') {
        before.extend(['!', ':']);
    }
    if is(last, "=-") {
        after.extend(['<', '>']);
    }
    if is(first, "<>") {
        before.extend(['-', '=']);
    }
    if is(last, "<>") {
        after.extend(['-', '=']);
    }
    for (with, joined) in [("/*", "/*"), ("|", "<>")] {
        if own.iter().any(|&c| with.contains(c)) {
            before.extend(joined.chars());
            after.extend(joined.chars());
        }
    }
    (before, after)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Art {
    pub text: String,
    pub file: String,
    pub line: usize,
    /// as tall as the drawing area
    pub bitmap: Bitmap,
}

/// One width of one variant.
#[derive(Debug, Clone, Default)]
pub struct Set {
    /// blank columns after a bitmap: 0 in half width, whose bitmaps are whole cells
    pub pad: usize,
    /// in code point order, the space first
    pub chars: Vec<Art>,
    /// in the order of [`SYMBOL_LIGATURES`], then [`LETTER_LIGATURES`]
    pub ligatures: Vec<Art>,
}

impl Set {
    pub fn advance(&self, art: &Art) -> usize {
        art.bitmap.width + self.pad
    }

    pub fn get(&self, c: char) -> &Art {
        &self.chars[c as usize - 0x20]
    }

    /// The characters of `text` side by side, without a ligature.
    pub fn compose(&self, text: &str) -> Vec<Vec<bool>> {
        let mut rows = vec![Vec::new(); self.chars[0].bitmap.height()];
        for c in text.chars() {
            let art = self.get(c);
            for (y, row) in rows.iter_mut().enumerate() {
                row.extend((0..self.advance(art)).map(|x| x < art.bitmap.width && art.bitmap.get(x, y)));
            }
        }
        rows
    }
}

#[derive(Debug, Clone, Default)]
pub struct Latin {
    pub half: Set,
    pub proportional: Set,
}

/// The picture of `art` with the blank columns up to its advance, as `@` and `.`.
pub fn picture_rows(set: &Set, art: &Art) -> Vec<String> {
    let b = &art.bitmap;
    let row = |y| (0..set.advance(art)).map(|x| if x < b.width && b.get(x, y) { '@' } else { '.' }).collect();
    (0..b.height()).map(row).collect()
}

/// Syllables and ASCII side by side as the font sets them, without ligatures. Any other character
/// has no drawing here and is left out.
pub fn line(font: &Font, half: bool, text: &str) -> Vec<String> {
    let set = if half { &font.latin.half } else { &font.latin.proportional };
    let mut rows = vec![String::new(); font.variant.draw.1];
    for c in text.chars() {
        let glyph = if (' '..='~').contains(&c) && !set.chars.is_empty() {
            picture_rows(set, set.get(c))
        } else if ('가'..='힣').contains(&c) {
            let gap = ".".repeat(font.variant.cell.0 - font.variant.draw.0);
            let text = font.glyphs[c as usize - 0xAC00].bitmap.text();
            text.lines().map(|row| row.replace('#', "@") + &gap).collect()
        } else {
            continue;
        };
        for (row, part) in rows.iter_mut().zip(glyph) {
            *row += &part;
        }
    }
    rows
}

/// Where the ink of each row is, moved to the left edge: what tells two pictures apart.
fn picture(rows: &[u32]) -> Vec<u32> {
    let left = rows.iter().filter(|r| **r != 0).map(|r| r.trailing_zeros()).min().unwrap_or(0);
    rows.iter().map(|r| r >> left).collect()
}

fn label(text: &str) -> Option<String> {
    let inner = text.strip_prefix('\'')?.strip_suffix('\'')?;
    (!inner.is_empty() && inner.chars().all(|c| (' '..='~').contains(&c))).then(|| inner.to_string())
}

/// One source file; `half` is the half-width cell, absent for the proportional drawings.
fn set(file: &str, text: &str, v: &Variant, half: Option<usize>, diags: &mut Vec<Diag>) -> Set {
    let gap = v.cell.0 - v.draw.0;
    let ligatures: Vec<&str> = SYMBOL_LIGATURES.iter().chain(LETTER_LIGATURES.iter().filter(|_| half.is_none())).copied().collect();
    let mut set = Set {
        pad: if half.is_some() { 0 } else { gap },
        ..Set::default()
    };
    let list = match blocks(file, text, label) {
        Ok(list) => list,
        Err(d) => {
            diags.push(d);
            return set;
        }
    };
    let mut found: BTreeMap<String, Art> = BTreeMap::new();
    for (text, line, bitmap) in list {
        let mut fail = |m: String| diags.push(Diag::error(file, line, format!("`{text}` {m}")));
        let length = text.chars().count();
        if length > 1 && !ligatures.contains(&text.as_str()) {
            fail("is not a ligature of this width".into());
            continue;
        }
        if bitmap.height() != v.cell.1 {
            fail(format!("is {} rows tall, the cell is {}", bitmap.height(), v.cell.1));
            continue;
        }
        if bitmap.rows[v.draw.1..].iter().any(|&r| r != 0) {
            fail(format!("inks the gap rows below the {} of the drawing area", v.draw.1));
        }
        let ink = bitmap.rows.iter().fold(0, |a, r| a | r);
        let right = 32 - ink.leading_zeros() as usize;
        match half {
            Some(cell) => {
                if bitmap.width != cell * length {
                    fail(format!("is {} columns wide, {length} half-width cell(s) are {}", bitmap.width, cell * length));
                    continue;
                }
                // a listed character may take half of the gap: 7 of 8 columns, none of 4
                let extra = if text.chars().any(|c| v.wide.contains(c)) { gap / 2 } else { 0 };
                let most = cell * length - gap + extra;
                if right > most {
                    fail(format!("inks column {right}, past the {most} it may (see `wide` in bitkodi.toml)"));
                }
            }
            None => {
                if text != " " && (ink & 1 == 0 || right != bitmap.width) {
                    fail("has a blank column at a side; a proportional bitmap is as wide as its ink".into());
                }
            }
        }
        if (text == " ") != (ink == 0) {
            fail(if ink == 0 { "is empty".into() } else { "has to be blank".into() });
        }
        let mut cropped = bitmap;
        cropped.rows.truncate(v.draw.1);
        let art = Art {
            text: text.clone(),
            file: file.to_string(),
            line,
            bitmap: cropped,
        };
        if let Some(first) = found.insert(text.clone(), art) {
            fail(format!("is already drawn at line {}", first.line));
        }
    }

    let missing: Vec<String> = characters()
        .map(String::from)
        .chain(ligatures.iter().map(|l| l.to_string()))
        .filter(|t| !found.contains_key(t))
        .map(|t| format!("`{t}`"))
        .collect();
    if !missing.is_empty() {
        diags.push(Diag::error(file, 1, format!("no drawing of {}", missing.join(" "))));
        return set;
    }
    set.chars = characters().map(|c| found[&c.to_string()].clone()).collect();
    set.ligatures = ligatures.iter().map(|l| found[*l].clone()).collect();
    set
}

/// What has to hold between drawings.
fn compare(set: &Set, diags: &mut Vec<Diag>) {
    let mut seen: HashMap<Vec<u32>, &Art> = HashMap::new();
    for art in set.chars[1..].iter().chain(&set.ligatures) {
        if let Some(first) = seen.insert(picture(&art.bitmap.rows), art) {
            let message = format!("`{}` is the same picture as `{}` at line {}", art.text, first.text, first.line);
            diags.push(Diag::error(&art.file, art.line, message));
        }
    }
    for art in &set.ligatures {
        let apart = set.compose(&art.text);
        let typed: Vec<u32> = apart.iter().map(|r| r.iter().enumerate().fold(0, |bits, (x, &on)| bits | u32::from(on) << x)).collect();
        if picture(&typed) == picture(&art.bitmap.rows) {
            diags.push(Diag::error(&art.file, art.line, format!("`{}` looks like its characters typed apart", art.text)));
        }
    }
}

/// Reads and checks both widths of every variant. `prefix` is prepended to file names.
pub fn load(files: &Files, prefix: &str, variants: &[Variant], diags: &mut Vec<Diag>) -> BTreeMap<String, Arc<Latin>> {
    let mut out = BTreeMap::new();
    let mut wanted = BTreeSet::new();
    for v in variants {
        let mut read = |width: &str, half: Option<usize>| {
            let path = format!("latin/{}/{width}.yaff", v.id);
            let file = format!("{prefix}{path}");
            wanted.insert(path.clone());
            let Some(text) = files.get(&path) else {
                diags.push(Diag::error(&file, 1, "missing: every variant draws ASCII in both widths"));
                return Set::default();
            };
            let before = diags.len();
            let set = set(&file, text, v, half, diags);
            if diags.len() == before {
                compare(&set, diags);
                if half.is_none() {
                    let digit = set.get('0').bitmap.width;
                    for art in ('1'..='9').map(|c| set.get(c)).filter(|a| a.bitmap.width != digit) {
                        let message = format!("`{}` is {} columns wide, `0` is {digit}: digits are tabular", art.text, art.bitmap.width);
                        diags.push(Diag::error(&art.file, art.line, message));
                    }
                }
            }
            set
        };
        let half = read("half", Some(v.cell.0 / 2));
        let proportional = read("proportional", None);
        out.insert(v.id.clone(), Arc::new(Latin { half, proportional }));
    }
    for path in files.keys().filter(|p| p.starts_with("latin/") && !wanted.contains(*p)) {
        diags.push(Diag::warning(&format!("{prefix}{path}"), 1, "no variant reads a file with this name"));
    }
    out
}
