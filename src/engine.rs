//! Degrades one stroke source into a pixel box: enumerate line placements, score them, keep the best.

use crate::source::{Shape, Stroke};

/// Small bitmap, at most 32 pixels wide. Bit `x` of `rows[y]` is pixel (x, y).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Bitmap {
    pub width: usize,
    pub rows: Vec<u32>,
}

impl Bitmap {
    pub fn new(width: usize, height: usize) -> Self {
        Bitmap { width, rows: vec![0; height] }
    }
    pub fn height(&self) -> usize {
        self.rows.len()
    }
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.rows[y] >> x & 1 == 1
    }
    pub fn set(&mut self, x: usize, y: usize) {
        if x < self.width && y < self.rows.len() {
            self.rows[y] |= 1 << x;
        }
    }
    pub fn clear(&mut self, x: usize, y: usize) {
        self.rows[y] &= !(1 << x);
    }
    /// Every pixel as a `factor` x `factor` block.
    pub fn scaled(&self, factor: usize) -> Bitmap {
        let mut out = Bitmap::new(self.width * factor, self.height() * factor);
        for y in 0..out.height() {
            for x in 0..out.width {
                if self.get(x / factor, y / factor) {
                    out.set(x, y);
                }
            }
        }
        out
    }
    pub fn blit(&mut self, other: &Bitmap, x: usize, y: usize) {
        for (dy, row) in other.rows.iter().enumerate() {
            self.rows[y + dy] |= row << x;
        }
    }
    pub fn text(&self) -> String {
        let mut out = String::new();
        for y in 0..self.height() {
            out.extend((0..self.width).map(|x| if self.get(x, y) { '#' } else { '.' }));
            out.push('\n');
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pen {
    /// width of a vertical stroke
    pub tx: usize,
    /// height of a horizontal stroke
    pub ty: usize,
    /// preferred blank pixels between parallel strokes
    pub gap: usize,
    /// smallest gap a crowded part may use
    pub min_gap: usize,
}

/// Which side of a part touches another part; strokes are only sacrificed there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Neighbor {
    Below,
    Above,
    None,
}

#[derive(Debug, Clone, Copy)]
pub struct Weights {
    pub proportion: f64,
    pub squeeze: f64,
    pub straddle: f64,
    pub thin: f64,
    pub drop: f64,
    pub merge: f64,
    pub shorten: f64,
    /// part of a squeeze penalty removed when the middle bar is shortened
    pub relief: f64,
    pub hidden: f64,
    /// per pixel a mirrored pair of x positions is off centre
    pub symmetry: f64,
    pub blot: f64,
    pub broken: f64,
    /// per enclosed blank or diagonal fork of the source that the bitmap no longer shows
    pub counter: f64,
    /// added to `thin` for a stroke away from the neighbor side
    pub thin_inner: f64,
    /// drawing the vertical strokes one pixel wide
    pub thin_vertical: f64,
    /// drawing every horizontal extent, slants included, one pixel high
    pub thin_flat: f64,
    /// two consonants of a pair drawing their facing strokes as one
    pub share: f64,
    /// per separate part of the source that the bitmap joins to another, on top of the crowding
    pub fused: f64,
    pub distinct: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Weights {
            proportion: 4.0,
            squeeze: 1.0,
            straddle: 1.6,
            thin: 2.2,
            drop: 3.5,
            merge: 3.5,
            shorten: 0.3,
            relief: 0.6,
            hidden: 1.5,
            symmetry: 0.5,
            blot: 2.0,
            broken: 4.0,
            counter: 12.0,
            thin_inner: 0.8,
            thin_vertical: 3.5,
            thin_flat: 9.0,
            share: 2.5,
            fused: 6.0,
            distinct: 16.0,
        }
    }
}

pub const TERMS: [&str; 16] = [
    "proportion",
    "squeeze",
    "straddle",
    "thin",
    "drop",
    "merge",
    "shorten",
    "hidden",
    "blot",
    "broken",
    "counter",
    "distinct",
    "share",
    "fused",
    "lost",
    "last_resort",
];
const PROPORTION: usize = 0;
const SQUEEZE: usize = 1;
const STRADDLE: usize = 2;
const THIN: usize = 3;
const DROP: usize = 4;
const MERGE: usize = 5;
const SHORTEN: usize = 6;
const HIDDEN: usize = 7;
const BLOT: usize = 8;
const BROKEN: usize = 9;
pub const COUNTER: usize = 10;
pub const DISTINCT: usize = 11;
pub const SHARE: usize = 12;
const FUSED: usize = 13;
pub const LOST: usize = 14;
pub const LAST_RESORT: usize = 15;
/// A thick pen is drawn thinner only when nothing drawn at full thickness can be read, so a thinned
/// picture costs more than any sum of the other penalties,
const THINNED: f64 = 100.0;
/// and a picture that cannot be read (an inside or a stroke gone, the same pixels as another
/// jamo, and, where the pen keeps a smallest gap, strokes run together) costs more than thinning.
pub const UNREADABLE: f64 = 1000.0;
/// Past that, what is lost weighs this many times over: a part crushed flat must not look as good
/// to a frame as one with a single pair of strokes run together.
const SEVERITY: f64 = 30.0;
/// Each stroke of the source that cannot be seen, left out or painted over, costs more than a
/// picture that is merely hard to read.
const INVISIBLE: f64 = 3000.0;

/// How many of a part's `strokes` count as unseen because the part is one blot: with a thick pen
/// and less than one dot of it blank (`inside` pixels), no more than one stroke is seen, whichever
/// pixels each of them painted.
pub fn blotted(strokes: usize, inside: usize, pen: Pen) -> usize {
    if thick(pen) && inside < pen.tx * pen.ty {
        strokes.saturating_sub(1)
    } else {
        0
    }
}

