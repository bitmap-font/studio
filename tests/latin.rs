//! The ASCII: what `check` refuses, what the twelve builds hold, and what HarfBuzz makes of them
//! with the ligatures on and off.

mod common;

use std::collections::BTreeMap;

use bitkodi::check::check_dir;
use bitkodi::emoji::{parse_label, Picture, Sequence};
use bitkodi::engine::Bitmap;
use bitkodi::latin::{characters, Art, Set, LETTER_LIGATURES, SYMBOL_LIGATURES};
use bitkodi::typeset::Font;
use common::{copy_project, run, source_project, Temp};
use freetype::face::LoadFlag;
use harfbuzz_sys as hb;

extern "C" {
    // hb-ot-layout.h and hb-ot-color.h, missing from the bindings
    fn hb_ot_layout_get_ligature_carets(font: *mut hb::hb_font_t, direction: u32, glyph: u32, start: u32, count: *mut u32, carets: *mut i32) -> u32;
    fn hb_ot_color_glyph_get_layers(face: *mut hb::hb_face_t, glyph: u32, start: u32, count: *mut u32, layers: *mut u32) -> u32;
}

#[derive(Debug, PartialEq, Eq)]
struct Shaped {
    glyph: u32,
    /// in pixels
    advance: i32,
    cluster: u32,
}

struct Built {
    file: Vec<u8>,
    face: freetype::Face,
    hb_face: *mut hb::hb_face_t,
    hb_font: *mut hb::hb_font_t,
    unit: i32,
    ascent: i32,
}

impl Built {
    fn new(font: &Font, half: bool, emoji: &BTreeMap<Sequence, Picture>) -> Built {
        let write = if half { bitkodi::ttf::write } else { bitkodi::ttf::write_proportional };
        Built::of(write(font, emoji, &font.variant.name, 0).unwrap(), font)
    }

    /// An already built file of the variant of `font`.
    fn of(file: Vec<u8>, font: &Font) -> Built {
        let library = freetype::Library::init().unwrap();
        let face = library.new_memory_face(file.clone(), 0).unwrap();
        face.set_pixel_sizes(0, font.variant.cell.1 as u32).unwrap();
        // the blob keeps its own copy
        let (hb_face, hb_font) = unsafe {
            let blob = hb::hb_blob_create(file.as_ptr().cast(), file.len() as u32, hb::HB_MEMORY_MODE_DUPLICATE, std::ptr::null_mut(), None);
            let hb_face = hb::hb_face_create(blob, 0);
            hb::hb_blob_destroy(blob);
            (hb_face, hb::hb_font_create(hb_face))
        };
        Built {
            file,
            face,
            hb_face,
            hb_font,
            unit: (1024 / font.variant.cell.1) as i32,
            ascent: font.variant.draw.1 as i32,
        }
    }

    /// `ligatures` false switches `calt` and `liga` off.
    fn shape(&self, text: &str, ligatures: bool) -> Vec<Shaped> {
        unsafe {
            let buffer = hb::hb_buffer_create();
            hb::hb_buffer_add_utf8(buffer, text.as_ptr().cast(), text.len() as i32, 0, text.len() as i32);
            hb::hb_buffer_guess_segment_properties(buffer);
            let off = [b"calt", b"liga"].map(|tag| hb::hb_feature_t {
                tag: u32::from_be_bytes(*tag),
                value: 0,
                start: 0,
                end: u32::MAX,
            });
            hb::hb_shape(self.hb_font, buffer, off.as_ptr(), if ligatures { 0 } else { off.len() as u32 });
            let mut n = 0;
            let infos = std::slice::from_raw_parts(hb::hb_buffer_get_glyph_infos(buffer, &mut n), n as usize);
            let positions = std::slice::from_raw_parts(hb::hb_buffer_get_glyph_positions(buffer, &mut n), n as usize);
            let out = infos
                .iter()
                .zip(positions)
                .map(|(i, p)| Shaped {
                    glyph: i.codepoint,
                    advance: p.x_advance / self.unit,
                    cluster: i.cluster,
                })
                .collect();
            hb::hb_buffer_destroy(buffer);
            out
        }
    }

