//! Saving a source must reach a connected page with the changed syllables.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bitkodi::review::Review;
use common::{copy_latin, copy_project, run, source_project, Temp, BIN};
use serde_json::Value;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

/// A server for the project in `temp`, and its address.
fn serve(temp: &Temp) -> (Server, String) {
    let mut server = Server(
        Command::new(BIN)
            .args(["review", temp.0.to_str().unwrap(), "--port", "0"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(server.0.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let address = line
        .split("http://")
        .nth(1)
        .and_then(|s| s.split('/').next())
        .unwrap_or_else(|| panic!("no address in `{line}`"))
        .to_string();
    (server, address)
}

fn request(address: &str, path: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
    stream
}

fn get(address: &str, path: &str) -> Value {
    let mut text = String::new();
    request(address, path).read_to_string(&mut text).unwrap();
    serde_json::from_str(text.split_once("\r\n\r\n").unwrap().1).unwrap()
}

fn next_event(events: &mut impl BufRead) -> u64 {
    loop {
        let mut line = String::new();
        assert_ne!(events.read_line(&mut line).unwrap(), 0, "event stream closed");
        if let Some(version) = line.strip_prefix("data: ") {
            return version.trim().parse().unwrap();
        }
    }
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn commit(dir: &Path) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", "base"]);
}

/// A copy of the project committed as the comparison base.
fn committed_project() -> Temp {
    let temp = Temp::new("review");
    copy_project(&temp.0);
    git(&temp.0, &["init", "-q"]);
    commit(&temp.0);
    temp
}

/// The same file without the tick of ㅏ, so that it reads as ㅣ.
fn without_tick(vowel: &str) -> String {
    let lines: Vec<&str> = vowel.lines().filter(|l| *l != "path d=\"M0 8 H16\"").collect();
    assert_ne!(lines.len(), vowel.lines().count());
    lines.join("\n")
}

fn encode(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

/// Marks the first variant of a glyph.
fn mark_target(glyph: &Value, how: &str) -> String {
    mark_variant(glyph, 0, how)
}

fn mark_variant(glyph: &Value, v: usize, how: &str) -> String {
    let field = |value: &Value| encode(value.as_str().unwrap());
    let variant = &glyph["variants"][v];
    format!("/api/mark?c={}&v={}&as={how}&seen={}", field(&glyph["c"]), field(&variant["id"]), field(&variant["seen"]))
}

fn names(list: &Value) -> String {
    list["glyphs"].as_array().unwrap().iter().map(|g| g["c"].as_str().unwrap()).collect()
}

/// The pipeline behind the page, without a socket or a file watcher: rebuild and response.
#[test]
fn saving_rebuilds_and_the_responses_show_it() {
    let temp = committed_project();
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let changes = review.changes();
    let wait = || {
        review.reload();
        changes.try_recv().expect("a rebuild notifies listeners");
    };
    let get = |target: &str| review.get(target).unwrap();
    let glyph = |c: char| get(&format!("/api/glyph?c={}", encode(&c.to_string())));
    assert_eq!(get("/api/list?view=changed")["total"], 0);

    let vowel = temp.0.join("vowel/ㅏ.stroke");
    let original = std::fs::read_to_string(&vowel).unwrap();
    let saved = Instant::now();
    std::fs::write(&vowel, without_tick(&original)).unwrap();
    wait();
    let list = get("/api/list?view=changed");
    println!(
        "save, rebuild and response (no watcher, HTTP or browser): {:?}, rebuild {} ms",
        saved.elapsed(),
        list["rebuildMs"]
    );
    assert!(list["total"].as_u64().unwrap() > 0);
    assert_eq!(list["counts"]["changed"], list["total"]);
    assert_eq!(list["glyphs"][0]["changed"], true);

    // the detail view: pieces, penalties, rejected candidates, in every variant
    let detail = glyph('를');
    let ids: Vec<&str> = detail["variants"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["8", "8x2", "16"]);
    let part = &detail["variants"][0]["parts"][0];
    assert!(part["sources"][0].as_str().unwrap().ends_with("ㄹ.stroke"));
    assert!(part["candidates"][0]["terms"]["proportion"].is_number());
    assert!(part["candidates"][1]["rejected"].is_string());
    assert!(part["sameCount"].as_u64().unwrap() > 1);

    // sample text: sentences that already use the syllable, and what the reviewer typed, untouched
    let lines = |path: &str| -> Vec<String> {
        let line = |l: &Value| l.as_array().unwrap().iter().map(|g| g["c"].as_str().unwrap()).collect();
        get(path)["lines"].as_array().unwrap().iter().map(line).collect()
    };
    let written = lines("/api/text?c=%EB%A5%BC");
    assert_eq!(written.len(), 3);
    assert!(written.iter().all(|line| line.contains('를')), "{written:?}");
    assert!(lines("/api/text?c=%EB%B7%81&t=%20").is_empty());
    assert_eq!(lines("/api/text?c=%EB%B7%81&t=%EA%B0%80%20%EB%82%98"), ["가 나"]);
    let text = get("/api/text?c=%EB%B7%81&t=%EA%B0%80%20%EB%82%98");
    assert_eq!(text["lines"][0][0]["pictures"].as_array().unwrap().len(), 3);
    assert!(text["lines"][0][1]["pictures"].is_null());

    // a broken file is reported with its line while the last good glyphs stay
    std::fs::write(&vowel, format!("{original}circle\n")).unwrap();
    wait();
    let list = get("/api/list?view=changed");
    let diag = &list["diags"][0];
    assert!(diag["file"].as_str().unwrap().ends_with("vowel/ㅏ.stroke"), "{diag}");
    assert_eq!(diag["line"], original.lines().count() + 1);
    assert!(list["total"].as_u64().unwrap() > 0);

    std::fs::write(&vowel, original).unwrap();
    wait();
    let list = get("/api/list?view=changed");
    assert_eq!(list["total"], 0);
    assert_eq!(list["diags"].as_array().unwrap().len(), 0);

    // an edited consonant reaches far more boxes than a vowel does
    let consonant = temp.0.join("consonant/ㄹ.stroke");
    let text = std::fs::read_to_string(&consonant).unwrap();
    let saved = Instant::now();
    std::fs::write(&consonant, text.replace("M0 8 V16 H16", "M0 8 V15 H16")).unwrap();
    wait();
    get("/api/list");
    println!("consonant save, rebuild and response: {:?}", saved.elapsed());
}

#[test]
fn the_list_narrows_by_jamo_and_finds_syllables() {
    let temp = committed_project();
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let get = |target: &str| review.get(target).unwrap();
    assert_eq!(get("/api/list")["total"], 11172);
    assert_eq!(get("/api/list?common=1")["total"], 2350);
    assert_eq!(names(&get("/api/list")).chars().count(), 300);
    // ㄱ, ㅏ, no coda; then every coda
    assert_eq!(names(&get("/api/list?cho=0&jung=0&jong=0")), "가");
    let all = get("/api/list?cho=0&jung=0");
    assert_eq!(all["total"], 28);
    assert_eq!(all["counts"]["unverified"], 28);
    assert_eq!(names(&get("/api/list?cho=0&jung=0&common=1&limit=3")), "가각간");
    // finding wins over the view and the filters, in the order typed
    assert_eq!(names(&get(&format!("/api/list?view=fix&cho=5&common=1&find={}", encode("뷁 a가뷁")))), "뷁가");
    assert!(review.get("/api/list?cho=x").is_none());
    assert!(review.get("/api/list?view=nothing").is_none());

    // the lowest scores of the variant come first
    for (v, id) in ["8", "8x2", "16"].iter().enumerate() {
        let list = get(&format!("/api/list?v={id}&view=low&cho=0&jung=0"));
        assert_eq!((&list["variant"], &list["total"]), (&serde_json::json!(id), &serde_json::json!(28)));
        let scores: Vec<f64> = names(&list)
            .chars()
            .map(|c| get(&format!("/api/glyph?c={}", encode(&c.to_string())))["variants"][v]["score"].as_f64().unwrap())
            .collect();
        assert!(scores.is_sorted(), "{id}: {scores:?}");
    }
    assert_eq!(get("/api/list?v=none")["variant"], "8");
}

/// 8 may be done while the others still wait: what happens to one variant is nothing to the others.
#[test]
fn every_variant_is_reviewed_on_its_own() {
    let temp = committed_project();
    let file = temp.0.join("human-verified.txt");
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let ga = || review.get("/api/glyph?c=%EA%B0%80").unwrap();
    let state = || -> Vec<(Value, bool)> { ga()["variants"].as_array().unwrap().iter().map(|v| (v["mark"].clone(), v["stale"] == true)).collect() };
    let found = |id: &str, view: &str| names(&review.get(&format!("/api/list?v={id}&view={view}&cho=0&jung=0&jong=0")).unwrap());
    let (none, verified, fix) = ((Value::Null, false), (Value::from("verified"), false), (Value::from("fix"), false));

    review.post(&mark_variant(&ga(), 0, "verified")).unwrap();
    assert_eq!(state(), [verified.clone(), none.clone(), none.clone()]);
    assert_eq!([found("8", "verified"), found("8x2", "verified"), found("16", "unverified")], ["가", "", "가"]);
    review.post(&mark_variant(&ga(), 2, "fix")).unwrap();
    assert_eq!(state(), [verified.clone(), none.clone(), fix.clone()]);
    let text = std::fs::read_to_string(&file).unwrap();
    let heads: Vec<&str> = text.lines().map(|l| l.rsplit_once(' ').unwrap().0).collect();
    assert_eq!(heads, ["가@16 fix", "가@8 verified"]);
    let undo = review.get("/api/list").unwrap()["undo"].clone();
    assert_eq!(undo, serde_json::json!({"c": "가", "v": "16"}));

    // a drawing over 16 asks for a fix of 16 alone, and 8 can still be marked
    let blank = [".".repeat(14).as_str(); 14].join("/");
    review.post("/api/undo").unwrap();
    review.post(&format!("/api/draw?c={}&v=16&rows={blank}", encode("가"))).unwrap();
    assert_eq!([found("16", "fix"), found("8", "fix"), found("8", "verified")], ["가", "", "가"]);
    assert_eq!(review.post(&mark_variant(&ga(), 2, "verified")).unwrap_err().0, "409 Conflict");
    review.post(&mark_variant(&ga(), 1, "verified")).unwrap();

    // when only 8x2 is drawn differently, 8 stays done
    let dot = format!("    @{}\n", ".".repeat(13)) + &format!("    {}\n", ".".repeat(14)).repeat(13);
    std::fs::create_dir_all(temp.0.join("overrides")).unwrap();
    std::fs::write(temp.0.join("overrides/test.yaff"), format!("가@8x2:\n{dot}")).unwrap();
    review.reload();
    assert_eq!(state(), [verified.clone(), (Value::from("verified"), true), none]);

    // a mark that does not say which variant is refused, in a post and in the file
    let whole = mark_variant(&ga(), 0, "verified").replace("&v=%38", "");
    assert_eq!(review.post(&whole).unwrap_err().0, "400 Bad Request");
    std::fs::write(&file, "가 verified 8=7x7:00 16=14x14:00\n").unwrap();
    review.reload();
    assert_eq!(review.post(&mark_variant(&ga(), 0, "none")).unwrap_err().0, "409 Conflict");
}

/// A human marks one syllable: it is kept on disk, and only for the pictures that were seen.
#[test]
fn a_mark_lasts_until_the_picture_changes() {
    let temp = committed_project();
    let file = temp.0.join("human-verified.txt");
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let glyph = |review: &Review, c: &str| review.get(&format!("/api/glyph?c={}", encode(c))).unwrap();
    let list = |query: &str| review.get(&format!("/api/list?{query}")).unwrap();
    let seen = glyph(&review, "가");
    assert!(seen["variants"][0]["mark"].is_null());

    assert_eq!(review.post(&mark_target(&seen, "verified")).unwrap()["c"], "가");
    assert_eq!(glyph(&review, "가")["variants"][0]["mark"], "verified");
    assert_eq!(names(&list("view=verified")), "가");
    assert_eq!(list("")["counts"]["verified"], 1);
    assert!(!names(&list("")).contains('가'));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("가@8 verified 7x7:") && text.lines().count() == 1, "{text}");
    assert_eq!(
        glyph(&Review::open(&temp.0, "HEAD").unwrap(), "가")["variants"][0]["mark"],
        "verified",
        "kept across restarts"
    );

    // 각 is to be fixed, 간 is fine; ㅏ loses its tick, and both come first, the reason still there
    let why = encode(" 받침이\n너무 -- 넓다 ");
    review.post(&format!("{}&why={why}", mark_target(&glyph(&review, "각"), "fix"))).unwrap();
    assert_eq!(names(&list("view=fix")), "각");
    review.post(&mark_target(&glyph(&review, "간"), "verified")).unwrap();
    review.post(&mark_target(&seen, "none")).unwrap();
    let vowel = temp.0.join("vowel/ㅏ.stroke");
    let original = std::fs::read_to_string(&vowel).unwrap();
    std::fs::write(&vowel, without_tick(&original)).unwrap();
    review.reload();
    let first = list("limit=3");
    assert_eq!(names(&first), "각간가");
    assert_eq!(first["counts"]["stale"], 2);
    assert_eq!(first["glyphs"][0]["mark"], "fix");
    assert_eq!(first["glyphs"][0]["stale"], true);
    assert_eq!(first["glyphs"][0]["reason"], "받침이 너무 -- 넓다");
    assert_eq!(names(&list("view=fix")), "");
    for how in ["verified", "fix"] {
        assert_eq!(review.post(&mark_target(&seen, how)).unwrap_err().0, "409 Conflict", "not the picture on screen");
    }
    assert!(glyph(&review, "가")["variants"][0]["mark"].is_null());

    std::fs::write(&vowel, original).unwrap();
    review.reload();
    assert_eq!(names(&list("view=fix")), "각", "the marked picture is back");
    assert_eq!(names(&list("view=verified")), "간");

    // a merge conflict is reported, and never overwritten
    let broken = format!("{}<<<<<<< HEAD\n", std::fs::read_to_string(&file).unwrap());
    std::fs::write(&file, &broken).unwrap();
    review.reload();
    let diag = list("")["diags"][0].clone();
    assert!(diag["file"].as_str().unwrap().ends_with("human-verified.txt"), "{diag}");
    assert_eq!(diag["line"], 3);
    assert_eq!(review.post(&mark_target(&seen, "verified")).unwrap_err().0, "409 Conflict");
    assert_eq!(review.post("/api/undo").unwrap_err().0, "409 Conflict");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

#[test]
fn undo_takes_back_the_latest_marks_one_by_one() {
    let temp = committed_project();
    let file = temp.0.join("human-verified.txt");
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let ga = || review.get("/api/glyph?c=%EA%B0%80").unwrap();
    let last = || review.get("/api/list?limit=1").unwrap()["undo"].clone();
    assert!(last().is_null());
    assert_eq!(review.post("/api/undo").unwrap_err().0, "409 Conflict");

    review.post(&format!("{}&why=x", mark_target(&ga(), "fix"))).unwrap();
    review.post(&mark_target(&ga(), "verified")).unwrap();
    review.post(&mark_target(&ga(), "verified")).unwrap(); // changes nothing, so there is nothing to take back
    assert_eq!(last()["c"], "가");
    assert_eq!(review.post("/api/undo").unwrap()["c"], "가");
    assert_eq!(ga()["variants"][0]["mark"], "fix");
    assert_eq!(ga()["variants"][0]["reason"], "x");
    review.post("/api/undo").unwrap();
    assert!(ga()["variants"][0]["mark"].is_null() && last().is_null());

    // the mark is no longer what that step left, such as after a git checkout: it is not overwritten
    review.post(&mark_target(&ga(), "verified")).unwrap();
    std::fs::write(&file, "").unwrap();
    assert_eq!(review.post("/api/undo").unwrap_err().0, "409 Conflict");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
}

/// A page that shows one syllable asks to undo that one only: another window may have added a step since.
#[test]
fn undo_of_one_syllable_leaves_the_step_of_another() {
    let temp = committed_project();
    let file = temp.0.join("human-verified.txt");
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let glyph = |c: &str| review.get(&format!("/api/glyph?c={}", encode(c))).unwrap();
    review.post(&mark_target(&glyph("가"), "verified")).unwrap();
    review.post(&mark_target(&glyph("나"), "verified")).unwrap();
    let both = std::fs::read_to_string(&file).unwrap();

    assert_eq!(review.post(&format!("/api/undo?c={}", encode("가"))).unwrap_err().0, "409 Conflict");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), both);
    assert_eq!(review.post(&format!("/api/undo?c={}", encode("나"))).unwrap()["c"], "나");
}

/// The human draws over a glyph: the picture is kept beside the sources until the font draws it.
#[test]
fn a_drawing_is_kept_until_the_font_matches_it() {
    let temp = committed_project();
    let file = temp.0.join("human-drawn.yaff");
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let glyph = |review: &Review, c: &str| review.get(&format!("/api/glyph?c={}", encode(c))).unwrap();
    let list = |query: &str| review.get(&format!("/api/list?{query}")).unwrap();
    let drawn = |c: &str, v: usize| glyph(&review, c)["variants"][v]["drawn"].clone();
    let draw = |c: &str, v: &str, rows: &[String]| review.post(&format!("/api/draw?c={}&v={v}&rows={}", encode(c), encode(&rows.join("/"))));
    let rows = |c: &str, v: usize| -> Vec<String> {
        let rows = glyph(&review, c)["variants"][v]["after"].clone();
        rows.as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect()
    };
    let font = rows("가", 0);
    // one pixel changed, whichever way
    let flip = |rows: &[String]| {
        let mut out = rows.to_vec();
        let other = if out[0].starts_with('#') { "." } else { "#" };
        out[0].replace_range(..1, other);
        out
    };
    let first = flip(&font);

    // a verified glyph that is drawn over is to be fixed, and cannot be verified again
    review.post(&mark_target(&glyph(&review, "가"), "verified")).unwrap();
    assert_eq!(draw("가", "8", &first).unwrap()["c"], "가");
    assert_eq!(drawn("가", 0), serde_json::json!(first));
    assert!(drawn("가", 1).is_null());
    assert_eq!(names(&list("view=fix")), "가");
    assert_eq!(list("view=fix")["glyphs"][0]["drawn"], serde_json::json!(first));
    // the list and the sample texts show it as drawn
    let text = review.get(&format!("/api/text?c={}&t={}", encode("힣"), encode("가"))).unwrap();
    let own = text["lines"].as_array().unwrap().last().unwrap();
    for pictures in [&list("view=fix")["glyphs"][0]["pictures"], &own[0]["pictures"]] {
        assert_eq!(pictures[0], serde_json::json!(first));
        assert_eq!(pictures[1], serde_json::json!(rows("가", 1)));
    }
    assert_eq!(names(&list("view=verified")), "");
    assert_eq!(review.post(&mark_target(&glyph(&review, "가"), "verified")).unwrap_err().0, "409 Conflict");
    let text = std::fs::read_to_string(&file).unwrap();
    let picture: String = first.iter().map(|r| format!("    {}\n", r.replace('#', "@"))).collect();
    assert!(text.ends_with(&format!("\n가@8:\n{picture}")), "{text}");
    assert_eq!(
        glyph(&Review::open(&temp.0, "HEAD").unwrap(), "가")["variants"][0]["drawn"],
        serde_json::json!(first),
        "kept across restarts"
    );

    // an empty picture is a drawing too; what the font draws, or no picture, is none
    let empty = vec![".".repeat(font[0].len()); font.len()];
    draw("가", "8", &empty).unwrap();
    draw("가", "8", &empty).unwrap(); // changes nothing, so there is nothing to take back
    assert_eq!(drawn("가", 0), serde_json::json!(empty));
    review.post("/api/undo").unwrap();
    assert_eq!(drawn("가", 0), serde_json::json!(first));
    draw("가", "8", &font).unwrap();
    assert!(drawn("가", 0).is_null());
    assert_eq!(names(&list("view=verified")), "가");
    review.post("/api/undo").unwrap();
    review.post(&format!("/api/draw?c={}&v=8", encode("가"))).unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains('@'));
    review.post("/api/undo").unwrap();
    assert_eq!(drawn("가", 0), serde_json::json!(first));

    for (v, rows) in [("8", &font[1..]), ("16", &font[..]), ("9", &font[..]), ("8", &["x".repeat(7), "x".repeat(7)][..])] {
        assert_eq!(draw("가", v, rows).unwrap_err().0, "400 Bad Request", "{v} {rows:?}");
    }

    // once the sources draw it that way it has been dealt with
    std::fs::create_dir_all(temp.0.join("overrides")).unwrap();
    std::fs::write(temp.0.join("overrides/drawn.yaff"), format!("가@8:\n{picture}")).unwrap();
    review.reload();
    assert_eq!(list("")["diags"].as_array().unwrap().iter().filter(|d| d["warning"] == false).count(), 0);
    assert!(drawn("가", 0).is_null());
    assert_eq!(names(&list("view=fix")), "");

    // the file has moved on since the last step, or cannot be read: it is not overwritten
    std::fs::write(&file, "").unwrap();
    assert_eq!(review.post("/api/undo").unwrap_err().0, "409 Conflict");
    let size = |rows: &[String]| rows.iter().map(|r| format!("    {}\n", r.replace('#', "@"))).collect::<String>();
    let whole = size(&font);
    for (broken, line) in [
        (format!("각@8:\n{whole}\n<<<<<<< HEAD\n"), 10),
        (format!("각@9:\n{whole}"), 1),
        (format!("각:\n{whole}"), 1),
        (format!("각@16:\n{whole}"), 1),
        (format!("각@8:\n{whole}\n각@8:\n{whole}"), 10),
    ] {
        std::fs::write(&file, &broken).unwrap();
        review.reload();
        let diags = list("")["diags"].clone();
        let diag = diags.as_array().unwrap().iter().find(|d| d["file"].as_str().unwrap().ends_with("human-drawn.yaff"));
        assert_eq!(diag.unwrap()["line"], line, "{broken}");
        assert_eq!(draw("나", "8", &flip(&rows("나", 0))).unwrap_err().0, "409 Conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
    }
}

/// The same through the file watcher, HTTP and SSE; needs permission to listen on localhost.
#[test]
fn saving_reaches_a_connected_page() {
    let temp = committed_project();
    let (_server, address) = serve(&temp);

    let mut events = BufReader::new(request(&address, "/events"));
    next_event(&mut events);
    assert_eq!(get(&address, "/api/list?view=changed")["total"], 0);

    // only the page itself may mark, and every open page hears of it
    let target = mark_target(&get(&address, "/api/glyph?c=%EA%B0%80"), "verified");
    let post = |origin: &str| {
        let mut stream = TcpStream::connect(&address).unwrap();
        write!(stream, "POST {target} HTTP/1.1\r\nHost: {address}\r\n{origin}Content-Length: 0\r\n\r\n").unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        line.split(' ').nth(1).unwrap().to_string()
    };
    assert_eq!(post(""), "403");
    assert_eq!(post("Origin: http://example.invalid\r\n"), "403");
    assert_eq!(get(&address, "/api/list")["counts"]["verified"], 0);
    assert_eq!(post(&format!("Origin: http://{address}\r\n")), "200");
    next_event(&mut events);
    assert_eq!(get(&address, "/api/list")["counts"]["verified"], 1);

    let vowel = temp.0.join("vowel/ㅏ.stroke");
    let original = std::fs::read_to_string(&vowel).unwrap();
    let saved = Instant::now();
    std::fs::write(&vowel, without_tick(&original)).unwrap();
    next_event(&mut events);
    let list = get(&address, "/api/list?view=changed");
    println!("save to changed syllables received: {:?}", saved.elapsed());
    assert!(list["total"].as_u64().unwrap() > 0);
}

/// Commits from before `beak` had its name still serve as the base to compare with.
#[test]
fn an_older_commit_can_be_the_base() {
    let temp = committed_project();
    let manifest = temp.0.join("bitkodi.toml");
    let now = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, now.replace("beak = true", "corner = \"iyagi\"")).unwrap();
    let git = Command::new("git")
        .arg("-C")
        .arg(&temp.0)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qam",
            "old",
        ])
        .status();
    assert!(git.unwrap().success());
    std::fs::write(&manifest, now).unwrap();
    let list = Review::open(&temp.0, "HEAD").unwrap().get("/api/list?view=changed").unwrap();
    assert_eq!((&list["total"], &list["diags"]), (&serde_json::json!(0), &serde_json::json!([])));
}

