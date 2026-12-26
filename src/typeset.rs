//! Composes syllables: `coda |+ vertical vowel |+ horizontal vowel |+ onset`.
//!
//! Each part takes what the parts before it left over. A frame (the split sizes) is chosen once per
//! vowel and coda, by the summed score of all 19 onsets, so syllables sharing a frame line up.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

use crate::audit;
use crate::engine::{self, Bitmap, Candidate, Neighbor, Pen, Weights, COUNTER, DISTINCT, LAST_RESORT, LOST, SHARE, TERMS};
use crate::latin::Latin;
use crate::overrides::{stands_beside, Override, Target};
use crate::project::{Jamo, Project, Variant, CODAS, ONSETS, VOWELS};
use crate::source::{Diag, Edge, Side, Stroke};
use crate::ticks;

const KEEP: usize = 6;
/// frame penalty per row of height difference between onset and coda
const BALANCE: f64 = 1.5;
/// parts of a thick pen stacked with no blank between them: dearer than any reshaping of a part,
/// far cheaper than thinning one
const TOUCHING: f64 = 20.0;
/// cost of a part that has no room for its strokes
const UNFIT: f64 = 100_000.0;
/// a picture only a couple of pen dots away from another jamo, thick pens: dearer than any
/// reshaping of a part, far cheaper than thinning one
const ALIKE: f64 = 20.0;
/// how many pixels apart still counts as alike
const NEAR: u32 = 8;

/// source hash, box width, box height, pen, neighbour, half of a pair
type RenderKey = (u64, usize, usize, Pen, Neighbor, bool);

/// source hashes of both halves, their names, box width, box height, pen, neighbour
type PairKey = (u64, u64, (char, char), usize, usize, Pen, Neighbor);

/// Engine results and joined pairs survive reloads, so only what edited sources reach is made again.
/// Only those of the sources and pens last typeset are kept, see [`Cache::retain`].
#[derive(Default)]
pub struct Cache {
    pub weights: Weights,
    made: Mutex<HashMap<RenderKey, Arc<Vec<Candidate>>>>,
    joined: Mutex<HashMap<PairKey, Vec<Candidate>>>,
}

impl Cache {
    pub fn with_weights(weights: Weights) -> Self {
        Cache { weights, ..Default::default() }
    }
}

fn hash(jamo: &Jamo) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{:?}", jamo.shape.strokes).hash(&mut h);
    h.finish()
}

impl Cache {
    /// Drops what `project` cannot reach: results of strokes or pens it no longer has. Without this
    /// every save would leave its predecessor behind.
    fn retain(&self, project: &Project) {
        let sources: HashSet<u64> = project.jamo.values().map(hash).collect();
        let pens: HashSet<Pen> = project.variants.iter().map(|v| v.pen).collect();
        self.made.lock().unwrap().retain(|k, _| sources.contains(&k.0) && pens.contains(&k.3));
        self.joined
            .lock()
            .unwrap()
            .retain(|k, _| sources.contains(&k.0) && sources.contains(&k.1) && pens.contains(&k.5));
    }

    /// `source` is the hash of `jamo`'s strokes.
    #[allow(clippy::too_many_arguments)]
    fn render(&self, jamo: &Jamo, source: u64, w: usize, h: usize, pen: Pen, neighbor: Neighbor, half: bool) -> Arc<Vec<Candidate>> {
        let key = (source, w, h, pen, neighbor, half);
        if let Some(found) = self.made.lock().unwrap().get(&key) {
            return found.clone();
        }
        let render = if half { engine::render_half } else { engine::render };
        let made = Arc::new(render(&jamo.shape, w, h, pen, neighbor, &self.weights, KEEP));
        self.made.lock().unwrap().insert(key, made.clone());
        made
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Form {
    /// onset beside a vertical vowel
    Side,
    /// onset above a horizontal vowel
    Below,
    Coda,
    Vowel,
}

impl Form {
    pub fn name(self) -> &'static str {
        match self {
            Form::Side => "side",
            Form::Below => "below",
            Form::Coda => "coda",
            Form::Vowel => "vowel",
        }
    }
    /// the word for it in an override label
    fn role(self) -> &'static str {
        match self {
            Form::Coda => "coda",
            Form::Vowel => "vowel",
            Form::Side | Form::Below => "onset",
        }
    }
    fn neighbor(self) -> Neighbor {
        match self {
            Form::Side | Form::Below => Neighbor::Below,
            Form::Coda => Neighbor::Above,
            Form::Vowel => Neighbor::None,
        }
    }
}

/// One jamo degraded into one box.
#[derive(Debug)]
pub struct Piece {
    pub jamo: char,
    pub form: Form,
    pub width: usize,
    pub height: usize,
    /// best first
    pub candidates: Vec<Candidate>,
    /// hand drawn replacement of the best candidate
    pub replaced: Option<(Bitmap, String, usize)>,
}

impl Piece {
    fn cost(&self) -> f64 {
        self.candidates.first().map_or(UNFIT, |c| c.cost)
    }
    pub fn bitmap(&self) -> Option<&Bitmap> {
        self.replaced.as_ref().map(|r| &r.0).or_else(|| self.candidates.first().map(|c| &c.bitmap))
    }
    /// source files the piece was made from
    pub fn sources(&self, project: &Project) -> Vec<String> {
        if let Some((_, file, line)) = &self.replaced {
            return vec![format!("{file}:{line}")];
        }
        let parts = project.cluster.get(&self.jamo).map_or(vec![self.jamo], |p| vec![p.0, p.1]);
        parts.iter().map(|c| source(project, *c, self.form).file.clone()).collect()
    }
}

fn source(project: &Project, jamo: char, form: Form) -> &Jamo {
    let side = (form == Form::Side).then(|| project.jamo.get(&format!("{jamo}.side"))).flatten();
    side.unwrap_or_else(|| &project.jamo[&jamo.to_string()])
}

struct Paid {
    distinct: f64,
    last_resort: f64,
    cost: f64,
}

pub struct Pieces<'a> {
    project: &'a Project,
    variant: &'a Variant,
    cache: &'a Cache,
    made: HashMap<(char, Form, usize, usize), Arc<Piece>>,
    /// stroke hash of every source, by the address of its `Jamo`
    hashes: HashMap<*const Jamo, u64>,
    /// penalty of all 19 onsets in one box
    onset_sums: HashMap<(Form, usize, usize), f64>,
    /// hand drawn pieces of this variant that ask for certain neighbours
    conditional: Vec<&'a Override>,
}

impl<'a> Pieces<'a> {
    pub fn new(project: &'a Project, variant: &'a Variant, cache: &'a Cache) -> Self {
        Pieces {
            project,
            variant,
            cache,
            made: HashMap::new(),
            hashes: project.jamo.values().map(|j| (std::ptr::from_ref(j), hash(j))).collect(),
            onset_sums: HashMap::new(),
            conditional: (project.overrides.iter())
                .filter(|o| o.variant.as_ref().is_none_or(|v| *v == variant.id))
                .filter(|o| o.asks())
                .collect(),
        }
    }

    /// Engine candidates for a single jamo, standing alone or as a `half` of a pair.
    fn single(&self, jamo: char, form: Form, w: usize, h: usize, half: bool) -> Arc<Vec<Candidate>> {
        let own = source(self.project, jamo, form);
        let hash = self.hashes[&std::ptr::from_ref(own)];
        self.cache.render(own, hash, w, h, self.variant.pen, form.neighbor(), half)
    }

    fn candidates(&self, jamo: char, form: Form, w: usize, h: usize) -> Vec<Candidate> {
        match self.project.cluster.get(&jamo) {
            Some(&parts) => self.joined(parts, form, w, h),
            None => self.single(jamo, form, w, h, false).as_ref().clone(),
        }
    }

