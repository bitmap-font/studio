//! Counts the syllables of a typeset variant that leave what the variant promises.

use crate::engine::{Bitmap, LAST_RESORT, TERMS, UNREADABLE};
use crate::typeset::{Font, Glyph, Piece, Rect};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Audit {
    /// two parts closer than the variant's `min_gap`
    pub too_close: Vec<char>,
    /// two parts with no blank between them; allowed only where `min_gap` is 0
    pub touching: Vec<char>,
    /// some stroke drawn thinner than the pen
    pub thinned: Vec<char>,
    /// some part with an inside or a stroke lost, the picture of another jamo, or strokes run
    /// together: any contact where the pen keeps a smallest gap (`min_gap` > 0), otherwise only
    /// parallel strokes that read as one. Judged only where the pen is thick enough to be thinned
    pub unreadable: Vec<char>,
    /// some stroke of a source that cannot be seen, left out or painted over
    pub dropped: Vec<char>,
    /// some bar drawn as two halves on neighbouring rows
    pub straddled: Vec<char>,
    /// same pixels as another syllable
    pub identical: Vec<char>,
    /// some ring or box of ㅁㅂㅇㅍㅎ filled in or opened
    pub closed: Vec<char>,
}

/// How many closed shapes a jamo has (ㅂ counts its lower box).
fn closed_shapes(jamo: char) -> usize {
    match jamo {
        'ㅁ' | 'ㅂ' | 'ㅇ' | 'ㅍ' | 'ㅎ' | 'ㄻ' | 'ㄼ' | 'ㄿ' | 'ㄶ' | 'ㅀ' | 'ㅄ' => 1,
        'ㅃ' => 2,
        _ => 0,
    }
}

/// Blank regions of the box that do not reach its edge. With `eared`, only regions that sit in a
/// lower box count: some row above the ceiling has both walls inked and a blank between them.
/// Without it a ㅂ drawn as ㅁ would pass.
fn holes(filled: &dyn Fn(usize, usize) -> bool, w: usize, h: usize, eared: bool) -> usize {
    let mut seen = vec![false; w * h];
    let mut count = 0;
    for start in 0..w * h {
        if seen[start] || filled(start % w, start / w) {
            continue;
        }
        let (mut stack, mut outside) = (vec![start], false);
        let (mut left, mut right, mut top) = (w, 0, h);
        seen[start] = true;
        while let Some(at) = stack.pop() {
            let (x, y) = (at % w, at / w);
            outside |= x == 0 || y == 0 || x == w - 1 || y == h - 1;
            (left, right, top) = (left.min(x), right.max(x), top.min(y));
            let around = [(x > 0).then(|| at - 1), (x + 1 < w).then(|| at + 1), (y > 0).then(|| at - w), (y + 1 < h).then(|| at + w)];
            for next in around.into_iter().flatten() {
                if !seen[next] && !filled(next % w, next / w) {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        let ears = || (0..top.saturating_sub(1)).any(|y| filled(left - 1, y) && filled(right + 1, y) && (left..=right).any(|x| !filled(x, y)));
        count += usize::from(!outside && (!eared || ears()));
    }
    count
}

/// The parts of the glyph whose ring or box has lost its inside. It looks only at the finished
/// pixels inside the box each jamo was drawn into, not at the engine's scoring: the box must hold,
/// for every closed shape of the jamo, a blank region that no 4-connected path leads out of.
pub fn lost_insides(g: &Glyph) -> Vec<(Rect, &Piece)> {
    lost_insides_of(&g.bitmap, &g.parts)
}

/// [`lost_insides`] of a picture not yet made a glyph.
pub(crate) fn lost_insides_of<'a>(bitmap: &Bitmap, parts: &'a [(Rect, Arc<Piece>)]) -> Vec<(Rect, &'a Piece)> {
    let lost = |(r, piece): &&(Rect, Arc<Piece>)| {
        let filled = |x: usize, y: usize| bitmap.get(r.x + x, r.y + y);
        let eared = matches!(piece.jamo, 'ㅂ' | 'ㅃ' | 'ㄼ' | 'ㅄ');
        holes(&filled, r.w, r.h, eared) < closed_shapes(piece.jamo)
    };
    parts.iter().filter(lost).map(|(r, piece)| (*r, piece.as_ref())).collect()
}

/// Whether the engine could draw some part of these only unreadably. A hand drawn part is not judged.
pub(crate) fn unreadable(parts: &[(Rect, Arc<Piece>)]) -> bool {
    parts.iter().any(|(_, p)| p.replaced.is_none() && p.candidates[0].terms[LAST_RESORT] >= UNREADABLE)
}

/// Strokes of these parts drawn thinner than the pen. A hand drawn part is not judged.
pub fn thin_strokes(parts: &[(Rect, Arc<Piece>)]) -> usize {
    parts
        .iter()
        .filter(|(_, p)| p.replaced.is_none())
        .map(|(_, p)| p.candidates[0].thinned.count_ones() as usize)
        .sum()
}

/// Whether two parts of the glyph have fewer than `gap` blank pixels between them.
fn closer(glyph: &Glyph, gap: usize) -> bool {
    let drawn: Vec<Bitmap> = glyph
        .parts
        .iter()
        .map(|(r, piece)| {
            let mut all = Bitmap::new(glyph.bitmap.width, glyph.bitmap.height());
            all.blit(piece.bitmap().expect("a composed part has a bitmap"), r.x, r.y);
            all
        })
        .collect();
    drawn.iter().enumerate().any(|(i, a)| {
        // every pixel within `gap` of `a`, diagonals included
        let mut near = a.clone();
        for _ in 0..gap {
            let wide: Vec<u32> = near.rows.iter().map(|r| r | r << 1 | r >> 1).collect();
            near.rows = (0..wide.len())
                .map(|y| wide[y.saturating_sub(1)..(y + 2).min(wide.len())].iter().fold(0, |a, r| a | r))
                .collect();
        }
        drawn[i + 1..].iter().any(|b| near.rows.iter().zip(&b.rows).any(|(x, y)| x & y != 0))
    })
}

pub fn audit(font: &Font) -> Audit {
    let term = |name: &str| TERMS.iter().position(|t| *t == name).expect("a known term");
    let (thin, straddle) = (term("thin"), term("straddle"));
    let mut out = Audit::default();
    for g in &font.glyphs {
        if !lost_insides(g).is_empty() {
            out.closed.push(g.char);
        }
        // a hand drawn syllable has no parts to judge
        if g.replaced.is_some() {
            continue;
        }
        let has = |at: usize| g.parts.iter().any(|(_, p)| p.replaced.is_none() && p.candidates[0].terms[at] > 0.0);
        for (list, yes) in [
            (&mut out.too_close, closer(g, font.variant.pen.min_gap)),
            (&mut out.touching, closer(g, 1)),
            (&mut out.thinned, has(thin)),
            (&mut out.unreadable, unreadable(&g.parts)),
            (&mut out.dropped, g.parts.iter().any(|(_, p)| p.replaced.is_none() && p.candidates[0].invisible > 0)),
            (&mut out.straddled, has(straddle)),
        ] {
            if yes {
                list.push(g.char);
            }
        }
    }
    out.identical = crate::check::duplicates(font).concat();
    out
}
