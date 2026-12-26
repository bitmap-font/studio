//! A font project: `bitkodi.toml`, `consonant/*.stroke`, `vowel/*.stroke`, `overrides/*.yaff`,
//! `latin/<variant>/{half,proportional}.yaff`.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use crate::emoji;
use crate::engine::Pen;
use crate::latin::{self, Latin};
use crate::overrides::{self, Override};
use crate::source::{self, Diag, Shape};

pub const ONSETS: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];
pub const VOWELS: [char; 21] = [
    'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ', 'ㅞ', 'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
];
pub const CODAS: [char; 27] = [
    'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ', 'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ', 'ㅀ', 'ㅁ', 'ㅂ', 'ㅄ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub id: String,
    pub name: String,
    pub cell: (usize, usize),
    pub draw: (usize, usize),
    pub pen: Pen,
    /// which emoji pictures it draws, by their side length; scaled up to the drawing area
    pub emoji: Option<usize>,
    /// strokes get a beak: a pixel out to the left of a top-left corner, and the bottom-left one clipped
    pub beak: bool,
    /// a coda beside a vertical vowel keeps the margin on its right that it has on its left; a
    /// cluster, which needs the room, gives up the left one instead
    pub centered_coda: bool,
    /// height and gap above, by coda, that every frame beside a vertical vowel uses
    pub coda_rows: BTreeMap<char, (usize, usize)>,
    /// ASCII characters whose half-width drawing may reach into half of the gap
    pub wide: String,
}

#[derive(Debug, Clone)]
pub struct Jamo {
    pub file: String,
    pub shape: Shape,
}

#[derive(Debug, Clone)]
pub struct Project {
    pub name: String,
    pub timestamp: i64,
    pub variants: Vec<Variant>,
    /// keyed by file stem: `ㄱ`, `ㄱ.side`, `ㅏ`
    pub jamo: BTreeMap<String, Jamo>,
    pub compound: BTreeMap<char, (char, char)>,
    pub cluster: BTreeMap<char, (char, char)>,
    pub overrides: Vec<Override>,
    /// ASCII by variant id
    pub latin: BTreeMap<String, Arc<Latin>>,
}

/// Project files by path relative to the project directory.
pub type Files = BTreeMap<String, String>;

fn wanted(path: &str) -> bool {
    path == "bitkodi.toml"
        || (path.starts_with("consonant/") || path.starts_with("vowel/")) && path.ends_with(".stroke")
        || (path.starts_with("overrides/") || path.starts_with("latin/")) && path.ends_with(".yaff")
}

pub fn read_dir(dir: &Path) -> Result<Files, Diag> {
    let mut files = Files::new();
    let io = |path: &Path, e: std::io::Error| Diag::error(&path.display().to_string(), 1, e.to_string());
    let manifest = dir.join("bitkodi.toml");
    files.insert("bitkodi.toml".into(), std::fs::read_to_string(&manifest).map_err(|e| io(&manifest, e))?);
    for sub in ["consonant", "vowel", "overrides"] {
        let folder = dir.join(sub);
        if sub == "overrides" && !folder.exists() {
            continue;
        }
        for entry in std::fs::read_dir(&folder).map_err(|e| io(&folder, e))? {
            let path = entry.map_err(|e| io(&folder, e))?.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                return Err(Diag::error(&path.display().to_string(), 1, "file name is not UTF-8"));
            };
            // macOS may hand back decomposed jamo names; ours are compatibility jamo, which do not decompose
            let relative = format!("{sub}/{name}");
            if wanted(&relative) {
                files.insert(relative, std::fs::read_to_string(&path).map_err(|e| io(&path, e))?);
            }
        }
    }
    // `check` asks for the files each variant needs, so a missing folder is reported there
    let folder = dir.join("latin");
    if folder.exists() {
        for variant in std::fs::read_dir(&folder).map_err(|e| io(&folder, e))? {
            let variant = variant.map_err(|e| io(&folder, e))?.path();
            if !variant.is_dir() {
                continue;
            }
            for entry in std::fs::read_dir(&variant).map_err(|e| io(&variant, e))? {
                let path = entry.map_err(|e| io(&variant, e))?.path();
                let Ok(relative) = path.strip_prefix(dir) else { continue };
                let Some(relative) = relative.to_str() else {
                    return Err(Diag::error(&path.display().to_string(), 1, "file name is not UTF-8"));
                };
                if wanted(relative) {
                    files.insert(relative.to_string(), std::fs::read_to_string(&path).map_err(|e| io(&path, e))?);
                }
            }
        }
    }
    Ok(files)
}

