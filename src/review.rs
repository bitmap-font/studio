//! The review page on localhost. Saving a source pushes an event over SSE; the only thing the page
//! writes is what the human said about each syllable (`verified.rs`) and drew over it (`drawn.rs`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use notify::{EventKind, RecursiveMode, Watcher};
use serde_json::{json, Value};

use crate::check::{check_base, lowest};
use crate::drawn::{self, Drawings};
use crate::emoji::{size_name, Emoji, Picture};
use crate::engine::{Bitmap, TERMS};
use crate::latin::{self, Set};
use crate::project::{self, Project};
use crate::source::Diag;
use crate::typeset::{Cache, Font, Frame, Piece};
use crate::verified::{self, Mark, Marks, Verdict};

type Built = Arc<(Project, Vec<Font>)>;

/// Other fonts the page shows next to ours, as their authors released them (`reference/README.md`).
const REFERENCES: &[(&str, &[u8])] = &[
    ("Galmuri7.woff2", include_bytes!("reference/Galmuri7.woff2")),
    ("dalmoori.woff2", include_bytes!("reference/dalmoori.woff2")),
    ("Galmuri9.woff2", include_bytes!("reference/Galmuri9.woff2")),
    ("Mona10.woff2", include_bytes!("reference/Mona10.woff2")),
    ("Galmuri11.woff2", include_bytes!("reference/Galmuri11.woff2")),
    ("Galmuri11-Bold.woff2", include_bytes!("reference/Galmuri11-Bold.woff2")),
    ("Mona8x12.woff2", include_bytes!("reference/Mona8x12.woff2")),
    ("Mona12.woff2", include_bytes!("reference/Mona12.woff2")),
    ("Mona12-Bold.woff2", include_bytes!("reference/Mona12-Bold.woff2")),
    ("Galmuri14.woff2", include_bytes!("reference/Galmuri14.woff2")),
    ("neodgm.woff2", include_bytes!("reference/neodgm.woff2")),
    ("DOSIyagiBoldface.ttf", include_bytes!("reference/DOSIyagiBoldface.ttf")),
];

/// What the page changed of a syllable in one variant: what the file held before and after.
#[derive(Clone)]
enum Step {
    Mark(char, String, Option<Mark>, Option<Mark>),
    Draw(char, String, Option<Bitmap>, Option<Bitmap>),
}

impl Step {
    /// the syllable and the variant
    fn of(&self) -> (char, &str) {
        match self {
            Step::Mark(c, v, ..) | Step::Draw(c, v, ..) => (*c, v),
        }
    }
}

/// The error of a post: the HTTP status and a message for the page.
type Refusal = (&'static str, String);

struct State {
    version: u64,
    base: Built,
    /// last project that loaded without errors
    current: Built,
    /// the emoji of the last sources that loaded without errors
    emoji: Arc<Emoji>,
    diags: Vec<Diag>,
    /// last marks that could be read
    marks: Marks,
    marks_diag: Option<Diag>,
    /// last drawings that could be read
    drawn: Drawings,
    drawn_diag: Option<Diag>,
    /// what undo takes back, latest last
    steps: Vec<Step>,
    rebuild_ms: u128,
}

impl State {
    /// Takes the marks and drawings on disk; true when that changes what the page shows.
    fn read_human(&mut self, dir: &Path) -> bool {
        let old = (self.marks.clone(), self.marks_diag.take());
        let old_drawn = (self.drawn.clone(), self.drawn_diag.take());
        match Marks::read(dir) {
            Ok(marks) => self.marks = marks,
            Err(d) => self.marks_diag = Some(d),
        }
        match Drawings::read(dir, &self.current.1) {
            Ok(drawn) => self.drawn = drawn,
            Err(d) => self.drawn_diag = Some(d),
        }
        (&self.marks, &self.marks_diag) != (&old.0, &old.1) || (&self.drawn, &self.drawn_diag) != (&old_drawn.0, &old_drawn.1)
    }
}

struct Server {
    dir: PathBuf,
    state: RwLock<State>,
    listeners: Mutex<Vec<Sender<u64>>>,
}

fn rows(b: &Bitmap) -> Value {
    json!(b.text().lines().collect::<Vec<_>>())
}

fn diags<'a>(list: impl IntoIterator<Item = &'a Diag>) -> Value {
    list.into_iter()
        .map(|d| json!({"file": d.file, "line": d.line, "message": d.message, "warning": d.warning}))
        .collect()
}