    /// Every jamo that can stand where `jamo` does, in the same box. One picks its bitmap at a
    /// time, and a later one pays for reading the same as an earlier one. The least distorted goes
    /// first; with a thick pen, which has few pictures to choose from, that is judged after what it
    /// pays, so a jamo with another picture left does not take the only one of its neighbour.
    fn group(&mut self, jamo: char, form: Form, w: usize, h: usize) {
        let simple = |side: Side| {
            VOWELS
                .iter()
                .copied()
                .filter(|v| !self.project.compound.contains_key(v) && self.project.side(*v) == side)
                .collect::<Vec<_>>()
        };
        let peers: Vec<char> = match form {
            Form::Side | Form::Below => ONSETS.to_vec(),
            Form::Coda => CODAS.to_vec(),
            Form::Vowel => simple(self.project.side(jamo)),
        };
        let mut lists: Vec<(char, Vec<Candidate>)> = peers.iter().map(|&p| (p, self.candidates(p, form, w, h))).collect();
        // stable: equally good jamo keep their dictionary order
        lists.sort_by(|a, b| a.1.first().map_or(UNFIT, |c| c.cost).total_cmp(&b.1.first().map_or(UNFIT, |c| c.cost)));
        let mut taken: Vec<Bitmap> = Vec::new();
        while !lists.is_empty() {
            let judged = |list: &[Candidate]| {
                let mut list = list.to_vec();
                list.iter_mut().for_each(|c| self.tell_apart(c, &taken));
                list.sort_by(|a, b| a.cost.total_cmp(&b.cost));
                list
            };
            let next = if engine::thick(self.variant.pen) {
                // the cost `judged` would put first, without copying the list
                let after = |c: &Candidate| self.paid(c, &taken).cost;
                let costs: Vec<f64> = lists.iter().map(|l| l.1.iter().map(after).min_by(f64::total_cmp).unwrap_or(UNFIT)).collect();
                (0..costs.len()).min_by(|&a, &b| costs[a].total_cmp(&costs[b])).expect("a jamo is left")
            } else {
                0
            };
            let list = judged(&lists[next].1);
            let (peer, _) = lists.remove(next);
            taken.extend(list.first().map(|c| c.bitmap.clone()));
            let piece = self.piece(peer, form, w, h, list);
            self.made.insert((peer, form, w, h), piece);
        }
    }

    /// Adds what `c` pays for reading like one of the pictures `taken`.
    fn tell_apart(&self, c: &mut Candidate, taken: &[Bitmap]) {
        let paid = self.paid(c, taken);
        c.terms[DISTINCT] = paid.distinct;
        c.terms[LAST_RESORT] += paid.last_resort;
        c.cost = paid.cost;
    }

    /// What [`Pieces::tell_apart`] makes of `c`.
    fn paid(&self, c: &Candidate, taken: &[Bitmap]) -> Paid {
        let pen = self.variant.pen;
        let weight = self.cache.weights.distinct;
        // fewer pixels than one dot of the pen is not a difference the eye finds
        let dot = (pen.tx * pen.ty) as u32;
        let closest = taken.iter().map(|other| apart(&c.bitmap, other)).min();
        let penalty = match closest {
            Some(0) => weight,
            Some(n) if n < dot => weight / 2.0,
            _ => 0.0,
        };
        let alike = if engine::thick(pen) && closest.is_some_and(|n| n > 0 && n <= NEAR) {
            ALIKE
        } else {
            0.0
        };
        let mut cost = c.cost + (penalty + alike);
        // also on top of an unreadable candidate, or crushed jamo collide for free
        // under a dot apart reads as the same letter too: dearer than thinning, yet not as
        // dear as the very same picture
        let mut last_resort = 0.0;
        if penalty > 0.0 && engine::thick(pen) {
            last_resort = engine::UNREADABLE * penalty / weight;
            cost += last_resort;
        }
        Paid {
            distinct: penalty + alike,
            last_resort,
            cost,
        }
    }

    /// [`Pieces::cluster`], made once for the strokes of its halves.
    fn joined(&self, parts: (char, char), form: Form, w: usize, h: usize) -> Vec<Candidate> {
        let hash = |jamo| self.hashes[&std::ptr::from_ref(source(self.project, jamo, form))];
        let key = (hash(parts.0), hash(parts.1), parts, w, h, self.variant.pen, form.neighbor());
        if let Some(found) = self.cache.joined.lock().unwrap().get(&key) {
            return found.clone();
        }
        let made = self.cluster(parts, form, w, h);
        self.cache.joined.lock().unwrap().insert(key, made.clone());
        made
    }

    /// Two consonants side by side, trying every split of the width. When both face each other with
    /// an upright, or both with a slant, they may also be drawn overlapping by up to one stroke
    /// width (a pixel less when the halves thinned their uprights).
    fn cluster(&self, parts: (char, char), form: Form, w: usize, h: usize) -> Vec<Candidate> {
        let pen = self.variant.pen;
        let weights = self.cache.weights;
        let mut out: Vec<Candidate> = Vec::new();
        let facing = (source(self.project, parts.0, form).shape.edge(true), source(self.project, parts.1, form).shape.edge(false));
        let shareable = matches!(facing, (Edge::Upright, Edge::Upright) | (Edge::Slant, Edge::Slant));
        let lowest = if shareable { -(pen.tx as isize) } else { 0 };
        // whether each stroke of the two halves is upright, and `None` for those never shared
        let ways: Vec<Option<bool>> = [parts.0, parts.1]
            .iter()
            .flat_map(|&p| &source(self.project, p, form).shape.strokes)
            .map(|s| match *s {
                Stroke::Segment(a, b) if a.0 == b.0 => Some(true),
                Stroke::Segment(a, b) if a.1 != b.1 => Some(false),
                _ => None,
            })
            .collect();
        let carried: Vec<bool> = [parts.0, parts.1]
            .iter()
            .flat_map(|&p| engine::carried(&source(self.project, p, form).shape.strokes))
            .collect();
        for left in pen.tx..w {
            for spacing in lowest..=pen.gap as isize {
                let Some(right) = w.checked_add_signed(-spacing).and_then(|r| r.checked_sub(left)).filter(|r| *r >= pen.tx) else {
                    continue;
                };
                // where the right half starts
                let Some(start) = left.checked_add_signed(spacing) else { continue };
                let (a, b) = (self.single(parts.0, form, left, h, true), self.single(parts.1, form, right, h, true));
                let (Some(a), Some(b)) = (a.first(), b.first()) else { continue };
                let mut terms = [0.0; TERMS.len()];
                for (i, t) in terms.iter_mut().enumerate() {
                    *t = a.terms[i] + b.terms[i];
                }
                // uprights of the two halves that meet with no blank between
                let abutting = usize::from(spacing == 0 && facing == (Edge::Upright, Edge::Upright));
                match usize::try_from(spacing) {
                    Ok(gap) => {
                        terms[1] += weights.squeeze * (pen.gap - gap) as f64;
                        // two uprights side by side read as one thick stroke
                        if gap == 0 && facing == (Edge::Upright, Edge::Upright) {
                            terms[5] += weights.merge;
                        }
                    }
                    Err(_) => terms[SHARE] += weights.share,
                }
                // uneven halves read badly
                terms[0] += 0.2 * left.abs_diff(right) as f64;
                let mut bitmap = Bitmap::new(w, h);
                bitmap.blit(&a.bitmap, 0, 0);
                bitmap.blit(&b.bitmap, start, 0);
                if spacing < 0 {
                    // overlapping must not fill what either half keeps open
                    let filled = (engine::holes(&a.bitmap) + engine::holes(&b.bitmap)).saturating_sub(engine::holes(&bitmap));
                    terms[COUNTER] += weights.counter * filled as f64;
                }
                let strokes: Vec<Bitmap> = (a.strokes.iter().map(|m| (m, 0)))
                    .chain(b.strokes.iter().map(|m| (m, start)))
                    .map(|(m, at)| {
                        let mut wide = Bitmap::new(w, h);
                        wide.blit(m, at, 0);
                        wide
                    })
                    .collect();
                // one upright or slant drawn for both halves shows both of them
                let shared = |i: usize, j: usize| (i < a.strokes.len()) != (j < a.strokes.len()) && ways[i] == ways[j] && ways[i].is_some();
                let mut unseen = engine::invisible(&strokes, &bitmap, &carried, shared).saturating_sub(a.invisible + b.invisible);
                // judged on the pair as it lands in the box; the seam must not pass two solid halves
                // off as a part with an inside
                let ink = |m: &Bitmap| m.rows.iter().map(|r| r.count_ones() as usize).sum::<usize>();
                let solid = ink(&a.bitmap) == a.bitmap.width * h && ink(&b.bitmap) == b.bitmap.width * h;
                let inside = if solid { 0 } else { w * h - ink(&bitmap) };
                unseen = unseen.max(engine::blotted(strokes.len(), inside, pen).saturating_sub(a.invisible + b.invisible));
                if engine::thick(pen) {
                    terms[LOST] += weights.drop * unseen as f64;
                }
                let shift = |list: &[(usize, usize)]| list.iter().map(|p| (p.0 + start, p.1)).collect::<Vec<_>>();
                if engine::thick(pen) {
                    // the halves already paid for themselves; drawing them together may still be unreadable
                    let halves = a.terms[LAST_RESORT] + b.terms[LAST_RESORT];
                    let mut joined = [0.0; TERMS.len()];
                    for i in 0..TERMS.len() {
                        joined[i] = terms[i] - a.terms[i] - b.terms[i];
                    }
                    terms[LAST_RESORT] = halves + engine::last_resort(&joined, 0, pen, abutting, unseen, &weights);
                }
                out.push(Candidate {
                    bitmap,
                    terms,
                    cost: terms.iter().sum(),
                    strokes,
                    invisible: a.invisible + b.invisible + unseen,
                    thinned: a.thinned | b.thinned << a.strokes.len(),
                    abutting: a.abutting + b.abutting + abutting,
                    how: format!("{}({left}) {} {spacing:+} {}({right}) {}", parts.0, a.how, parts.1, b.how),
                    top_left: [a.top_left.clone(), shift(&b.top_left)].concat(),
                    bottom_left: [a.bottom_left.clone(), shift(&b.bottom_left)].concat(),
                });
            }
        }
        out.sort_by(|a, b| a.cost.total_cmp(&b.cost).then_with(|| a.how.cmp(&b.how)));
        out.truncate(KEEP);
        out
    }

