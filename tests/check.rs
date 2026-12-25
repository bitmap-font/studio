//! `check` must fail, naming file and line, on broken input and pass on the same input repaired.

mod common;

use std::path::Path;

use bitkodi::check::check_dir;
use common::{copy_project, copy_without_emoji, run, source_project, Temp};

fn check(dir: &Path) -> (i32, String) {
    let out = run(&["check", dir.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap(), text)
}

/// Writes `content` into a fresh copy of the project and runs `check`.
fn with(file: &str, content: &str) -> (i32, String) {
    let temp = Temp::new("check");
    copy_project(&temp.0);
    std::fs::write(temp.0.join(file), content).unwrap();
    check(&temp.0)
}

fn fails(result: (i32, String), at: &str) {
    assert_eq!(result.0, 1, "{}", result.1);
    assert!(result.1.contains(at), "expected `{at}` in:\n{}", result.1);
}

fn passes(result: (i32, String)) {
    assert_eq!(result.0, 0, "{}", result.1);
}

const HEADER: &str = "width = 16\nheight = 16\nrest = [2, 0, 14, 9]\n---\n";

#[test]
fn the_shipped_project_passes() {
    let shipped = Temp::new("shipped");
    copy_without_emoji(&shipped.0);
    let (code, text) = check(&shipped.0);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("0 warning(s)"), "{text}");
}

#[test]
fn broken_source_is_reported_at_its_line() {
    fails(
        with("consonant/ㄱ.stroke", &format!("{HEADER}path d=\"M0 0 H16\"\npath d=\"M16 0 Q 3\"\n")),
        "consonant/ㄱ.stroke:6: error",
    );
    passes(with("consonant/ㄱ.stroke", &format!("{HEADER}path d=\"M0 0 H16\"\npath d=\"M16 0 V16\"\n")));
}

#[test]
fn a_point_outside_the_canvas_overflows() {
    fails(with("consonant/ㄱ.stroke", &format!("{HEADER}path d=\"M0 0 H17 V16\"\n")), "consonant/ㄱ.stroke:5: error");
}

#[test]
fn an_override_larger_than_the_drawing_area_overflows() {
    let row = |n: usize| format!("    {}\n", "@".repeat(n));
    // 7x7 is the drawing area of variant 8, so 8 columns do not fit there
    fails(with("overrides/a.yaff", &format!("# wide\n가@8:\n{}", row(8))), "overrides/a.yaff:2: error");
    passes(with("overrides/a.yaff", &format!("가@8:\n{}", row(7))));
}

#[test]
fn equally_narrow_overrides_overlap() {
    fails(with("overrides/a.yaff", "가:\n    @\n\n가:\n    @\n"), "overrides/a.yaff:4: error");
    // both narrower than "every variant, every context" by one condition, and both can match
    fails(
        with("overrides/a.yaff", "ㄱ.onset.5x2@8:\n    @@@@@\n    ....@\n\nㄱ.onset.5x2.side:\n    @@@@@\n    ....@\n"),
        "overrides/a.yaff:5: error",
    );
    passes(with("overrides/a.yaff", "가:\n    @\n\n가@8:\n    @@\n"));
}

#[test]
fn a_malformed_override_names_the_row() {
    fails(with("overrides/a.yaff", "가:\n    @@\n    @x\n"), "overrides/a.yaff:3: error");
}

#[test]
fn a_missing_jamo_is_an_error_not_a_missing_glyph() {
    let temp = Temp::new("check");
    copy_project(&temp.0);
    std::fs::remove_file(temp.0.join("consonant/ㅎ.stroke")).unwrap();
    fails(check(&temp.0), "bitkodi.toml:1: error: no source for jamo `ㅎ`");
}

#[test]
fn nearly_equal_coordinates_only_warn() {
    let result = with("consonant/ㄱ.stroke", &format!("{HEADER}path d=\"M0 0 H16\"\npath d=\"M15.9 0 V16\"\n"));
    assert!(result.1.contains("consonant/ㄱ.stroke:6: warning"), "{}", result.1);
    passes(result);
}

#[test]
fn the_narrower_override_wins() {
    let temp = Temp::new("override");
    copy_project(&temp.0);
    std::fs::write(temp.0.join("overrides/a.yaff"), "가:\n    @.\n\n가@16:\n    .@\n").unwrap();
    let checked = check_dir(&temp.0, &Default::default());
    let (_, fonts) = checked.result.unwrap();
    for font in fonts {
        // 가 is the first syllable; bit x is column x
        let expected = if font.variant.id == "16" { 0b10 } else { 0b01 };
        assert_eq!(font.glyphs[0].bitmap.rows[0], expected, "variant {}", font.variant.id);
    }
}

