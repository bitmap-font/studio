//! Shrinks the shapes of one emoji to a picture size.
//!
//! The drawing goes onto a lattice with an odd side, so it has a true middle: the picture itself at
//! 7, and 13 lines at 14, whose middle row and column are then doubled. Lines are one lattice line
//! wide. Every distinct coordinate of the drawing gets one lattice line, shared by edges and lines
//! alike, and coordinates at the same distance from opposite sides of the canvas get mirrored lines:
//! a drawing whose written points mirror each other stays mirrored.

use std::collections::{BTreeMap, BTreeSet};

use crate::engine::Bitmap;
use crate::source::Point;

#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    /// runs of straight lines; filled, each run is closed and they cut each other out (even-odd)
    Path(Vec<Vec<Point>>),
    /// by the corners of its bounding box
    Ellipse(Point, Point),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub colour: [u8; 3],
    /// the inside and the outline, or the outline alone
    pub fill: bool,
    pub geometry: Geometry,
    pub line: usize,
}

/// Picture pixels, top row first; `None` is transparent.
pub type Pixels = Vec<Option<[u8; 3]>>;

/// What two coordinates of one side cost for sharing a lattice line, in squared lattice steps.
const MERGE: f64 = 0.1;

/// Coordinates are compared in thousandths, so that `cx - rx` meets a written number.
fn key(v: f64) -> i64 {
    (v * 1000.0).round() as i64
}

/// The lattice line of each coordinate along one axis of length `extent`: in order, near its
/// proportional place, and apart from the others where that costs less than [`MERGE`].
fn place(coordinates: &BTreeSet<i64>, extent: i64, side: usize) -> BTreeMap<i64, usize> {
    let half = (side - 1) / 2;
    // distance from the nearer side of the canvas, with the sides that use it
    let mut distances: BTreeMap<i64, u8> = BTreeMap::new();
    for &v in coordinates {
        *distances.entry(v.min(extent - v)).or_default() |= match (2 * v).cmp(&extent) {
            std::cmp::Ordering::Less => 1,
            std::cmp::Ordering::Greater => 2,
            std::cmp::Ordering::Equal => 3,
        };
    }
    // (line, sides already on it) to (cost, lines so far)
    let mut best: BTreeMap<(usize, u8), (f64, Vec<usize>)> = BTreeMap::new();
    for (i, (&d, &sides)) in distances.iter().enumerate() {
        let middle = 2 * d == extent;
        let ideal = d as f64 * (side - 1) as f64 / extent as f64;
        let mut next: BTreeMap<(usize, u8), (f64, Vec<usize>)> = BTreeMap::new();
        let start = [((0, 0), (0.0, Vec::new()))];
        let from: Vec<_> = if i == 0 { start.into_iter().collect() } else { best.into_iter().collect() };
        for ((last, used), (cost, lines)) in from {
            for line in if middle { half } else { last }..=half {
                let shared = if i > 0 && line == last { used } else { 0 };
                let mut merges = (shared & sides).count_ones();
                // on the middle line a coordinate meets its own mirror image
                if line == half && !middle && sides == 3 {
                    merges += 1;
                }
                let cost = cost + (line as f64 - ideal).powi(2) + MERGE * f64::from(merges);
                let state = (line, shared | sides);
                if next.get(&state).is_none_or(|n| cost < n.0) {
                    let mut lines = lines.clone();
                    lines.push(line);
                    next.insert(state, (cost, lines));
                }
            }
        }
        best = next;
    }
    let lines = best.into_values().min_by(|a, b| a.0.total_cmp(&b.0)).map_or_else(Vec::new, |b| b.1);
    let by_distance: BTreeMap<i64, usize> = distances.keys().copied().zip(lines).collect();
    coordinates
        .iter()
        .map(|&v| {
            let line = by_distance[&v.min(extent - v)];
            (v, if 2 * v > extent { side - 1 - line } else { line })
        })
        .collect()
}

type Cell = (i64, i64);

/// The lattice points of a line. Halfway between two it takes the one nearer the middle, which
/// mirrors with the line.
fn segment(a: Cell, b: Cell, middle: i64, out: &mut BTreeSet<Cell>) {
    let steep = (b.1 - a.1).abs() > (b.0 - a.0).abs();
    let turn = |p: Cell| if steep { (p.1, p.0) } else { p };
    let (a, b) = (turn(a), turn(b));
    let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let run = b.0 - a.0;
    for x in a.0..=b.0 {
        let y = if run == 0 {
            a.1
        } else {
            let num = a.1 * run + (x - a.0) * (b.1 - a.1);
            let (low, rest) = (num.div_euclid(run), num.rem_euclid(run));
            low + i64::from(2 * rest > run || 2 * rest == run && low < middle)
        };
        out.insert(turn((x, y)));
    }
}