    /// The ink of a shaped run as FreeType draws it, and its width.
    fn render(&self, run: &[Shaped]) -> (Vec<(i32, i32)>, i32) {
        let (mut ink, mut pen) = (Vec::new(), 0);
        for shaped in run {
            self.face.load_glyph(shaped.glyph, LoadFlag::RENDER | LoadFlag::TARGET_MONO | LoadFlag::NO_HINTING).unwrap();
            let slot = self.face.glyph();
            let bitmap = slot.bitmap();
            for y in 0..bitmap.rows() {
                for x in 0..bitmap.width() {
                    if bitmap.buffer()[(y * bitmap.pitch() + x / 8) as usize] & (0x80 >> (x % 8)) != 0 {
                        ink.push((pen + slot.bitmap_left() + x, self.ascent - slot.bitmap_top() + y));
                    }
                }
            }
            pen += shaped.advance;
        }
        ink.sort_unstable_by_key(|p| (p.1, p.0));
        (ink, pen)
    }
}

impl Drop for Built {
    fn drop(&mut self) {
        unsafe {
            hb::hb_font_destroy(self.hb_font);
            hb::hb_face_destroy(self.hb_face);
        }
    }
}

/// `31-fe0f-20e3` as the code points an emoji source names.
fn sequence(name: &str) -> Sequence {
    let label: Vec<String> = name.split('-').map(|c| format!("u+{c}")).collect();
    parse_label(&label.join(", ")).unwrap().0
}

/// A filled 14x14 emoji.
fn square() -> Picture {
    let mut mono = Bitmap::new(14, 14);
    for i in 0..196 {
        mono.set(i % 14, i / 14);
    }
    Picture {
        file: String::new(),
        line: 1,
        size: 14,
        pixels: vec![Some([1, 2, 3]); 196],
        mono,
    }
}

fn drawn(art: &Art) -> Vec<(i32, i32)> {
    let b = &art.bitmap;
    (0..b.height())
        .flat_map(|y| (0..b.width).filter(move |&x| b.get(x, y)).map(move |x| (x as i32, y as i32)))
        .collect()
}

fn fonts() -> Vec<Font> {
    let checked = check_dir(&source_project(), &Default::default());
    checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags)).1
}

/// Every variant in both widths.
fn every(mut test: impl FnMut(&str, &Font, bool, &Set, &Built)) {
    for font in fonts() {
        for half in [true, false] {
            let name = format!("{} {}", font.variant.id, if half { "half" } else { "proportional" });
            let set = if half { &font.latin.half } else { &font.latin.proportional };
            test(&name, &font, half, set, &Built::new(&font, half, &Default::default()));
        }
    }
}

#[test]
fn every_character_is_its_drawing_at_its_width() {
    every(|name, font, half, set, built| {
        let syllable = built.shape("가", true)[0].advance;
        assert_eq!(syllable as usize, font.variant.cell.0, "{name}");
        for (c, art) in characters().zip(&set.chars) {
            let shaped = built.shape(&c.to_string(), true);
            assert_ne!(shaped[0].glyph, 0, "{name}: {c:?}");
            let advance = if half {
                syllable / 2
            } else {
                (art.bitmap.width + font.variant.cell.0 - font.variant.draw.0) as i32
            };
            assert_eq!(shaped[0].advance, advance, "{name}: {c:?}");
            assert_eq!(built.render(&shaped), (drawn(art), advance), "{name}: {c:?}");
        }
        let digits: Vec<i32> = ('0'..='9').map(|c| built.shape(&c.to_string(), true)[0].advance).collect();
        assert!(digits.iter().all(|&d| d == digits[0]), "{name}: {digits:?}");
    });
}