/// Whether the variant has strokes that could be thinned at all.
pub fn thick(pen: Pen) -> bool {
    pen.tx > 1 || pen.ty > 1
}

/// The last resort penalty of a candidate with these terms and this many thinned and invisible
/// strokes.
/// Strokes of one part running together (`merge`, `fused`) make it unreadable if the pen keeps
/// a smallest gap. Where no gap is allowed, contact is an ordinary penalty, except `abutting`:
/// parallel strokes drawn over each other, or side by side so far that they read as one stroke of
/// double thickness.
pub fn last_resort(terms: &[f64; TERMS.len()], thinned: usize, pen: Pen, abutting: usize, invisible: usize, weights: &Weights) -> f64 {
    let contact = if pen.min_gap > 0 {
        terms[MERGE] + terms[FUSED]
    } else {
        weights.merge * abutting as f64
    };
    let lost = contact + [HIDDEN, BROKEN, COUNTER].iter().map(|&t| terms[t]).sum::<f64>();
    let unreadable = if lost > 0.0 { UNREADABLE + SEVERITY * lost } else { 0.0 };
    THINNED * thinned as f64 + INVISIBLE * invisible as f64 + unreadable
}

/// For each stroke, whether it needs no pixel of its own because it shows with its neighbours:
/// it only joins two others, both its ends being ends of other strokes (the short uprights of ㄹ),
/// or it is the upright head running into a slant, one stroke of the letter with it (ㅅ, ㅈ, ㅊ).
pub fn carried(strokes: &[Stroke]) -> Vec<bool> {
    let others = |i: usize| {
        strokes.iter().enumerate().filter(move |&(j, _)| j != i).filter_map(|(_, o)| match *o {
            Stroke::Segment(a, b) => Some((a, b)),
            Stroke::Ellipse(..) => None,
        })
    };
    let heads = slant_heads(strokes);
    strokes
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let Stroke::Segment(a, b) = *s else { return false };
            let joins = [a, b].iter().all(|&p| others(i).any(|(c, d)| c == p || d == p));
            joins || heads[i]
        })
        .collect()
}

/// For each stroke, whether it is an upright running down into a slant.
fn slant_heads(strokes: &[Stroke]) -> Vec<bool> {
    strokes
        .iter()
        .map(|s| {
            let Stroke::Segment(a, b) = *s else { return false };
            let foot = if a.1 > b.1 { a } else { b };
            let slant_below = |o: &Stroke| match *o {
                Stroke::Segment(c, d) => c.0 != d.0 && c.1 != d.1 && (c == foot && d.1 > foot.1 || d == foot && c.1 > foot.1),
                Stroke::Ellipse(..) => false,
            };
            a.0 == b.0 && strokes.iter().any(slant_below)
        })
        .collect()
}

/// How many strokes cannot be seen in `picture`. A stroke shows by a pixel no other stroke painted;
/// a `carried` one (see [`carried`]) shows by any pixel. `shared` names the pairs where one painted stroke stands for both.
pub fn invisible(strokes: &[Bitmap], picture: &Bitmap, carried: &[bool], shared: impl Fn(usize, usize) -> bool) -> usize {
    (0..strokes.len())
        .filter(|&i| {
            !(0..picture.height()).any(|y| {
                let others = if carried[i] {
                    0
                } else {
                    (0..strokes.len()).filter(|&j| j != i && !shared(i, j)).fold(0, |a, j| a | strokes[j].rows[y])
                };
                strokes[i].rows[y] & !others & picture.rows[y] != 0
            })
        })
        .count()
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub bitmap: Bitmap,
    /// penalty per entry of [`TERMS`]
    pub terms: [f64; TERMS.len()],
    pub cost: f64,
    /// the pixels of `bitmap` each source stroke painted, in the order of the source
    pub strokes: Vec<Bitmap>,
    /// pairs of parallel strokes drawn over each other or read as one thick stroke (`side_by_side`)
    pub abutting: usize,
    /// source strokes without a pixel of their own, see [`invisible`]
    pub invisible: usize,
    /// source strokes drawn thinner than the pen, one bit each in the order of the source
    pub thinned: u64,
    /// human readable description of the line placement
    pub how: String,
    /// pixels at the top-left and bottom-left corners, for the paint style
    pub top_left: Vec<(usize, usize)>,
    pub bottom_left: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Paint,
    Drop,
    Thin,
    /// thinned although no other part is on this side
    ThinInner,
    Straddle,
}

struct Seg {
    a: (usize, usize),
    b: (usize, usize),
    ellipse: Option<usize>,
    /// which source stroke this belongs to
    stroke: usize,
}

/// A point as indexes into the distinct x and y coordinates.
type Vertex = (usize, usize);
/// (segment, tail end on a vertical stroke, foot on a horizontal one)
type Hook = (usize, Vertex, Vertex);

struct Skeleton {
    u: Vec<f64>,
    v: Vec<f64>,
    segs: Vec<Seg>,
    /// hooks: (segment, tail end vertex on a vertical, foot vertex on a horizontal)
    hooks: Vec<Hook>,
}

fn axis(values: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut v: Vec<f64> = values.collect();
    v.sort_by(f64::total_cmp);
    v.dedup();
    v
}