/// Even-odd over all runs together; points on an edge are left to the outline.
fn encloses(runs: &[Vec<Cell>], p: Cell) -> bool {
    let mut inside = false;
    for run in runs {
        for (i, &a) in run.iter().enumerate() {
            let b = run[(i + 1) % run.len()];
            if (a.1 <= p.1) != (b.1 <= p.1) {
                let right = (a.0 - p.0) * (b.1 - a.1) + (p.1 - a.1) * (b.0 - a.0);
                inside ^= (right > 0) == (b.1 > a.1) && right != 0;
            }
        }
    }
    inside
}

fn neighbours((x, y): Cell) -> [Cell; 4] {
    [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
}

/// A point and the eight around it: a concave corner touches the outside only diagonally.
fn around((x, y): Cell) -> impl Iterator<Item = Cell> {
    (y - 1..=y + 1).flat_map(move |y| (x - 1..=x + 1).map(move |x| (x, y)))
}

/// The lattice points of a shape's outline, or its line; with `inside`, of its inside too.
fn cells(shape: &Shape, at: &impl Fn(Point) -> Cell, side: usize, inside: bool) -> BTreeSet<Cell> {
    let middle = (side as i64 - 1) / 2;
    let mut out = BTreeSet::new();
    match &shape.geometry {
        Geometry::Path(runs) => {
            let runs: Vec<Vec<Cell>> = runs.iter().map(|r| r.iter().map(|&p| at(p)).collect()).collect();
            for run in &runs {
                run.windows(2).for_each(|w| segment(w[0], w[1], middle, &mut out));
                if shape.fill {
                    segment(run[run.len() - 1], run[0], middle, &mut out);
                }
            }
            if inside {
                let all = (0..side as i64).flat_map(|y| (0..side as i64).map(move |x| (x, y)));
                out.extend(all.filter(|&p| encloses(&runs, p)));
            }
        }
        &Geometry::Ellipse(a, b) => {
            let ((x0, y0), (x1, y1)) = (at(a), at(b));
            let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
            let within = |(x, y): Cell| {
                if !(x0..=x1).contains(&x) || !(y0..=y1).contains(&y) {
                    return false;
                }
                let (dx, dy) = (2 * x - x0 - x1, 2 * y - y0 - y1);
                // the middle of each side is always reached, so that edges line up with other shapes
                let tip = (x == x0 || x == x1) && dy.abs() <= 1 || (y == y0 || y == y1) && dx.abs() <= 1;
                tip || dx * dx * h * h + dy * dy * w * w <= w * w * h * h
            };
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let edge = neighbours((x, y)).into_iter().any(|p| !within(p));
                    if within((x, y)) && (inside || edge) {
                        out.insert((x, y));
                    }
                }
            }
        }
    }
    out
}

/// The lattice the shapes of one drawing share, and how it covers the picture.
struct Lattice {
    size: usize,
    side: usize,
    xs: BTreeMap<i64, usize>,
    ys: BTreeMap<i64, usize>,
}

impl Lattice {
    fn new(canvas: Point, shapes: &[Shape], size: usize) -> Lattice {
        // an even picture has no middle line: draw one short and double the middle row and column
        let side = size - (1 - size % 2);
        let points: Vec<Point> = shapes.iter().flat_map(|s| corners(&s.geometry)).collect();
        let xs = place(&points.iter().map(|p| key(p.0)).collect(), key(canvas.0), side);
        let ys = place(&points.iter().map(|p| key(p.1)).collect(), key(canvas.1), side);
        Lattice { size, side, xs, ys }
    }

    fn cells(&self, shape: &Shape, inside: bool) -> BTreeSet<Cell> {
        let at = |p: Point| (self.xs[&key(p.0)] as i64, self.ys[&key(p.1)] as i64);
        cells(shape, &at, self.side, inside)
    }