#[test]
fn a_symbol_ligature_shows_its_drawing_among_other_text() {
    every(|name, font, half, set, built| {
        let cell = font.variant.cell.0 as i32 / 2;
        for art in set.ligatures.iter().filter(|a| SYMBOL_LIGATURES.contains(&a.text.as_str())) {
            let text = art.text.as_str();
            let n = text.len();
            for (before, after) in [("", ""), ("a", "b"), ("한", "글"), (" ", " "), ("(", ")"), ("1", "2")] {
                let line = format!("{before}{text}{after}");
                let shaped = built.shape(&line, true);
                let start = before.chars().count();
                let around = start + after.chars().count();
                // a glyph a character in half width, one glyph otherwise
                let taken = if half { n } else { 1 };
                assert_eq!(shaped.len(), around + taken, "{name}: {line:?} {shaped:?}");
                let run = &shaped[start..start + taken];
                let width = if half { n as i32 * cell } else { set.advance(art) as i32 };
                assert_eq!(built.render(run), (drawn(art), width), "{name}: {line:?}");
                if half {
                    for (i, glyph) in run.iter().enumerate() {
                        assert_eq!((glyph.advance, glyph.cluster as usize), (cell, before.len() + i), "{name}: {line:?}");
                    }
                }
                // what stands around is untouched
                let plain = built.shape(&line, false);
                let glyphs = |run: &[Shaped]| run.iter().map(|s| s.glyph).collect::<Vec<_>>();
                assert_eq!(glyphs(&shaped[..start]), glyphs(&plain[..start]), "{name}: {line:?}");
                assert_eq!(glyphs(&shaped[start + taken..]), glyphs(&plain[start + n..]), "{name}: {line:?}");
            }
        }
    });
}

/// HarfBuzz gives a run the script of its first letter and Hangul has `calt` off, so an arrow after a
/// syllable needs the `hang` script's `liga`; the emoji ligatures have to be there as well.
#[test]
fn ligatures_apply_in_a_run_of_hangul_script_and_go_off_with_the_features() {
    let font = fonts().pop().unwrap();
    let pictures: BTreeMap<Sequence, Picture> = ["1f1f0", "1f1f7", "1f1f0-1f1f7"].map(|name| (sequence(name), square())).into();
    for half in [true, false] {
        let built = Built::new(&font, half, &pictures);
        for line in ["가 != 나", "가->", "가 === 나"] {
            assert_ne!(built.shape(line, true), built.shape(line, false), "{line}");
        }
        assert_eq!(built.shape("가\u{1F1F0}\u{1F1F7}", true).len(), 2);
    }
}

#[test]
fn letter_ligatures_are_proportional_only_and_carry_carets() {
    every(|name, _, half, set, built| {
        for text in LETTER_LIGATURES {
            let line = format!("o{text}e");
            if half {
                assert_eq!(built.shape(&line, true), built.shape(&line, false), "{name}: {line}");
                continue;
            }
            let art = set.ligatures.iter().find(|a| a.text == *text).unwrap();
            let shaped = built.shape(&line, true);
            assert_eq!(shaped.len(), 3, "{name}: {line} {shaped:?}");
            assert_eq!(built.render(&shaped[1..2]), (drawn(art), set.advance(art) as i32), "{name}: {line}");
        }
        for art in set.ligatures.iter().filter(|_| !half) {
            let glyph = built.shape(&art.text, true)[0].glyph;
            let (mut count, mut carets) = (8u32, [0i32; 8]);
            // 4 is HB_DIRECTION_LTR
            unsafe { hb_ot_layout_get_ligature_carets(built.hb_font, 4, glyph, 0, &mut count, carets.as_mut_ptr()) };
            let carets = &carets[..count as usize];
            assert_eq!(carets.len(), art.text.len() - 1, "{name}: {}", art.text);
            let width = set.advance(art) as i32 * built.unit;
            assert!(
                carets.windows(2).all(|w| w[0] < w[1]) && carets[0] > 0 && carets[carets.len() - 1] < width,
                "{name}: {} {carets:?}",
                art.text
            );
        }
    });
}

/// Operators that mean different things look different once shaped, `<=` and an arrow included.
#[test]
fn operators_stay_told_apart_once_shaped() {
    every(|name, _, _, _, built| {
        let texts = ["=", "==", "===", "!=", "!==", "-", "--", "->", "-->", "=>", "<=", ">=", "<-", "<->", ":", "::", ":="];
        let drawn: Vec<_> = texts.iter().map(|t| built.render(&built.shape(t, true)).0).collect();
        for (i, a) in drawn.iter().enumerate() {
            for (j, b) in drawn.iter().enumerate().skip(i + 1) {
                assert_ne!(a, b, "{name}: {} and {}", texts[i], texts[j]);
            }
        }
    });
}