fn git(dir: &Path, args: &[&str]) -> Result<String, Diag> {
    let fail = |m: String| Diag::error(&dir.display().to_string(), 1, m);
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .output()
        .map_err(|e| fail(format!("git: {e}")))?;
    if !out.status.success() {
        return Err(fail(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim())));
    }
    String::from_utf8(out.stdout).map_err(|_| fail("git output is not UTF-8".into()))
}

/// The project as committed at `rev`.
pub fn read_git(dir: &Path, rev: &str) -> Result<Files, Diag> {
    let mut files = Files::new();
    for path in git(dir, &["ls-tree", "-r", "--name-only", rev, "--", "."])?.lines() {
        if wanted(path) {
            files.insert(path.to_string(), git(dir, &["show", &format!("{rev}:./{path}")])?);
        }
    }
    let Some(manifest) = files.get_mut("bitkodi.toml") else {
        return Err(Diag::error(&dir.display().to_string(), 1, format!("no font project at {rev}")));
    };
    // what `beak` was called in older commits, which stay as they are
    *manifest = manifest.replace("corner = \"iyagi\"", "beak = true");
    Ok(files)
}

fn manifest_line(text: &str, needle: &str) -> usize {
    text.lines().position(|l| l.contains(needle)).map_or(1, |i| i + 1)
}

/// Parses every file, collecting all diagnostics. `prefix` is prepended to file names in them.
pub fn load(files: &Files, prefix: &str) -> (Option<Project>, Vec<Diag>) {
    load_as(files, prefix, false)
}

/// [`load`] for the comparison base of `review`: a revision older than the ASCII has no `latin/` at
/// all and gets empty sets. One that has some of it is held to all of it.
pub fn load_base(files: &Files, prefix: &str) -> (Option<Project>, Vec<Diag>) {
    load_as(files, prefix, !files.keys().any(|k| k.starts_with("latin/")))
}

fn load_as(files: &Files, prefix: &str, without_ascii: bool) -> (Option<Project>, Vec<Diag>) {
    let mut diags = Vec::new();
    let manifest_name = format!("{prefix}bitkodi.toml");
    let text = files.get("bitkodi.toml").map(String::as_str).unwrap_or_default();
    let manifest = match parse_manifest(&manifest_name, text) {
        Ok(m) => Some(m),
        Err(d) => {
            diags.push(d);
            None
        }
    };
    let mut jamo = BTreeMap::new();
    let mut overrides = Vec::new();
    for (path, text) in files {
        let file = format!("{prefix}{path}");
        if let Some(stem) = path.strip_suffix(".stroke").and_then(|p| p.split_once('/')).map(|p| p.1) {
            let folder = path.split_once('/').map_or("", |p| p.0);
            let base = stem.strip_suffix(".side").unwrap_or(stem);
            let mut chars = base.chars();
            let single = chars.next().filter(|_| chars.next().is_none());
            let misplaced = single.is_some_and(|c| match folder {
                "vowel" => ONSETS.contains(&c) || CODAS.contains(&c),
                _ => VOWELS.contains(&c),
            });
            if misplaced {
                diags.push(Diag::error(&file, 1, format!("`{base}` does not belong in {folder}/")));
                continue;
            }
            match source::parse(&file, text) {
                Ok((shape, warnings)) => {
                    diags.extend(warnings);
                    if let Some(first) = jamo.insert(stem.to_string(), Jamo { file: file.clone(), shape }) {
                        diags.push(Diag::error(&file, 1, format!("`{stem}` is already defined in {}", first.file)));
                    }
                }
                Err(d) => diags.push(d),
            }
        } else if path.starts_with("overrides/") {
            match overrides::parse(&file, text) {
                Ok(list) => overrides.extend(list),
                Err(d) => diags.push(d),
            }
        }
    }
    diags.extend(overrides::conflicts(&overrides));
    let Some(mut project) = manifest else {
        return (None, diags);
    };

    project.latin = if without_ascii {
        project.variants.iter().map(|v| (v.id.clone(), Arc::default())).collect()
    } else {
        latin::load(files, prefix, &project.variants, &mut diags)
    };

    // every jamo a syllable can ask for must exist, directly or as a cluster of existing ones
    let present = |c: char| files.keys().any(|k| *k == format!("consonant/{c}.stroke") || *k == format!("vowel/{c}.stroke"));
    for c in ONSETS.iter().chain(&CODAS).chain(&VOWELS) {
        let parts = project.cluster.get(c).or_else(|| project.compound.get(c)).map_or(vec![*c], |p| vec![p.0, p.1]);
        for part in parts {
            if !present(part) {
                let d = Diag::error(&manifest_name, 1, format!("no source for jamo `{part}` (needed by `{c}`)"));
                if !diags.contains(&d) {
                    diags.push(d);
                }
            }
        }
    }
    for o in &overrides {
        for v in &project.variants {
            if o.variant.as_ref().is_some_and(|id| *id != v.id) {
                continue;
            }
            if o.bitmap.width > v.draw.0 || o.bitmap.height() > v.draw.1 {
                diags.push(Diag::error(
                    &o.file,
                    o.line,
                    format!(
                        "{}x{} overflows the {}x{} drawing area of variant `{}`",
                        o.bitmap.width,
                        o.bitmap.height(),
                        v.draw.0,
                        v.draw.1,
                        v.id
                    ),
                ));
            }
        }
        if let Some(id) = &o.variant {
            if !project.variants.iter().any(|v| v.id == *id) {
                diags.push(Diag::error(&o.file, o.line, format!("unknown variant `{id}`")));
            }
        }
    }
    // a part placed before another has to say on which side of the rest it sits
    let leading = VOWELS.iter().flat_map(|v| project.compound.get(v).map_or(vec![*v], |p| vec![p.0, p.1]));
    let leading = leading.chain(CODAS.iter().map(|c| project.cluster.get(c).map_or(*c, |p| p.0)));
    for c in leading {
        if let Some(j) = jamo.get(&c.to_string()) {
            if j.shape.side().is_none() {
                let d = Diag::error(&j.file, 1, "needs `rest = [x, y, w, h]` with a margin that says where this part sits");
                if !diags.contains(&d) {
                    diags.push(d);
                }
            }
        }
    }
    let used = |stem: &str| {
        let base = stem.strip_suffix(".side").unwrap_or(stem);
        let single = base.chars().next().filter(|c| c.len_utf8() == base.len());
        single.is_some_and(|c| {
            let parts = ONSETS
                .iter()
                .chain(&CODAS)
                .chain(&VOWELS)
                .flat_map(|j| project.cluster.get(j).or_else(|| project.compound.get(j)).map_or(vec![*j], |p| vec![p.0, p.1]));
            parts.into_iter().any(|p| p == c) && !(base != stem && VOWELS.contains(&c))
        })
    };
    for (stem, j) in &jamo {
        if !used(stem) {
            diags.push(Diag::warning(&j.file, 1, "no syllable uses a source with this file name"));
        }
    }
    if diags.iter().any(|d| !d.warning) {
        return (None, diags);
    }
    project.jamo = jamo;
    project.overrides = overrides;
    (Some(project), diags)
}