/// Every font the page can pick must be there to load.
#[test]
fn the_page_can_load_every_reference_font() {
    let temp = committed_project();
    let (_server, address) = serve(&temp);
    let fetch = |path: &str| {
        let mut bytes = Vec::new();
        request(&address, path).read_to_end(&mut bytes).unwrap();
        bytes
    };
    let page = include_str!("../src/review.html");
    let files: Vec<&str> = page.split("file: \"").skip(1).map(|rest| rest.split('"').next().unwrap()).collect();
    assert!(files.len() > 10, "{files:?}");
    for file in files {
        let on_disk = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/reference").join(file)).unwrap();
        assert!(fetch(&format!("/reference/{file}")).ends_with(&on_disk), "{file}");
    }
    assert!(fetch("/reference/none.woff2").starts_with(b"HTTP/1.1 404"));
}

/// The page gets both widths, each ligature beside its characters typed apart, and a saved ASCII
/// source reaches the width it draws and no other.
#[test]
fn both_widths_and_the_ligatures_are_shown_and_follow_a_save() {
    let temp = committed_project();
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let get = |target: &str| review.get(target).unwrap();
    let ascii = get("/api/ascii?v=8");
    for (width, ligatures) in [("half", 21), ("proportional", 26)] {
        assert_eq!(ascii[width]["characters"].as_array().unwrap().len(), 95);
        let list = ascii[width]["ligatures"].as_array().unwrap();
        assert_eq!(list.len(), ligatures, "{width}");
        assert!(list.iter().all(|l| l["apart"] != l["after"] && l["before"] == l["after"]), "{width}");
    }

    // the mixed line is as wide as its characters are in the width asked for
    let line = |width: &str| get(&format!("/api/text?v=8&w={width}&t=%EA%B0%80i"))["line"][0].as_str().unwrap().len();
    assert_eq!((line("half"), line("proportional")), (8 + 4, 8 + 2));

    let file = temp.0.join("latin/8/proportional.yaff");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replacen("'.':\n    .\n    .\n", "'.':\n    @\n    .\n", 1)).unwrap();
    review.reload();
    let changed = |width: &str| {
        let ascii = get("/api/ascii?v=8");
        let list = ascii[width]["characters"].as_array().unwrap();
        list.iter()
            .filter(|c| c["before"] != c["after"])
            .map(|c| c["c"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(changed("proportional"), ["."]);
    assert!(changed("half").is_empty());
}

#[test]
fn a_base_older_than_the_ascii_still_compares_the_syllables() {
    let temp = committed_project();
    std::fs::remove_dir_all(temp.0.join("latin")).unwrap();
    commit(&temp.0);
    copy_latin(&source_project(), &temp.0);
    let review = Review::open(&temp.0, "HEAD").unwrap();
    let get = |target: &str| review.get(target).unwrap();

    let state = get("/api/state");
    assert_eq!((&state["baseAscii"], &state["changedTotal"]), (&false.into(), &0.into()));
    let text = get("/api/text?v=8&t=%EA%B0%80a");
    let (syllable, a) = (&text["glyphs"][0], &text["glyphs"][1]);
    assert!(syllable["before"].is_array() && syllable["before"] == syllable["after"]);
    assert!(a["before"].is_null() && a["after"].is_array(), "{a}");
    let ascii = get("/api/ascii?v=8");
    for (list, length) in [("characters", 95), ("ligatures", 21)] {
        let list = ascii["half"][list].as_array().unwrap();
        assert_eq!(list.len(), length);
        assert!(list.iter().all(|c| c["before"].is_null() && c["after"].is_array()));
    }

    // opened on a working copy that fails, the page shows the base: no ASCII on either side
    std::fs::remove_dir_all(temp.0.join("latin")).unwrap();
    let broken = Review::open(&temp.0, "HEAD").unwrap();
    let get = |target: &str| broken.get(target).unwrap();
    assert!(get("/api/state")["diags"].to_string().contains("missing: every variant draws ASCII"));
    assert_eq!(get("/api/text?v=8&t=%EA%B0%80a")["line"], get("/api/text?v=8&t=%EA%B0%80")["line"]);
    let characters = get("/api/ascii?v=8")["half"]["characters"].clone();
    assert!(characters.as_array().unwrap().iter().all(|c| c["before"].is_null() && c["after"].is_null()));
}

#[test]
fn ascii_missing_from_the_working_copy_or_half_missing_from_the_base_is_refused() {
    let temp = committed_project();
    let review = Review::open(&temp.0, "HEAD").unwrap();
    assert_eq!(review.get("/api/state").unwrap()["baseAscii"], true);
    std::fs::remove_dir_all(temp.0.join("latin")).unwrap();
    review.reload();
    let diags = review.get("/api/state").unwrap()["diags"].to_string();
    assert!(diags.contains("missing: every variant draws ASCII"), "{diags}");
    let out = temp.0.join("out");
    for args in [&["check"][..], &["build", "--out", out.to_str().unwrap()]] {
        let result = run(&[&[args[0], temp.0.to_str().unwrap()], &args[1..]].concat());
        assert_eq!(result.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("latin/8/half.yaff:1: error: missing"), "{args:?}");
    }

    copy_latin(&source_project(), &temp.0);
    std::fs::remove_file(temp.0.join("latin/8/half.yaff")).unwrap();
    commit(&temp.0);
    let error = Review::open(&temp.0, "HEAD").err().unwrap();
    assert!(error.contains("latin/8/half.yaff:1: error: missing"), "{error}");
}

/// Saving an emoji source reaches the page with the three variants in colour; a broken one is
/// reported with its line while the last good pictures stay.
#[test]
fn saving_an_emoji_source_reaches_a_connected_page() {
    let temp = committed_project();
    std::fs::create_dir(temp.0.join("emoji")).unwrap();
    let mut server = Server(
        Command::new(BIN)
            .args(["review", temp.0.to_str().unwrap(), "--port", "0"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(server.0.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let address = line.split("http://").nth(1).and_then(|s| s.split('/').next()).unwrap().to_string();
    let mut events = BufReader::new(request(&address, "/events"));
    let first = next_event(&mut events);
    assert_eq!(get(&address, "/api/emoji?v=8")["emoji"].as_array().unwrap().len(), 0);

    // events of the start may still arrive, so wait for the answer that shows the save
    let mut until = |done: &dyn Fn(&Value) -> bool| loop {
        assert!(next_event(&mut events) > first);
        let out = get(&address, "/api/emoji?v=8");
        if done(&out) {
            return out;
        }
    };
    let source = temp.0.join("emoji/a.yaff");
    let text = |colour: &str| format!("color.palette:\n    Y {colour}\ncolor.canvas: 16 16\nu+1f600:\n    -\n\n    color.shapes:\n        Y fill ellipse cx=8 cy=8 rx=8 ry=8\n");
    std::fs::write(&source, text("#ffcc33")).unwrap();
    let out = until(&|o| o["emoji"][0]["variants"][0]["rows"][3][3] == "#ffcc33");
    let variants = out["emoji"][0]["variants"].as_array().unwrap();
    let sides: Vec<_> = variants.iter().map(|v| (v["v"].as_str().unwrap(), v["rows"].as_array().unwrap().len())).collect();
    assert_eq!(sides, [("8", 7), ("8x2", 14), ("16", 14)]);
    assert!(variants[0]["rows"][0][0].is_null(), "outside the disc is transparent");
    // beside each, the monochrome picture: the ring of the disc, its middle empty
    for (variant, side) in variants.iter().zip([7, 14, 14]) {
        let mono = variant["mono"].as_array().unwrap();
        assert_eq!(mono.len(), side);
        assert_eq!(mono[side / 2].as_str().unwrap().as_bytes()[..1], *b"#", "{variant}");
        assert_eq!(mono[side / 2].as_str().unwrap().as_bytes()[side / 2], b'.', "{variant}");
    }

    std::fs::write(&source, text("#3366ff")).unwrap();
    let good = until(&|o| o["emoji"][0]["variants"][0]["rows"][3][3] == "#3366ff");

    // a monochrome bitmap saved beside it reaches the page too, and leaves the colour
    std::fs::write(temp.0.join("emoji/b.yaff"), format!("u+1f600@7x7.mono:\n{}", "    @@@@@@@\n".repeat(7))).unwrap();
    let good = until(&|o| o["emoji"][0]["variants"][0]["mono"][3] == "#######" && o["emoji"][0]["variants"][0]["rows"] == good["emoji"][0]["variants"][0]["rows"]);

    std::fs::write(&source, text("#3366ff") + "        Q fill ellipse cx=8 cy=8 rx=8 ry=8\n").unwrap();
    let broken = until(&|o| !o["diags"].as_array().unwrap().is_empty());
    let diag = &broken["diags"][0];
    assert!(diag["file"].as_str().unwrap().ends_with("emoji/a.yaff"), "{diag}");
    assert_eq!(diag["line"], 9);
    assert_eq!(broken["emoji"], good["emoji"]);
}
