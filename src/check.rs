//! Loading and validating a project. `build` and `check` share it, so neither can skip a problem.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::audit::audit;
use crate::project::{self, Project};
use crate::source::Diag;
use crate::typeset::{typeset, Cache, Font};

pub struct Checked {
    pub diags: Vec<Diag>,
    /// present only when there is no error
    pub result: Option<(Project, Vec<Font>)>,
}

pub fn check_files(files: &project::Files, prefix: &str, cache: &Cache) -> Checked {
    let (project, mut diags) = project::load(files, prefix);
    let Some(project) = project else {
        return Checked { diags, result: None };
    };
    let fonts = match typeset(&project, cache) {
        Ok(fonts) => fonts,
        Err(d) => {
            diags.push(d);
            return Checked { diags, result: None };
        }
    };
    let mut used = HashSet::new();
    for font in &fonts {
        for glyph in &font.glyphs {
            used.extend(glyph.replaced.clone());
            used.extend(glyph.parts.iter().filter_map(|p| p.1.replaced.as_ref().map(|r| (r.1.clone(), r.2))));
            if glyph.bitmap.rows.iter().all(|r| *r == 0) {
                let file = format!("{prefix}bitkodi.toml");
                diags.push(Diag::error(&file, 1, format!("`{}` is empty in variant `{}`", glyph.char, font.variant.id)));
            }
        }
    }
    for font in &fonts {
        let close = audit(font).too_close;
        if !close.is_empty() {
            let v = &font.variant;
            let file = format!("{prefix}bitkodi.toml");
            let line = files
                .get("bitkodi.toml")
                .map_or(1, |t| t.lines().position(|l| l.contains(&format!("\"{}\"", v.id))).map_or(1, |i| i + 1));
            let some: String = close.iter().take(10).collect();
            let message = format!("variant `{}`: {} syllables have parts closer than min_gap {} ({some})", v.id, close.len(), v.pen.min_gap);
            diags.push(Diag::error(&file, line, message));
        }
    }
    for o in &project.overrides {
        if !used.contains(&(o.file.clone(), o.line)) {
            diags.push(Diag::warning(&o.file, o.line, "override matches no glyph"));
        }
    }
    let ok = diags.iter().all(|d| d.warning);
    Checked {
        diags,
        result: ok.then_some((project, fonts)),
    }
}

pub fn check_dir(dir: &Path, cache: &Cache) -> Checked {
    let prefix = format!("{}/", dir.display());
    match project::read_dir(dir) {
        Ok(files) => check_files(&files, &prefix, cache),
        Err(d) => Checked { diags: vec![d], result: None },
    }
}

/// Groups of different syllables with identical pixels, largest first.
pub fn duplicates(font: &Font) -> Vec<Vec<char>> {
    let mut groups: BTreeMap<&[u32], Vec<char>> = BTreeMap::new();
    for g in &font.glyphs {
        groups.entry(&g.bitmap.rows).or_default().push(g.char);
    }
    let mut out: Vec<Vec<char>> = groups.into_values().filter(|g| g.len() > 1).collect();
    out.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));
    out
}

/// Glyph indexes from the worst score up.
pub fn lowest(font: &Font, count: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..font.glyphs.len()).collect();
    order.sort_by(|&a, &b| font.glyphs[a].score.total_cmp(&font.glyphs[b].score).then(a.cmp(&b)));
    order.truncate(count);
    order
}