impl State {
    /// The base commit may predate a variant; comparing against itself shows no change.
    fn base_of<'a>(&'a self, font: &'a Font) -> &'a Font {
        self.base.1.iter().find(|f| f.variant.id == font.variant.id).unwrap_or(font)
    }

    fn changed(&self, font: &Font, i: usize) -> bool {
        font.glyphs[i].bitmap != self.base_of(font).glyphs[i].bitmap
    }

    /// The mark of a syllable in one variant, and whether its picture there has changed since.
    fn mark(&self, font: &Font, i: usize) -> Option<(&Mark, bool)> {
        let glyph = &font.glyphs[i];
        let mark = self.marks.get(glyph.char, &font.variant.id)?;
        Some((mark, mark.seen != verified::picture(&glyph.bitmap)))
    }

    /// The drawing the font does not match yet; one that it matches has been dealt with.
    fn drawing(&self, font: &Font, i: usize) -> Option<&Bitmap> {
        let glyph = &font.glyphs[i];
        self.drawn.get(glyph.char, &font.variant.id).filter(|b| **b != glyph.bitmap)
    }

    /// What the list and the panel both show of a syllable in one variant.
    fn summary(&self, font: &Font, i: usize) -> Value {
        let mark = self.mark(font, i);
        let (name, reason) = match mark.map(|(m, _)| &m.verdict) {
            None => (None, None),
            Some(Verdict::Verified) => (Some("verified"), None),
            Some(Verdict::Fix(why)) => (Some("fix"), Some(why)),
        };
        json!({
            "mark": name, "stale": mark.is_some_and(|m| m.1), "reason": reason,
            "drawn": self.drawing(font, i).map(rows),
        })
    }

    /// A syllable as it is meant to look in every variant: what was drawn over it, else what the font has.
    fn pictures(&self, i: usize) -> Value {
        self.current.1.iter().map(|f| rows(self.drawing(f, i).unwrap_or(&f.glyphs[i].bitmap))).collect()
    }

    fn variants(&self) -> Value {
        let size = |s: (usize, usize)| [s.0, s.1];
        self.current
            .1
            .iter()
            .map(|f| &f.variant)
            .map(|v| json!({"id": v.id, "cell": size(v.cell), "draw": size(v.draw)}))
            .collect()
    }
}

/// The 2,350 syllables of KS X 1001, which cover nearly all everyday text.
fn is_common(c: char) -> bool {
    static COMMON: OnceLock<HashSet<char>> = OnceLock::new();
    COMMON.get_or_init(|| include_str!("ksx1001.txt").chars().collect()).contains(&c)
}

/// Up to three sentences that use the syllable; a rare one may have none.
fn sentences<'a>(c: char) -> impl Iterator<Item = &'a str> {
    include_str!("sentences.txt").lines().filter(move |line| line.contains(c)).take(3)
}

/// Rows as the page draws them, `#` filled.
fn hashes(rows: Vec<String>) -> Vec<String> {
    rows.into_iter().map(|r| r.replace('@', "#")).collect()
}

fn set(font: &Font, half: bool) -> &Set {
    if half {
        &font.latin.half
    } else {
        &font.latin.proportional
    }
}

fn character(font: &Font, base: &Font, half: bool, c: char) -> Value {
    // a set is empty in a revision older than the ASCII
    let picture = |f: &Font| {
        let set = set(f, half);
        (!set.chars.is_empty()).then(|| hashes(latin::picture_rows(set, set.get(c))))
    };
    json!({"c": c.to_string(), "before": picture(base), "after": picture(font)})
}

/// Every character and ligature of one width, each ligature also as its characters typed apart.
fn ascii(font: &Font, base: &Font, half: bool) -> Value {
    let now = set(font, half);
    // a base with ASCII passed the same check, so it has the same ligatures in the same order
    let ligatures: Vec<Value> = now
        .ligatures
        .iter()
        .enumerate()
        .map(|(i, art)| {
            let old = set(base, half).ligatures.get(i);
            let apart: Vec<String> = now.compose(&art.text).iter().map(|r| r.iter().map(|&on| if on { '#' } else { '.' }).collect()).collect();
            json!({
                "c": art.text, "apart": apart,
                "before": old.map(|old| hashes(latin::picture_rows(set(base, half), old))),
                "after": hashes(latin::picture_rows(now, art)),
            })
        })
        .collect();
    json!({"characters": latin::characters().map(|c| character(font, base, half, c)).collect::<Vec<_>>(), "ligatures": ligatures})
}