fn parse_manifest(file: &str, text: &str) -> Result<Project, Diag> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| {
        let line = e.span().map_or(1, |s| text[..s.start].matches('\n').count() + 1);
        Diag::error(file, line, e.message().to_string())
    })?;
    let fail = |needle: &str, m: String| Diag::error(file, manifest_line(text, needle), m);
    let known = |t: &toml::Table, keys: &[&str]| match t.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(fail(k, format!("unknown key `{k}`"))),
        None => Ok(()),
    };
    known(&table, &["name", "timestamp", "compound", "cluster", "variant"])?;
    let string = |t: &toml::Table, k: &str| {
        t.get(k)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| fail(k, format!("`{k}` must be a string")))
    };
    let number = |v: &toml::Value| v.as_integer().and_then(|v| usize::try_from(v).ok());
    let pair = |t: &toml::Table, k: &str| -> Result<(usize, usize), Diag> {
        t.get(k)
            .and_then(|v| v.as_array())
            .filter(|a| a.len() == 2)
            .and_then(|a| Some((number(&a[0])?, number(&a[1])?)))
            .ok_or_else(|| fail(k, format!("`{k}` must be [width, height]")))
    };
    let one = |s: &str| {
        let mut chars = s.chars();
        chars.next().filter(|_| chars.next().is_none())
    };
    let recipes = |k: &str| -> Result<BTreeMap<char, (char, char)>, Diag> {
        let section = table.get(k).and_then(|v| v.as_table()).ok_or_else(|| fail(k, format!("missing [{k}]")))?;
        section
            .iter()
            .map(|(name, parts)| {
                let parts: Option<Vec<char>> = parts.as_array().and_then(|a| a.iter().map(|p| one(p.as_str()?)).collect());
                match (one(name), parts.as_deref()) {
                    (Some(c), Some([a, b])) => Ok((c, (*a, *b))),
                    _ => Err(fail(name, format!("`{name}` must list two jamo"))),
                }
            })
            .collect()
    };
    let (compound, cluster) = (recipes("compound")?, recipes("cluster")?);
    if let Some(c) = compound.keys().find(|c| cluster.contains_key(c)) {
        return Err(fail(&c.to_string(), format!("`{c}` is in both [compound] and [cluster]")));
    }
    // both end up in output file names
    let file_part = |s: &str| !s.is_empty() && !s.starts_with('.') && !s.contains(['/', '\\', ':', '\0']);
    let mut variants: Vec<Variant> = Vec::new();
    for v in table
        .get("variant")
        .and_then(|v| v.as_array())
        .ok_or_else(|| fail("variant", "missing [[variant]]".into()))?
    {
        let v = v.as_table().ok_or_else(|| fail("variant", "[[variant]] must be a table".into()))?;
        known(
            v,
            &[
                "id",
                "name",
                "cell",
                "draw",
                "stroke",
                "gap",
                "min_gap",
                "beak",
                "centered_coda",
                "coda_rows",
                "emoji",
                "wide",
            ],
        )?;
        let (cell, draw, stroke) = (pair(v, "cell")?, pair(v, "draw")?, pair(v, "stroke")?);
        let id = string(v, "id")?;
        let gap = v.get("gap").and_then(number).ok_or_else(|| fail("gap", "`gap` must be a number".into()))?;
        let min_gap = v.get("min_gap").and_then(number).ok_or_else(|| fail("min_gap", "`min_gap` must be a number".into()))?;
        let at = format!("\"{id}\"");
        if !file_part(&id) || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(fail(&at, format!("variant id `{id}` must be ASCII letters, digits, `-` or `_`")));
        }
        // the default macOS file system does not tell case apart
        if let Some(other) = variants.iter().find(|o| o.id.eq_ignore_ascii_case(&id)) {
            return Err(fail(&at, format!("variant id `{id}` writes the same files as `{}`", other.id)));
        }
        if draw.0 > cell.0 || draw.1 > cell.1 {
            return Err(fail(&at, format!("variant `{id}`: drawing area exceeds the cell")));
        }
        if cell.0 > 32 || cell.1 > 32 || draw.0 < 4 * stroke.0 || draw.1 < 4 * stroke.1 || stroke.0 == 0 || stroke.1 == 0 || min_gap > gap {
            return Err(fail(&at, format!("variant `{id}`: unusable grid, stroke or gap")));
        }
        let flag = |k: &str| match v.get(k).map(|s| s.as_bool()) {
            None => Ok(false),
            Some(Some(on)) => Ok(on),
            Some(None) => Err(fail(k, format!("`{k}` must be true or false"))),
        };
        let emoji = match v.get("emoji") {
            None => None,
            Some(value) => Some(
                number(value)
                    .filter(|&s| emoji::SIZES.contains(&s) && draw.0 == draw.1 && draw.0 % s == 0)
                    .ok_or_else(|| fail("emoji", format!("variant `{id}`: `emoji` must be 7 or 14 and divide a square drawing area")))?,
            ),
        };
        let mut coda_rows = BTreeMap::new();
        if let Some(rows) = v.get("coda_rows") {
            let rows = rows.as_table().ok_or_else(|| fail("coda_rows", "`coda_rows` must be a table".into()))?;
            // the recipes name the same jamo higher up, so look from this variant's table on
            let table = text.find(&at).and_then(|i| Some(i + text[i..].find("coda_rows")?)).unwrap_or(0);
            let above_table = text[..table].matches('\n').count();
            let fail = |name: &str, m: String| Diag::error(file, above_table + manifest_line(&text[table..], name), m);
            for name in rows.keys() {
                let coda = one(name)
                    .filter(|c| CODAS.contains(c))
                    .ok_or_else(|| fail(name, format!("`{name}` is not a final consonant")))?;
                let (height, above) = pair(rows, name).map_err(|d| fail(name, d.message))?;
                if height < stroke.1 || above < min_gap || above > gap || height + above + stroke.1 > draw.1 {
                    return Err(fail(name, format!("`{name}` must be [height, gap above] that fit variant `{id}`")));
                }
                coda_rows.insert(coda, (height, above));
            }
        }
        variants.push(Variant {
            id,
            name: string(v, "name")?,
            cell,
            draw,
            pen: Pen {
                tx: stroke.0,
                ty: stroke.1,
                gap,
                min_gap,
            },
            beak: flag("beak")?,
            centered_coda: flag("centered_coda")?,
            coda_rows,
            emoji,
            wide: match v.get("wide") {
                None => String::new(),
                Some(_) => string(v, "wide")?,
            },
        });
    }
    let name = string(&table, "name")?;
    if !file_part(&name) {
        return Err(fail("name", format!("`name` is used in file names and cannot be `{name}`")));
    }
    Ok(Project {
        name,
        timestamp: table
            .get("timestamp")
            .and_then(|v| v.as_integer())
            .ok_or_else(|| fail("timestamp", "`timestamp` must be an integer".into()))?,
        variants,
        jamo: BTreeMap::new(),
        compound,
        cluster,
        overrides: Vec::new(),
        latin: BTreeMap::new(),
    })
}