fn skeleton(shape: &Shape) -> Skeleton {
    let ends = |s: &Stroke| match *s {
        Stroke::Segment(a, b) | Stroke::Ellipse(a, b) => [a, b],
    };
    let xs = axis(shape.strokes.iter().flat_map(|s| ends(s).map(|p| p.0)));
    let ys = axis(shape.strokes.iter().flat_map(|s| ends(s).map(|p| p.1)));
    let norm = |list: &[f64]| -> Vec<f64> {
        let (lo, hi) = (list[0], list[list.len() - 1]);
        list.iter().map(|v| if hi > lo { (v - lo) / (hi - lo) } else { 0.5 }).collect()
    };
    let id = |p: (f64, f64)| (xs.iter().position(|x| *x == p.0).unwrap(), ys.iter().position(|y| *y == p.1).unwrap());
    let mut segs = Vec::new();
    for (i, stroke) in shape.strokes.iter().enumerate() {
        match *stroke {
            Stroke::Segment(a, b) => segs.push(Seg {
                a: id(a),
                b: id(b),
                ellipse: None,
                stroke: i,
            }),
            Stroke::Ellipse(a, b) => {
                let ((x0, y0), (x1, y1)) = (id(a), id(b));
                for (p, q) in [((x0, y0), (x1, y0)), ((x0, y1), (x1, y1)), ((x0, y0), (x0, y1)), ((x1, y0), (x1, y1))] {
                    segs.push(Seg {
                        a: p,
                        b: q,
                        ellipse: Some(i),
                        stroke: i,
                    });
                }
            }
        }
    }
    let mut hooks = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        if s.a.0 == s.b.0 || s.a.1 == s.b.1 {
            continue;
        }
        let on = |p: (usize, usize), vertical: bool| segs.iter().any(|o| (o.a == p || o.b == p) && if vertical { o.a.0 == o.b.0 } else { o.a.1 == o.b.1 });
        for (tail, foot) in [(s.a, s.b), (s.b, s.a)] {
            if on(tail, true) && on(foot, false) && ys[foot.1] > ys[tail.1] {
                hooks.push((i, tail, foot));
            }
        }
    }
    Skeleton {
        u: norm(&xs),
        v: norm(&ys),
        segs,
        hooks,
    }
}

/// Non-decreasing positions with the first at 0 and the last at `max`, each near its proportional place.
fn placements(u: &[f64], max: usize) -> Vec<Vec<usize>> {
    if u.len() == 1 {
        return vec![vec![max / 2]];
    }
    fn go(u: &[f64], max: usize, i: usize, prefix: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if i == u.len() - 1 {
            prefix.push(max);
            out.push(prefix.clone());
            prefix.pop();
            return;
        }
        let target = u[i] * max as f64;
        let lo = (target - 3.0).floor().max(*prefix.last().unwrap() as f64) as usize;
        let hi = ((target + 3.0).ceil() as usize).min(max);
        for p in lo..=hi {
            prefix.push(p);
            go(u, max, i + 1, prefix, out);
            prefix.pop();
        }
    }
    let mut out = Vec::new();
    go(u, max, 1, &mut vec![0], &mut out);
    out
}

fn proportion(u: &[f64], pos: &[f64], max: usize) -> f64 {
    if max == 0 {
        return u.iter().map(|u| u * u).sum::<f64>() / u.len() as f64;
    }
    u.iter().zip(pos).map(|(u, p)| (p / max as f64 - u).powi(2)).sum()
}

fn overlap(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// Whether two parallel strokes with these extents along their length, drawn with no blank between
/// them, look like one thick stroke: they run side by side for more than half of the longer one.
/// A short dash resting on a long bar still shows as a dash.
fn side_by_side(a: (f64, f64), b: (f64, f64)) -> bool {
    2.0 * (a.1.min(b.1) - a.0.max(b.0)) > (a.1 - a.0).max(b.1 - b.0)
}

/// Penalty for two parallel strokes whose pixel distance is `gap`.
fn crowding(gap: isize, pen: Pen, w: &Weights) -> (f64, f64) {
    if gap >= pen.gap as isize {
        (0.0, 0.0)
    } else if gap >= pen.min_gap as isize {
        (w.squeeze * (pen.gap as isize - gap) as f64, 0.0)
    } else {
        (0.0, w.merge * (pen.min_gap as isize - gap).min(2) as f64 + w.squeeze)
    }
}

fn line_pixels(a: (isize, isize), b: (isize, isize)) -> Vec<(isize, isize)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let n = dx.abs().max(dy.abs());
    if n == 0 {
        return vec![a];
    }
    (0..=n)
        .map(|i| (a.0 + (2 * dx * i + n).div_euclid(2 * n), a.1 + (2 * dy * i + n).div_euclid(2 * n)))
        .collect()
}

fn components(b: &Bitmap) -> usize {
    let mut seen = Bitmap::new(b.width, b.height());
    let mut count = 0;
    for y in 0..b.height() {
        for x in 0..b.width {
            if !b.get(x, y) || seen.get(x, y) {
                continue;
            }
            count += 1;
            let mut stack = vec![(x, y)];
            seen.set(x, y);
            while let Some((x, y)) = stack.pop() {
                for ny in y.saturating_sub(1)..(y + 2).min(b.height()) {
                    for nx in x.saturating_sub(1)..(x + 2).min(b.width) {
                        if b.get(nx, ny) && !seen.get(nx, ny) {
                            seen.set(nx, ny);
                            stack.push((nx, ny));
                        }
                    }
                }
            }
        }
    }
    count
}

/// Whether the grid point `p` lies on the stroke.
fn touches(p: (usize, usize), s: &Seg) -> bool {
    let between = |v: usize, a: usize, b: usize| v >= a.min(b) && v <= a.max(b);
    s.a == p || s.b == p || (s.a.0 == s.b.0 && p.0 == s.a.0 && between(p.1, s.a.1, s.b.1)) || (s.a.1 == s.b.1 && p.1 == s.a.1 && between(p.0, s.a.0, s.b.0))
}

fn source_components(sk: &Skeleton) -> usize {
    let mut group: Vec<usize> = (0..sk.segs.len()).collect();
    for i in 0..sk.segs.len() {
        for j in 0..sk.segs.len() {
            let (a, b) = (&sk.segs[i], &sk.segs[j]);
            if touches(a.a, b) || touches(a.b, b) || (a.ellipse.is_some() && a.ellipse == b.ellipse) {
                let (from, to) = (group[i], group[j]);
                group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
            }
        }
    }
    group.sort_unstable();
    group.dedup();
    group.len()
}