    fn onset_sum(&mut self, form: Form, w: usize, h: usize) -> f64 {
        if let Some(&sum) = self.onset_sums.get(&(form, w, h)) {
            return sum;
        }
        let sum = ONSETS.iter().map(|&o| self.get(o, form, w, h).cost()).sum();
        self.onset_sums.insert((form, w, h), sum);
        sum
    }

    pub fn get(&mut self, jamo: char, form: Form, w: usize, h: usize) -> Arc<Piece> {
        if !self.made.contains_key(&(jamo, form, w, h)) {
            self.group(jamo, form, w, h);
        }
        self.made[&(jamo, form, w, h)].clone()
    }

    /// The hand drawn piece that this onset, vowel and final ask for in box `r`, and where it goes. It
    /// may take up to `spare` blank columns to the left or right and blank rows above or below; the largest wins.
    fn conditional(&self, piece: &Piece, r: Rect, spare: Spare, onset: char, (vowel, coda): VowelCoda) -> Option<(Rect, Arc<Piece>)> {
        let fits = |o: &&&Override| match &o.target {
            Target::Piece {
                jamo,
                role,
                width,
                height,
                form,
                beside,
                after,
            } => {
                (*jamo, role.as_str()) == (piece.jamo, piece.form.role())
                    && (r.w..=r.w + spare.left + spare.right).contains(width)
                    && (r.h..=r.h + spare.above + spare.below).contains(height)
                    && form.as_ref().is_none_or(|f| f == piece.form.name())
                    && stands_beside(beside, vowel, coda)
                    && (after.is_empty() || after.contains(&onset))
            }
            Target::Syllable(_) => false,
        };
        let found = self.conditional.iter().filter(fits).max_by_key(|o| (o.bitmap.width * o.bitmap.height(), o.narrowness()))?;
        let (w, h) = (found.bitmap.width, found.bitmap.height());
        let drawn = Piece {
            jamo: piece.jamo,
            form: piece.form,
            width: w,
            height: h,
            candidates: piece.candidates.clone(),
            replaced: Some((found.bitmap.clone(), found.file.clone(), found.line)),
        };
        let x = r.x - (w - r.w).min(spare.left);
        let y = r.y - (h - r.h).min(spare.above);
        Some((Rect { x, y, w, h }, Arc::new(drawn)))
    }

    fn piece(&self, jamo: char, form: Form, w: usize, h: usize, candidates: Vec<Candidate>) -> Arc<Piece> {
        let role = form.role();
        let replaced = self
            .project
            .overrides
            .iter()
            .filter(|o| o.variant.as_ref().is_none_or(|v| *v == self.variant.id))
            .filter(|o| match &o.target {
                Target::Piece {
                    jamo: j,
                    role: r,
                    width,
                    height,
                    form: f,
                    ..
                } => !o.asks() && (*j, r.as_str(), *width, *height) == (jamo, role, w, h) && f.as_ref().is_none_or(|f| f == form.name()),
                Target::Syllable(_) => false,
            })
            .max_by_key(|o| o.narrowness())
            .map(|o| (o.bitmap.clone(), o.file.clone(), o.line));
        Arc::new(Piece {
            jamo,
            form,
            width: w,
            height: h,
            candidates,
            replaced,
        })
    }
}

