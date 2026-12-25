//! The read-only review page on localhost. Saving a source pushes an event over SSE.

use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use notify::{EventKind, RecursiveMode, Watcher};
use serde_json::{json, Value};

use crate::check::{check_base, lowest};
use crate::emoji::{size_name, Emoji, Picture};
use crate::engine::{Bitmap, TERMS};
use crate::latin::{self, Set};
use crate::project::{self, Project};
use crate::source::Diag;
use crate::typeset::{Cache, Font, Frame, Glyph, Piece};

type Built = Arc<(Project, Vec<Font>)>;

struct State {
    version: u64,
    base: Built,
    /// last project that loaded without errors
    current: Built,
    /// the emoji of the last sources that loaded without errors
    emoji: Arc<Emoji>,
    diags: Vec<Diag>,
    rebuild_ms: u128,
}

struct Server {
    state: RwLock<State>,
    listeners: Mutex<Vec<Sender<u64>>>,
}

fn rows(b: &Bitmap) -> Value {
    json!(b.text().lines().collect::<Vec<_>>())
}

fn diags(list: &[Diag]) -> Value {
    list.iter()
        .map(|d| json!({"file": d.file, "line": d.line, "message": d.message, "warning": d.warning}))
        .collect()
}

fn summary(font: &Font, base: &Font, index: usize) -> Value {
    let (g, b) = (&font.glyphs[index], &base.glyphs[index]);
    json!({"c": g.char.to_string(), "score": g.score, "before": rows(&b.bitmap), "after": rows(&g.bitmap)})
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

fn changed(font: &Font, base: &Font) -> Vec<usize> {
    (0..font.glyphs.len()).filter(|&i| font.glyphs[i].bitmap != base.glyphs[i].bitmap).collect()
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

fn glyph_json(project: &Project, font: &Font, base: &Font, index: usize) -> Value {
    let g: &Glyph = &font.glyphs[index];
    let mut out = summary(font, base, index);
    let parts: Vec<Value> = g
        .parts
        .iter()
        .map(|(r, p)| {
            let mut v = piece_json(project, font, p);
            v["at"] = json!([r.x, r.y]);
            v
        })
        .collect();
    out["parts"] = parts.into();
    out["override"] = json!(g.replaced.as_ref().map(|r| format!("{}:{}", r.0, r.1)));
    let f = &g.frame;
    out["frame"] = json!({
        "chosen": frame_text(&f.frame), "penalty": f.penalty, "total": f.total,
        "others": f.others.iter().map(|o| json!({"frame": frame_text(&o.0), "total": o.1})).collect::<Vec<_>>(),
    });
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

fn api(state: &State, path: &str, query: &HashMap<String, String>) -> Option<Value> {
    let (project, fonts) = &*state.current;
    let id = query.get("v").map(String::as_str);
    let at = fonts.iter().position(|f| Some(f.variant.id.as_str()) == id).unwrap_or(0);
    let font = &fonts[at];
    // the base commit may predate a variant; comparing against itself shows no change
    let base = state.base.1.iter().find(|f| f.variant.id == font.variant.id).unwrap_or(font);
    let index = |c: char| ('가'..='힣').contains(&c).then(|| c as usize - 0xAC00);
    let mut out = match path {
        "/api/state" => {
            let list = changed(font, base);
            json!({
                "variants": fonts.iter().map(|f| f.variant.id.clone()).collect::<Vec<_>>(),
                "changedTotal": list.len(),
                "changed": list.iter().take(300).map(|&i| summary(font, base, i)).collect::<Vec<_>>(),
            })
        }
        "/api/low" => json!({"glyphs": lowest(font, 200).into_iter().map(|i| summary(font, base, i)).collect::<Vec<_>>()}),
        "/api/text" => {
            let half = query.get("w").is_none_or(|w| w != "proportional");
            let text: String = query.get("t")?.chars().take(500).collect();
            let glyphs: Vec<Value> = text
                .chars()
                .map(|c| match index(c) {
                    Some(i) => summary(font, base, i),
                    None if (' '..='~').contains(&c) => character(font, base, half, c),
                    None => json!({"c": c.to_string()}),
                })
                .collect();
            json!({"glyphs": glyphs, "line": hashes(latin::line(font, half, &text))})
        }
        "/api/ascii" => json!({"half": ascii(font, base, true), "proportional": ascii(font, base, false)}),
        "/api/emoji" => json!({"emoji": emoji_json(&state.emoji, fonts)}),
        "/api/glyph" => glyph_json(project, font, base, index(query.get("c")?.chars().next()?)?),
        _ => return None,
    };
    out["baseAscii"] = state.base.1.iter().any(|f| !f.latin.half.chars.is_empty()).into();
    out["version"] = state.version.into();
    out["diags"] = diags(&state.diags);
    out["rebuildMs"] = json!(state.rebuild_ms as u64);
    Some(out)
}

fn answer(server: &Server, target: &str) -> Option<Value> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query: HashMap<String, String> = query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .filter_map(|(k, v)| Some((k.to_string(), decode(v)?)))
        .collect();
    api(&server.state.read().unwrap(), path, &query)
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
    let mut host = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_string();
            }
        }
    }
    // a foreign Host means another site resolved its name to us
    if host != format!("localhost:{port}") && host != format!("127.0.0.1:{port}") {
        return respond(&stream, "403 Forbidden", "text/plain", b"localhost only");
    }
    let mut words = request.split_whitespace();
    let (Some("GET"), Some(target)) = (words.next(), words.next()) else {
        return respond(&stream, "405 Method Not Allowed", "text/plain", b"read only");
    };
    match target.split('?').next().unwrap_or(target) {
        "/" => respond(&stream, "200 OK", "text/html", include_bytes!("review.html")),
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

fn reload(server: &Server, dir: &Path, cache: &Cache) {
    let start = Instant::now();
    let checked = crate::check::check_dir(dir, cache);
    let mut state = server.state.write().unwrap();
    state.diags = checked.diags;
    if let Some(result) = checked.result {
        state.current = Arc::new(result);
        state.emoji = Arc::new(checked.emoji);
    }
    state.rebuild_ms = start.elapsed().as_millis();
    state.version += 1;
    let version = state.version;
    eprintln!("rebuilt #{version} in {} ms", state.rebuild_ms);
    drop(state);
    server.listeners.lock().unwrap().retain(|l| l.send(version).is_ok());
}

/// A project and its comparison base, without the HTTP front.
pub struct Review {
    server: Arc<Server>,
    dir: PathBuf,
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
        let server = Arc::new(Server {
            state: RwLock::new(State {
                version: 1,
                base: base_built,
                current,
                emoji,
                diags: checked.diags,
                rebuild_ms: 0,
            }),
            listeners: Mutex::new(Vec::new()),
        });
        Ok(Review { server, dir, cache })
    }

    /// Rebuilds from the files on disk and notifies the listeners.
    pub fn reload(&self) {
        reload(&self.server, &self.dir, &self.cache);
    }

    /// Rebuilds whenever a source is saved, until the returned watcher is dropped.
    pub fn watch(&self) -> Result<notify::RecommendedWatcher, String> {
        let (send, events) = channel();
        let mut watcher = notify::recommended_watcher(send).map_err(|e| e.to_string())?;
        watcher
            .watch(&self.dir, RecursiveMode::Recursive)
            .map_err(|e| format!("watch {}: {e}", self.dir.display()))?;
        let (server, dir, cache) = (self.server.clone(), self.dir.clone(), self.cache.clone());
        std::thread::spawn(move || {
            let relevant = |e: &notify::Result<notify::Event>| match e {
                Ok(e) => !matches!(e.kind, EventKind::Access(_)),
                Err(e) => {
                    eprintln!("error: watching sources: {e}");
                    false
                }
            };
            while let Ok(event) = events.recv() {
                if !relevant(&event) {
                    continue;
                }
                // editors write in several steps; wait for them to finish
                while events.recv_timeout(Duration::from_millis(30)).is_ok() {}
                reload(&server, &dir, &cache);
            }
        });
        Ok(watcher)
    }

    /// Receives the new version number after every rebuild.
    pub fn changes(&self) -> Receiver<u64> {
        subscribe(&self.server)
    }

    /// The JSON the page gets for a request such as `/api/state?v=8`.
    pub fn get(&self, target: &str) -> Option<Value> {
        answer(&self.server, target)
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