/// Number of blank regions that do not reach the edge of the bitmap.
pub fn holes(b: &Bitmap) -> usize {
    let mut seen = Bitmap::new(b.width, b.height());
    let mut count = 0;
    for y in 0..b.height() {
        for x in 0..b.width {
            if b.get(x, y) || seen.get(x, y) {
                continue;
            }
            let mut open = false;
            let mut stack = vec![(x, y)];
            seen.set(x, y);
            while let Some((x, y)) = stack.pop() {
                open |= x == 0 || y == 0 || x + 1 == b.width || y + 1 == b.height();
                let next = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
                for (nx, ny) in next {
                    if nx < b.width && ny < b.height() && !b.get(nx, ny) && !seen.get(nx, ny) {
                        seen.set(nx, ny);
                        stack.push((nx, ny));
                    }
                }
            }
            count += usize::from(!open);
        }
    }
    count
}

/// Enclosed blanks of the source itself, drawn with room between all coordinates.
fn source_holes(sk: &Skeleton) -> usize {
    let at = |p: Vertex| (2 * p.0 as isize, 2 * p.1 as isize);
    let mut b = Bitmap::new(2 * sk.u.len() - 1, 2 * sk.v.len() - 1);
    for s in &sk.segs {
        for (x, y) in line_pixels(at(s.a), at(s.b)) {
            b.set(x as usize, y as usize);
        }
    }
    holes(&b)
}

/// Pairs of diagonals that leave one vertex downwards to opposite sides, as their lower ends.
fn forks(sk: &Skeleton) -> Vec<(Vertex, Vertex)> {
    let diagonals: Vec<&Seg> = sk.segs.iter().filter(|s| s.a.0 != s.b.0 && s.a.1 != s.b.1).collect();
    let mut out = Vec::new();
    for a in &diagonals {
        for b in &diagonals {
            for (top, left) in [(a.a, a.b), (a.b, a.a)] {
                for (other, right) in [(b.a, b.b), (b.b, b.a)] {
                    if top == other && left.0 < top.0 && right.0 > top.0 && left.1 > top.1 && right.1 > top.1 {
                        out.push((left, right));
                    }
                }
            }
        }
    }
    out
}

/// All distinct bitmaps for `shape` in a `width`x`height` box, best first, at most `keep`.
/// An empty result means a stroke does not fit the box at all.
pub fn render(shape: &Shape, width: usize, height: usize, pen: Pen, neighbor: Neighbor, weights: &Weights, keep: usize) -> Vec<Candidate> {
    degrade(shape, width, height, pen, neighbor, weights, keep, false)
}

/// Like [`render`], for one half of a consonant pair: whether the pair is a blot (see [`blotted`])
/// is judged on the two halves together.
pub fn render_half(shape: &Shape, width: usize, height: usize, pen: Pen, neighbor: Neighbor, weights: &Weights, keep: usize) -> Vec<Candidate> {
    degrade(shape, width, height, pen, neighbor, weights, keep, true)
}

#[allow(clippy::too_many_arguments)]
fn degrade(shape: &Shape, width: usize, height: usize, pen: Pen, neighbor: Neighbor, weights: &Weights, keep: usize, half: bool) -> Vec<Candidate> {
    // a pen of one pixel has no room to keep every stroke: there an unseen one is only counted,
    // since buying it back makes syllables look alike
    let mut found = render_with(shape, width, height, pen, pen, neighbor, weights, keep, half);
    let upright = shape.strokes.iter().any(|s| match s {
        Stroke::Segment(a, b) => a.0 == b.0,
        Stroke::Ellipse(..) => true,
    });
    // the whole part with a thinner pen: (pen, penalty, note)
    let mut lighter = Vec::new();
    if pen.tx > 1 && upright {
        lighter.push((Pen { tx: 1, ..pen }, weights.thin_vertical, " 세로획:얇게"));
    }
    if pen.ty > 1 {
        // slanted strokes can only be flattened this way
        lighter.push((Pen { ty: 1, ..pen }, weights.thin_flat, " 가로 두께 전부 1px"));
    }
    for (thin, penalty, note) in lighter {
        // the whole part is thinned: its last resort penalty is replaced, not added to
        for mut c in render_with(shape, width, height, thin, pen, neighbor, weights, keep, half) {
            let before = c.terms[LAST_RESORT];
            c.terms[THIN] += penalty;
            // a thinner upright pen leaves level strokes as they are, a thinner level pen uprights
            for (i, s) in shape.strokes.iter().enumerate() {
                let narrower = match *s {
                    Stroke::Segment(a, b) if thin.tx < pen.tx => a.1 != b.1,
                    Stroke::Segment(a, b) => a.0 != b.0,
                    Stroke::Ellipse(..) => true,
                };
                c.thinned |= u64::from(narrower) << i;
            }
            c.terms[LAST_RESORT] = last_resort(&c.terms, shape.strokes.len(), pen, c.abutting, c.invisible, weights);
            c.cost += penalty + c.terms[LAST_RESORT] - before;
            c.how.push_str(note);
            match found.iter().position(|f| f.bitmap == c.bitmap) {
                Some(i) if found[i].cost <= c.cost => {}
                existing => {
                    if let Some(i) = existing {
                        found.remove(i);
                    }
                    found.insert(found.partition_point(|f| f.cost <= c.cost), c);
                }
            }
        }
    }
    found.truncate(keep);
    found
}