/// Longer runs, and operators that only contain a ligature, stay as typed.
const PLAIN: [&str; 28] = [
    "=====", "=====>", "<=====", "-----", "----->", "<-----", ">>>>", "<<<<", "/////", "::::", ":::", "....", "=>>", "<<=", "==>", "<==", "!===", "<!---", "-->>", "<<->>", "<->>",
    "****/", "//**", "|>>", "<<|", "</>", "a</b>", "<br/>",
];

#[test]
fn longer_runs_and_switched_off_ligatures_leave_the_characters() {
    every(|name, _, _, set, built| {
        for text in PLAIN {
            for line in [text.to_string(), format!("x {text} y"), format!("가{text}나")] {
                assert_eq!(built.shape(&line, true), built.shape(&line, false), "{name}: {line:?}");
            }
        }
        for art in &set.ligatures {
            let off = built.shape(&art.text, false);
            let typed: Vec<u32> = art.text.chars().map(|c| built.face.get_char_index(c as usize).unwrap()).collect();
            assert_eq!(off.iter().map(|s| s.glyph).collect::<Vec<_>>(), typed, "{name}: {}", art.text);
        }
    });
}

fn coloured(built: &Built, glyph: u32) -> bool {
    unsafe { hb_ot_color_glyph_get_layers(built.hb_face, glyph, 0, std::ptr::null_mut(), std::ptr::null_mut()) > 0 }
}