/// A line of syllables and ASCII mixed, in one width, and each of its characters before and after.
fn mixed(font: &Font, base: &Font, half: bool, text: &str) -> Value {
    let glyphs: Vec<Value> = text
        .chars()
        .map(|c| match index(c) {
            Some(i) => json!({"c": c.to_string(), "score": font.glyphs[i].score, "before": rows(&base.glyphs[i].bitmap), "after": rows(&font.glyphs[i].bitmap)}),
            None if (' '..='~').contains(&c) => character(font, base, half, c),
            None => json!({"c": c.to_string()}),
        })
        .collect();
    json!({"glyphs": glyphs, "line": hashes(latin::line(font, half, text))})
}

/// Why a candidate lost: the penalties it pays more of than the winner.
fn reason(winner: &[f64], loser: &[f64]) -> String {
    let worse: Vec<String> = TERMS
        .iter()
        .zip(winner.iter().zip(loser))
        .filter(|(_, (w, l))| *l - *w > 1e-9)
        .map(|(name, (w, l))| format!("{name} +{:.2}", l - w))
        .collect();
    if worse.is_empty() {
        "동점: 윗줄 우선 규칙".into()
    } else {
        worse.join(", ")
    }
}

fn piece_json(project: &Project, font: &Font, piece: &Arc<Piece>) -> Value {
    let terms = |t: &[f64]| -> Value { TERMS.iter().zip(t).map(|(n, v)| (n.to_string(), json!(v))).collect::<serde_json::Map<_, _>>().into() };
    let same: Vec<char> = font
        .glyphs
        .iter()
        .filter(|g| {
            g.parts
                .iter()
                .any(|p| (p.1.jamo, p.1.form, p.1.width, p.1.height) == (piece.jamo, piece.form, piece.width, piece.height))
        })
        .map(|g| g.char)
        .collect();
    let candidates: Vec<Value> = piece
        .candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            json!({
                "bitmap": rows(&c.bitmap), "cost": c.cost, "terms": terms(&c.terms), "how": c.how,
                "rejected": (i > 0).then(|| reason(&piece.candidates[0].terms, &c.terms)),
            })
        })
        .collect();
    json!({
        "jamo": piece.jamo.to_string(), "form": piece.form.name(), "width": piece.width, "height": piece.height,
        "sources": piece.sources(project),
        "override": piece.replaced.as_ref().map(|r| rows(&r.0)),
        "candidates": candidates,
        "sameCount": same.len(),
        "same": same.iter().take(400).collect::<String>(),
    })
}

fn frame_text(f: &Frame) -> String {
    let parts: Vec<String> = ["받침", "모음", "모음 둘째"]
        .iter()
        .zip(f)
        .filter(|(_, (size, _))| *size > 0)
        .map(|(name, (size, gap))| format!("{name} {size}px(간격 {gap})"))
        .collect();
    parts.join(" · ")
}

fn variant_json(state: &State, font: &Font, i: usize) -> Value {
    let project = &state.current.0;
    let g = &font.glyphs[i];
    let parts: Vec<Value> = g
        .parts
        .iter()
        .map(|(r, p)| {
            let mut v = piece_json(project, font, p);
            v["at"] = json!([r.x, r.y]);
            v
        })
        .collect();
    let f = &g.frame;
    let shown = json!({
        "id": font.variant.id, "after": rows(&g.bitmap),
        "seen": verified::picture(&g.bitmap), "score": g.score,
        "override": g.replaced.as_ref().map(|r| format!("{}:{}", r.0, r.1)),
        "frame": {
            "chosen": frame_text(&f.frame), "penalty": f.penalty, "total": f.total,
            "others": f.others.iter().map(|o| json!({"frame": frame_text(&o.0), "total": o.1})).collect::<Vec<_>>(),
        },
        "parts": parts,
    });
    let mut out = state.summary(font, i);
    out.as_object_mut().unwrap().extend(shown.as_object().unwrap().clone());
    out
}

fn respond(mut stream: &TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

fn decode(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(if b == b'+' { b' ' } else { b });
        }
    }
    String::from_utf8(out).ok()
}

