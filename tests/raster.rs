//! What shrinking promises, over many generated drawings: a mirrored drawing stays mirrored, edges
//! and lines on one coordinate share their pixels, and no shape disappears without being named.

use bitkodi::raster::{render, shown, Geometry, Shape};

const CANVAS: (f64, f64) = (16.0, 16.0);
const SIZES: [usize; 2] = [14, 7];
const CASES: u64 = 3000;

/// xorshift: the same drawings every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    /// A coordinate on the canvas, in halves so that many are off the whole numbers.
    fn coordinate(&mut self) -> f64 {
        self.below(33) as f64 / 2.0
    }
}

fn shape(colour: u8, fill: bool, geometry: Geometry) -> Shape {
    Shape {
        colour: [colour; 3],
        fill,
        geometry,
        line: 0,
    }
}

/// A path of a few points, or an ellipse.
fn geometry(random: &mut Random) -> Geometry {
    if random.below(2) == 0 {
        let (mut x, mut y) = ([0.0; 2], [0.0; 2]);
        while x[0] >= x[1] || y[0] >= y[1] {
            x = [random.coordinate(), random.coordinate()];
            y = [random.coordinate(), random.coordinate()];
        }
        Geometry::Ellipse((x[0], y[0]), (x[1], y[1]))
    } else {
        let points = 2 + random.below(4);
        Geometry::Path(vec![(0..points).map(|_| (random.coordinate(), random.coordinate())).collect()])
    }
}

fn mirrored(g: &Geometry, across: bool) -> Geometry {
    let flip = |(x, y): (f64, f64)| if across { (CANVAS.0 - x, y) } else { (x, CANVAS.1 - y) };
    match g {
        Geometry::Path(runs) => Geometry::Path(runs.iter().map(|r| r.iter().map(|&p| flip(p)).collect()).collect()),
        &Geometry::Ellipse(a, b) => {
            let (a, b) = (flip(a), flip(b));
            Geometry::Ellipse((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))
        }
    }
}

fn drawing(random: &mut Random) -> Vec<Shape> {
    (0..1 + random.below(4))
        .map(|_| {
            let (colour, fill) = (random.below(3) as u8, random.below(2) == 0);
            shape(colour, fill, geometry(random))
        })
        .collect()
}

#[test]
fn mirrored_drawings_stay_mirrored() {
    let mut random = Random(0x5eed);
    for case in 0..CASES {
        let across = case % 2 == 0;
        // each shape with its mirror image, one right after the other in the same colour
        let shapes: Vec<Shape> = drawing(&mut random)
            .into_iter()
            .flat_map(|s| {
                let image = shape(s.colour[0], s.fill, mirrored(&s.geometry, across));
                [s, image]
            })
            .collect();
        for size in SIZES {
            // swapping each pair changes what lies on top, so mirroring the picture has to equal
            // the picture of the pairs swapped
            let swapped: Vec<Shape> = shapes.chunks(2).flat_map(|p| [p[1].clone(), p[0].clone()]).collect();
            let (picture, other) = (render(CANVAS, &shapes, size).0, render(CANVAS, &swapped, size).0);
            for y in 0..size {
                for x in 0..size {
                    let (mx, my) = if across { (size - 1 - x, y) } else { (x, size - 1 - y) };
                    assert_eq!(picture[y * size + x], other[my * size + mx], "case {case}, {size}px, ({x}, {y}): {shapes:?}");
                }
            }
        }
    }
}

/// Columns (or rows) a shape paints when it is drawn among the others: taken from the picture of
/// all shapes, with this one in a colour of its own on top.
fn extent(shapes: &[Shape], i: usize, size: usize, rows: bool) -> (usize, usize) {
    let mut marked = shapes.to_vec();
    let mut own = marked.remove(i);
    own.colour = [255; 3];
    marked.push(own);
    let picture = render(CANVAS, &marked, size).0;
    let lines: Vec<usize> = (0..size * size)
        .filter(|&p| picture[p] == Some([255; 3]))
        .map(|p| if rows { p / size } else { p % size })
        .collect();
    (*lines.iter().min().unwrap(), *lines.iter().max().unwrap())
}

