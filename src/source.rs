//! Stroke source files: a `key = value` header, `---`, then one SVG-like shape per line.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub file: String,
    pub line: usize,
    pub message: String,
    pub warning: bool,
}

impl Diag {
    pub fn error(file: &str, line: usize, message: impl Into<String>) -> Self {
        Diag {
            file: file.into(),
            line,
            message: message.into(),
            warning: false,
        }
    }
    pub fn warning(file: &str, line: usize, message: impl Into<String>) -> Self {
        Diag {
            warning: true,
            ..Self::error(file, line, message)
        }
    }
}

impl fmt::Display for Diag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = if self.warning { "warning" } else { "error" };
        write!(f, "{}:{}: {kind}: {}", self.file, self.line, self.message)
    }
}

pub type Point = (f64, f64);

#[derive(Debug, Clone, PartialEq)]
pub enum Stroke {
    /// A straight centre line between two points.
    Segment(Point, Point),
    /// An ellipse, given by its bounding box.
    Ellipse(Point, Point),
}

/// Where a part sits relative to the rectangle it leaves for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
    /// the next part goes inside, as in 回
    Around,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub width: f64,
    pub height: f64,
    /// `[x, y, w, h]` left over for the next part.
    pub rest: Option<[f64; 4]>,
    pub strokes: Vec<Stroke>,
}

/// What a shape ends in on its left or right edge, so that two can share it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Upright,
    Slant,
    Other,
}

impl Shape {
    /// The kind of stroke at the outermost x coordinate; `right` picks the right edge.
    pub fn edge(&self, right: bool) -> Edge {
        let ends = self.strokes.iter().flat_map(|s| match *s {
            Stroke::Segment(a, b) | Stroke::Ellipse(a, b) => [a.0, b.0],
        });
        let edge = if right { ends.fold(f64::MIN, f64::max) } else { ends.fold(f64::MAX, f64::min) };
        let at_edge = |upright: bool| {
            self.strokes.iter().any(|s| match *s {
                Stroke::Segment(a, b) if upright => a.0 == edge && b.0 == edge,
                Stroke::Segment(a, b) => a.0 != b.0 && a.1 != b.1 && (a.0 == edge || b.0 == edge),
                Stroke::Ellipse(..) => false,
            })
        };
        if at_edge(true) {
            Edge::Upright
        } else if at_edge(false) {
            Edge::Slant
        } else {
            Edge::Other
        }
    }

    /// Read off `rest`: a margin on all four sides surrounds the next part. Otherwise the part sits on
    /// the widest margin that has none opposite; matching margins on opposite sides are only insets.
    pub fn side(&self) -> Option<Side> {
        let [x, y, w, h] = self.rest?;
        let left = x / self.width;
        let right = (self.width - x - w) / self.width;
        let top = y / self.height;
        let bottom = (self.height - y - h) / self.height;
        if [left, right, top, bottom].iter().all(|m| *m > 0.0) {
            return Some(Side::Around);
        }
        [(left, right, Side::Left), (right, left, Side::Right), (top, bottom, Side::Top), (bottom, top, Side::Bottom)]
            .into_iter()
            .filter(|(margin, opposite, _)| *margin > 0.0 && *opposite == 0.0)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|m| m.2)
    }
}

/// The `d="..."` of a path: one list of points for each `M`, without zero-length steps. A list of one
/// point draws nothing; a path of only those is refused.
/// `point` accepts or refuses every coordinate pair.
pub fn path(attrs: &str, point: &mut impl FnMut(f64, f64) -> Result<Point, String>) -> Result<Vec<Vec<Point>>, String> {
    let d = attrs.trim().strip_prefix("d=\"").and_then(|v| v.strip_suffix('"')).ok_or("path must be `path d=\"...\"`")?;
    let mut spaced = String::new();
    for c in d.chars() {
        if c.is_ascii_alphabetic() {
            spaced.extend([' ', c, ' ']);
        } else {
            spaced.push(if c == ',' { ' ' } else { c });
        }
    }
    let commands: Vec<&str> = spaced.split_whitespace().collect();
    let mut i = 0;
    let (mut at, mut start): (Option<Point>, Option<Point>) = (None, None);
    let mut runs: Vec<Vec<Point>> = Vec::new();
    while i < commands.len() {
        let c = commands[i];
        let arity = match c {
            "M" | "L" => 2,
            "H" | "V" => 1,
            "Z" => 0,
            _ => return Err(format!("unsupported path command `{c}` (M, L, H, V, Z)")),
        };
        let mut args = [0.0; 2];
        for (k, slot) in args.iter_mut().enumerate().take(arity) {
            let t = commands.get(i + 1 + k).ok_or_else(|| format!("`{c}` needs {arity} number(s)"))?;
            *slot = t.parse().map_err(|_| format!("expected a number, got `{t}`"))?;
        }
        i += 1 + arity;
        if c == "M" {
            let p = point(args[0], args[1])?;
            at = Some(p);
            start = Some(p);
            runs.push(vec![p]);
            continue;
        }
        let from = at.ok_or("path must start with M")?;
        let to = match c {
            "L" => point(args[0], args[1])?,
            "H" => point(args[0], from.1)?,
            "V" => point(from.0, args[0])?,
            _ => start.expect("set with `at`"),
        };
        if to != from {
            runs.last_mut().expect("opened by M").push(to);
        }
        at = Some(to);
    }
    if runs.iter().all(|r| r.len() < 2) {
        return Err("path draws nothing".into());
    }
    Ok(runs)
}