/// Every emoji as each variant draws it, `null` where the variant has no picture of it. A pixel is
/// `#rrggbb`, or `null` where it is transparent; `mono` is the picture beside it, as of syllables.
fn emoji_json(emoji: &Emoji, fonts: &[Font]) -> Value {
    let drawn: Vec<_> = fonts.iter().map(|f| (&f.variant, emoji.scaled(f.variant.emoji, f.variant.draw.0))).collect();
    let pixels = |p: &Picture| -> Value {
        let row = |y| (0..p.size).map(|x| p.get(x, y).map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))).collect::<Vec<_>>();
        json!((0..p.size).map(row).collect::<Vec<_>>())
    };
    let sequences: BTreeSet<&Vec<u32>> = emoji.sizes.values().flat_map(|p| p.keys()).collect();
    sequences
        .into_iter()
        .map(|sequence| {
            let text: String = sequence.iter().filter_map(|&c| char::from_u32(c)).collect();
            let code = sequence.iter().map(|c| format!("u+{c:04x}")).collect::<Vec<_>>().join(", ");
            let variants: Vec<Value> = drawn
                .iter()
                .map(|(v, pictures)| {
                    let picture = pictures.get(sequence);
                    let size = v.emoji.map(size_name);
                    json!({"v": v.id, "size": size, "rows": picture.map(&pixels), "mono": picture.map(|p| rows(&p.mono))})
                })
                .collect();
            json!({"text": text, "code": code, "variants": variants})
        })
        .collect()
}

fn index(c: char) -> Option<usize> {
    ('가'..='힣').contains(&c).then(|| c as usize - 0xAC00)
}

/// One view of the syllables that pass the filters, or exactly the syllables of `find`. Every variant is
/// reviewed on its own: all but the pictures is about variant `v`, or the first one if there is no such.
fn list(state: &State, query: &HashMap<String, String>) -> Option<Value> {
    // the numbers count from 0 in code point order; coda 0 is none
    let number = |name: &str| query.get(name).map(|v| v.parse::<usize>()).transpose().ok();
    let (cho, jung, jong) = (number("cho")?, number("jung")?, number("jong")?);
    let limit = number("limit")?.unwrap_or(300);
    let common = query.get("common").is_some_and(|v| v == "1");
    let is = |wanted: Option<usize>, n: usize| wanted.is_none_or(|w| w == n);
    let fonts = &state.current.1;
    let font = fonts.iter().find(|f| Some(&f.variant.id) == query.get("v")).unwrap_or(&fonts[0]);
    let glyphs = &font.glyphs;
    let passes = |i: usize| is(cho, i / 588) && is(jung, i / 28 % 21) && is(jong, i % 28) && (!common || is_common(glyphs[i].char));
    let (mut stale, mut unmarked, mut fix, mut verified, mut changed) = (vec![], vec![], vec![], vec![], vec![]);
    let mut passing = 0;
    for i in (0..glyphs.len()).filter(|&i| passes(i)) {
        passing += 1;
        match state.mark(font, i) {
            // a drawing asks for a fix whatever the mark says
            _ if state.drawing(font, i).is_some() => &mut fix,
            None => &mut unmarked,
            Some((_, true)) => &mut stale,
            Some((Mark { verdict: Verdict::Fix(_), .. }, _)) => &mut fix,
            Some((Mark { verdict: Verdict::Verified, .. }, _)) => &mut verified,
        }
        .push(i);
        if state.changed(font, i) {
            changed.push(i);
        }
    }
    let counts = json!({
        "unverified": stale.len() + unmarked.len(), "stale": stale.len(), "fix": fix.len(),
        "verified": verified.len(), "changed": changed.len(), "low": passing,
    });
    let found = if let Some(text) = query.get("find") {
        let mut known = HashSet::new();
        text.chars().filter_map(index).filter(|&i| known.insert(i)).collect()
    } else {
        match query.get("view").map_or("unverified", String::as_str) {
            // what was marked and then changed comes first
            "unverified" => [stale, unmarked].concat(),
            "fix" => fix,
            "verified" => verified,
            "changed" => changed,
            "low" => lowest(font, glyphs.len()).into_iter().filter(|&i| passes(i)).collect(),
            _ => return None,
        }
    };
    let show = |&i: &usize| {
        let mut v = state.summary(font, i);
        v["c"] = glyphs[i].char.to_string().into();
        v["changed"] = state.changed(font, i).into();
        v["pictures"] = state.pictures(i);
        v
    };
    Some(json!({
        "variants": state.variants(), "variant": font.variant.id,
        "glyphs": found.iter().take(limit).map(show).collect::<Vec<_>>(),
        "total": found.len(), "counts": counts,
        "undo": state.steps.last().map(Step::of).map(|(c, v)| json!({"c": c.to_string(), "v": v})),
    }))
}