/// Strip thickness and gap of each part placed before the onset, in pipeline order:
/// coda, then up to two vowel parts. An absent part is `(0, 0)`.
pub type Frame = [(usize, usize); 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// `A |+ B`: A takes a strip of `rest` on its side (or all of it when it surrounds B),
/// and what is left, past the gap, goes to the parts after it.
pub fn place(rest: Rect, side: Side, size: usize, gap: usize) -> Option<(Rect, Rect)> {
    let Rect { x, y, w, h } = rest;
    let cut = size + gap;
    let (a, b) = match side {
        Side::Right => (
            Rect {
                x: (x + w).checked_sub(size)?,
                w: size,
                ..rest
            },
            Rect { w: w.checked_sub(cut)?, ..rest },
        ),
        Side::Left => (
            Rect { w: size, ..rest },
            Rect {
                x: x + cut,
                w: w.checked_sub(cut)?,
                ..rest
            },
        ),
        Side::Bottom => (
            Rect {
                y: (y + h).checked_sub(size)?,
                h: size,
                ..rest
            },
            Rect { h: h.checked_sub(cut)?, ..rest },
        ),
        Side::Top => (
            Rect { h: size, ..rest },
            Rect {
                y: y + cut,
                h: h.checked_sub(cut)?,
                ..rest
            },
        ),
        Side::Around => (
            rest,
            Rect {
                x: x + cut,
                y: y + cut,
                w: w.checked_sub(2 * cut)?,
                h: h.checked_sub(2 * cut)?,
            },
        ),
    };
    (a.w > 0 && a.h > 0 && b.w > 0 && b.h > 0).then_some((a, b))
}

#[derive(Debug)]
pub struct FrameChoice {
    pub frame: Frame,
    /// gap and proportion penalty of this frame
    pub penalty: f64,
    /// penalty summed over the 19 onsets
    pub total: f64,
    /// next best frames with their totals
    pub others: Vec<(Frame, f64)>,
}

impl Project {
    /// A vowel as the parts of its pipeline: one, or two for a compound vowel.
    fn vowel_parts(&self, vowel: char) -> Vec<char> {
        self.compound.get(&vowel).map_or(vec![vowel], |p| vec![p.0, p.1])
    }
    /// The jamo whose `rest` speaks for a part: the first of a cluster.
    fn head(&self, jamo: char) -> char {
        self.cluster.get(&jamo).map_or(jamo, |p| p.0)
    }
    fn rest(&self, jamo: char) -> [f64; 4] {
        let shape = &self.jamo[&*self.head(jamo).encode_utf8(&mut [0; 4])].shape;
        let [x, y, w, h] = shape.rest.expect("loading requires `rest` on every part that precedes another");
        [x / shape.width, y / shape.height, w / shape.width, h / shape.height]
    }
    pub fn side(&self, jamo: char) -> Side {
        let shape = &self.jamo[&*self.head(jamo).encode_utf8(&mut [0; 4])].shape;
        shape.side().expect("loading requires a direction")
    }
}

/// The parts before the onset: coda first, then the vowel.
fn stages(project: &Project, vowel: char, coda: Option<char>) -> [Option<char>; 3] {
    let v = project.vowel_parts(vowel);
    [coda, Some(v[0]), v.get(1).copied()]
}

/// The vowel and coda that [`stages`] was made from.
fn vowel_coda(project: &Project, [coda, first, second]: [Option<char>; 3]) -> VowelCoda {
    let first = first.expect("a syllable has a vowel");
    let vowel = second.map_or(first, |second| {
        let made = project.compound.iter().find(|(_, parts)| **parts == (first, second));
        *made.expect("two vowel parts come from a compound").0
    });
    (vowel, coda)
}

/// The blank columns and rows around a box that a hand drawn piece may take.
struct Spare {
    left: usize,
    right: usize,
    above: usize,
    below: usize,
}

/// What the sources say about the parts of one vowel and coda, whatever frame is tried.
struct Layout {
    sides: [Option<Side>; 3],
    /// side margin of the parts stacked with a vowel that only lies below
    margin: usize,
    /// left and right margin of the coda
    coda: (usize, usize),
}

impl Layout {
    fn new(project: &Project, variant: &Variant, stages: [Option<char>; 3]) -> Self {
        let inset = |share: f64| (share * variant.draw.0 as f64).round() as usize;
        // a vowel that only lies below narrows the parts stacked with it by the margins of its `rest`
        let vowels = || stages[1..].iter().flatten();
        let margin = match vowels().all(|&v| matches!(project.side(v), Side::Bottom | Side::Top)) {
            true => vowels().map(|&v| inset(project.rest(v)[0])).max().unwrap_or(0),
            false => 0,
        };
        // the coda keeps its own side margin when nothing narrows the syllable
        let coda = match (margin, stages[0]) {
            (0, Some(coda)) => match (inset(project.rest(coda)[0]), variant.centered_coda) {
                (own, false) => (own, 0),
                (own, true) if project.cluster.contains_key(&coda) => (0, own),
                (own, true) => (own, own),
            },
            _ => (margin, margin),
        };
        Layout {
            sides: stages.map(|j| j.map(|j| project.side(j))),
            margin,
            coda,
        }
    }
}

/// The box of every stage, and of the onset in what they leave over.
fn boxes(variant: &Variant, layout: &Layout, f: Frame) -> Option<([Option<Rect>; 3], Rect)> {
    let (width, height) = variant.draw;
    let side = layout.margin;
    let mut rest = Rect { x: 0, y: 0, w: width, h: height };
    let mut placed = [None; 3];
    for (i, toward) in layout.sides.into_iter().enumerate() {
        let Some(toward) = toward else { continue };
        let (mut a, left_over) = place(rest, toward, f[i].0, f[i].1)?;
        if i == 0 {
            let (left, right) = layout.coda;
            a.x += left;
            a.w = a.w.checked_sub(left + right).filter(|w| *w > 0)?;
        }
        rest = left_over;
        placed[i] = Some(a);
    }
    rest.x += side;
    rest.w = rest.w.checked_sub(2 * side).filter(|w| *w > 0)?;
    Some((placed, rest))
}

fn onset_form(project: &Project, stages: [Option<char>; 3]) -> Form {
    let lies_below = |v: &char| matches!(project.side(*v), Side::Bottom | Side::Top);
    if stages[1..].iter().flatten().any(lies_below) {
        Form::Below
    } else {
        Form::Side
    }
}

/// The share of the canvas along its strip that a part asks for, from its `rest`.
fn wanted(project: &Project, jamo: char) -> f64 {
    let rest = project.rest(jamo);
    match project.side(jamo) {
        Side::Left | Side::Right => 1.0 - rest[2],
        Side::Top | Side::Bottom => 1.0 - rest[3],
        Side::Around => (1.0 - rest[2]) / 2.0,
    }
}

fn extent(variant: &Variant, side: Side) -> (usize, usize) {
    match side {
        Side::Left | Side::Right => (variant.draw.0, variant.pen.tx),
        Side::Top | Side::Bottom | Side::Around => (variant.draw.1, variant.pen.ty),
    }
}

/// Gap and proportion penalty of giving one part placed before the onset this size and gap.
fn stage_penalty(project: &Project, weights: Weights, variant: &Variant, jamo: char, (size, g): (usize, usize)) -> f64 {
    let pen = variant.pen;
    let side = project.side(jamo);
    let beside = matches!(side, Side::Left | Side::Right);
    let squeeze = 1.5 * weights.squeeze * (pen.gap - g.min(pen.gap)) as f64;
    // jamo standing side by side must not touch, whatever a crowded part may do inside
    let least = if beside { pen.min_gap.max(1) } else { pen.min_gap };
    let joined = if engine::thick(pen) && beside && g == 0 { engine::UNREADABLE } else { 0.0 };
    let touching = if engine::thick(pen) && g == 0 { TOUCHING } else { 0.0 };
    let gap = squeeze + weights.merge * least.saturating_sub(g) as f64 + joined + touching;
    let got = size as f64 / extent(variant, side).0 as f64;
    gap + weights.proportion * (got - wanted(project, jamo)).powi(2)
}

/// The parts of a syllable in this frame with their boxes, onset last, and the picture they make.
/// `Err` names the jamo that has no room, or is `None` if the frame has no boxes.
fn compose(pieces: &mut Pieces, onset: char, stages: [Option<char>; 3], frame: Frame) -> Result<Composed, Option<(char, Rect)>> {
    let (project, variant) = (pieces.project, pieces.variant);
    let layout = Layout::new(project, variant, stages);
    let (placed, onset_box) = boxes(variant, &layout, frame).ok_or(None)?;
    let mut bitmap = Bitmap::new(variant.draw.0, variant.draw.1);
    let mut parts = Vec::new();
    let mut corners = (Vec::new(), Vec::new());
    let before = stages
        .into_iter()
        .zip(placed)
        .enumerate()
        .filter_map(|(i, (j, r))| Some((j?, if i == 0 { Form::Coda } else { Form::Vowel }, r?, frame[i].1)));
    for (jamo, form, r, gap) in before.chain([(onset, onset_form(project, stages), onset_box, 0)]) {
        let mut r = r;
        let mut piece = pieces.get(jamo, form, r.w, r.h);
        if !pieces.conditional.is_empty() {
            let none = Spare {
                left: 0,
                right: 0,
                above: 0,
                below: 0,
            };
            let spare = match form {
                Form::Coda => Spare { right: layout.coda.1, ..none },
                // these stand right on the gap above the coda, and right on the one after what is left of them
                Form::Vowel if project.side(jamo) == Side::Right => Spare {
                    left: frame[1].1,
                    below: frame[0].1,
                    ..none
                },
                Form::Side => Spare {
                    right: frame[1].1,
                    below: frame[0].1,
                    ..none
                },
                // a taller onset pushes the vowel under it down a row, and that the coda; the pieces
                // below it have to be drawn with that row blank
                Form::Below | Form::Vowel if stages[0].is_some() => Spare { below: 1, ..none },
                // with no final under it, it rises through the gap to the onset instead
                Form::Vowel => Spare { above: gap, ..none },
                _ => none,
            };
            if let Some(found) = pieces.conditional(&piece, r, spare, onset, vowel_coda(project, stages)) {
                (r, piece) = found;
            }
        }
        bitmap.blit(piece.bitmap().ok_or(Some((jamo, r)))?, r.x, r.y);
        if piece.replaced.is_none() {
            let best = &piece.candidates[0];
            corners.0.extend(best.top_left.iter().map(|p| (p.0 + r.x, p.1 + r.y)));
            corners.1.extend(best.bottom_left.iter().map(|p| (p.0 + r.x, p.1 + r.y)));
        }
        parts.push((r, piece));
    }
    if variant.beak {
        draw_beaks(&mut bitmap, &corners.0, &corners.1);
    }
    Ok(Composed { bitmap, parts })
}

/// Beaks: a pixel more left of each top-left corner, the bottom-left ones gone.
fn draw_beaks(bitmap: &mut Bitmap, top_left: &[(usize, usize)], bottom_left: &[(usize, usize)]) {
    for &(x, y) in top_left {
        if x >= 1 && (x < 2 || !bitmap.get(x - 2, y)) {
            bitmap.set(x - 1, y);
        }
    }
    for &(x, y) in bottom_left {
        bitmap.clear(x, y);
    }
}

struct Composed {
    bitmap: Bitmap,
    parts: Vec<(Rect, Arc<Piece>)>,
}

/// Pixels in which two pictures of the same size differ.
fn apart(a: &Bitmap, b: &Bitmap) -> u32 {
    a.rows.iter().zip(&b.rows).map(|(a, b)| (a ^ b).count_ones()).sum()
}

/// Frames are chosen for each of these.
type VowelCoda = (char, Option<char>);

/// The syllable of every onset in one frame; `None` where a part has no room.
type Row = Vec<Option<Bitmap>>;

fn row(pieces: &mut Pieces, stages: [Option<char>; 3], frame: Frame) -> Row {
    ONSETS.iter().map(|&o| compose(pieces, o, stages, frame).ok().map(|c| c.bitmap)).collect()
}

/// Hands `see` the pixels between every two syllables of this frame that one jamo tells apart,
/// always in the same order: the onsets among themselves, then each against the other vowels and
/// the other codas, as `drawn` has them. It also says whether the other one can no longer move: an
/// onset of this frame, or a syllable whose frame is in `chosen`.
fn distances(
    pieces: &mut Pieces,
    (vowel, coda): VowelCoda,
    stages: [Option<char>; 3],
    frame: Frame,
    (drawn, chosen): (&HashMap<VowelCoda, Row>, &Chosen),
    mut see: impl FnMut(u32, bool) -> ControlFlow<()>,
) -> ControlFlow<()> {
    let vowels = VOWELS.into_iter().filter(|&v| v != vowel).map(|v| (v, coda));
    let codas = std::iter::once(None).chain(CODAS.into_iter().map(Some)).filter(|&c| c != coda).map(|c| (vowel, c));
    let others: Vec<(&Row, bool)> = vowels.chain(codas).map(|key| (&drawn[&key], chosen.contains_key(&key))).collect();
    let mut before: Row = Vec::new();
    for (i, onset) in ONSETS.into_iter().enumerate() {
        let syllable = compose(pieces, onset, stages, frame).ok().map(|c| c.bitmap);
        for (other, fixed) in before.iter().map(|b| (b, true)).chain(others.iter().map(|&(row, fixed)| (&row[i], fixed))) {
            // a part without room has paid for itself in the frame's cost
            let pixels = match (&syllable, other) {
                (Some(a), Some(b)) => apart(a, b),
                _ => u32::MAX,
            };
            see(pixels, fixed)?;
        }
        before.push(syllable);
    }
    ControlFlow::Continue(())
}

/// The penalty for two pictures this many pixels apart: more the closer they are within `NEAR`.
fn crowded(apart: u32) -> f64 {
    ALIKE * f64::from((NEAR + 1).saturating_sub(apart))
}

/// The frame to use instead of the cheapest, judged on whole syllables: boxes of different sizes
/// can put two jamo in nearly the same place, which nothing before this sees. Another frame may win
/// by being told apart better from the syllables that are settled (those still to be chosen can
/// move away themselves). It may not bring within `NEAR` two syllables that the cheapest keeps
/// plainly apart, more than twice as far: one pair pulled apart is no reason to push another
/// together.
///
/// Only frames that `admit` passes take part; `None` if it passes none.
fn told_apart(
    pieces: &mut Pieces,
    key: VowelCoda,
    stages: [Option<char>; 3],
    ranked: &[Ranked],
    syllables: (&HashMap<VowelCoda, Row>, &Chosen),
    mut admit: impl FnMut(&mut Pieces, Frame) -> bool,
) -> Option<Ranked> {
    let first = ranked.iter().position(|r| admit(pieces, r.0))?;
    let mut best = ranked[first];
    let mut base = Vec::new();
    let mut paid = 0.0;
    let _ = distances(pieces, key, stages, best.0, syllables, |d, fixed| {
        base.push(d);
        if fixed {
            paid += crowded(d);
        }
        ControlFlow::Continue(())
    });
    best.2 += paid;
    for &(frame, penalty, total) in &ranked[first + 1..] {
        // the penalty only adds, so no frame dearer than the best so far can win
        if total >= best.2 {
            break;
        }
        if !admit(pieces, frame) {
            continue;
        }
        let (mut with, mut at) = (total, 0);
        let kept = distances(pieces, key, stages, frame, syllables, |d, fixed| {
            let closer = d <= NEAR && base[at] > 2 * NEAR;
            (with, at) = (with + if fixed { crowded(d) } else { 0.0 }, at + 1);
            if closer || with >= best.2 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        if kept.is_continue() {
            best = (frame, penalty, with);
        }
    }
    Some(best)
}

/// Whether every side stroke of the vowel shows in all 19 syllables of this frame.
fn side_strokes_show(pieces: &mut Pieces, stages: [Option<char>; 3], frame: Frame) -> bool {
    ONSETS.iter().all(|&onset| {
        let project = pieces.project;
        // a part without room has no strokes to judge, and has paid for itself in the frame's cost
        compose(pieces, onset, stages, frame).map_or(true, |c| shows_side_strokes(project, &c))
    })
}

fn shows_side_strokes(project: &Project, syllable: &Composed) -> bool {
    syllable
        .parts
        .iter()
        .filter(|(_, p)| p.form == Form::Vowel)
        .all(|(r, p)| ticks::shortest(project, p.jamo, *r, &syllable.bitmap).is_none_or(|n| n >= ticks::LEAST))
}

/// What one coda or vowel part says in a box of one size, before any onset is composed.
#[derive(Clone, Copy)]
struct Shared {
    unreadable: bool,
    thinned: usize,
    /// whether the side strokes of a vowel show with the piece alone in its box
    shows: bool,
    /// a corner in the box's second column: its beak looks left of the box
    edge: bool,
}

/// The coda and vowel of one cell, judged once for every box size: nearly all frames end here.
struct Screen {
    stages: [Option<char>; 3],
    layout: Layout,
    /// by stage and box size; the inner `None` rules the box out
    seen: Vec<Option<Option<Shared>>>,
}

impl Screen {
    fn new(project: &Project, variant: &Variant, stages: [Option<char>; 3]) -> Self {
        Screen {
            stages,
            layout: Layout::new(project, variant, stages),
            seen: vec![None; 3 * (variant.draw.0 + 1) * (variant.draw.1 + 1)],
        }
    }

    /// Whether the frame is unreadable in some part and how many strokes its coda and vowel thin,
    /// or `None` if they already rule it out, whatever the syllables around: a part has no room or
    /// hides a stroke, or a side stroke does not show. Every onset shares these parts, so
    /// [`may_replace`] would refuse such a frame too.
    fn judge(&mut self, pieces: &mut Pieces, frame: Frame) -> Option<(bool, usize)> {
        let (project, variant) = (pieces.project, pieces.variant);
        let (placed, onset_box) = boxes(variant, &self.layout, frame)?;
        let across = variant.draw.0 + 1;
        let area = across * (variant.draw.1 + 1);
        let (mut unreadable, mut thinned) = (false, 0);
        for (i, (jamo, r)) in self.stages.into_iter().zip(placed).enumerate() {
            let (Some(jamo), Some(r)) = (jamo, r) else { continue };
            let shared = (*self.seen[i * area + r.h * across + r.w].get_or_insert_with(|| {
                let form = if i == 0 { Form::Coda } else { Form::Vowel };
                Shared::of(project, variant, pieces.get(jamo, form, r.w, r.h), r)
            }))?;
            // the box of a vowel holds that vowel's ink only, so its strokes can be judged alone,
            // unless a beak could differ there: a part right of it can grow a pixel into
            // the box, and `edge` looks left of it
            if !shared.shows && !(shared.edge && r.x >= 1) {
                let near = |o: Rect| o.x <= r.x + r.w && r.x < o.x + o.w && o.y < r.y + r.h && r.y < o.y + o.h;
                let others = placed.iter().enumerate().filter(|&(k, _)| k != i).filter_map(|(_, o)| *o);
                if !others.chain([onset_box]).any(near) {
                    return None;
                }
            }
            unreadable |= shared.unreadable;
            thinned += shared.thinned;
        }
        Some((unreadable, thinned))
    }
}

impl Shared {
    /// `None` if the piece has no room or hides a stroke. Nothing here depends on where `r` is.
    fn of(project: &Project, variant: &Variant, piece: Arc<Piece>, r: Rect) -> Option<Shared> {
        let bitmap = piece.bitmap()?;
        if piece.replaced.is_none() && piece.candidates[0].invisible > 0 {
            return None;
        }
        let corners = piece.replaced.is_none().then(|| &piece.candidates[0]);
        let mut own = Bitmap::new(variant.draw.0, variant.draw.1);
        own.blit(bitmap, r.x, r.y);
        if let Some(best) = corners.filter(|_| variant.beak) {
            let at = |list: &[(usize, usize)]| list.iter().map(|p| (p.0 + r.x, p.1 + r.y)).collect::<Vec<_>>();
            draw_beaks(&mut own, &at(&best.top_left), &at(&best.bottom_left));
        }
        let shows = piece.form != Form::Vowel || ticks::shortest(project, piece.jamo, r, &own).is_none_or(|n| n >= ticks::LEAST);
        let edge = variant.beak && corners.is_some_and(|best| best.top_left.iter().any(|p| p.0 == 1));
        let part = [(r, piece)];
        Some(Shared {
            unreadable: audit::unreadable(&part),
            thinned: audit::thin_strokes(&part),
            shows,
            edge,
        })
    }
}

/// The syllables of all 19 onsets in one frame, `None` if a part has no room.
fn syllables_of(pieces: &mut Pieces, stages: [Option<char>; 3], frame: Frame) -> Option<Vec<Composed>> {
    ONSETS.iter().map(|&onset| compose(pieces, onset, stages, frame).ok()).collect()
}

/// Pixel edges along which the inks of two parts of a syllable meet, for every two of onset,
/// vertical vowel, horizontal vowel and coda. A beak outside every box belongs
/// to the part on its right, whose corner it grew from.
fn contacts(project: &Project, syllable: &Composed) -> [u32; 6] {
    let role = |p: &Piece| match p.form {
        Form::Side | Form::Below => 0,
        Form::Vowel if matches!(project.side(p.jamo), Side::Left | Side::Right) => 1,
        Form::Vowel => 2,
        Form::Coda => 3,
    };
    let rows = &syllable.bitmap.rows;
    // the ink of each role, a row at a time: a pixel belongs to the first part whose box holds it,
    // one outside every box to the first part holding the pixel to its right
    let mut ink = vec![[0u32; 4]; rows.len()];
    let mut left = rows.clone();
    for shift in [0, 1] {
        for (r, p) in &syllable.parts {
            let role = role(p);
            for y in r.y..r.y + r.h {
                let mine = left[y] & (columns(r) >> shift);
                ink[y][role] |= mine;
                left[y] &= !mine;
            }
        }
    }
    assert!(left.iter().all(|&row| row == 0), "ink comes from a part");
    let mut met = [0; 6];
    // (0,1) (0,2) (0,3) (1,2) (1,3) (2,3)
    for (pair, (a, b)) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)].into_iter().enumerate() {
        for (y, row) in ink.iter().enumerate() {
            let beside = (row[a] & row[b] >> 1).count_ones() + (row[b] & row[a] >> 1).count_ones();
            let under = ink.get(y + 1).map_or(0, |next| (row[a] & next[b]).count_ones() + (row[b] & next[a]).count_ones());
            met[pair] += beside + under;
        }
    }
    met
}

/// Whether a whole row is blank under the ink of an onset lying above its vowel, and above the ink
/// of the coda; true where there is no such part. Parts that do not meet may still lack the second:
/// a stem that ends right over the open top of a ㅂ makes it ㅁ.
fn blank_rows(syllable: &Composed) -> [bool; 2] {
    let rows = &syllable.bitmap.rows;
    let mut blank = [true; 2];
    for (r, p) in &syllable.parts {
        let columns = columns(r);
        let inked = |&y: &usize| rows[y] & columns != 0;
        match p.form {
            Form::Below => {
                let last = (r.y..r.y + r.h).rev().find(inked);
                blank[0] = last.and_then(|y| rows.get(y + 1)).is_some_and(|row| row & columns == 0);
            }
            Form::Coda => {
                let first = (r.y..r.y + r.h).find(inked);
                blank[1] = first.is_some_and(|y| y > 0 && rows[y - 1] == 0);
            }
            Form::Side | Form::Vowel => {}
        }
    }
    blank
}

/// The columns of a box, as the bits of a bitmap row.
fn columns(r: &Rect) -> u32 {
    (((1u64 << r.w) - 1) << r.x) as u32
}

/// How well the syllables of one frame read, against which another frame for them is held.
struct Standing {
    unreadable: Vec<bool>,
    closed: Vec<bool>,
    /// strokes drawn thinner than the pen
    thinned: Vec<usize>,
    /// pairs of onsets whose syllables are no more than `NEAR` pixels apart
    alike: usize,
    /// the pixels between the two closest
    nearest: u32,
    /// where the parts of each syllable meet, see [`contacts`]
    contacts: Vec<[u32; 6]>,
    /// whether the coda has a blank row above, see [`blank_rows`]
    parted: Vec<bool>,
    /// syllables of another vowel or coda no more than `NEAR` pixels from one of these
    alike_elsewhere: usize,
}

impl Standing {
    /// `neighbors` holds, onset by onset, the syllables that differ in the vowel or the coda only.
    fn of(project: &Project, syllables: &[Composed], neighbors: &[Vec<&Bitmap>]) -> Self {
        let between: Vec<u32> = (syllables.iter().enumerate())
            .flat_map(|(i, a)| syllables[..i].iter().map(move |b| apart(&a.bitmap, &b.bitmap)))
            .collect();
        Standing {
            unreadable: syllables.iter().map(|c| audit::unreadable(&c.parts)).collect(),
            closed: syllables.iter().map(|c| !audit::lost_insides_of(&c.bitmap, &c.parts).is_empty()).collect(),
            thinned: syllables.iter().map(|c| audit::thin_strokes(&c.parts)).collect(),
            alike: between.iter().filter(|&&d| d <= NEAR).count(),
            nearest: between.into_iter().min().expect("19 onsets"),
            contacts: syllables.iter().map(|c| contacts(project, c)).collect(),
            parted: syllables.iter().map(|c| blank_rows(c)[1]).collect(),
            alike_elsewhere: (syllables.iter().zip(neighbors))
                .map(|(c, others)| others.iter().filter(|other| apart(&c.bitmap, other) <= NEAR).count())
                .sum(),
        }
    }
}

/// Whether a frame may replace the one `before` stands for, whose side strokes do not all show:
/// they show in it, it draws every syllable, hides no stroke, fills no part of several strokes and
/// repeats no picture, neither among its own nor of those `taken` elsewhere. Against `before`, no syllable
/// turns unreadable or closed or has more strokes drawn thinner than the pen, no two parts meet
/// along more edges, no coda loses the blank row above it, no more onsets look alike and none
/// closer than the closest did, up to `NEAR`, and there are no more look-alikes among the
/// `neighbors`.
///
/// Nearly every frame fails, so this stops at the first syllable that does, cheapest checks first;
/// the counts only grow with each syllable, so stopping there changes no answer.
fn may_replace(pieces: &mut Pieces, stages: [Option<char>; 3], frame: Frame, taken: &dyn Fn(&[u32]) -> bool, neighbors: &[Vec<&Bitmap>], before: &Standing) -> bool {
    let project = pieces.project;
    let mut syllables: Vec<Composed> = Vec::with_capacity(ONSETS.len());
    let (mut alike, mut alike_elsewhere) = (0, 0);
    for (i, onset) in ONSETS.into_iter().enumerate() {
        let Ok(c) = compose(pieces, onset, stages, frame) else { return false };
        if (audit::unreadable(&c.parts) && !before.unreadable[i]) || audit::thin_strokes(&c.parts) > before.thinned[i] {
            return false;
        }
        for other in &syllables {
            let pixels = apart(&c.bitmap, &other.bitmap);
            if pixels == 0 || pixels < before.nearest.min(NEAR) {
                return false;
            }
            alike += usize::from(pixels <= NEAR);
        }
        alike_elsewhere += neighbors[i].iter().filter(|other| apart(&c.bitmap, other) <= NEAR).count();
        if alike > before.alike || alike_elsewhere > before.alike_elsewhere || taken(&c.bitmap.rows) {
            return false;
        }
        let lost = c.parts.iter().any(|(_, p)| p.replaced.is_none() && p.candidates[0].invisible > 0);
        let solid = c.parts.iter().any(|(r, p)| {
            let full = (r.y..r.y + r.h).all(|y| c.bitmap.rows[y] & columns(r) == columns(r));
            full && {
                let halves = project.cluster.get(&p.jamo).map_or(vec![p.jamo], |h| vec![h.0, h.1]);
                halves.iter().map(|j| project.jamo[&j.to_string()].shape.strokes.len()).sum::<usize>() > 1
            }
        });
        if lost || solid || !shows_side_strokes(project, &c) {
            return false;
        }
        if contacts(project, &c).iter().zip(&before.contacts[i]).any(|(now, then)| now > then) || (before.parted[i] && !blank_rows(&c)[1]) {
            return false;
        }
        if !before.closed[i] && !audit::lost_insides_of(&c.bitmap, &c.parts).is_empty() {
            return false;
        }
        syllables.push(c);
    }
    true
}

type Chosen = HashMap<VowelCoda, Arc<FrameChoice>>;

/// (frame, its own gap and proportion penalty, total)
type Ranked = (Frame, f64, f64);

/// Every frame that has boxes, cheapest first.
fn rank_frames(pieces: &mut Pieces, stages: [Option<char>; 3]) -> Vec<Ranked> {
    let project = pieces.project;
    let variant = pieces.variant;
    let pen = variant.pen;
    let big = variant.draw.0 / 8;
    let form = onset_form(project, stages);
    // only sizes near the preferred share are worth trying, wider gaps first
    let options: Vec<Vec<(usize, usize)>> = stages
        .into_iter()
        .enumerate()
        .map(|(i, jamo)| {
            let Some(jamo) = jamo else { return vec![(0, 0)] };
            if let Some(&rows) = variant.coda_rows.get(&jamo).filter(|_| i == 0 && form == Form::Side) {
                return vec![rows];
            }
            let (of, min) = extent(variant, project.side(jamo));
            let want = (wanted(project, jamo) * of as f64).round() as usize;
            let spread = if i == 0 { 2 * big } else { big + 1 };
            let spread = if engine::thick(pen) { of } else { spread };
            let sizes = want.saturating_sub(spread).max(min)..=(want + spread).min(of);
            sizes.flat_map(|size| (pen.min_gap..=pen.gap).rev().map(move |gap| (size, gap))).collect()
        })
        .collect();
    let layout = Layout::new(project, variant, stages);
    let penalties: Vec<Vec<f64>> = stages
        .into_iter()
        .zip(&options)
        .map(|(jamo, list)| match jamo {
            Some(jamo) => list.iter().map(|&o| stage_penalty(project, pieces.cache.weights, variant, jamo, o)).collect(),
            None => Vec::new(),
        })
        .collect();
    // costs by box, so that a frame seen before in part costs no lookup by jamo
    let across = variant.draw.0 + 1;
    let area = across * (variant.draw.1 + 1);
    let mut part_costs = vec![None; 3 * area];
    let mut onset_costs = vec![None; area];

    let mut all: Vec<Ranked> = Vec::new();
    for (a, &first) in options[0].iter().enumerate() {
        for (b, &second) in options[1].iter().enumerate() {
            for (c, &third) in options[2].iter().enumerate() {
                let frame = [first, second, third];
                let Some((placed, onset)) = boxes(variant, &layout, frame) else { continue };
                let mut penalty: f64 = stages
                    .iter()
                    .zip(&penalties)
                    .zip([a, b, c])
                    .filter(|((jamo, _), _)| jamo.is_some())
                    .map(|((_, list), at)| list[at])
                    .sum();
                if stages[0].is_some() {
                    // onset and coda of one syllable should be about the same height
                    penalty += BALANCE * onset.h.abs_diff(frame[0].0) as f64;
                }
                let mut shared = penalty;
                for (i, (jamo, r)) in stages.into_iter().zip(placed).enumerate() {
                    if let (Some(j), Some(r)) = (jamo, r) {
                        shared += *part_costs[i * area + r.h * across + r.w].get_or_insert_with(|| pieces.get(j, if i == 0 { Form::Coda } else { Form::Vowel }, r.w, r.h).cost());
                    }
                }
                let onsets = *onset_costs[onset.h * across + onset.w].get_or_insert_with(|| pieces.onset_sum(form, onset.w, onset.h));
                all.push((frame, penalty, onsets + ONSETS.len() as f64 * shared));
            }
        }
    }
    // ties keep the enumeration order: wider gaps before narrower, smaller parts before larger
    all.sort_by(|a, b| a.2.total_cmp(&b.2));
    all
}

#[derive(Debug, Clone)]
pub struct Glyph {
    pub char: char,
    /// the drawing area; the margin of the cell is implicit
    pub bitmap: Bitmap,
    pub parts: Vec<(Rect, Arc<Piece>)>,
    pub frame: Arc<FrameChoice>,
    /// higher is better: minus the summed penalties
    pub score: f64,
    pub replaced: Option<(String, usize)>,
}

#[derive(Debug)]
pub struct Font {
    pub variant: Variant,
    /// 11172 glyphs in code point order
    pub glyphs: Vec<Glyph>,
    /// ASCII, drawn by hand
    pub latin: Arc<Latin>,
}

pub fn decompose(c: char) -> (char, char, Option<char>) {
    let i = c as usize - 0xAC00;
    (ONSETS[i / 588], VOWELS[i / 28 % 21], (!i.is_multiple_of(28)).then(|| CODAS[i % 28 - 1]))
}

pub fn syllables() -> impl Iterator<Item = char> {
    '가'..='힣'
}

/// A side stroke that does not show is not weighed against anything: where the frame chosen has
/// one, the best of the frames that show them all and read no worse takes its place (see
/// [`may_replace`]), and it stays if there is none.
/// This comes after every choice is made, so no other frame moves. Cells are taken in vowel then
/// coda order, each held against the frames accepted before it: the look-alikes across two cells
/// cannot be counted in one alone, and never grow this way.
fn show_side_strokes(pieces: &mut Pieces, keys: &[Key], drawn: &mut HashMap<VowelCoda, Row>, chosen: &mut Chosen) {
    // how many syllables of all cells show each picture
    let mut pictures: HashMap<Vec<u32>, usize> = HashMap::new();
    for bitmap in drawn.values().flatten().flatten() {
        *pictures.entry(bitmap.rows.clone()).or_default() += 1;
    }
    for (key, stages, ranked) in keys {
        if side_strokes_show(pieces, *stages, chosen[key].frame) {
            continue;
        }
        // shown by a cell other than this one
        let own = &drawn[key];
        let taken = |rows: &[u32]| pictures.get(rows).is_some_and(|&all| all > own.iter().flatten().filter(|b| b.rows == rows).count());
        let (vowel, coda) = *key;
        let neighbors: Vec<Vec<&Bitmap>> = (0..ONSETS.len())
            .map(|i| {
                keys.iter()
                    .filter(|((v, c), ..)| (*v == vowel) != (*c == coda))
                    .filter_map(|(k, ..)| drawn[k][i].as_ref())
                    .collect()
            })
            .collect();
        // made when a frame first gets past its shared parts
        let mut before = None;
        let mut screen = Screen::new(pieces.project, pieces.variant, *stages);
        let admit = |pieces: &mut Pieces, frame| {
            let Some((unreadable, thinned)) = screen.judge(pieces, frame) else { return false };
            let before: &Standing = before.get_or_insert_with(|| {
                let first = syllables_of(pieces, *stages, chosen[key].frame).expect("a chosen frame draws every syllable");
                Standing::of(pieces.project, &first, &neighbors)
            });
            // no syllable of the frame can be better than what its shared parts are
            if unreadable && before.unreadable.contains(&false) {
                return false;
            }
            if before.thinned.iter().any(|&then| thinned > then) {
                return false;
            }
            may_replace(pieces, *stages, frame, &taken, &neighbors, before)
        };
        let Some((frame, penalty, total)) = told_apart(pieces, *key, *stages, ranked, (drawn, chosen), admit) else {
            continue;
        };
        let new = row(pieces, *stages, frame);
        for bitmap in drawn[key].iter().flatten() {
            *pictures.get_mut(&bitmap.rows).expect("counted") -= 1;
        }
        for bitmap in new.iter().flatten() {
            *pictures.entry(bitmap.rows.clone()).or_default() += 1;
        }
        drawn.insert(*key, new);
        let rest = ranked.iter().filter(|r| r.0 != frame).take(4).map(|r| (r.0, r.2)).collect();
        chosen.insert(
            *key,
            Arc::new(FrameChoice {
                frame,
                penalty,
                total,
                others: rest,
            }),
        );
    }
}

/// [`told_apart`] for a pen that may leave no blank between parts, where the penalties for
/// look-alikes can outweigh the one for touching. It takes only frames that, onset by onset, part no
/// less than the cheapest does: no two parts meet along more edges (see [`contacts`]) and the coda
/// keeps the blank row above it (see [`blank_rows`]); the cheapest itself always is one. But the
/// choice among all frames stays where this one would give up a blank row that it has, under an
/// onset or above a coda: then one blank is only traded for another.
fn told_apart_unjoined(pieces: &mut Pieces, key: VowelCoda, stages: [Option<char>; 3], ranked: &[Ranked], syllables: (&HashMap<VowelCoda, Row>, &Chosen)) -> Ranked {
    let least: Vec<Option<([u32; 6], bool)>> = ONSETS
        .iter()
        .map(|&onset| compose(pieces, onset, stages, ranked[0].0).ok().map(|c| (contacts(pieces.project, &c), blank_rows(&c)[1])))
        .collect();
    let unjoined = told_apart(pieces, key, stages, ranked, syllables, |pieces, frame| {
        ONSETS.iter().zip(&least).all(|(&onset, least)| match compose(pieces, onset, stages, frame) {
            Ok(c) => least.is_none_or(|(most, parted)| (!parted || blank_rows(&c)[1]) && contacts(pieces.project, &c).iter().zip(most).all(|(&now, then)| now <= then)),
            // a part without room has paid for itself in the frame's cost, but not where it had room
            Err(_) => least.is_none(),
        })
    })
    .expect("the cheapest frame takes part");
    // the blank rows of every syllable in a frame
    let blanks = |pieces: &mut Pieces, frame| ONSETS.map(|onset| compose(pieces, onset, stages, frame).ok().map(|c| blank_rows(&c)));
    let has = blanks(pieces, unjoined.0);
    // a choice with every blank row gives none up, and the other choice need not be made
    if has.iter().flatten().all(|&blank| blank == [true; 2]) {
        return unjoined;
    }
    let free = told_apart(pieces, key, stages, ranked, syllables, |_, _| true).expect("every frame takes part");
    let gives_up = (blanks(pieces, free.0).into_iter().zip(has)).any(|(had, has)| had.zip(has).is_some_and(|(had, has)| had.iter().zip(has).any(|(&had, has)| had && !has)));
    if gives_up {
        free
    } else {
        unjoined
    }
}

/// A vowel and coda with their parts and every frame for them.
type Key = (VowelCoda, [Option<char>; 3], Vec<Ranked>);

/// One frame per vowel and coda: the cheapest for all onsets, and with a thick pen the best told
/// apart (see [`told_apart`]), where parts may touch without joining them more (see
/// [`told_apart_unjoined`]), among those showing its side strokes (see [`show_side_strokes`]).
/// `Err` is a syllable no frame has boxes for.
fn choose_frames(pieces: &mut Pieces) -> Result<Chosen, char> {
    let project = pieces.project;
    let mut keys = Vec::new();
    for (v, vowel) in VOWELS.into_iter().enumerate() {
        for (t, coda) in std::iter::once(None).chain(CODAS.into_iter().map(Some)).enumerate() {
            let stages = stages(project, vowel, coda);
            let ranked = rank_frames(pieces, stages);
            if ranked.is_empty() {
                return Err(char::from_u32((0xAC00 + 28 * v + t) as u32).expect("a syllable"));
            }
            keys.push(((vowel, coda), stages, ranked));
        }
    }
    let thick = engine::thick(pieces.variant.pen);
    // every syllable in its cheapest frame, so a choice also sees those still to be chosen
    let mut drawn = HashMap::new();
    if thick {
        for (key, stages, ranked) in &keys {
            drawn.insert(*key, row(pieces, *stages, ranked[0].0));
        }
    }
    let mut chosen = Chosen::new();
    for (key, stages, ranked) in &keys {
        let (frame, penalty, total) = if thick {
            match pieces.variant.pen.min_gap {
                0 => told_apart_unjoined(pieces, *key, *stages, ranked, (&drawn, &chosen)),
                _ => told_apart(pieces, *key, *stages, ranked, (&drawn, &chosen), |_, _| true).expect("every frame takes part"),
            }
        } else {
            ranked[0]
        };
        if thick {
            drawn.insert(*key, row(pieces, *stages, frame));
        }
        let others = ranked.iter().filter(|r| r.0 != frame).take(4).map(|r| (r.0, r.2)).collect();
        chosen.insert(*key, Arc::new(FrameChoice { frame, penalty, total, others }));
    }
    if thick {
        show_side_strokes(pieces, &keys, &mut drawn, &mut chosen);
    }
    Ok(chosen)
}

fn typeset_variant(project: &Project, variant: &Variant, cache: &Cache) -> Result<Font, Diag> {
    let mut pieces = Pieces::new(project, variant, cache);
    let fail = |c: char, what: String| {
        let (onset, ..) = decompose(c);
        Diag::error(
            &project.jamo[&onset.to_string()].file,
            1,
            format!("cannot compose `{c}` in variant `{}`: {what}", variant.id),
        )
    };
    let frames = choose_frames(&mut pieces).map_err(|c| fail(c, "no frame fits the drawing area".into()))?;
    let mut glyphs = Vec::with_capacity(11172);
    for c in syllables() {
        let (onset, vowel, coda) = decompose(c);
        let stages = stages(project, vowel, coda);
        let frame = frames[&(vowel, coda)].clone();
        let Composed { mut bitmap, parts } = compose(&mut pieces, onset, stages, frame.frame).map_err(|at| {
            let (jamo, r) = at.expect("a chosen frame has boxes");
            fail(c, format!("`{jamo}` does not fit {}x{}", r.w, r.h))
        })?;
        let score = -frame.penalty - parts.iter().map(|(_, p)| p.cost()).sum::<f64>();
        let replaced = project
            .overrides
            .iter()
            .filter(|o| o.target == Target::Syllable(c) && o.variant.as_ref().is_none_or(|v| *v == variant.id))
            .max_by_key(|o| o.narrowness());
        if let Some(o) = replaced {
            bitmap = Bitmap::new(variant.draw.0, variant.draw.1);
            bitmap.blit(&o.bitmap, 0, 0);
        }
        glyphs.push(Glyph {
            char: c,
            bitmap,
            parts,
            frame,
            score,
            replaced: replaced.map(|o| (o.file.clone(), o.line)),
        });
    }
    let latin = project.latin[&variant.id].clone();
    Ok(Font {
        variant: variant.clone(),
        glyphs,
        latin,
    })
}

/// Every variant of the project, one thread each.
pub fn typeset(project: &Project, cache: &Cache) -> Result<Vec<Font>, Diag> {
    let fonts = std::thread::scope(|scope| {
        let running: Vec<_> = project.variants.iter().map(|v| scope.spawn(move || typeset_variant(project, v, cache))).collect();
        running.into_iter().map(|t| t.join().expect("typesetting thread panicked")).collect()
    });
    cache.retain(project);
    fonts
}

/// Syllables that some frame, of any size and any allowed gap, draws with every stroke at full
/// thickness and every part readable. A thinned syllable outside this set cannot be helped.
pub fn full_strokes_fit(project: &Project, variant: &Variant, cache: &Cache) -> (HashSet<char>, usize) {
    let thin = TERMS.iter().position(|t| *t == "thin").expect("a known term");
    some_frame(project, variant, cache, |c| c.terms[thin] == 0.0 && c.terms[LAST_RESORT] == 0.0)
}

/// Syllables that some frame draws with every part readable, thinned or not. An unreadable
/// syllable outside this set cannot be helped by choosing another frame.
pub fn readable_fit(project: &Project, variant: &Variant, cache: &Cache) -> HashSet<char> {
    some_frame(project, variant, cache, |c| c.terms[LAST_RESORT] < engine::UNREADABLE).0
}

/// Tries every frame that leaves a blank between parts side by side: the syllables for which one has all parts `good`, and, summed over (vowel,
/// coda), the most onsets a single frame serves that way.
fn some_frame(project: &Project, variant: &Variant, cache: &Cache, good: impl Fn(&Candidate) -> bool) -> (HashSet<char>, usize) {
    let mut pieces = Pieces::new(project, variant, cache);
    let pen = variant.pen;
    let full = |p: &Piece| p.candidates.first().is_some_and(&good);
    let mut onsets: HashMap<(Form, usize, usize), Vec<char>> = HashMap::new();
    let mut fit = HashSet::new();
    let mut shared = 0;
    for vowel in VOWELS {
        for coda in std::iter::once(None).chain(CODAS.into_iter().map(Some)) {
            let stages = stages(project, vowel, coda);
            let options = stages.map(|jamo| {
                let Some(jamo) = jamo else { return vec![(0, 0)] };
                let side = project.side(jamo);
                let (of, min) = extent(variant, side);
                // a frame that runs parts side by side together is not readable, see `stage_penalty`
                let beside = engine::thick(pen) && matches!(side, Side::Left | Side::Right);
                let least = if beside { pen.min_gap.max(1) } else { pen.min_gap };
                (min..=of).flat_map(|size| (least..=pen.gap).map(move |gap| (size, gap))).collect()
            });
            let form = onset_form(project, stages);
            let layout = Layout::new(project, variant, stages);
            let mut left: Vec<char> = ONSETS.to_vec();
            let mut most = 0;
            for &first in &options[0] {
                for &second in &options[1] {
                    for &third in &options[2] {
                        if most == ONSETS.len() {
                            continue;
                        }
                        let Some((placed, onset)) = boxes(variant, &layout, [first, second, third]) else {
                            continue;
                        };
                        let parts_full = stages.into_iter().zip(placed).enumerate().all(|(i, (jamo, b))| match (jamo, b) {
                            (Some(j), Some(b)) => full(&pieces.get(j, if i == 0 { Form::Coda } else { Form::Vowel }, b.w, b.h)),
                            _ => true,
                        });
                        if !parts_full {
                            continue;
                        }
                        let here = onsets
                            .entry((form, onset.w, onset.h))
                            .or_insert_with(|| ONSETS.into_iter().filter(|&o| full(&pieces.get(o, form, onset.w, onset.h))).collect());
                        most = most.max(here.len());
                        left.retain(|&o| {
                            let fits = here.contains(&o);
                            if fits {
                                let (l, v) = (ONSETS.iter().position(|&x| x == o), VOWELS.iter().position(|&x| x == vowel));
                                let t = coda.map_or(0, |c| CODAS.iter().position(|&x| x == c).expect("a coda") + 1);
                                let code = 0xAC00 + 588 * l.expect("an onset") + 28 * v.expect("a vowel") + t;
                                fit.insert(char::from_u32(code as u32).expect("a syllable"));
                            }
                            !fits
                        });
                    }
                }
            }
            shared += most;
        }
    }
    (fit, shared)
}