#[test]
fn piece_overrides_replace_consonants_and_vowels() {
    let temp = Temp::new("piece");
    copy_project(&temp.0);
    let (_, before) = check_dir(&temp.0, &Default::default()).result.unwrap();
    // the boxes 가 is made of in variant 8 decide the labels
    let ga = &before.iter().find(|f| f.variant.id == "8").unwrap().glyphs[0];
    let mut yaff = String::new();
    for (_, piece) in &ga.parts {
        let role = if piece.jamo == 'ㅏ' { "vowel" } else { "onset" };
        yaff += &format!("{}.{role}.{}x{}@8:\n", piece.jamo, piece.width, piece.height);
        let row = format!("    {}\n", "@".repeat(piece.width));
        yaff += &row.repeat(piece.height);
        yaff += "\n";
    }
    std::fs::write(temp.0.join("overrides/a.yaff"), yaff).unwrap();
    let checked = check_dir(&temp.0, &Default::default());
    assert!(checked.diags.is_empty(), "{:?}", checked.diags);
    let (_, after) = checked.result.unwrap();
    let ink: u32 = after.iter().find(|f| f.variant.id == "8").unwrap().glyphs[0]
        .bitmap
        .rows
        .iter()
        .map(|r| r.count_ones())
        .sum();
    // both boxes are now solid
    let area: usize = ga.parts.iter().map(|(r, _)| r.w * r.h).sum();
    assert_eq!(ink as usize, area);
}

#[test]
fn a_misspelt_setting_is_an_error() {
    let manifest = std::fs::read_to_string(source_project().join("bitkodi.toml")).unwrap();
    let line = manifest.lines().position(|l| l.starts_with("corner")).unwrap() + 1;
    fails(
        with("bitkodi.toml", &manifest.replace("corner =", "conrer =")),
        &format!("bitkodi.toml:{line}: error: unknown key `conrer`"),
    );
    passes(with("bitkodi.toml", &manifest));
}

#[test]
fn a_source_nothing_uses_is_pointed_out() {
    let result = with("consonant/ㄱ.sdie.stroke", &format!("{HEADER}path d=\"M0 0 H16\"\n"));
    assert!(result.1.contains("ㄱ.sdie.stroke:1: warning"), "{}", result.1);
    passes(result);
}

#[test]
fn two_variants_that_would_write_the_same_files_are_an_error() {
    let manifest = std::fs::read_to_string(source_project().join("bitkodi.toml")).unwrap();
    for id in ["8", "8X2", "a/b", ".."] {
        let renamed = manifest.replace("id = \"16\"", &format!("id = \"{id}\""));
        fails(with("bitkodi.toml", &renamed), "bitkodi.toml:");
    }
}

#[test]
fn a_source_in_the_wrong_folder_is_an_error() {
    // vowel/ㄱ.stroke would otherwise replace consonant/ㄱ without a word
    let source = std::fs::read_to_string(source_project().join("consonant/ㄱ.stroke")).unwrap();
    fails(with("vowel/ㄱ.stroke", &source), "vowel/ㄱ.stroke:1");
    fails(with("consonant/ㅏ.stroke", &source), "consonant/ㅏ.stroke:1");
}

#[test]
fn a_recipe_entry_that_names_a_jamo_twice_is_an_error() {
    let manifest = std::fs::read_to_string(source_project().join("bitkodi.toml")).unwrap();
    for extra in ["\"ㄲx\" = [\"ㄱ\", \"ㄱ\"]", "\"ㅘ\" = [\"ㄱ\", \"ㄱ\"]", "\"ㅥ\" = [\"ㄴ\", \"ㄴ\", 3]"] {
        fails(with("bitkodi.toml", &manifest.replace("[cluster]\n", &format!("[cluster]\n{extra}\n"))), "bitkodi.toml:");
    }
}

#[test]
fn check_tells_how_many_syllables_of_each_variant_cannot_be_read() {
    let (code, text) = check(&source_project());
    assert_eq!(code, 0, "{text}");
    let line = |id: &str| {
        text.lines()
            .find(|l| l.starts_with(&format!("{id}: ")))
            .unwrap_or_else(|| panic!("no line for {id}:\n{text}"))
    };
    for id in ["8x2", "16"] {
        assert!(line(id).ends_with(" unreadable"), "{text}");
    }
    // a pen of one pixel is not judged, which is not the same as none
    assert!(line("8").ends_with("unreadable not judged"), "{text}");
}
