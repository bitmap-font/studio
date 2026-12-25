//! How far the side strokes of a vowel show, read off a finished syllable.
//!
//! A vowel's source says which strokes these are: the ones running across it, the level ones of a
//! vowel standing beside the onset and the upright ones of a vowel lying below it. In the picture a
//! line of the box inked along three quarters of the vowel is its pillar or bar; what a side stroke
//! inks outside those lines is what shows of it.

use crate::engine::Bitmap;
use crate::project::Project;
use crate::source::{Side, Stroke};
use crate::typeset::Rect;

/// a side stroke shorter than this does not tell its vowel from the one without it, thick pens
pub const LEAST: usize = 2;

/// The length of the shortest side stroke of `vowel` drawn in `r`, zero if one of them does not
/// show apart from the others; `None` for a vowel that has none.
pub fn shortest(project: &Project, vowel: char, r: Rect, bitmap: &Bitmap) -> Option<usize> {
    let shape = &project.jamo[&*vowel.encode_utf8(&mut [0; 4])].shape;
    let beside = matches!(project.side(vowel), Side::Left | Side::Right);
    let mut across: Vec<f64> = shape
        .strokes
        .iter()
        .filter_map(|s| match *s {
            Stroke::Segment(a, b) if beside && a.1 == b.1 => Some(a.1),
            Stroke::Segment(a, b) if !beside && a.0 == b.0 => Some(a.0),
            _ => None,
        })
        .collect();
    across.sort_by(f64::total_cmp);
    across.dedup();
    if across.is_empty() {
        return None;
    }
    // `i` runs the way the side strokes do, `j` along the pillar or bar
    let (long, wide) = if beside { (r.w, r.h) } else { (r.h, r.w) };
    let ink = |i: usize, j: usize| if beside { bitmap.get(r.x + i, r.y + j) } else { bitmap.get(r.x + j, r.y + i) };
    let off: Vec<usize> = (0..long).filter(|&i| 4 * (0..wide).filter(|&j| ink(i, j)).count() < 3 * wide).collect();
    let mut found = Vec::new();
    let mut run: Vec<bool> = vec![false; off.len()];
    for j in 0..=wide {
        let here: Vec<bool> = off.iter().map(|&i| j < wide && ink(i, j)).collect();
        if here.contains(&true) {
            run.iter_mut().zip(here).for_each(|(a, b)| *a |= b);
        } else if run.contains(&true) {
            // the longest unbroken stretch of this stroke
            let (mut most, mut now, mut last) = (0, 0, None);
            for (&i, &on) in off.iter().zip(&run) {
                now = match on {
                    true if last == i.checked_sub(1) && now > 0 => now + 1,
                    true => 1,
                    false => 0,
                };
                (most, last) = (most.max(now), Some(i));
            }
            found.push(most);
            run.fill(false);
        }
    }
    Some(if found.len() < across.len() { 0 } else { found.into_iter().min().expect("a stroke") })
}