/// The six fonts `build` makes of the project with the emoji fixtures and `more` drawn on top.
fn built_with_fixtures(more: &[&str]) -> Vec<(String, bool, Built)> {
    let project = Temp::new("latin-emoji");
    copy_project(&project.0);
    std::fs::create_dir(project.0.join("emoji")).unwrap();
    std::fs::write(project.0.join("emoji/fixtures.yaff"), include_str!("../testdata/emoji/fixtures.yaff")).unwrap();
    if !more.is_empty() {
        // a box for each: which picture it is does not matter here
        let mut source = "color.palette:\n    Y #ffcc33\ncolor.canvas: 16 16\n".to_string();
        for label in more {
            source += &format!("{label}:\n    -\n\n    color.shapes:\n        Y fill path d=\"M1 1 H15 V15 H1 Z\"\n\n");
        }
        std::fs::write(project.0.join("emoji/more.yaff"), source).unwrap();
    }
    let out = Temp::new("latin-emoji-out");
    let result = run(&["build", project.0.to_str().unwrap(), "--out", out.0.to_str().unwrap()]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let mut built = Vec::new();
    for font in fonts() {
        for (suffix, half) in [("", true), ("-Proportional", false)] {
            let name = format!("Bitkodi-{}{suffix}.ttf", font.variant.id);
            let file = std::fs::read(out.0.join(&name)).unwrap();
            built.push((name, half, Built::of(file, &font)));
        }
    }
    built
}

const KEYCAPS: [&str; 5] = [
    "u+20e3",
    "u+31, u+fe0f, u+20e3",
    "u+23, u+fe0f, u+20e3",
    "u+2a, u+fe0f, u+20e3",
    "u+2764, u+fe0f, u+200d, u+1f525",
];

#[test]
fn emoji_and_letter_ligatures_do_not_block_each_other() {
    let colour = ["1️⃣", "#️⃣", "*️⃣", "🇰🇷", "❤️‍🔥", "❤️", "⭐", "😀"];
    let monochrome = ["❤", "❤\u{FE0E}", "⭐\u{FE0E}"];
    let lines: [&[&str]; 5] = [
        &["a", "->", "b", " ", "❤️", " ", "==", " ", "⭐\u{FE0E}", " ", "fi"],
        &["한", "->", "글", " ", "1️⃣", " ", "->", " ", "1"],
        &["1️⃣", "==", "❤️‍🔥", "->", "🇰🇷", "!=", "⭐", "ffi", "❤"],
        &["/", "*️⃣", " ", "*️⃣", "/"],
        &["가", "/", "*️⃣", "#️⃣"],
    ];
    let widths = |run: Vec<Shaped>| run.into_iter().map(|s| (s.glyph, s.advance)).collect::<Vec<_>>();
    for (name, half, built) in built_with_fixtures(&KEYCAPS) {
        let syllable = built.shape("가", true)[0].advance;
        for text in colour.iter().chain(&monochrome) {
            let shaped = built.shape(text, true);
            assert_eq!(shaped.len(), 1, "{name}: {text:?} {shaped:?}");
            assert_ne!(shaped[0].glyph, 0, "{name}: {text:?}");
            assert_eq!(coloured(&built, shaped[0].glyph), colour.contains(text), "{name}: {text:?}");
            assert_eq!(shaped[0].advance, syllable, "{name}: {text:?}");
            assert_eq!(shaped, built.shape(text, false), "{name}: {text:?} needs liga or calt");
        }
        for tokens in lines {
            let line = tokens.concat();
            for on in [true, false] {
                let apart: Vec<_> = tokens.iter().flat_map(|t| widths(built.shape(t, on))).collect();
                assert_eq!(widths(built.shape(&line, on)), apart, "{name}: {line:?}, ligatures {on}");
            }
        }
        // the comparison above means something only if the letters do ligate on their own
        for (text, ligates) in [("->", true), ("==", true), ("fi", !half), ("ffi", !half)] {
            assert_eq!(built.shape(text, true) != built.shape(text, false), ligates, "{name}: {text}");
        }
    }
}

#[test]
fn a_keycap_needs_its_drawing_and_leaves_the_character_a_letter() {
    for drawn in [false, true] {
        let labels: &[&str] = if drawn { &KEYCAPS } else { &[] };
        for (name, _, built) in built_with_fixtures(labels) {
            for base in ["1", "#"] {
                let letter = built.shape(base, true);
                assert!(!coloured(&built, letter[0].glyph), "{name}: {base}");
                let keycap = built.shape(&format!("{base}\u{FE0F}\u{20E3}"), true);
                if drawn {
                    assert!(keycap.len() == 1 && coloured(&built, keycap[0].glyph), "{name}: {base} {keycap:?}");
                } else {
                    assert_eq!(keycap[0], letter[0], "{name}: {base}");
                    assert!(keycap.iter().all(|s| !coloured(&built, s.glyph)), "{name}: {base} {keycap:?}");
                }
            }
        }
    }
}

#[test]
fn digits_and_signs_stay_text_next_to_keycaps() {
    let bases = "#*0123456789";
    let pictures: BTreeMap<Sequence, Picture> = bases
        .chars()
        .map(|c| format!("{:x}-fe0f-20e3", c as u32))
        .chain(["20e3".to_string()])
        .map(|name| (sequence(&name), square()))
        .collect();
    let font = fonts().pop().unwrap();
    for half in [true, false] {
        let built = Built::new(&font, half, &pictures);
        let plain = Built::new(&font, half, &Default::default());
        for line in ["0123456789 #*", "#1 *2* ## ** 3,900", "a != b // #"] {
            let shaped = built.shape(line, true);
            assert_eq!(built.render(&shaped), plain.render(&plain.shape(line, true)), "{line:?}");
            assert!(shaped.iter().all(|s| !coloured(&built, s.glyph)), "{line:?}");
        }
        for c in bases.chars() {
            let shaped = built.shape(&format!("{c}\u{FE0F}\u{20E3}"), true);
            assert_eq!(shaped.len(), 1, "{c}");
            assert!(coloured(&built, shaped[0].glyph), "{c}");
        }
    }
}

#[test]
fn both_widths_are_built_the_same_twice_and_say_what_they_are() {
    let out = [Temp::new("latin-a"), Temp::new("latin-b")];
    for dir in &out {
        let result = run(&["build", source_project().to_str().unwrap(), "--out", dir.0.to_str().unwrap()]);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    }
    let library = freetype::Library::init().unwrap();
    for id in ["8", "8x2", "16"] {
        for (suffix, fixed) in [("", true), ("-Proportional", false)] {
            let name = format!("Bitkodi-{id}{suffix}.ttf");
            let file = std::fs::read(out[0].0.join(&name)).unwrap();
            assert_eq!(file, std::fs::read(out[1].0.join(&name)).unwrap(), "{name}");
            let face = library.new_memory_face(file, 0).unwrap();
            assert_eq!(face.is_fixed_width(), fixed, "{name}");
            assert_eq!(face.family_name().unwrap().ends_with("Proportional"), !fixed, "{name}");
        }
    }
    let font = fonts().remove(0);
    assert_ne!(Built::new(&font, true, &Default::default()).file, Built::new(&font, false, &Default::default()).file);
}

/// The rows of README's table, counted from the top: capital top, x-height top, the row on the
/// baseline, the bottom of a descender.
fn lines(variant: &str) -> [usize; 4] {
    match variant {
        "8" => [0, 2, 5, 6],
        "8x2" | "16" => [0, 4, 11, 13],
        other => panic!("no metrics for {other}"),
    }
}

/// Drawings that leave those rows on purpose: variant, width, character, first and last inked row.
const OFF_THE_LINES: [(&str, &str, char, usize, usize); 2] = [
    // the tail of Q goes down into the descender rows, away from O
    ("8x2", "half", 'Q', 0, 13),
    ("16", "half", 'Q', 0, 13),
];

#[test]
fn capitals_digits_and_small_letters_stand_on_the_lines_of_the_table() {
    let mut wrong = Vec::new();
    every(|name, font, _, set, _| {
        let [cap, x, base, descender] = lines(&font.variant.id);
        let (variant, width) = name.split_once(' ').unwrap();
        for art in set.chars.iter().chain(set.ligatures.iter().filter(|a| LETTER_LIGATURES.contains(&a.text.as_str()))) {
            // ascenders and dots have no row in the table, so only the bottom of those is measured
            let (top, bottom) = match art.text.chars().next().unwrap() {
                _ if art.text.len() > 1 => (None, base),
                'A'..='Z' | '0'..='9' => (Some(cap), base),
                'j' => (None, descender),
                'g' | 'p' | 'q' | 'y' => (Some(x), descender),
                'b' | 'd' | 'f' | 'h' | 'i' | 'k' | 'l' | 't' => (None, base),
                'a'..='z' => (Some(x), base),
                _ => continue,
            };
            let inked: Vec<usize> = (0..art.bitmap.height()).filter(|&y| art.bitmap.rows[y] != 0).collect();
            let found = (inked[0], inked[inked.len() - 1]);
            let off = OFF_THE_LINES.iter().find(|e| (e.0, e.1, e.2.to_string()) == (variant, width, art.text.clone()));
            let expected = off.map_or((top.unwrap_or(found.0), bottom), |e| (e.3, e.4));
            if found != expected {
                wrong.push(format!("{name} {}: rows {found:?}, expected {expected:?}", art.text));
            }
        }
    });
    assert!(wrong.is_empty(), "{} off their lines:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_letter_is_one_piece() {
    every(|name, _, _, set, _| {
        for c in ('A'..='Z').chain('a'..='z').filter(|c| !"ij".contains(*c)) {
            let mut left = drawn(set.get(c));
            let mut reached = vec![left.pop().unwrap()];
            while let Some((x, y)) = reached.pop() {
                let touches = |p: &(i32, i32)| (p.0 - x).abs() <= 1 && (p.1 - y).abs() <= 1;
                reached.extend(left.iter().copied().filter(touches));
                left.retain(|p| !touches(p));
            }
            assert!(left.is_empty(), "{name}: `{c}` is in pieces, {left:?} apart from the rest");
        }
    });
}

/// The drawing of `label` in `text`, its label line included.
fn block<'a>(text: &'a str, label: &str) -> &'a str {
    let start = text.find(&format!("'{label}':\n")).unwrap();
    &text[start..start + text[start..].find("\n\n").unwrap() + 2]
}