fn api(state: &State, path: &str, query: &HashMap<String, String>) -> Option<Value> {
    let fonts = &state.current.1;
    // the variant the ASCII is asked about, picked as the list picks it
    let font = fonts.iter().find(|f| Some(&f.variant.id) == query.get("v")).unwrap_or(&fonts[0]);
    let base = state.base_of(font);
    let mut out = match path {
        "/api/list" => list(state, query)?,
        // about a syllable (`c`), sample sentences; without one, a mixed line of the reviewer's
        "/api/text" if query.contains_key("c") => {
            let show = |c: char| match index(c) {
                Some(i) => json!({"c": c.to_string(), "pictures": state.pictures(i)}),
                None => json!({"c": c.to_string()}),
            };
            // the sentences of the syllable, then the reviewer's own text as it was typed
            let own: String = query.get("t").into_iter().flat_map(|t| t.chars()).take(500).collect();
            let lines = sentences(query.get("c")?.parse().ok()?).chain(Some(own.as_str()).filter(|t| !t.trim().is_empty()));
            let lines: Vec<Vec<_>> = lines.map(|line| line.chars().map(show).collect()).collect();
            json!({"variants": state.variants(), "lines": lines})
        }
        "/api/glyph" => {
            let i = index(query.get("c")?.parse().ok()?)?;
            let variants: Vec<Value> = fonts.iter().map(|f| variant_json(state, f, i)).collect();
            json!({"c": fonts[0].glyphs[i].char.to_string(), "variants": variants})
        }
        "/api/text" => {
            let half = query.get("w").is_none_or(|w| w != "proportional");
            let text: String = query.get("t")?.chars().take(500).collect();
            mixed(font, base, half, &text)
        }
        "/api/ascii" => json!({"half": ascii(font, base, true), "proportional": ascii(font, base, false)}),
        "/api/state" => json!({
            "variants": fonts.iter().map(|f| f.variant.id.clone()).collect::<Vec<_>>(),
            "changedTotal": (0..font.glyphs.len()).filter(|&i| state.changed(font, i)).count(),
        }),
        "/api/emoji" => json!({"emoji": emoji_json(&state.emoji, fonts)}),
        _ => return None,
    };
    out["baseAscii"] = state.base.1.iter().any(|f| !f.latin.half.chars.is_empty()).into();
    out["version"] = state.version.into();
    out["diags"] = diags(state.diags.iter().chain(&state.marks_diag).chain(&state.drawn_diag));
    out["rebuildMs"] = json!(state.rebuild_ms as u64);
    Some(out)
}

fn parse(target: &str) -> (&str, HashMap<String, String>) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .filter_map(|(k, v)| Some((k.to_string(), decode(v)?)))
        .collect();
    (path, query)
}

fn answer(server: &Server, target: &str) -> Option<Value> {
    let (path, query) = parse(target);
    api(&server.state.read().unwrap(), path, &query)
}

/// Answers a post with the syllable it changed.
fn post(server: &Server, target: &str) -> Result<Value, Refusal> {
    let (path, query) = parse(target);
    let mut state = server.state.write().unwrap();
    let c = match path {
        "/api/mark" => mark(&mut state, &server.dir, &query)?,
        "/api/draw" => draw(&mut state, &server.dir, &query)?,
        "/api/undo" => undo(&mut state, &server.dir, &query)?,
        _ => return Err(("404 Not Found", "not found".into())),
    };
    let version = state.version;
    drop(state);
    notify_all(server, version);
    Ok(json!({"c": c.to_string()}))
}

/// The marks as they are on disk now: another program, such as git, may have changed them.
fn marks_on_disk(dir: &Path) -> Result<Marks, Refusal> {
    Marks::read(dir).map_err(|d| ("409 Conflict", d.to_string()))
}

fn save(state: &mut State, dir: &Path, marks: Marks) -> Result<(), Refusal> {
    marks.write(dir).map_err(|e| ("500 Internal Server Error", format!("human-verified.txt: {e}")))?;
    state.marks = marks;
    state.marks_diag = None;
    Ok(())
}

fn drawings_on_disk(state: &State, dir: &Path) -> Result<Drawings, Refusal> {
    Drawings::read(dir, &state.current.1).map_err(|d| ("409 Conflict", d.to_string()))
}

fn save_drawings(state: &mut State, dir: &Path, drawn: Drawings) -> Result<(), Refusal> {
    drawn.write(dir).map_err(|e| ("500 Internal Server Error", format!("human-drawn.yaff: {e}")))?;
    state.drawn = drawn;
    state.drawn_diag = None;
    Ok(())
}