    /// The picture pixels, row by row, that lattice points stand for.
    fn mask(&self, cells: &BTreeSet<Cell>) -> Vec<bool> {
        let (middle, extra) = ((self.side - 1) / 2, self.size - self.side);
        let pixels_of = |line: usize| match line.cmp(&middle) {
            std::cmp::Ordering::Less => line..=line,
            std::cmp::Ordering::Equal => line..=line + extra,
            std::cmp::Ordering::Greater => line + extra..=line + extra,
        };
        let mut mask = vec![false; self.size * self.size];
        for &(x, y) in cells {
            for row in pixels_of(y as usize) {
                for column in pixels_of(x as usize) {
                    mask[row * self.size + column] = true;
                }
            }
        }
        mask
    }
}

/// Paints the masks in order, without those at `skip`.
fn paint(shapes: &[Shape], masks: &[Vec<bool>], length: usize, skip: &[usize]) -> Pixels {
    let mut pixels = vec![None; length];
    for (i, (shape, mask)) in shapes.iter().zip(masks).enumerate() {
        if !skip.contains(&i) {
            pixels.iter_mut().zip(mask).filter(|p| *p.1).for_each(|p| *p.0 = Some(shape.colour));
        }
    }
    pixels
}

/// The points a geometry is written with: path points, or the corners of an ellipse's box.
fn corners(geometry: &Geometry) -> Vec<Point> {
    match geometry {
        Geometry::Path(runs) => runs.concat(),
        &Geometry::Ellipse(a, b) => vec![a, b],
    }
}

/// Least and greatest coordinates.
fn bounds(geometry: &Geometry) -> (Point, Point) {
    let start = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    corners(geometry)
        .into_iter()
        .fold(start, |(low, high), p| ((low.0.min(p.0), low.1.min(p.1)), (high.0.max(p.0), high.1.max(p.1))))
}

/// How near counts as on a line of the drawing.
fn near(canvas: Point) -> f64 {
    canvas.0.max(canvas.1) * 1e-6
}

/// For each shape, the earlier ones of its colour that cover exactly what it covers: the drawing
/// shows the same with them or without, so they neither hide it nor stand in for it.
fn copies(canvas: Point, shapes: &[Shape]) -> Vec<Vec<usize>> {
    let near = near(canvas);
    let within = |a: &Shape, b: &Shape| samples(a, near).into_iter().all(|p| covers(b, p, near));
    // only shapes with one bounding box can cover the same, which spares sampling all other pairs
    let same = |a: &Shape, b: &Shape| a.colour == b.colour && bounds(&a.geometry) == bounds(&b.geometry) && within(a, b) && within(b, a);
    (0..shapes.len()).map(|i| (0..i).filter(|&j| same(&shapes[j], &shapes[i])).collect()).collect()
}

/// The indexes of the shapes that can be taken away, with their copies underneath, without
/// `picture` changing.
fn lost<T: PartialEq>(canvas: Point, shapes: &[Shape], picture: impl Fn(&[usize]) -> T) -> Vec<usize> {
    let all = picture(&[]);
    let copies = copies(canvas, shapes).into_iter().enumerate();
    copies.filter(|(i, copies)| picture(&[copies.as_slice(), &[*i]].concat()) == all).map(|(i, _)| i).collect()
}

/// The `size`×`size` picture of the shapes, and the indexes of those it does not show: taking one
/// of them away leaves the same picture.
pub fn render(canvas: Point, shapes: &[Shape], size: usize) -> (Pixels, Vec<usize>) {
    let lattice = Lattice::new(canvas, shapes, size);
    let masks: Vec<Vec<bool>> = shapes.iter().map(|s| lattice.mask(&lattice.cells(s, s.fill))).collect();
    let picture = |skip: &[usize]| paint(shapes, &masks, size * size, skip);
    (picture(&[]), lost(canvas, shapes, picture))
}

