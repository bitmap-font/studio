//! Every stroke of the source must leave a mark in the syllable: some pixel that no other stroke of
//! the part accounts for. This reads only where each stroke was painted, not what the engine
//! thought of it.

use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::project::Project;
use bitkodi::source::Stroke;
use bitkodi::typeset::{Font, Glyph};

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Upright,
    Slant,
    Other,
}

/// (half, direction) of every source stroke of a part.
fn strokes(project: &Project, jamo: char, side: bool) -> Vec<(usize, Way)> {
    let halves = project.cluster.get(&jamo).map_or(vec![jamo], |p| vec![p.0, p.1]);
    let mut out = Vec::new();
    for (half, c) in halves.into_iter().enumerate() {
        let own = side.then(|| project.jamo.get(&format!("{c}.side"))).flatten();
        let shape = &own.unwrap_or_else(|| &project.jamo[&c.to_string()]).shape;
        for s in &shape.strokes {
            let way = match *s {
                Stroke::Segment(a, b) if a.0 == b.0 => Way::Upright,
                Stroke::Segment(a, b) if a.1 != b.1 => Way::Slant,
                _ => Way::Other,
            };
            out.push((half, way));
        }
    }
    out
}

/// Strokes that have no room of their own and show with their neighbours: one joining two others at
/// their ends (the short uprights of ㄹ, hidden where the two bars touch), and the upright head of a
/// slant (ㅅ, ㅈ, ㅊ), which is one stroke of the letter with it.
fn carried(project: &Project, jamo: char, side: bool) -> Vec<bool> {
    let halves = project.cluster.get(&jamo).map_or(vec![jamo], |p| vec![p.0, p.1]);
    let mut out = Vec::new();
    for c in halves {
        let own = side.then(|| project.jamo.get(&format!("{c}.side"))).flatten();
        let shape = &own.unwrap_or_else(|| &project.jamo[&c.to_string()]).shape;
        let segments: Vec<_> = shape.strokes.iter().map(|s| if let Stroke::Segment(a, b) = *s { Some([a, b]) } else { None }).collect();
        for (i, s) in segments.iter().enumerate() {
            let others = || segments.iter().enumerate().filter(|&(j, _)| j != i).filter_map(|(_, o)| *o);
            out.push(s.is_some_and(|[a, b]| {
                let joins = [a, b].iter().all(|p| others().any(|o| o.contains(p)));
                let foot = if a.1 > b.1 { a } else { b };
                let head = a.0 == b.0 && others().any(|[c, d]| c.0 != d.0 && (c == foot && d.1 > foot.1 || d == foot && c.1 > foot.1));
                joins || head
            }));
        }
    }
    out
}

/// Whether some stroke of some part of the glyph cannot be seen.
fn loses_a_stroke(project: &Project, glyph: &Glyph) -> bool {
    glyph.parts.iter().filter(|(_, p)| p.replaced.is_none()).any(|(r, piece)| {
        let best = &piece.candidates[0];
        let source = strokes(project, piece.jamo, piece.form.name() == "side");
        assert_eq!(best.strokes.len(), source.len(), "{}: a mask for every source stroke", piece.jamo);
        for (y, row) in best.bitmap.rows.iter().enumerate() {
            let union = best.strokes.iter().fold(0, |a, m| a | m.rows[y]);
            assert_eq!(*row, union, "{}: the masks make up the picture", piece.jamo);
        }
        let needs_none = carried(project, piece.jamo, piece.form.name() == "side");
        (0..source.len()).any(|i| {
            !(0..r.h).any(|y| {
                // one upright or slant drawn for both halves of a pair shows both of them
                let others = (0..source.len())
                    .filter(|&j| !needs_none[i] && j != i && !(source[i].0 != source[j].0 && source[i].1 == source[j].1 && source[i].1 != Way::Other))
                    .fold(0, |a, j| a | best.strokes[j].rows[y]);
                (best.strokes[i].rows[y] & !others) << r.x & glyph.bitmap.rows[r.y + y] != 0
            })
        })
    })
}

fn check(id: &str) {
    let checked = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi"), &Default::default());
    let (project, fonts) = checked.result.unwrap_or_else(|| panic!("{:?}", checked.diags));
    let font: &Font = fonts.iter().find(|f| f.variant.id == id).expect("the variant");
    let lost: String = font.glyphs.iter().filter(|g| g.replaced.is_none() && loses_a_stroke(&project, g)).map(|g| g.char).collect();
    assert!(
        lost.is_empty(),
        "variant {id}: {} syllables lose a stroke, e.g. {}",
        lost.chars().count(),
        lost.chars().take(30).collect::<String>()
    );
}

#[test]
fn every_source_stroke_shows_in_the_wide_variant() {
    check("16");
}

#[test]
fn every_source_stroke_shows_in_the_bold_variant() {
    check("8x2");
}