/// Marks variant `v` of a syllable `verified` or `fix`, or clears its mark (`none`). `seen` is what the human
/// was looking at: a rebuild in between must not get its new picture marked unseen.
fn mark(state: &mut State, dir: &Path, query: &HashMap<String, String>) -> Result<char, Refusal> {
    let bad = || ("400 Bad Request", "expected c, v, as=verified|fix|none and seen".to_string());
    let field = |name: &str| query.get(name).ok_or_else(bad);
    let c = field("c")?.parse::<char>().map_err(|_| bad())?;
    let i = index(c).ok_or_else(bad)?;
    let v = field("v")?;
    let font = state.current.1.iter().find(|f| f.variant.id == *v).ok_or_else(bad)?;
    let now = verified::picture(&font.glyphs[i].bitmap);
    let verdict = match field("as")?.as_str() {
        "verified" => Some(Verdict::Verified),
        "fix" => Some(Verdict::Fix(verified::one_line(query.get("why").map_or("", String::as_str)))),
        "none" => None,
        _ => return Err(bad()),
    };
    if verdict.is_some() && *field("seen")? != now {
        return Err(("409 Conflict", format!("{c}: 보는 사이에 그림이 바뀌어 표시하지 않았습니다")));
    }
    if verdict == Some(Verdict::Verified) && state.drawing(font, i).is_some() {
        return Err(("409 Conflict", format!("{c}: 고칠 모양을 그려 둔 글자입니다. 이대로 좋으면 그림을 먼저 지우세요")));
    }
    let after = verdict.map(|verdict| Mark { verdict, seen: now });
    let mut marks = marks_on_disk(dir)?;
    let before = marks.get(c, v).cloned();
    if before == after {
        state.marks = marks;
        state.marks_diag = None;
        return Ok(c);
    }
    marks.set(c, v, after.clone());
    save(state, dir, marks)?;
    state.steps.push(Step::Mark(c, v.clone(), before, after));
    Ok(c)
}

/// Rows of `#` and `.` joined by `/`, of exactly this size.
fn picture(text: &str, (width, height): (usize, usize)) -> Option<Bitmap> {
    let rows: Vec<&str> = text.split('/').collect();
    let mut out = Bitmap::new(width, height);
    if rows.len() != height || rows.iter().any(|row| row.len() != width) {
        return None;
    }
    for (y, row) in rows.iter().enumerate() {
        for (x, p) in row.bytes().enumerate() {
            match p {
                b'#' => out.set(x, y),
                b'.' => {}
                _ => return None,
            }
        }
    }
    Some(out)
}

/// Keeps `rows` as what variant `v` of a syllable should look like; without `rows`, or with those the font
/// already draws, the drawing goes away. An empty picture is kept: it is where a new drawing may start.
fn draw(state: &mut State, dir: &Path, query: &HashMap<String, String>) -> Result<char, Refusal> {
    let bad = || ("400 Bad Request", "expected c, v and the rows of a whole glyph".to_string());
    let c = query.get("c").and_then(|c| c.parse::<char>().ok()).ok_or_else(bad)?;
    let i = index(c).ok_or_else(bad)?;
    let v = query.get("v").ok_or_else(bad)?;
    let font = state.current.1.iter().find(|f| f.variant.id == *v).ok_or_else(bad)?;
    let after = match query.get("rows") {
        Some(rows) => Some(picture(rows, font.variant.draw).ok_or_else(bad)?).filter(|b| *b != font.glyphs[i].bitmap),
        None => None,
    };
    let mut drawn = drawings_on_disk(state, dir)?;
    let before = drawn.get(c, v).cloned();
    if before == after {
        state.drawn = drawn;
        state.drawn_diag = None;
        return Ok(c);
    }
    drawn.set(c, v, after.clone());
    save_drawings(state, dir, drawn)?;
    state.steps.push(Step::Draw(c, v.clone(), before, after));
    Ok(c)
}