/// `demand` is the variant's pen, not the one drawing: a thick variant's parts keep its demands
/// when tried with a thinner pen.
#[allow(clippy::too_many_arguments)]
fn render_with(shape: &Shape, width: usize, height: usize, pen: Pen, demand: Pen, neighbor: Neighbor, weights: &Weights, keep: usize, half: bool) -> Vec<Candidate> {
    let sk = skeleton(shape);
    let every_stroke = thick(demand);
    // a blank smaller than one dot of the pen is no inside the eye finds
    let dot = demand.tx * demand.ty;
    // how far a crowded bar may be cut back: a pixel, or far enough to open an inside
    let cuts = if every_stroke { vec![0, 1, dot] } else { vec![0, 1] };
    if width < pen.tx || height < pen.ty {
        return Vec::new();
    }
    let (mx, my) = (width - pen.tx, height - pen.ty);
    let w = weights;
    let sources = source_components(&sk);
    let enclosed = source_holes(&sk);
    let forks = forks(&sk);
    let carried = carried(&shape.strokes);
    let heads = slant_heads(&shape.strokes);

    let horizontal: Vec<&Seg> = sk.segs.iter().filter(|s| s.a.1 == s.b.1).collect();
    let vertical: Vec<&Seg> = sk.segs.iter().filter(|s| s.a.0 == s.b.0).collect();
    let xr = |s: &Seg| (s.a.0.min(s.b.0), s.a.0.max(s.b.0));
    let yr = |s: &Seg| (s.a.1.min(s.b.1), s.a.1.max(s.b.1));
    let mut lines: Vec<usize> = horizontal.iter().map(|s| s.a.1).collect();
    lines.sort_unstable();
    lines.dedup();

    // x positions are chosen first: they only interact through vertical stroke spacing
    let mut xs: Vec<(f64, f64, f64, Vec<usize>, usize)> = placements(&sk.u, mx)
        .into_iter()
        .map(|pos| {
            let prop = w.proportion * proportion(&sk.u, &pos.iter().map(|&p| p as f64).collect::<Vec<_>>(), mx);
            // a mirrored source must stay mirrored
            let n = pos.len();
            let lopsided: usize = (0..n / 2)
                .filter(|&i| (sk.u[i] + sk.u[n - 1 - i] - 1.0).abs() < 1e-9)
                .map(|i| (pos[i] + pos[n - 1 - i]).abs_diff(mx))
                .sum();
            let prop = prop + w.symmetry * lopsided as f64;
            let (mut squeeze, mut merge) = (0.0, 0.0);
            let mut abutting = 0;
            for (i, a) in vertical.iter().enumerate() {
                for b in &vertical[i + 1..] {
                    let (l, r) = if a.a.0 < b.a.0 { (a, b) } else { (b, a) };
                    if l.a.0 != r.a.0 && overlap(yr(l), yr(r)) {
                        let gap = pos[r.a.0] as isize - (pos[l.a.0] + pen.tx) as isize;
                        let along = |s: &Seg| (sk.v[yr(s).0], sk.v[yr(s).1]);
                        abutting += usize::from(gap < 0 || gap == 0 && side_by_side(along(l), along(r)));
                        let (s, m) = crowding(gap, pen, w);
                        squeeze += s;
                        merge += m;
                    }
                }
            }
            (prop, squeeze, merge, pos, abutting)
        })
        .collect();
    xs.sort_by(|a, b| (a.0 + a.1 + a.2).total_cmp(&(b.0 + b.1 + b.2)).then_with(|| a.3.cmp(&b.3)));
    // The two best. A lone stem among bars may lean to either side equally well, so keep all that
    // tie with the second; for other shapes more placements only crowd out different pictures.
    let lone_stem = vertical.len() == 1 && horizontal.len() + 1 == sk.segs.len();
    match xs.get(1).map(|x| x.0 + x.1 + x.2) {
        Some(second) if lone_stem => xs.retain(|x| x.0 + x.1 + x.2 <= second + 1e-9),
        _ => xs.truncate(2),
    }

    // options per horizontal line
    let options: Vec<Vec<Line>> = lines
        .iter()
        .map(|&y| {
            let mut list = vec![Line::Paint];
            let segs: Vec<&&Seg> = horizontal.iter().filter(|s| s.a.1 == y).collect();
            let ring = segs.iter().any(|s| s.ellipse.is_some());
            let sacrificial = lines.len() > 1
                && match neighbor {
                    Neighbor::Below => y == *lines.last().unwrap() && y == sk.v.len() - 1,
                    Neighbor::Above => y == lines[0] && y == 0,
                    Neighbor::None => false,
                };
            if sacrificial && !ring {
                list.push(Line::Drop);
            }
            if pen.ty > 1 {
                list.push(if sacrificial { Line::Thin } else { Line::ThinInner });
            }
            if !ring && segs.len() == 1 && y != 0 && y != sk.v.len() - 1 {
                let dir = |x: usize| {
                    let p = (x, y);
                    let up = vertical.iter().any(|v| (v.a == p || v.b == p) && yr(v).0 < y);
                    let down = vertical.iter().any(|v| (v.a == p || v.b == p) && yr(v).1 > y);
                    (up, down)
                };
                let (l, r) = xr(segs[0]);
                if (dir(l), dir(r)) == ((false, true), (true, false)) {
                    list.push(Line::Straddle);
                }
            }
            list
        })
        .collect();
    let mut choices: Vec<Vec<Line>> = vec![Vec::new()];
    for list in &options {
        choices = choices.iter().flat_map(|c| list.iter().map(move |o| [c.as_slice(), &[*o]].concat())).collect();
    }

    let mut found: Vec<(Candidate, Vec<usize>)> = Vec::new();
    let mut strokes = vec![Bitmap::new(width, height); shape.strokes.len()];
    let ys = placements(&sk.v, my);
    for (xprop, xsqueeze, xmerge, x, xabutting) in &xs {
        for y in &ys {
            for choice in &choices {
                for &cut in &cuts {
                    let mut terms = [0.0; TERMS.len()];
                    // a straddled bar sits halfway between its two rows
                    let centre = |i: usize| {
                        y[i] as f64
                            + if lines.iter().zip(choice).any(|(&l, &c)| l == i && c == Line::Straddle) {
                                pen.ty as f64 - 0.5
                            } else {
                                0.0
                            }
                    };
                    terms[PROPORTION] = xprop + w.proportion * proportion(&sk.v, &(0..y.len()).map(centre).collect::<Vec<_>>(), my);
                    terms[SQUEEZE] = *xsqueeze;
                    terms[MERGE] = *xmerge;
                    let kind = |line: usize| lines.iter().position(|l| *l == line).map_or(Line::Paint, |i| choice[i]);
                    // top pixel row and thickness of a horizontal line at one of its ends
                    let row = |p: (usize, usize)| -> (usize, usize) {
                        let base = y[p.1];
                        match kind(p.1) {
                            Line::Paint => (base, pen.ty),
                            Line::Drop => (base, pen.ty),
                            // the bottom line stays on the bottom edge
                            Line::Thin | Line::ThinInner if lines.len() > 1 && lines.last() == Some(&p.1) => (base + pen.ty - 1, 1),
                            Line::Thin | Line::ThinInner => (base, 1),
                            Line::Straddle => {
                                let right = horizontal.iter().any(|s| s.a.1 == p.1 && xr(s).1 == p.0);
                                (base + pen.ty - 1 + usize::from(!right), 1)
                            }
                        }
                    };
                    if lines.iter().any(|&l| kind(l) == Line::Straddle && y[l] + pen.ty >= height) {
                        continue;
                    }
                    for c in choice {
                        match c {
                            Line::Paint => {}
                            Line::Drop => terms[DROP] += w.drop,
                            Line::Thin => terms[THIN] += w.thin,
                            Line::ThinInner => terms[THIN] += w.thin + w.thin_inner,
                            Line::Straddle => terms[STRADDLE] += w.straddle,
                        }
                    }

                    // spacing of horizontal strokes, using the rows actually painted
                    let mut tight = Vec::new();
                    let mut abutting = *xabutting;
                    for (i, a) in horizontal.iter().enumerate() {
                        for b in &horizontal[i + 1..] {
                            let (t, u) = if a.a.1 < b.a.1 { (a, b) } else { (b, a) };
                            if t.a.1 == u.a.1 || !overlap(xr(t), xr(u)) || kind(t.a.1) == Line::Drop || kind(u.a.1) == Line::Drop {
                                continue;
                            }
                            let along = |s: &Seg| (sk.u[xr(s).0], sk.u[xr(s).1]);
                            let one_stroke = side_by_side(along(t), along(u));
                            let straddled = kind(t.a.1) == Line::Straddle || kind(u.a.1) == Line::Straddle;
                            let upper_end = (row(t.a).0 + row(t.a).1).max(row(t.b).0 + row(t.b).1);
                            let lower_start = row(u.a).0.min(row(u.b).0);
                            let gap = lower_start as isize - upper_end as isize;
                            let (s, m) = crowding(gap, pen, w);
                            if straddled {
                                // the two halves already separate the strokes visually
                                if gap < 0 {
                                    abutting += 1;
                                    terms[MERGE] += m;
                                }
                            } else {
                                abutting += usize::from(gap < 0 || gap == 0 && one_stroke);
                                terms[SQUEEZE] += s;
                                terms[MERGE] += m;
                                if s + m > 0.0 {
                                    tight.push((t.a.1, u.a.1, s));
                                }
                            }
                        }
                    }

                    // shortening the free end of a crowded middle bar
                    let mut short = Vec::new();
                    if cut > 0 {
                        for (si, s) in horizontal.iter().enumerate() {
                            let line = s.a.1;
                            if s.ellipse.is_some() || line == lines[0] || line == *lines.last().unwrap() || !tight.iter().any(|t| t.0 == line || t.1 == line) {
                                continue;
                            }
                            let (l, r) = xr(s);
                            let free = |x: usize| !sk.segs.iter().any(|o| !std::ptr::eq(o, *s) && touches((x, line), o));
                            if free(l) != free(r) {
                                short.push((si, free(r)));
                                for t in tight.iter().filter(|t| t.0 == line || t.1 == line) {
                                    terms[SQUEEZE] -= t.2 * w.relief;
                                }
                                terms[SHORTEN] += w.shorten * cut as f64;
                            }
                        }
                        if short.is_empty() {
                            continue;
                        }
                    }

                    strokes.iter_mut().for_each(|m| m.rows.fill(0));
                    let mut bars = Bitmap::new(width, height);
                    // bars of strokes that are not part of a ring: rounding a ring leaves them whole
                    let mut straight = Bitmap::new(width, height);
                    let mut skip: Vec<usize> = Vec::new();
                    // (tail vertex, its row): the tail of a hook runs at 45 degrees
                    let mut tails: Vec<((usize, usize), usize)> = Vec::new();
                    for &(seg, tail, foot) in &sk.hooks {
                        let run = x[tail.0].abs_diff(x[foot.0]);
                        let fy = row(foot).0;
                        // a thick tail needs some upright left above it, or the hook reads as another bar
                        let upright = if pen.ty > 1 { pen.ty } else { 0 };
                        if fy > run + upright {
                            tails.push((tail, fy - run));
                        } else {
                            // too short for a tail: straighten it
                            tails.push((tail, fy));
                            skip.push(seg);
                            skip.extend(sk.segs.iter().enumerate().filter(|(_, o)| o.a.1 == o.b.1 && (o.a == foot || o.b == foot)).map(|(i, _)| i));
                        }
                    }
                    let at = |p: (usize, usize)| tails.iter().find(|t| t.0 == p).map_or_else(|| row(p), |t| (t.1, pen.ty));
                    let stamp = |bm: &mut Bitmap, px: isize, py: isize, sw: usize, sh: usize| {
                        for dy in 0..sh {
                            for dx in 0..sw {
                                if px >= 0 && py >= 0 {
                                    bm.set(px as usize + dx, py as usize + dy);
                                }
                            }
                        }
                    };
                    let mut hi = 0;
                    for (i, s) in sk.segs.iter().enumerate() {
                        let is_bar = s.a.1 == s.b.1;
                        let this_bar = hi;
                        if is_bar {
                            hi += 1;
                        }
                        if skip.contains(&i) || (is_bar && kind(s.a.1) == Line::Drop) {
                            continue;
                        }
                        if is_bar {
                            let (l, r) = if s.a.0 < s.b.0 { (s.a, s.b) } else { (s.b, s.a) };
                            let (mut x0, mut x1) = (x[l.0], x[r.0] + pen.tx);
                            for &(si, right) in &short {
                                if si == this_bar {
                                    let by = cut.min((x1 - x0).saturating_sub(pen.tx));
                                    if right {
                                        x1 -= by
                                    } else {
                                        x0 += by
                                    }
                                }
                            }
                            let (ry, t) = row(l);
                            if kind(l.1) == Line::Straddle {
                                let n = x1 - x0;
                                let (low, high) = (row(l).0, row(r).0);
                                stamp(&mut strokes[s.stroke], x0 as isize, low as isize, n / 2 + 1, 1);
                                stamp(&mut strokes[s.stroke], (x1 - n / 2) as isize, high as isize, n / 2, 1);
                            } else {
                                stamp(&mut strokes[s.stroke], x0 as isize, ry as isize, x1 - x0, t);
                                stamp(&mut bars, x0 as isize, ry as isize, x1 - x0, t);
                                if s.ellipse.is_none() {
                                    stamp(&mut straight, x0 as isize, ry as isize, x1 - x0, t);
                                }
                            }
                        } else if s.a.0 == s.b.0 {
                            let (top, bottom) = if s.a.1 < s.b.1 { (s.a, s.b) } else { (s.b, s.a) };
                            let (y0, y1) = (at(top).0, at(bottom).0 + at(bottom).1);
                            stamp(&mut strokes[s.stroke], x[top.0] as isize, y0 as isize, pen.tx, y1.saturating_sub(y0).max(1));
                        } else {
                            let (from, to) = ((x[s.a.0] as isize, at(s.a).0 as isize), (x[s.b.0] as isize, at(s.b).0 as isize));
                            for (px, py) in line_pixels(from, to) {
                                stamp(&mut strokes[s.stroke], px, py, pen.tx, pen.ty);
                            }
                        }
                    }

                    let mut bitmap = Bitmap::new(width, height);
                    for mask in &strokes {
                        bitmap.blit(mask, 0, 0);
                    }

                    // ellipses lose their corners once there is an inside to keep
                    let mut top_left = Vec::new();
                    let mut bottom_left = Vec::new();
                    for s in &sk.segs {
                        if s.a.1 != s.b.1 || matches!(kind(s.a.1), Line::Drop | Line::Straddle) {
                            continue;
                        }
                        let l = if s.a.0 < s.b.0 { s.a } else { s.b };
                        let touching = |down: bool| {
                            sk.segs
                                .iter()
                                .any(|o| o.a.0 == o.b.0 && (o.a == l || o.b == l) && if down { yr(o).1 > l.1 } else { yr(o).0 < l.1 })
                        };
                        if s.ellipse.is_none() {
                            if touching(true) && !touching(false) {
                                top_left.push((x[l.0], row(l).0));
                            }
                            if touching(false) && !touching(true) {
                                bottom_left.push((x[l.0], row(l).0 + row(l).1 - 1));
                            }
                        }
                    }
                    for (i, stroke) in shape.strokes.iter().enumerate() {
                        if !matches!(stroke, Stroke::Ellipse(..)) {
                            continue;
                        }
                        let own: Vec<&Seg> = sk.segs.iter().filter(|s| s.ellipse == Some(i)).collect();
                        let (x0, x1) = (x[own[2].a.0], x[own[3].a.0] + pen.tx);
                        let ((y0, top), (low, bottom)) = (row(own[0].a), row(own[1].a));
                        let y1 = low + bottom;
                        if x1 - x0 > 2 * pen.tx && y1 > y0 + top + bottom {
                            for (thick, up) in [(top, false), (bottom, true)] {
                                for dy in 0..thick {
                                    for dx in 0..pen.tx {
                                        let cy = if up { y1 - 1 - dy } else { y0 + dy };
                                        // a two by two corner loses three pixels; the fourth still joins the
                                        // sides, and a single one missing would read as a box (ㅁ)
                                        if pen.tx == 1 || thick == 1 || dx + dy < 2 {
                                            for cx in [x0 + dx, x1 - 1 - dx].into_iter().filter(|&cx| !straight.get(cx, cy)) {
                                                bitmap.clear(cx, cy);
                                                bars.clear(cx, cy);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // rounding took pixels from the rings
                    for mask in &mut strokes {
                        mask.rows.iter_mut().zip(&bitmap.rows).for_each(|(m, b)| *m &= b);
                    }

                    // (ears of the source, ears painted over)
                    let mut ears = (0, 0);
                    for v in &vertical {
                        if v.ellipse.is_some() {
                            continue;
                        }
                        let (top, bottom) = if v.a.1 < v.b.1 { (v.a, v.b) } else { (v.b, v.a) };
                        let (y0, y1) = (at(top).0, (at(bottom).0 + at(bottom).1).min(height));
                        let col = x[top.0];
                        let covered = |py: usize| (col..col + pen.tx).all(|px| bars.get(px, py));
                        // an end that sticks out past the bars is part of the letter (the ears of ㅂ)
                        let stub =
                            |end: (usize, usize), py: usize| !horizontal.iter().any(|h| touches(end, h)) && horizontal.iter().any(|h| touches((end.0, h.a.1), v)) && covered(py);
                        if !horizontal.iter().any(|h| touches(top, h)) && horizontal.iter().any(|h| touches((top.0, h.a.1), v)) {
                            ears.0 += 1;
                            ears.1 += usize::from(covered(y0));
                        }
                        // where every stroke must show, the upright head of a slant shows with the slant
                        if !(every_stroke && heads[v.stroke]) && ((y0..y1).all(covered) || y1 > y0 && (stub(top, y0) || stub(bottom, y1 - 1))) {
                            terms[HIDDEN] += w.hidden;
                        }
                    }
                    // a short bar swallowed by a longer one is gone
                    for a in &horizontal {
                        let swallowed = horizontal.iter().any(|b| {
                            let inside = xr(b).0 <= xr(a).0 && xr(a).1 <= xr(b).1 && xr(a) != xr(b);
                            a.a.1 != b.a.1 && inside && row(a.a).0 == row(b.a).0 && kind(a.a.1) != Line::Drop && kind(b.a.1) != Line::Drop
                        });
                        if a.ellipse.is_none() && swallowed {
                            terms[HIDDEN] += w.hidden;
                        }
                    }
                    let both = !horizontal.is_empty() && !vertical.is_empty() || lines.len() > 1;
                    let ink = bitmap.rows.iter().fold(0, |a, r| a | r);
                    let filled: Vec<u32> = bitmap.rows.iter().copied().filter(|r| *r != 0).collect();
                    if both && ink != 0 && filled.iter().all(|r| *r == ink) && (ink >> ink.trailing_zeros()).wrapping_add(1).is_power_of_two() {
                        terms[BLOT] += w.blot;
                    }
                    let parts = components(&bitmap);
                    if parts > sources {
                        terms[BROKEN] += w.broken;
                    }
                    // the dash of ㅊ lying on its bar reads as ㅈ
                    terms[FUSED] = w.fused * sources.saturating_sub(parts) as f64;

                    let closed = forks
                        .iter()
                        .filter(|(l, r)| {
                            let bottom = (at(*l).0 + at(*l).1).max(at(*r).0 + at(*r).1).min(height) - 1;
                            // the arms must stand apart over the height of one stroke
                            (0..pen.ty).any(|up| bottom < up || !(x[l.0] + pen.tx..x[r.0]).any(|px| !bitmap.get(px, bottom - up)))
                        })
                        .count();
                    // without its ears a ㅂ is a ㅁ, however open the box stays
                    let shut = enclosed > 0 && ears.0 > 0 && ears.0 == ears.1;
                    let lost = enclosed.saturating_sub(holes(&bitmap)) + closed + usize::from(shut);
                    terms[COUNTER] = w.counter * lost as f64;

                    let mut invisible = invisible(&strokes, &bitmap, &carried, |_, _| false);
                    if !half {
                        let ink: u32 = bitmap.rows.iter().map(|r| r.count_ones()).sum();
                        invisible = invisible.max(blotted(shape.strokes.len(), width * height - ink as usize, demand));
                    }
                    // a line left out on purpose has already paid as a drop
                    let dropped: usize = choice
                        .iter()
                        .zip(&lines)
                        .filter(|(c, _)| **c == Line::Drop)
                        .map(|(_, &l)| {
                            let mut owners: Vec<usize> = horizontal.iter().filter(|s| s.a.1 == l).map(|s| s.stroke).collect();
                            owners.dedup();
                            owners.len()
                        })
                        .sum();
                    if every_stroke {
                        terms[LOST] = w.drop * invisible.saturating_sub(dropped) as f64;
                    }

                    if thick(pen) {
                        let thinned = choice.iter().filter(|c| matches!(c, Line::Thin | Line::ThinInner)).count();
                        terms[LAST_RESORT] = last_resort(&terms, thinned, pen, abutting, invisible, w);
                    }
                    let thin_strokes = (choice.iter().zip(&lines))
                        .filter(|(c, _)| matches!(c, Line::Thin | Line::ThinInner))
                        .flat_map(|(_, &l)| horizontal.iter().filter(move |s| s.a.1 == l).map(|s| s.stroke))
                        .fold(0u64, |mask, stroke| mask | 1 << stroke);
                    let cost = terms.iter().sum::<f64>();
                    let worst = found.len() >= keep && cost >= found.last().map_or(f64::MAX, |f| f.0.cost);
                    let existing = found.iter().position(|f| f.0.bitmap == bitmap);
                    if existing.map_or(worst, |i| found[i].0.cost <= cost) {
                        continue;
                    }
                    if let Some(i) = existing {
                        found.remove(i);
                    }
                    let how = describe(x, y, &lines, choice, !short.is_empty());
                    let at = found.partition_point(|f| f.0.cost <= cost);
                    found.insert(
                        at,
                        (
                            Candidate {
                                bitmap,
                                terms,
                                cost,
                                strokes: strokes.clone(),
                                invisible,
                                thinned: thin_strokes,
                                abutting,
                                how,
                                top_left,
                                bottom_left,
                            },
                            y.clone(),
                        ),
                    );
                    found.truncate(keep);
                }
            }
        }
    }
    found.into_iter().map(|f| f.0).collect()
}

fn describe(x: &[usize], y: &[usize], lines: &[usize], choice: &[Line], shortened: bool) -> String {
    let mut out = format!("x={x:?} y={y:?}");
    for (line, c) in lines.iter().zip(choice) {
        let name = match c {
            Line::Paint => continue,
            Line::Drop => "버림",
            Line::Thin | Line::ThinInner => "얇게",
            Line::Straddle => "걸침",
        };
        out.push_str(&format!(" 가로줄{line}:{name}"));
    }
    if shortened {
        out.push_str(" 끝줄임");
    }
    out
}
