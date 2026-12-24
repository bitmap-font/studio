//! Readability as the finished syllables show it. Nothing here asks the engine how it drew them:
//! only the pixels, the box each part was given, and how many strokes the source of a jamo has.

use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::project::Project;
use bitkodi::typeset::Font;

fn load() -> (Project, Vec<Font>) {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags))
}

fn variant<'a>(fonts: &'a [Font], id: &str) -> &'a Font {
    fonts.iter().find(|f| f.variant.id == id).expect("the variant")
}

/// A part of several strokes (a pair of consonants has those of both) drawn as a filled box shows
/// none of them. A jamo of one stroke, like ㅣ, is a filled box by design.
#[test]
fn no_part_of_several_strokes_is_a_solid_block() {
    let (project, fonts) = load();
    let strokes = |jamo: char| {
        let halves = project.cluster.get(&jamo).map_or(vec![jamo], |p| vec![p.0, p.1]);
        halves.iter().map(|c| project.jamo[&c.to_string()].shape.strokes.len()).sum::<usize>()
    };
    for id in ["8x2", "16"] {
        let solid: String = variant(&fonts, id)
            .glyphs
            .iter()
            .filter(|g| {
                g.parts
                    .iter()
                    .any(|(r, p)| strokes(p.jamo) > 1 && (r.y..r.y + r.h).all(|y| (r.x..r.x + r.w).all(|x| g.bitmap.get(x, y))))
            })
            .map(|g| g.char)
            .collect();
        assert!(
            solid.is_empty(),
            "variant {id}: {} syllables, e.g. {}",
            solid.chars().count(),
            solid.chars().take(20).collect::<String>()
        );
    }
}
