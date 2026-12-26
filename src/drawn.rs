//! What a human drew over a glyph in the review page: `human-drawn.yaff` beside the sources.
//!
//! One label per syllable and variant, such as `각@8:`, holding the whole picture as it should look.
//! It is feedback to correct the sources by, not an override: the build never reads it.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use crate::engine::Bitmap;
use crate::overrides::{self, Target};
use crate::source::Diag;
use crate::typeset::Font;

/// The file and its temporary copy both start with this.
pub const STEM: &str = "human-drawn";
const FILE: &str = "human-drawn.yaff";
const HEAD: &str = "\
# 검수 화면에서 사람이 그린, 글자가 이렇게 생겨야 한다는 그림이다.
# 획 원본과 설정을 고칠 때 참고한다. 빌드는 이 파일을 읽지 않는다.
# 검수 화면이 통째로 다시 쓰므로 여기에 적은 주석은 남지 않는다.
";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Drawings(BTreeMap<(char, String), Bitmap>);

impl Drawings {
    /// A missing file is no drawings. Anything that is not the picture of a syllable in one of the variants
    /// fails the whole read, so that nothing is written back without it.
    pub fn read(dir: &Path, fonts: &[Font]) -> Result<Drawings, Diag> {
        let path = dir.join(FILE);
        let name = path.display().to_string();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Drawings::default()),
            Err(e) => return Err(Diag::error(&name, 0, e.to_string())),
        };
        let mut drawings = Drawings::default();
        for drawn in overrides::parse(&name, &text)? {
            let error = |message: String| Err(Diag::error(&name, drawn.line, message));
            let (Target::Syllable(c), Some(id)) = (drawn.target, drawn.variant) else {
                return error("expected a label `<syllable>@<variant>:`".into());
            };
            let Some(font) = fonts.iter().find(|f| f.variant.id == id) else {
                return error(format!("no variant `{id}`"));
            };
            let (size, (w, h)) = ((drawn.bitmap.width, drawn.bitmap.height()), font.variant.draw);
            if size != (w, h) {
                return error(format!("{c}@{id} is {}x{} but the variant draws {w}x{h}", size.0, size.1));
            }
            if drawings.0.insert((c, id.clone()), drawn.bitmap).is_some() {
                return error(format!("{c}@{id} is drawn twice"));
            }
        }
        Ok(drawings)
    }

    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        let mut text = HEAD.to_string();
        for ((c, id), bitmap) in &self.0 {
            text += &format!("\n{c}@{id}:\n");
            for row in bitmap.text().lines() {
                text += &format!("    {}\n", row.replace('#', "@"));
            }
        }
        // a crash in the middle of writing must not cost the drawings so far
        let temporary = dir.join(format!("{STEM}.tmp"));
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, dir.join(FILE))
    }

    pub fn get(&self, c: char, id: &str) -> Option<&Bitmap> {
        self.0.get(&(c, id.to_string()))
    }

    pub fn set(&mut self, c: char, id: &str, drawing: Option<Bitmap>) {
        let key = (c, id.to_string());
        match drawing {
            Some(bitmap) => self.0.insert(key, bitmap),
            None => self.0.remove(&key),
        };
    }
}