/// The runs of shapes that make one area in monochrome: fills of one colour drawn one after another,
/// and every line by itself.
fn areas(shapes: &[Shape], skip: &[usize]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in (0..shapes.len()).filter(|i| !skip.contains(i)) {
        match out.last_mut() {
            Some(run) if shapes[i].fill && shapes[run[0]].fill && shapes[run[0]].colour == shapes[i].colour => run.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

/// The monochrome `size`×`size` picture of the shapes, and the indexes of those it does not show.
///
/// A filled area is its outline: it empties what is under it and draws its edge. Lines are drawn as
/// they are. With `knockout` the colour of the first shape is inked solid and every other colour is
/// cut out of it.
pub fn render_mono(canvas: Point, shapes: &[Shape], knockout: bool, size: usize) -> (Bitmap, Vec<usize>) {
    let lattice = Lattice::new(canvas, shapes, size);
    let cells: Vec<(BTreeSet<Cell>, BTreeSet<Cell>)> = shapes.iter().map(|s| (lattice.cells(s, s.fill), lattice.cells(s, false))).collect();
    let picture = |skip: &[usize]| {
        let mut ink: BTreeSet<Cell> = BTreeSet::new();
        if knockout {
            for (i, shape) in shapes.iter().enumerate().filter(|s| !skip.contains(&s.0)) {
                if shape.colour == shapes[0].colour {
                    ink.extend(&cells[i].0);
                } else {
                    ink.retain(|c| !cells[i].0.contains(c));
                }
            }
        } else {
            for run in areas(shapes, skip) {
                if !shapes[run[0]].fill {
                    ink.extend(&cells[run[0]].1);
                    continue;
                }
                let area: BTreeSet<Cell> = run.iter().flat_map(|&i| &cells[i].0).copied().collect();
                ink.retain(|c| !area.contains(c));
                let edges = run.iter().flat_map(|&i| &cells[i].1);
                ink.extend(edges.filter(|&&c| around(c).any(|n| !area.contains(&n))));
            }
        }
        lattice.mask(&ink)
    };
    let mut bitmap = Bitmap::new(size, size);
    for (i, _) in picture(&[]).into_iter().enumerate().filter(|p| p.1) {
        bitmap.set(i % size, i / size);
    }
    (bitmap, lost(canvas, shapes, picture))
}

/// The monochrome picture of colour pixels alone: the pixels at the outer edge, and along every
/// border between two colours those of the rarer one, which is the feature drawn on the other.
pub fn outline_of(pixels: &[Option<[u8; 3]>], size: usize) -> Bitmap {
    let mut count: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    for &colour in pixels.iter().flatten() {
        *count.entry(colour).or_default() += 1;
    }
    let get = |x: i64, y: i64| {
        let inside = (0..size as i64).contains(&x) && (0..size as i64).contains(&y);
        inside.then(|| pixels[y as usize * size + x as usize]).flatten()
    };
    let mut bitmap = Bitmap::new(size, size);
    for y in 0..size as i64 {
        for x in 0..size as i64 {
            let Some(own) = get(x, y) else { continue };
            let edge = neighbours((x, y))
                .into_iter()
                .any(|(nx, ny)| get(nx, ny).is_none_or(|other| (count[&other], other) > (count[&own], own)));
            if edge {
                bitmap.set(x as usize, y as usize);
            }
        }
    }
    bitmap
}

/// Whether the drawing itself shows `p` as part of the shape, outline included.
fn covers(shape: &Shape, p: Point, near: f64) -> bool {
    match &shape.geometry {
        Geometry::Path(runs) => {
            let on = |a: Point, b: Point| {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                // a closing step of no length is a point
                let along = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(near * near)).clamp(0.0, 1.0);
                (p.0 - a.0 - along * dx).hypot(p.1 - a.1 - along * dy) <= near
            };
            let edges = |run: &Vec<Point>| -> Vec<(Point, Point)> {
                let mut edges: Vec<_> = run.windows(2).map(|w| (w[0], w[1])).collect();
                if shape.fill && run[0] != run[run.len() - 1] {
                    edges.push((run[run.len() - 1], run[0]));
                }
                edges
            };
            let edges: Vec<(Point, Point)> = runs.iter().flat_map(edges).collect();
            let crossings = edges
                .iter()
                .filter(|(a, b)| (a.1 <= p.1) != (b.1 <= p.1) && a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) > p.0);
            edges.iter().any(|&(a, b)| on(a, b)) || shape.fill && crossings.count() % 2 == 1
        }
        &Geometry::Ellipse(a, b) => {
            let (rx, ry) = ((b.0 - a.0) / 2.0, (b.1 - a.1) / 2.0);
            let radius = ((p.0 - a.0 - rx) / rx).hypot((p.1 - a.1 - ry) / ry);
            let slack = near / rx.min(ry);
            radius <= 1.0 + slack && (shape.fill || radius >= 1.0 - slack)
        }
    }
}

/// Points spread over a shape: along its outline, and over its inside if it is filled.
fn samples(shape: &Shape, near: f64) -> Vec<Point> {
    const ALONG: usize = 64;
    const ACROSS: usize = 64;
    let mut out = Vec::new();
    let bounds = match &shape.geometry {
        Geometry::Path(runs) => {
            for run in runs {
                let closing = shape.fill.then(|| (run[run.len() - 1], run[0]));
                for (a, b) in run.windows(2).map(|w| (w[0], w[1])).chain(closing) {
                    out.extend((0..=ALONG).map(|i| {
                        let t = i as f64 / ALONG as f64;
                        (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
                    }));
                }
            }
            runs.concat()
        }
        &Geometry::Ellipse(a, b) => {
            let (rx, ry) = ((b.0 - a.0) / 2.0, (b.1 - a.1) / 2.0);
            out.extend((0..4 * ALONG).map(|i| {
                let angle = i as f64 / (4 * ALONG) as f64 * std::f64::consts::TAU;
                (a.0 + rx + rx * angle.cos(), a.1 + ry + ry * angle.sin())
            }));
            vec![a, b]
        }
    };
    if shape.fill {
        let low = bounds.iter().fold((f64::MAX, f64::MAX), |m, p| (m.0.min(p.0), m.1.min(p.1)));
        let high = bounds.iter().fold((f64::MIN, f64::MIN), |m, p| (m.0.max(p.0), m.1.max(p.1)));
        for j in 0..ACROSS {
            for i in 0..ACROSS {
                let part = |k: usize| (k as f64 + 0.5) / ACROSS as f64;
                let p = (low.0 + part(i) * (high.0 - low.0), low.1 + part(j) * (high.1 - low.1));
                if covers(shape, p, near) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// The indexes of the shapes the drawing itself shows: somewhere no later shape covers them, and
/// what lies under them there has another colour.
pub fn shown(canvas: Point, shapes: &[Shape]) -> Vec<usize> {
    let near = near(canvas);
    let copies = copies(canvas, shapes);
    (0..shapes.len())
        .filter(|&i| {
            samples(&shapes[i], near).into_iter().any(|p| {
                let under = (0..i).rev().find(|j| !copies[i].contains(j) && covers(&shapes[*j], p, near)).map(|j| &shapes[j]);
                !shapes[i + 1..].iter().any(|s| covers(s, p, near)) && under.is_none_or(|u| u.colour != shapes[i].colour)
            })
        })
        .collect()
}

/// Whether the monochrome drawing itself has ink at `p`, see [`render_mono`].
fn inked(shapes: &[Shape], knockout: bool, p: Point, skip: &[usize], near: f64) -> bool {
    if knockout {
        let top = (0..shapes.len()).rev().find(|i| !skip.contains(i) && covers(&shapes[*i], p, near));
        return top.is_some_and(|i| shapes[i].colour == shapes[0].colour);
    }
    let mut ink = false;
    for run in areas(shapes, skip) {
        let within = |p: Point| run.iter().any(|&i| covers(&shapes[i], p, near));
        if !within(p) {
            continue;
        }
        ink = !shapes[run[0]].fill || {
            let edge = run.iter().any(|&i| {
                let outline = Shape {
                    fill: false,
                    geometry: closed(&shapes[i].geometry),
                    ..shapes[i]
                };
                covers(&outline, p, near)
            });
            let step = 10.0 * near;
            let steps = [-step, 0.0, step];
            edge && !steps.iter().all(|x| steps.iter().all(|y| within((p.0 + x, p.1 + y))))
        };
    }
    ink
}

/// The geometry with every run of a path closed.
fn closed(geometry: &Geometry) -> Geometry {
    match geometry {
        Geometry::Path(runs) => Geometry::Path(runs.iter().map(|r| r.iter().copied().chain([r[0]]).collect()).collect()),
        ellipse => ellipse.clone(),
    }
}

/// The indexes of the shapes the monochrome drawing itself shows: without one of them it differs
/// somewhere.
pub fn shown_mono(canvas: Point, shapes: &[Shape], knockout: bool) -> Vec<usize> {
    let near = near(canvas);
    let copies = copies(canvas, shapes);
    (0..shapes.len())
        .filter(|&i| {
            let without = [copies[i].as_slice(), &[i]].concat();
            samples(&shapes[i], near)
                .into_iter()
                .any(|p| inked(shapes, knockout, p, &copies[i], near) != inked(shapes, knockout, p, &without, near))
        })
        .collect()
}