#[test]
fn what_shares_a_coordinate_shares_its_pixels() {
    let mut random = Random(0xa11);
    for case in 0..CASES {
        // one x (or y) that a filled shape ends on, a line runs along and an ellipse reaches
        let rows = case % 2 == 0;
        let at = 1.0 + random.below(29) as f64 / 2.0;
        let turn = |p: (f64, f64)| if rows { (p.1, p.0) } else { p };
        let along = |random: &mut Random| {
            let (a, b) = (random.below(8) as f64, 9.0 + random.below(8) as f64);
            (a, b)
        };
        let (a, b) = along(&mut random);
        let edge = shape(0, true, Geometry::Path(vec![[(0.0, a), (at, a), (at, b), (0.0, b)].map(turn).to_vec()]));
        let (c, d) = along(&mut random);
        let line = shape(1, false, Geometry::Path(vec![vec![turn((at, c)), turn((at, d))]]));
        let (e, f) = along(&mut random);
        let (p, q) = (turn((0.0, e)), turn((at, f)));
        let oval = shape(2, random.below(2) == 0, Geometry::Ellipse(p, q));
        let mut shapes = vec![edge, line, oval];
        // shapes elsewhere add coordinates that compete for the same lattice lines
        shapes.extend(drawing(&mut random));
        for size in SIZES {
            let edges = [0, 1, 2].map(|i| extent(&shapes, i, size, rows).1);
            assert!(
                edges[0] == edges[1] && edges[1] == edges[2],
                "case {case}, {size}px, coordinate {at}: ends at {edges:?} {shapes:?}"
            );
        }
    }
}

#[test]
fn a_shape_is_on_the_picture_or_named() {
    let mut random = Random(0x10c);
    let mut named = [0; 2];
    for case in 0..CASES {
        // a few large shapes and a few dots
        let mut shapes = drawing(&mut random);
        for _ in 0..random.below(4) {
            let (x, y) = (random.below(31) as f64 / 2.0, random.below(31) as f64 / 2.0);
            let dot = Geometry::Path(vec![vec![(x, y), (x + 0.5, y), (x + 0.5, y + 0.5)]]);
            shapes.insert(random.below(shapes.len() as u64 + 1) as usize, shape(random.below(3) as u8, true, dot));
        }
        let visible = shown(CANVAS, &shapes);
        for (k, size) in SIZES.into_iter().enumerate() {
            let (picture, hidden) = render(CANVAS, &shapes, size);
            for &i in &visible {
                // on the picture: in a colour of its own it changes what is drawn. It keeps its
                // coordinates, so nothing moves
                let mut without = shapes.to_vec();
                without[i].colour = [99; 3];
                let changes = render(CANVAS, &without, size).0 != picture;
                assert!(changes || hidden.contains(&i), "case {case}, {size}px: shape {i} is gone without a word {shapes:?}");
                named[k] += usize::from(hidden.contains(&i));
            }
        }
    }
    // the generated drawings do lose shapes, so the warning is exercised
    println!("named as lost: {} at 14px, {} at 7px", named[0], named[1]);
    assert!(named[1] > 0);
}

/// At 7 the door of the house stands apart from its walls, and the heart keeps the notch between
/// its two round halves.
#[test]
fn small_features_of_the_drawings_are_not_merged_away() {
    let (emoji, _) = bitkodi::emoji::load(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata")), "");
    let row = |c: u32, y: usize| -> Vec<bool> {
        let picture = &emoji.sizes[&7][&vec![c]];
        // the colour of the outline, which is that of the door frame too
        (0..7).map(|x| picture.get(x, y) == picture.get(1, 6)).collect()
    };
    // wall, gap, door, gap, wall
    assert_eq!(row(0x1F3E0, 5)[1..6], [true, false, true, false, true]);
    let top: Vec<bool> = (0..7).map(|x| emoji.sizes[&7][&vec![0x2764]].get(x, 0).is_some()).collect();
    assert_eq!(top, [false, true, true, false, true, true, false]);
}

/// The two limits the README states: a line that lands on the middle lattice line is two pixels
/// wide at 14, and a shape that only looks mirrored, with a point on one side alone, need not be.
#[test]
fn the_limits_the_readme_names() {
    let outline = |fill, points: &[(f64, f64)]| {
        let shapes = [shape(1, fill, Geometry::Path(vec![points.to_vec()]))];
        render(CANVAS, &shapes, 14).0
    };
    let line = outline(false, &[(7.5, 2.0), (7.5, 14.0)]);
    assert_eq!((0..14).filter(|x| line[7 * 14 + x].is_some()).collect::<Vec<_>>(), [6, 7]);
    let triangle = outline(true, &[(8.0, 1.0), (15.0, 15.0), (1.0, 15.0), (4.5, 8.0), (8.0, 1.0)]);
    assert!((0..14 * 14).any(|i| triangle[i].is_some() != triangle[i / 14 * 14 + 13 - i % 14].is_some()));
}
