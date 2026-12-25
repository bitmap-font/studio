//! How much two jamo pictures differ to a reader who sees one syllable alone: neither where a
//! picture stands nor how long its strokes run makes it another letter, a stroke it has does.
//!
//! The pictures are laid over each other at the offset leaving the fewest differing pixels, after
//! dropping from the larger one rows and columns of runs of more than two equal ones. If each then has
//! pixels the other lacks, a stroke has moved and every differing pixel counts; if one only has
//! more than the other, the largest connected piece of it counts.

/// A picture cut to its ink: row `y`, bit `x`.
pub type Shape = Vec<u32>;

/// pictures no further apart than this read as the same letter: a side stroke one pixel long
pub const SAME: u32 = 3;

pub fn shape(rows: &[u32]) -> Shape {
    let ink = rows.iter().fold(0, |a, r| a | r);
    let Some(first) = rows.iter().position(|&r| r != 0) else { return Vec::new() };
    let last = rows.iter().rposition(|&r| r != 0).expect("there is ink");
    rows[first..=last].iter().map(|r| r >> ink.trailing_zeros()).collect()
}

fn width(a: &[u32]) -> usize {
    (32 - a.iter().fold(0, |a, r| a | r).leading_zeros()) as usize
}

fn transpose(a: &[u32]) -> Shape {
    (0..width(a)).map(|x| a.iter().enumerate().fold(0, |c, (y, r)| c | ((r >> x) & 1) << y)).collect()
}

/// `a` with up to `n` rows dropped, only from runs of equal rows and never below two of a run: a
/// stroke two pixels long stays that long
fn shrunk(a: Shape, n: usize) -> Vec<Shape> {
    let mut all = vec![a];
    let mut from = 0;
    for _ in 0..n {
        let end = all.len();
        for at in from..end {
            for i in 2..all[at].len() {
                if all[at][i] == all[at][i - 1] && all[at][i] == all[at][i - 2] {
                    let mut less = all[at].clone();
                    less.remove(i);
                    if !all.contains(&less) {
                        all.push(less);
                    }
                }
            }
        }
        from = end;
    }
    all
}

/// `a` as it is, and brought toward the size of `b`
fn fitted(a: &[u32], b: &[u32]) -> Vec<Shape> {
    let narrower = width(a).saturating_sub(width(b));
    let mut all = Vec::new();
    for tall in shrunk(a.to_vec(), a.len().saturating_sub(b.len())) {
        for wide in shrunk(transpose(&tall), narrower) {
            let back = transpose(&wide);
            if !all.contains(&back) {
                all.push(back);
            }
        }
    }
    all
}

/// pixels in the largest 4-connected piece
fn largest(mut rows: Vec<u32>) -> u32 {
    let mut most = 0;
    while let Some(start) = rows.iter().position(|&r| r != 0) {
        let mut piece = vec![0; rows.len()];
        piece[start] = rows[start] & rows[start].wrapping_neg();
        let mut grew = true;
        while grew {
            grew = false;
            for y in 0..rows.len() {
                let above = if y > 0 { piece[y - 1] } else { 0 };
                let below = piece.get(y + 1).copied().unwrap_or(0);
                let next = (piece[y] | piece[y] << 1 | piece[y] >> 1 | above | below) & rows[y];
                grew |= next != piece[y];
                piece[y] = next;
            }
        }
        most = most.max(piece.iter().map(|r| r.count_ones()).sum());
        rows.iter_mut().zip(&piece).for_each(|(r, p)| *r &= !p);
    }
    most
}

/// (fewest differing pixels over all offsets, what counts of them)
fn laid_over(a: &[u32], b: &[u32]) -> (u32, u32) {
    let (wa, wb) = (width(a), width(b));
    let mut best = (u32::MAX, u32::MAX);
    for dy in 0..(a.len() + b.len()).saturating_sub(1) {
        for dx in 0..(wa + wb).saturating_sub(1) {
            // `a` stands at (wb, b.len()), `b` slides across it
            let at = |p: &[u32], y: usize, from: usize, shift: usize| y.checked_sub(from).and_then(|y| p.get(y)).map_or(0, |r| r << shift);
            let rows = || (0..a.len() + 2 * b.len()).map(|y| (at(a, y, b.len(), wb), at(b, y, dy + 1, dx + 1)));
            let count = rows().map(|(a, b)| (a ^ b).count_ones()).sum();
            if count > best.0 {
                continue;
            }
            let both_ways = rows().any(|(a, b)| a & !b != 0) && rows().any(|(a, b)| b & !a != 0);
            let counts = if both_ways { count } else { largest(rows().map(|(a, b)| a ^ b).collect()) };
            best = best.min((count, counts));
        }
    }
    best
}

/// The pixels that tell `a` from `b`; at most [`SAME`] reads as the same letter.
pub fn residual(a: &[u32], b: &[u32]) -> u32 {
    if a.is_empty() || b.is_empty() {
        return largest(if a.is_empty() { b } else { a }.to_vec());
    }
    let (some, others) = (fitted(a, b), fitted(b, a));
    some.iter()
        .flat_map(|a| others.iter().map(move |b| laid_over(a, b)))
        .min()
        .expect("each picture fits itself")
        .1
}