/// Takes back the last step, unless the file has since said something else of that syllable. With `c`, only
/// a step on that syllable: the page that shows no other may not have heard of the latest one.
fn undo(state: &mut State, dir: &Path, query: &HashMap<String, String>) -> Result<char, Refusal> {
    let Some(step) = state.steps.last().cloned() else {
        return Err(("409 Conflict", "되돌릴 것이 없습니다".into()));
    };
    let c = step.of().0;
    if query.get("c").is_some_and(|only| only.chars().ne([c])) {
        return Err(("409 Conflict", format!("{c}: 마지막 표시나 그림이 화면에 없는 글자의 것이라 되돌리지 않았습니다")));
    }
    let moved_on = |state: &mut State, what: &str| {
        state.steps.pop();
        Err(("409 Conflict", format!("{c}: 그 뒤에 {what} 따로 바뀌어 되돌리지 않았습니다")))
    };
    match step {
        Step::Mark(_, v, before, after) => {
            let mut marks = marks_on_disk(dir)?;
            if marks.get(c, &v) != after.as_ref() {
                return moved_on(state, "표시가");
            }
            marks.set(c, &v, before);
            save(state, dir, marks)?;
        }
        Step::Draw(_, v, before, after) => {
            let mut drawn = drawings_on_disk(state, dir)?;
            if drawn.get(c, &v) != after.as_ref() {
                return moved_on(state, "그림이");
            }
            drawn.set(c, &v, before);
            save_drawings(state, dir, drawn)?;
        }
    }
    state.steps.pop();
    Ok(c)
}

fn notify_all(server: &Server, version: u64) {
    server.listeners.lock().unwrap().retain(|l| l.send(version).is_ok());
}

fn subscribe(server: &Server) -> Receiver<u64> {
    let (send, receive) = channel();
    server.listeners.lock().unwrap().push(send);
    receive
}

fn handle(server: &Server, stream: TcpStream, port: u16) -> std::io::Result<()> {
    let mut reader = BufReader::new(&stream);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let (mut host, mut origin) = (String::new(), String::new());
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_string();
            } else if name.eq_ignore_ascii_case("origin") {
                origin = value.trim().to_string();
            }
        }
    }
    // a foreign Host means another site resolved its name to us
    if host != format!("localhost:{port}") && host != format!("127.0.0.1:{port}") {
        return respond(&stream, "403 Forbidden", "text/plain", b"localhost only");
    }
    let mut words = request.split_whitespace();
    let target = match (words.next(), words.next()) {
        (Some("GET"), Some(target)) => target,
        // any page the browser has open can post to us, but not under our origin
        (Some("POST"), Some(_)) if origin != format!("http://{host}") => {
            return respond(&stream, "403 Forbidden", "text/plain", b"same origin only");
        }
        (Some("POST"), Some(target)) => {
            return match post(server, target) {
                Ok(v) => respond(&stream, "200 OK", "application/json", v.to_string().as_bytes()),
                Err((status, message)) => respond(&stream, status, "text/plain", message.as_bytes()),
            };
        }
        _ => return respond(&stream, "405 Method Not Allowed", "text/plain", b"GET or POST only"),
    };
    match target.split('?').next().unwrap_or(target) {
        "/" => respond(&stream, "200 OK", "text/html", include_bytes!("review.html")),
        path if path.starts_with("/reference/") => match REFERENCES.iter().find(|(name, _)| path["/reference/".len()..] == **name) {
            Some((_, font)) => respond(&stream, "200 OK", "application/octet-stream", font),
            None => respond(&stream, "404 Not Found", "text/plain", b"not found"),
        },
        "/events" => {
            let receive = subscribe(server);
            let mut out = &stream;
            write!(out, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\n\r\n")?;
            let version = server.state.read().unwrap().version;
            write!(out, "data: {version}\n\n")?;
            for version in receive {
                write!(out, "data: {version}\n\n")?;
            }
            Ok(())
        }
        _ => match answer(server, target) {
            Some(v) => respond(&stream, "200 OK", "application/json", v.to_string().as_bytes()),
            None => respond(&stream, "404 Not Found", "text/plain", b"not found"),
        },
    }
}

fn reload(server: &Server, cache: &Cache) {
    let start = Instant::now();
    let checked = crate::check::check_dir(&server.dir, cache);
    let mut state = server.state.write().unwrap();
    state.diags = checked.diags;
    if let Some(result) = checked.result {
        state.current = Arc::new(result);
        state.emoji = Arc::new(checked.emoji);
    }
    state.read_human(&server.dir);
    state.rebuild_ms = start.elapsed().as_millis();
    state.version += 1;
    let version = state.version;
    eprintln!("rebuilt #{version} in {} ms", state.rebuild_ms);
    drop(state);
    notify_all(server, version);
}

/// A project and its comparison base, without the HTTP front.
pub struct Review {
    server: Arc<Server>,
    cache: Arc<Cache>,
}

