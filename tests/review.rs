//! Saving a source must reach a connected page with the before and after of the changed syllables.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bitkodi::review::Review;
use common::{copy_project, Temp, BIN};
use serde_json::Value;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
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

/// A copy of the project committed as the comparison base.
fn committed_project() -> Temp {
    let temp = Temp::new("review");
    copy_project(&temp.0);
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&temp.0)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "base"]);
    temp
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
    assert_eq!(get("/api/state?v=8")["changedTotal"], 0);

    // ㅏ loses its tick, so it reads as ㅣ
    let vowel = temp.0.join("vowel/ㅏ.stroke");
    let original = std::fs::read_to_string(&vowel).unwrap();
    let saved = Instant::now();
    std::fs::write(&vowel, original.replace("path d=\"M0 8 H16\"\n", "")).unwrap();
    wait();
    let state = get("/api/state?v=8");
    println!(
        "save, rebuild and response (no watcher, HTTP or browser): {:?}, rebuild {} ms",
        saved.elapsed(),
        state["rebuildMs"]
    );
    assert!(state["changedTotal"].as_u64().unwrap() > 0);
    assert_ne!(state["changed"][0]["before"], state["changed"][0]["after"]);

    // the detail view: pieces, penalties, rejected candidates
    let glyph = get("/api/glyph?v=8&c=%EB%A5%BC");
    let part = &glyph["parts"][0];
    assert!(part["sources"][0].as_str().unwrap().ends_with("ㄹ.stroke"));
    assert!(part["candidates"][0]["terms"]["proportion"].is_number());
    assert!(part["candidates"][1]["rejected"].is_string());
    assert!(part["sameCount"].as_u64().unwrap() > 1);
    let low = get("/api/low?v=8");
    let scores: Vec<f64> = low["glyphs"].as_array().unwrap().iter().map(|g| g["score"].as_f64().unwrap()).collect();
    assert!(scores.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(get("/api/text?v=8&t=%EA%B0%80%20")["glyphs"][1]["c"], " ");

    // a broken file is reported with its line while the last good glyphs stay
    std::fs::write(&vowel, format!("{original}circle\n")).unwrap();
    wait();
    let state = get("/api/state?v=8");
    let diag = &state["diags"][0];
    assert!(diag["file"].as_str().unwrap().ends_with("vowel/ㅏ.stroke"), "{diag}");
    assert_eq!(diag["line"], original.lines().count() + 1);
    assert!(state["changedTotal"].as_u64().unwrap() > 0);

    std::fs::write(&vowel, original).unwrap();
    wait();
    let state = get("/api/state?v=8");
    assert_eq!(state["changedTotal"], 0);
    assert_eq!(state["diags"].as_array().unwrap().len(), 0);

    // an edited consonant reaches far more boxes than a vowel does
    let consonant = temp.0.join("consonant/ㄹ.stroke");
    let text = std::fs::read_to_string(&consonant).unwrap();
    let saved = Instant::now();
    std::fs::write(&consonant, text.replace("M0 8 V16 H16", "M0 8 V15 H16")).unwrap();
    wait();
    get("/api/state?v=8");
    println!("consonant save, rebuild and response: {:?}", saved.elapsed());
}

/// The same through the file watcher, HTTP and SSE; needs permission to listen on localhost.
#[test]
fn saving_reaches_a_connected_page() {
    let temp = committed_project();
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

    let mut events = BufReader::new(request(&address, "/events"));
    next_event(&mut events);
    assert_eq!(get(&address, "/api/state?v=8")["changedTotal"], 0);

    // ㅏ loses its tick, so it reads as ㅣ
    let vowel = temp.0.join("vowel/ㅏ.stroke");
    let original = std::fs::read_to_string(&vowel).unwrap();
    let saved = Instant::now();
    std::fs::write(&vowel, original.replace("path d=\"M0 8 H16\"\n", "")).unwrap();
    next_event(&mut events);
    let state = get(&address, "/api/state?v=8");
    println!("save to changed syllables received: {:?}", saved.elapsed());
    assert!(state["changedTotal"].as_u64().unwrap() > 0);
    let first = &state["changed"][0];
    assert_ne!(first["before"], first["after"]);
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
