//! Hand drawn exceptions in the YAFF subset: label lines ending in `:`, then indented rows of `@` and `.`.
//!
//! Labels: `각:` (whole syllable), `각@16:` (only in variant `16`),
//! `ㄱ.onset.5x4:` (jamo piece; `onset`, `coda` or `vowel`), `ㄱ.onset.5x4.side@8:` (piece in one context and variant).

use crate::engine::Bitmap;
use crate::source::Diag;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Syllable(char),
    /// role is `onset`, `coda` or `vowel`; an onset's form is `side` or `below`
    Piece {
        jamo: char,
        role: String,
        width: usize,
        height: usize,
        form: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct Override {
    pub target: Target,
    pub variant: Option<String>,
    pub bitmap: Bitmap,
    pub file: String,
    pub line: usize,
}

impl Override {
    /// How narrow the condition is; the narrower override wins.
    pub fn narrowness(&self) -> usize {
        let form = matches!(&self.target, Target::Piece { form: Some(_), .. });
        usize::from(self.variant.is_some()) + usize::from(form)
    }
}

/// Two overrides conflict when they are equally narrow and some glyph could match both.
pub fn conflicts(list: &[Override]) -> Vec<Diag> {
    let mut out = Vec::new();
    for (i, b) in list.iter().enumerate() {
        for a in &list[..i] {
            let same_variant = a.variant.is_none() || b.variant.is_none() || a.variant == b.variant;
            let same_target = match (&a.target, &b.target) {
                (Target::Syllable(x), Target::Syllable(y)) => x == y,
                (
                    Target::Piece {
                        jamo: j,
                        role: r,
                        width: w,
                        height: h,
                        form: f,
                    },
                    Target::Piece { jamo, role, width, height, form },
                ) => (j, r, w, h) == (jamo, role, width, height) && (f.is_none() || form.is_none() || f == form),
                _ => false,
            };
            if same_variant && same_target && a.narrowness() == b.narrowness() {
                out.push(Diag::error(&b.file, b.line, format!("overlaps the equally narrow override at {}:{}", a.file, a.line)));
            }
        }
    }
    out
}

fn label(text: &str) -> Option<(Target, Option<String>)> {
    let (body, variant) = match text.split_once('@') {
        Some((b, v)) if !v.is_empty() => (b, Some(v.to_string())),
        Some(_) => return None,
        None => (text, None),
    };
    let parts: Vec<&str> = body.split('.').collect();
    let single = |s: &str| {
        let mut chars = s.chars();
        chars.next().filter(|_| chars.next().is_none())
    };
    let target = match parts.as_slice() {
        [syllable] => Target::Syllable(single(syllable).filter(|c| ('가'..='힣').contains(c))?),
        [jamo, role @ ("onset" | "coda" | "vowel"), size, form @ ..] => {
            let (w, h) = size.split_once('x')?;
            let form = match form {
                [] => None,
                [f @ ("side" | "below")] if *role == "onset" => Some(f.to_string()),
                _ => return None,
            };
            Target::Piece {
                jamo: single(jamo)?,
                role: role.to_string(),
                width: w.parse().ok()?,
                height: h.parse().ok()?,
                form,
            }
        }
        _ => return None,
    };
    Some((target, variant))
}

pub fn parse(file: &str, text: &str) -> Result<Vec<Override>, Diag> {
    let mut out = Vec::new();
    for ((target, variant), line, bitmap) in blocks(file, text, label)? {
        if let Target::Piece { width: w, height: h, .. } = target {
            if (w, h) != (bitmap.width, bitmap.height()) {
                return Err(Diag::error(
                    file,
                    line,
                    format!("label says {w}x{h} but the bitmap is {}x{}", bitmap.width, bitmap.height()),
                ));
            }
        }
        out.push(Override {
            target,
            variant,
            bitmap,
            file: file.to_string(),
            line,
        });
    }
    Ok(out)
}

/// The YAFF subset: every label with its line and the bitmap below it. `label` reads a label
/// without its `:`.
pub(crate) fn blocks<T>(file: &str, text: &str, label: impl Fn(&str) -> Option<T>) -> Result<Vec<(T, usize, Bitmap)>, Diag> {
    let mut out = Vec::new();
    let mut labels: Vec<(T, usize)> = Vec::new();
    let mut rows: Vec<(&str, usize)> = Vec::new();
    let lines = text.lines().chain([""]);
    for (index, raw) in lines.enumerate() {
        let n = index + 1;
        let indented = raw.starts_with([' ', '\t']);
        let line = raw.trim();
        if indented && !line.is_empty() {
            if labels.is_empty() {
                return Err(Diag::error(file, n, "bitmap row without a label"));
            }
            rows.push((line, n));
            continue;
        }
        if !rows.is_empty() {
            let width = rows[0].0.len();
            let mut bitmap = Bitmap::new(width, rows.len());
            for (y, (row, row_line)) in rows.iter().enumerate() {
                if row.len() != width || width > 32 {
                    return Err(Diag::error(file, *row_line, "rows of one glyph must have one width of at most 32"));
                }
                for (x, c) in row.chars().enumerate() {
                    match c {
                        '@' => bitmap.set(x, y),
                        '.' => {}
                        _ => return Err(Diag::error(file, *row_line, format!("unexpected `{c}` (use @ and .)"))),
                    }
                }
            }
            for (name, line) in labels.drain(..) {
                out.push((name, line, bitmap.clone()));
            }
            rows.clear();
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let name = line
            .strip_suffix(':')
            .ok_or_else(|| Diag::error(file, n, format!("expected a label ending in `:`, got `{line}`")))?;
        labels.push((label(name).ok_or_else(|| Diag::error(file, n, format!("unknown label `{name}`")))?, n));
    }
    if let Some((_, line)) = labels.first() {
        return Err(Diag::error(file, *line, "label without a bitmap"));
    }
    Ok(out)
}
