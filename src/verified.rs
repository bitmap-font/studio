//! What a human said about each syllable in each variant: `human-verified.txt` beside the sources.
//!
//! One line per syllable and variant, as each variant is reviewed on its own: `가@8 verified 7x7:..`, or
//! `가@16 fix 14x14:.. -- the reason`. The line holds the picture the human was looking at, so a mark goes
//! stale as soon as the build draws the syllable differently in that variant.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use crate::engine::Bitmap;
use crate::source::Diag;

/// The file and its temporary copy both start with this.
pub const STEM: &str = "human-verified";
const FILE: &str = "human-verified.txt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Verified,
    /// to be fixed, with the reason; the reason may be empty
    Fix(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub verdict: Verdict,
    /// the `picture` that was marked
    pub seen: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks(BTreeMap<(char, String), Mark>);

/// The exact pixels as text: `WxH:` and the rows in hex, bit 0 being the leftmost pixel.
pub fn picture(b: &Bitmap) -> String {
    let digits = b.width.div_ceil(4);
    let rows: String = b.rows.iter().map(|row| format!("{row:0digits$x}")).collect();
    format!("{}x{}:{rows}", b.width, b.height())
}

/// The text on one line, with single spaces.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse(line: &str) -> Option<((char, String), Mark)> {
    let (head, why) = line.split_once(" -- ").map_or((line, None), |(head, why)| (head, Some(why)));
    let mut fields = head.split_whitespace();
    let (c, id) = fields.next()?.split_once('@').filter(|(_, id)| !id.is_empty())?;
    let c = c.parse::<char>().ok().filter(|c| ('가'..='힣').contains(c))?;
    let verdict = match (fields.next()?, why) {
        ("verified", None) => Verdict::Verified,
        ("fix", why) => Verdict::Fix(one_line(why.unwrap_or(""))),
        _ => return None,
    };
    let seen = fields.next().filter(|p| p.contains(':'))?.to_string();
    fields.next().is_none().then(|| ((c, id.to_string()), Mark { verdict, seen }))
}

impl Marks {
    /// A missing file is no marks. A line that does not parse (a merge conflict) fails the whole read,
    /// so that nothing is written back without it.
    pub fn read(dir: &Path) -> Result<Marks, Diag> {
        let path = dir.join(FILE);
        let name = path.display().to_string();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Marks::default()),
            Err(e) => return Err(Diag::error(&name, 0, e.to_string())),
        };
        let mut marks = Marks::default();
        for (i, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let Some((key, mark)) = parse(line) else {
                let expected = "expected `<syllable>@<variant> verified|fix <picture> [-- <reason>]`";
                return Err(Diag::error(&name, i + 1, expected));
            };
            if marks.0.get(&key).is_some_and(|old| *old != mark) {
                return Err(Diag::error(&name, i + 1, format!("{}@{} is marked twice, differently", key.0, key.1)));
            }
            marks.0.insert(key, mark);
        }
        Ok(marks)
    }

    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        let mut text = String::new();
        for ((c, id), Mark { verdict, seen }) in &self.0 {
            text += &match verdict {
                Verdict::Verified => format!("{c}@{id} verified {seen}\n"),
                Verdict::Fix(why) if why.is_empty() => format!("{c}@{id} fix {seen}\n"),
                Verdict::Fix(why) => format!("{c}@{id} fix {seen} -- {why}\n"),
            };
        }
        // a crash in the middle of writing must not cost the marks so far
        let temporary = dir.join(format!("{STEM}.tmp"));
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, dir.join(FILE))
    }

    pub fn get(&self, c: char, id: &str) -> Option<&Mark> {
        self.0.get(&(c, id.to_string()))
    }

    pub fn set(&mut self, c: char, id: &str, mark: Option<Mark>) {
        let key = (c, id.to_string());
        match mark {
            Some(mark) => self.0.insert(key, mark),
            None => self.0.remove(&key),
        };
    }
}