/// `cx= cy= rx= ry=` as the corners of the bounding box.
pub fn ellipse(attrs: &str, point: &mut impl FnMut(f64, f64) -> Result<Point, String>) -> Result<(Point, Point), String> {
    let mut values = [None; 4];
    for attr in attrs.split_whitespace() {
        let parsed = attr.split_once('=').and_then(|(k, v)| {
            let k = ["cx", "cy", "rx", "ry"].iter().position(|n| *n == k)?;
            Some((k, v.trim_matches('"').parse::<f64>().ok()?))
        });
        let (k, v) = parsed.ok_or_else(|| format!("bad ellipse attribute `{attr}`"))?;
        values[k] = Some(v);
    }
    let [Some(cx), Some(cy), Some(rx), Some(ry)] = values else {
        return Err("ellipse needs cx, cy, rx, ry".into());
    };
    if rx <= 0.0 || ry <= 0.0 {
        return Err("ellipse radii must be positive".into());
    }
    Ok((point(cx - rx, cy - ry)?, point(cx + rx, cy + ry)?))
}

pub fn parse(file: &str, text: &str) -> Result<(Shape, Vec<Diag>), Diag> {
    let err = |line: usize, m: String| Diag::error(file, line, m);
    let (mut width, mut height, mut rest) = (None, None, None);
    let mut strokes = Vec::new();
    let mut body = false;
    // every coordinate with the line it first appears on, to report near-duplicates
    let mut xs: Vec<(f64, usize)> = Vec::new();
    let mut ys: Vec<(f64, usize)> = Vec::new();

    for (index, raw) in text.lines().enumerate() {
        let n = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !body {
            if line == "---" {
                body = true;
                continue;
            }
            let (key, value) = line.split_once('=').ok_or_else(|| err(n, format!("expected `key = value` or `---`, got `{line}`")))?;
            let value = value.trim();
            let number = |v: &str| v.trim().parse::<f64>().ok().filter(|v| v.is_finite());
            match key.trim() {
                "width" => width = Some(number(value).filter(|v| *v > 0.0).ok_or_else(|| err(n, format!("bad width `{value}`")))?),
                "height" => height = Some(number(value).filter(|v| *v > 0.0).ok_or_else(|| err(n, format!("bad height `{value}`")))?),
                "rest" => {
                    let inner = value.strip_prefix('[').and_then(|v| v.strip_suffix(']'));
                    let list: Option<Vec<f64>> = inner.and_then(|v| v.split(',').map(number).collect());
                    let list: [f64; 4] = list
                        .and_then(|v| v.try_into().ok())
                        .ok_or_else(|| err(n, format!("rest must be `[x, y, w, h]`, got `{value}`")))?;
                    rest = Some((list, n));
                }
                other => return Err(err(n, format!("unknown header key `{other}`"))),
            }
            continue;
        }
        let (width, height) = match (width, height) {
            (Some(w), Some(h)) => (w, h),
            _ => return Err(err(n, "header must declare width and height".into())),
        };
        let mut point = |x: f64, y: f64| -> Result<Point, String> {
            if !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y) {
                return Err(format!("point ({x}, {y}) is outside the {width}x{height} canvas"));
            }
            for (list, v) in [(&mut xs, x), (&mut ys, y)] {
                if !list.iter().any(|(o, _)| *o == v) {
                    list.push((v, n));
                }
            }
            Ok((x, y))
        };
        if let Some(rest) = line.strip_prefix("path ") {
            for points in path(rest, &mut point).map_err(|m| err(n, m))? {
                strokes.extend(points.windows(2).map(|w| Stroke::Segment(w[0], w[1])));
            }
        } else if let Some(attrs) = line.strip_prefix("ellipse ") {
            let (a, b) = ellipse(attrs, &mut point).map_err(|m| err(n, m))?;
            strokes.push(Stroke::Ellipse(a, b));
        } else {
            return Err(err(n, format!("expected `path` or `ellipse`, got `{line}`")));
        }
    }
    let (Some(width), Some(height)) = (width, height) else {
        return Err(err(1, "header must declare width and height".into()));
    };
    if strokes.is_empty() {
        return Err(err(text.lines().count().max(1), "no shapes after `---`".into()));
    }
    if let Some(([x, y, w, h], n)) = rest {
        if x < 0.0 || y < 0.0 || w <= 0.0 || h <= 0.0 || x + w > width || y + h > height {
            return Err(err(n, "rest rectangle is outside the canvas".into()));
        }
    }

    let mut warnings = Vec::new();
    for (name, list, size) in [("x", &mut xs, width), ("y", &mut ys, height)] {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in list.windows(2) {
            if pair[1].0 - pair[0].0 < size * 0.02 {
                let line = pair[0].1.max(pair[1].1);
                warnings.push(Diag::warning(
                    file,
                    line,
                    format!("nearly equal {name} coordinates {} and {}; equal values are one stroke line", pair[0].0, pair[1].0),
                ));
            }
        }
    }
    Ok((
        Shape {
            width,
            height,
            rest: rest.map(|r| r.0),
            strokes,
        },
        warnings,
    ))
}