impl Review {
    pub fn open(dir: &Path, base: &str) -> Result<Review, String> {
        let dir: PathBuf = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
        let cache = Arc::new(Cache::default());
        let failed = |what: &str, list: &[Diag]| format!("{what} does not build:\n{}", list.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"));
        let files = project::read_git(&dir, base).map_err(|d| d.to_string())?;
        let checked = check_base(&files, &format!("{base}:"), &cache);
        let base_built: Built = Arc::new(checked.result.ok_or_else(|| failed(&format!("base {base}"), &checked.diags))?);
        let checked = crate::check::check_dir(&dir, &cache);
        // a broken working copy still opens: the page shows the error over the base glyphs
        let emoji = Arc::new(if checked.result.is_some() { checked.emoji } else { Emoji::default() });
        let current = checked.result.map(Arc::new).unwrap_or_else(|| base_built.clone());
        let mut state = State {
            version: 1,
            base: base_built,
            current,
            emoji,
            diags: checked.diags,
            marks: Marks::default(),
            marks_diag: None,
            drawn: Drawings::default(),
            drawn_diag: None,
            steps: Vec::new(),
            rebuild_ms: 0,
        };
        state.read_human(&dir);
        let server = Arc::new(Server {
            dir,
            state: RwLock::new(state),
            listeners: Mutex::new(Vec::new()),
        });
        Ok(Review { server, cache })
    }

    /// Rebuilds from the files on disk and notifies the listeners.
    pub fn reload(&self) {
        reload(&self.server, &self.cache);
    }

    /// Rebuilds whenever a source is saved, until the returned watcher is dropped.
    pub fn watch(&self) -> Result<notify::RecommendedWatcher, String> {
        let (send, events) = channel();
        let mut watcher = notify::recommended_watcher(send).map_err(|e| e.to_string())?;
        watcher
            .watch(&self.server.dir, RecursiveMode::Recursive)
            .map_err(|e| format!("watch {}: {e}", self.server.dir.display()))?;
        let (server, cache) = (self.server.clone(), self.cache.clone());
        std::thread::spawn(move || {
            let of_human = |p: &PathBuf| {
                let name = p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
                [verified::STEM, drawn::STEM].iter().any(|stem| name.starts_with(stem))
            };
            while let Ok(first) = events.recv() {
                let (mut sources, mut human) = (false, false);
                let mut next = Some(first);
                while let Some(event) = next {
                    match event {
                        Ok(e) if matches!(e.kind, EventKind::Access(_)) => {}
                        // marking a syllable or drawing over it changes no picture, so it must not cost a rebuild
                        Ok(e) if !e.paths.is_empty() && e.paths.iter().all(of_human) => human = true,
                        Ok(_) => sources = true,
                        Err(e) => eprintln!("error: watching sources: {e}"),
                    }
                    // editors write in several steps; wait for them to finish
                    next = events.recv_timeout(Duration::from_millis(30)).ok();
                }
                if sources {
                    reload(&server, &cache);
                } else if human {
                    let mut state = server.state.write().unwrap();
                    let (changed, version) = (state.read_human(&server.dir), state.version);
                    drop(state);
                    // our own write is already known and announced
                    if changed {
                        notify_all(&server, version);
                    }
                }
            }
        });
        Ok(watcher)
    }

    /// Receives the version number after every rebuild and every changed mark or drawing.
    pub fn changes(&self) -> Receiver<u64> {
        subscribe(&self.server)
    }

    /// The JSON the page gets for a request such as `/api/list?view=low`.
    pub fn get(&self, target: &str) -> Option<Value> {
        answer(&self.server, target)
    }

    /// What the page posts, such as `/api/mark?c=가&v=8&as=verified&seen=...`; the error is the HTTP status and message.
    pub fn post(&self, target: &str) -> Result<Value, Refusal> {
        post(&self.server, target)
    }
}

pub fn serve(dir: &Path, base: &str, port: u16) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("cannot listen on 127.0.0.1:{port}: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let review = Review::open(dir, base)?;
    let _watcher = review.watch()?;
    // a save between the first read and the start of watching would otherwise be missed
    review.reload();
    println!("review: http://127.0.0.1:{port}/ (base {base})");
    for stream in listener.incoming() {
        let stream = stream.map_err(|e| e.to_string())?;
        let server = review.server.clone();
        std::thread::spawn(move || {
            if let Err(e) = handle(&server, stream, port) {
                // the browser closing its event stream is the normal end of one
                if e.kind() != std::io::ErrorKind::BrokenPipe {
                    eprintln!("error: {e}");
                }
            }
        });
    }
    Ok(())
}