/// `check` of a copy of the project with `file` rewritten.
fn check_with(file: &str, edit: impl Fn(String) -> String) -> (i32, String) {
    let temp = Temp::new("latin-check");
    copy_project(&temp.0);
    let path = temp.0.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    let edited = edit(text.clone());
    assert_ne!(edited, text, "the edit of {file} changes nothing");
    std::fs::write(&path, edited).unwrap();
    let out = run(&["check", temp.0.to_str().unwrap()]);
    (out.status.code().unwrap(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn line_of(file: &str, label: &str) -> usize {
    let text = std::fs::read_to_string(source_project().join(file)).unwrap();
    text.lines().position(|l| l == format!("'{label}':")).unwrap() + 1
}

fn fails(result: (i32, String), at: &str) {
    assert_eq!(result.0, 1, "{}", result.1);
    assert!(result.1.contains(at), "expected `{at}` in:\n{}", result.1);
}

/// The drawing of `label` with `change` applied to each of its rows.
fn rows(label: &'static str, change: impl Fn(usize, &str) -> String) -> impl Fn(String) -> String {
    move |text| {
        let old = block(&text, label).to_string();
        let new: String = old.trim_end().lines().skip(1).enumerate().map(|(y, r)| format!("    {}\n", change(y, r.trim()))).collect();
        text.replace(&old, &format!("'{label}':\n{new}\n"))
    }
}

#[test]
fn check_refuses_a_missing_character_or_ligature() {
    for file in ["latin/8/half.yaff", "latin/16/proportional.yaff"] {
        for label in ["q", "->"] {
            let result = check_with(file, |text| text.replace(block(&text, label), ""));
            fails(result, &format!("{file}:1: error: no drawing of `{label}`"));
        }
    }
    let temp = Temp::new("latin-gone");
    copy_project(&temp.0);
    std::fs::remove_file(temp.0.join("latin/8x2/proportional.yaff")).unwrap();
    let out = run(&["check", temp.0.to_str().unwrap()]);
    fails(
        (out.status.code().unwrap(), String::from_utf8_lossy(&out.stderr).into_owned()),
        "latin/8x2/proportional.yaff:1: error: missing",
    );
}

#[test]
fn check_refuses_a_wrong_width() {
    let at = |file: &str, label: &str| format!("{file}:{}: error: `{label}`", line_of(file, label));
    // a column short of the cell, and of the two cells of a ligature
    for label in ["a", "=="] {
        let file = "latin/8/half.yaff";
        fails(check_with(file, rows(label, |_, r| r[..r.len() - 1].to_string())), &at(file, label));
    }
    // ink in the gap: `a` may not reach column 7 of 8, the listed `m` may but not column 8
    for (label, column) in [("a", 6), ("m", 7)] {
        let file = "latin/16/half.yaff";
        let result = check_with(
            file,
            rows(label, move |y, r| if y == 5 { format!("{}@{}", &r[..column], &r[column + 1..]) } else { r.to_string() }),
        );
        fails(result, &at(file, label));
    }
    let file = "latin/8/proportional.yaff";
    fails(check_with(file, rows("a", |_, r| format!("{r}."))), &at(file, "a"));
    fails(check_with(file, rows("1", |_, r| format!("{r}{}", &r[r.len() - 1..]))), &at(file, "1"));
}

#[test]
fn check_refuses_two_characters_or_a_ligature_looking_alike() {
    let file = "latin/8/half.yaff";
    let copy = |from: &'static str, to: &'static str| {
        move |text: String| {
            let new = block(&text, from).replace(&format!("'{from}':"), &format!("'{to}':"));
            text.replace(block(&text, to), &new)
        }
    };
    let alike = format!("{file}:{}: error: `O` is the same picture as `0`", line_of(file, "O"));
    fails(check_with(file, copy("0", "O")), &alike);
    fails(check_with(file, copy("==", "!=")), "is the same picture as");
    // `--` drawn as two hyphens
    let apart = |text: String| {
        let hyphen: Vec<String> = block(&text, "-").lines().skip(1).map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        rows("--", move |y, _| hyphen[y].repeat(2))(text)
    };
    fails(check_with(file, apart), "`--` looks like its characters typed apart");
}
