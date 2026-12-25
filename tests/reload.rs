//! What `reload()` keeps between saves must never stand in for what an edit changed.

mod common;

use std::path::Path;
use std::process::Command;

use bitkodi::review::Review;
use common::{copy_latin, copy_project, source_project, Temp};
use serde_json::Value;

/// A copy of the project at `from` as it is now, committed, so that it can be opened.
fn committed(from: &Path) -> Temp {
    let temp = Temp::new("reload");
    for sub in ["consonant", "vowel", "overrides"] {
        std::fs::create_dir_all(temp.0.join(sub)).unwrap();
        for entry in std::fs::read_dir(from.join(sub)).unwrap() {
            let path = entry.unwrap().path();
            std::fs::copy(&path, temp.0.join(sub).join(path.file_name().unwrap())).unwrap();
        }
    }
    std::fs::copy(from.join("bitkodi.toml"), temp.0.join("bitkodi.toml")).unwrap();
    copy_latin(from, &temp.0);
    for args in [&["init", "-q"][..], &["add", "-A"], &["commit", "-qm", "base"]] {
        let status = Command::new("git")
            .arg("-C")
            .arg(&temp.0)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }
    temp
}

/// All 11172 bitmaps of the three variants, and for every vowel and coda of each its frame and the
/// parts of one syllable, with their candidates. `dir` is left out of the file names, so that
/// copies in different places compare.
fn shown(review: &Review, dir: &Path) -> Vec<(String, Value)> {
    let dir = format!("{}/", dir.canonicalize().unwrap().display());
    let get = |target: String| {
        let mut out = review.get(&target).unwrap_or_else(|| panic!("no answer to {target}"));
        assert!(out["diags"].as_array().unwrap().iter().all(|d| d["warning"] == true), "{}", out["diags"]);
        let fields = out.as_object_mut().unwrap();
        fields.remove("version");
        fields.remove("rebuildMs");
        fields.remove("before");
        serde_json::from_str::<Value>(&out.to_string().replace(&dir, "")).unwrap()
    };
    let syllables: Vec<char> = ('가'..='힣').collect();
    let mut all = Vec::new();
    for v in ["8", "8x2", "16"] {
        for chunk in syllables.chunks(500) {
            let mut out = get(format!("/api/text?v={v}&t={}", chunk.iter().collect::<String>()));
            for glyph in out["glyphs"].as_array_mut().unwrap() {
                let c = glyph["c"].as_str().unwrap().to_string();
                all.push((format!("{v} {c} bitmap"), glyph["after"].take()));
            }
        }
        for c in &syllables[..588] {
            all.push((format!("{v} {c} frame and parts"), get(format!("/api/glyph?v={v}&c={c}"))));
        }
    }
    assert_eq!(all.len(), 3 * (11172 + 588));
    all
}

fn first_difference(a: &[(String, Value)], b: &[(String, Value)]) -> Option<String> {
    a.iter().zip(b).find(|(a, b)| a != b).map(|(a, _)| a.0.clone())
}

#[test]
fn a_reloaded_review_shows_what_a_new_one_would() {
    let mut start = Temp::new("reload-start");
    copy_project(&start.0);
    std::fs::copy(source_project().join("overrides/tieut.yaff"), start.0.join("overrides/tieut.yaff")).unwrap();
    start = committed(&start.0);
    let review = Review::open(&start.0, "HEAD").unwrap();
    let original = shown(&review, &start.0);

    let edits = [
        ("vowel/ㅏ.stroke", "M0 8 H16", "M0 7 H16"),
        // an onset and a coda, alone and in ㄵ and ㄶ
        ("consonant/ㄴ.stroke", "V16 H16", "V16 H16 V8"),
        // the second half of ㄳ, ㄽ and ㅄ
        ("consonant/ㅅ.stroke", "L16 16", "L16 12"),
        ("overrides/tieut.yaff", "    @@@@@@..\n    @@@@@@@.\n", "    @@@@@@..\n    @@@@@@..\n"),
        ("bitkodi.toml", "gap = 2\nmin_gap = 1", "gap = 1\nmin_gap = 1"),
    ];
    let mut previous = original.clone();
    let mut restore = Vec::new();
    for (file, old, new) in edits {
        let path = start.0.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(old), "{file} has no {old:?}");
        std::fs::write(&path, text.replacen(old, new, 1)).unwrap();
        restore.push((path, text));
        review.reload();
        let reloaded = shown(&review, &start.0);
        assert!(first_difference(&reloaded, &previous).is_some(), "editing {file} changes nothing, so it checks nothing");
        let copy = committed(&start.0);
        let fresh = shown(&Review::open(&copy.0, "HEAD").unwrap(), &copy.0);
        assert_eq!(first_difference(&reloaded, &fresh), None, "stale after editing {file}");
        previous = reloaded;
    }

    for (path, text) in restore {
        std::fs::write(path, text).unwrap();
    }
    review.reload();
    assert_eq!(first_difference(&shown(&review, &start.0), &original), None, "stale after restoring the sources");
}
