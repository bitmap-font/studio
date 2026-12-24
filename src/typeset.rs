//! Composes syllables: `coda |+ vertical vowel |+ horizontal vowel |+ onset`.
//!
//! Each part takes what the parts before it left over. A frame (the split sizes) is chosen once per
//! vowel and coda, by the summed score of all 19 onsets, so syllables sharing a frame line up.

use std::collections::hash_map::{DefaultHasher, Entry};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use crate::engine::{self, Bitmap, Candidate, Neighbor, Pen, Weights, DISTINCT, TERMS};
use crate::overrides::Target;
use crate::project::{Jamo, Project, Variant, CODAS, HORIZONTAL, ONSETS, VOWELS};
use crate::source::Diag;

const KEEP: usize = 6;
/// frame penalty per row of height difference between onset and coda
const BALANCE: f64 = 1.5;
/// cost of a part that has no room for its strokes
const UNFIT: f64 = 100.0;

/// source hash, box width, box height, pen, neighbour
type RenderKey = (u64, usize, usize, Pen, Neighbor);

/// Engine results survive reloads, so only edited sources are degraded again.
#[derive(Default)]
pub struct Cache {
    pub weights: Weights,
    made: Mutex<HashMap<RenderKey, Arc<Vec<Candidate>>>>,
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
    fn render(&self, jamo: &Jamo, w: usize, h: usize, pen: Pen, neighbor: Neighbor) -> Arc<Vec<Candidate>> {
        let key = (hash(jamo), w, h, pen, neighbor);
        if let Some(found) = self.made.lock().unwrap().get(&key) {
            return found.clone();
        }
        let made = Arc::new(engine::render(&jamo.shape, w, h, pen, neighbor, &self.weights, KEEP));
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

pub struct Pieces<'a> {
    project: &'a Project,
    variant: &'a Variant,
    cache: &'a Cache,
    made: HashMap<(char, Form, usize, usize), Arc<Piece>>,
    /// penalty of all 19 onsets in one box
    onset_sums: HashMap<(Form, usize, usize), f64>,
}

impl<'a> Pieces<'a> {
    pub fn new(project: &'a Project, variant: &'a Variant, cache: &'a Cache) -> Self {
        Pieces {
            project,
            variant,
            cache,
            made: HashMap::new(),
            onset_sums: HashMap::new(),
        }
    }

    /// Engine candidates for a single (not clustered) jamo.
    fn single(&self, jamo: char, form: Form, w: usize, h: usize) -> Vec<Candidate> {
        let own = source(self.project, jamo, form);
        self.cache.render(own, w, h, self.variant.pen, form.neighbor()).as_ref().clone()
    }

    fn candidates(&self, jamo: char, form: Form, w: usize, h: usize) -> Vec<Candidate> {
        match self.project.cluster.get(&jamo) {
            Some(&parts) => self.cluster(parts, form, w, h),
            None => self.single(jamo, form, w, h),
        }
    }

    /// Every jamo that can stand where `jamo` does, in the same box. The least distorted picks its
    /// bitmap first; a later one pays for reading the same as an earlier one.
    fn group(&mut self, jamo: char, form: Form, w: usize, h: usize) {
        let simple = |horizontal: bool| {
            VOWELS
                .iter()
                .copied()
                .filter(|v| !self.project.compound.contains_key(v) && HORIZONTAL.contains(v) == horizontal)
                .collect::<Vec<_>>()
        };
        let peers: Vec<char> = match form {
            Form::Side | Form::Below => ONSETS.to_vec(),
            Form::Coda => CODAS.to_vec(),
            Form::Vowel => simple(HORIZONTAL.contains(&jamo)),
        };
        let weight = self.cache.weights.distinct;
        let mut lists: Vec<(char, Vec<Candidate>)> = peers.iter().map(|&p| (p, self.candidates(p, form, w, h))).collect();
        // stable: equally good jamo keep their dictionary order
        lists.sort_by(|a, b| a.1.first().map_or(UNFIT, |c| c.cost).total_cmp(&b.1.first().map_or(UNFIT, |c| c.cost)));
        let mut taken: HashSet<Bitmap> = HashSet::new();
        for (peer, mut list) in lists {
            for c in &mut list {
                if taken.contains(&c.bitmap) {
                    c.terms[DISTINCT] = weight;
                    c.cost += weight;
                }
            }
            list.sort_by(|a, b| a.cost.total_cmp(&b.cost));
            if let Some(best) = list.first() {
                taken.insert(best.bitmap.clone());
            }
            let piece = self.piece(peer, form, w, h, list);
            self.made.insert((peer, form, w, h), piece);
        }
    }

    /// Two consonants side by side, trying every split of the width.
    fn cluster(&self, parts: (char, char), form: Form, w: usize, h: usize) -> Vec<Candidate> {
        let pen = self.variant.pen;
        let weights = self.cache.weights;
        let mut out: Vec<Candidate> = Vec::new();
        for left in pen.tx..w {
            for gap in 0..=pen.gap {
                let Some(right) = w.checked_sub(left + gap).filter(|r| *r >= pen.tx) else { continue };
                let (a, b) = (self.single(parts.0, form, left, h), self.single(parts.1, form, right, h));
                let (Some(a), Some(b)) = (a.first(), b.first()) else { continue };
                let mut terms = [0.0; TERMS.len()];
                for (i, t) in terms.iter_mut().enumerate() {
                    *t = a.terms[i] + b.terms[i];
                }
                terms[1] += weights.squeeze * (pen.gap - gap) as f64;
                // uneven halves read badly
                terms[0] += 0.2 * left.abs_diff(right) as f64;
                let mut bitmap = Bitmap::new(w, h);
                bitmap.blit(&a.bitmap, 0, 0);
                bitmap.blit(&b.bitmap, left + gap, 0);
                let shift = |list: &[(usize, usize)]| list.iter().map(|p| (p.0 + left + gap, p.1)).collect::<Vec<_>>();
                out.push(Candidate {
                    bitmap,
                    terms,
                    cost: terms.iter().sum(),
                    how: format!("{}({left}) {}+{gap} {}({right}) {}", parts.0, a.how, parts.1, b.how),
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

    fn piece(&self, jamo: char, form: Form, w: usize, h: usize, candidates: Vec<Candidate>) -> Arc<Piece> {
        let role = match form {
            Form::Coda => "coda",
            Form::Vowel => "vowel",
            Form::Side | Form::Below => "onset",
        };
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
                } => (*j, r.as_str(), *width, *height) == (jamo, role, w, h) && f.as_ref().is_none_or(|f| f == form.name()),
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

/// Split sizes for one vowel and coda, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Frame {
    pub coda_h: usize,
    pub coda_gap: usize,
    pub vert_w: usize,
    pub vert_gap: usize,
    pub horz_h: usize,
    pub horz_gap: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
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

struct Slots {
    vert: Option<char>,
    horz: Option<char>,
}

impl Project {
    fn slots(&self, vowel: char) -> Slots {
        match self.compound.get(&vowel) {
            Some(&(h, v)) => Slots { vert: Some(v), horz: Some(h) },
            None if HORIZONTAL.contains(&vowel) => Slots { vert: None, horz: Some(vowel) },
            None => Slots { vert: Some(vowel), horz: None },
        }
    }
    fn rest(&self, jamo: char) -> Option<[f64; 4]> {
        let j = &self.jamo[&jamo.to_string()];
        j.shape
            .rest
            .map(|[x, y, w, h]| [x / j.shape.width, y / j.shape.height, w / j.shape.width, h / j.shape.height])
    }
}

/// The boxes of coda, vertical vowel, horizontal vowel and onset, in pipeline order.
fn boxes(project: &Project, variant: &Variant, slots: &Slots, coda: Option<char>, f: Frame) -> Option<[Option<Rect>; 4]> {
    let (width, height) = variant.draw;
    let inset = |share: f64| (share * width as f64).round() as usize;
    // a lone horizontal vowel narrows the parts stacked with it
    let side = match (slots.vert, slots.horz) {
        (None, Some(h)) => inset(project.rest(h).map_or(0.0, |r| r[0])),
        _ => 0,
    };
    // the space the parts placed so far have left
    let mut rest = Rect { x: 0, y: 0, w: width, h: height };
    let coda_box = match coda {
        Some(c) => {
            let cluster_first = project.cluster.get(&c).map_or(c, |p| p.0);
            let left = if side > 0 { side } else { inset(project.rest(cluster_first).map_or(0.0, |r| r[0])) };
            let b = Rect {
                x: left,
                y: height.checked_sub(f.coda_h)?,
                w: width.checked_sub(left + side)?,
                h: f.coda_h,
            };
            rest.h = rest.h.checked_sub(f.coda_h + f.coda_gap)?;
            Some(b)
        }
        None => None,
    };
    let vert_box = match slots.vert {
        Some(_) => {
            rest.w = rest.w.checked_sub(f.vert_w + f.vert_gap)?;
            Some(Rect {
                x: width - f.vert_w,
                y: rest.y,
                w: f.vert_w,
                h: rest.h,
            })
        }
        None => None,
    };
    rest.x += side;
    rest.w = rest.w.checked_sub(2 * side)?;
    let horz_box = match slots.horz {
        Some(_) => {
            let w = if slots.vert.is_some() { rest.w } else { width };
            let x = if slots.vert.is_some() { rest.x } else { 0 };
            let y = (rest.y + rest.h).checked_sub(f.horz_h)?;
            rest.h = rest.h.checked_sub(f.horz_h + f.horz_gap)?;
            Some(Rect { x, y, w, h: f.horz_h })
        }
        None => None,
    };
    (rest.w > 0 && rest.h > 0).then_some([coda_box, vert_box, horz_box, Some(rest)])
}

fn onset_form(slots: &Slots) -> Form {
    if slots.horz.is_none() {
        Form::Side
    } else {
        Form::Below
    }
}

fn frame_penalty(project: &Project, weights: Weights, variant: &Variant, slots: &Slots, coda: Option<char>, f: Frame) -> f64 {
    let pen = variant.pen;
    let gap = |g: usize| {
        let squeeze = 1.5 * weights.squeeze * (pen.gap - g.min(pen.gap)) as f64;
        squeeze + weights.merge * pen.min_gap.saturating_sub(g) as f64
    };
    // preferred shares come from the `rest` rectangles of the sources
    let share = |got: usize, of: usize, jamo: char, axis: usize| {
        let want = 1.0 - project.rest(jamo).map_or(0.5, |r| r[axis]);
        weights.proportion * (got as f64 / of as f64 - want).powi(2)
    };
    let mut total = 0.0;
    if let Some(c) = coda {
        let first = project.cluster.get(&c).map_or(c, |p| p.0);
        total += gap(f.coda_gap) + share(f.coda_h, variant.draw.1, first, 3);
    }
    if let Some(v) = slots.vert {
        total += gap(f.vert_gap) + share(f.vert_w, variant.draw.0, v, 2);
    }
    if let Some(h) = slots.horz {
        total += gap(f.horz_gap) + share(f.horz_h, variant.draw.1, h, 3);
    }
    total
}

fn choose_frame(pieces: &mut Pieces, vowel: char, coda: Option<char>) -> Option<FrameChoice> {
    let project = pieces.project;
    let variant = pieces.variant;
    let pen = variant.pen;
    let slots = project.slots(vowel);
    let (width, height) = variant.draw;
    // only sizes near the preferred share are worth trying
    let range = |used: bool, jamo: Option<char>, axis: usize, of: usize, min: usize, spread: usize| -> Vec<usize> {
        let Some(jamo) = jamo.filter(|_| used) else { return vec![0] };
        let want = ((1.0 - project.rest(jamo).map_or(0.5, |r| r[axis])) * of as f64).round() as usize;
        (want.saturating_sub(spread).max(min)..=(want + spread).min(of)).collect()
    };
    let gaps = |used: bool| if used { (0..=pen.gap).rev().collect::<Vec<_>>() } else { vec![0] };
    let first_coda = coda.map(|c| project.cluster.get(&c).map_or(c, |p| p.0));
    let form = onset_form(&slots);
    let big = width / 8;

    let mut all: Vec<(Frame, f64, f64)> = Vec::new();
    for coda_h in range(coda.is_some(), first_coda, 3, height, pen.ty, 2 * big) {
        for coda_gap in gaps(coda.is_some()) {
            for vert_w in range(slots.vert.is_some(), slots.vert, 2, width, pen.tx, big + 1) {
                for vert_gap in gaps(slots.vert.is_some()) {
                    for horz_h in range(slots.horz.is_some(), slots.horz, 3, height, pen.ty, big + 1) {
                        for horz_gap in gaps(slots.horz.is_some()) {
                            let frame = Frame {
                                coda_h,
                                coda_gap,
                                vert_w,
                                vert_gap,
                                horz_h,
                                horz_gap,
                            };
                            let Some(boxes) = boxes(project, variant, &slots, coda, frame) else { continue };
                            let mut penalty = frame_penalty(project, pieces.cache.weights, variant, &slots, coda, frame);
                            if coda.is_some() {
                                // onset and coda of one syllable should be about the same height
                                penalty += BALANCE * boxes[3].unwrap().h.abs_diff(frame.coda_h) as f64;
                            }
                            let mut shared = penalty;
                            for (jamo, b, form) in [(coda, boxes[0], Form::Coda), (slots.vert, boxes[1], Form::Vowel), (slots.horz, boxes[2], Form::Vowel)] {
                                if let (Some(j), Some(b)) = (jamo, b) {
                                    shared += pieces.get(j, form, b.w, b.h).cost();
                                }
                            }
                            let onset = boxes[3].unwrap();
                            let onsets = pieces.onset_sum(form, onset.w, onset.h);
                            all.push((frame, penalty, onsets + ONSETS.len() as f64 * shared));
                        }
                    }
                }
            }
        }
    }
    // ties keep the enumeration order: wider gaps before narrower, smaller parts before larger
    all.sort_by(|a, b| a.2.total_cmp(&b.2));
    let (frame, penalty, total) = *all.first()?;
    Some(FrameChoice {
        frame,
        penalty,
        total,
        others: all.iter().skip(1).take(4).map(|a| (a.0, a.2)).collect(),
    })
}

#[derive(Debug)]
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
}

pub fn decompose(c: char) -> (char, char, Option<char>) {
    let i = c as usize - 0xAC00;
    (ONSETS[i / 588], VOWELS[i / 28 % 21], (!i.is_multiple_of(28)).then(|| CODAS[i % 28 - 1]))
}

pub fn syllables() -> impl Iterator<Item = char> {
    '가'..='힣'
}

fn typeset_variant(project: &Project, variant: &Variant, cache: &Cache) -> Result<Font, Diag> {
    let mut pieces = Pieces::new(project, variant, cache);
    let mut frames: HashMap<(char, Option<char>), Arc<FrameChoice>> = HashMap::new();
    let mut glyphs = Vec::with_capacity(11172);
    for c in syllables() {
        let (onset, vowel, coda) = decompose(c);
        let slots = project.slots(vowel);
        let fail = |what: String| {
            Diag::error(
                &project.jamo[&onset.to_string()].file,
                1,
                format!("cannot compose `{c}` in variant `{}`: {what}", variant.id),
            )
        };
        let frame = match frames.entry((vowel, coda)) {
            Entry::Occupied(e) => e.get().clone(),
            Entry::Vacant(e) => {
                let choice = choose_frame(&mut pieces, vowel, coda).ok_or_else(|| fail("no frame fits the drawing area".into()))?;
                e.insert(Arc::new(choice)).clone()
            }
        };
        let places = boxes(project, variant, &slots, coda, frame.frame).expect("a chosen frame has boxes");
        let mut bitmap = Bitmap::new(variant.draw.0, variant.draw.1);
        let mut parts = Vec::new();
        let mut score = -frame.penalty;
        let mut corners = (Vec::new(), Vec::new());
        let jamo = [(coda, Form::Coda), (slots.vert, Form::Vowel), (slots.horz, Form::Vowel), (Some(onset), onset_form(&slots))];
        for ((jamo, form), place) in jamo.into_iter().zip(places) {
            let (Some(jamo), Some(r)) = (jamo, place) else { continue };
            let piece = pieces.get(jamo, form, r.w, r.h);
            let drawn = piece.bitmap().ok_or_else(|| fail(format!("`{jamo}` does not fit {}x{}", r.w, r.h)))?;
            bitmap.blit(drawn, r.x, r.y);
            score -= piece.cost();
            if piece.replaced.is_none() {
                let best = &piece.candidates[0];
                corners.0.extend(best.top_left.iter().map(|p| (p.0 + r.x, p.1 + r.y)));
                corners.1.extend(best.bottom_left.iter().map(|p| (p.0 + r.x, p.1 + r.y)));
            }
            parts.push((r, piece));
        }
        if variant.iyagi_corner {
            for (x, y) in corners.0 {
                if x >= 1 && (x < 2 || !bitmap.get(x - 2, y)) {
                    bitmap.set(x - 1, y);
                }
            }
            for (x, y) in corners.1 {
                bitmap.clear(x, y);
            }
        }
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
    Ok(Font { variant: variant.clone(), glyphs })
}

/// Every variant of the project, one thread each.
pub fn typeset(project: &Project, cache: &Cache) -> Result<Vec<Font>, Diag> {
    std::thread::scope(|scope| {
        let running: Vec<_> = project.variants.iter().map(|v| scope.spawn(move || typeset_variant(project, v, cache))).collect();
        running.into_iter().map(|t| t.join().expect("typesetting thread panicked")).collect()
    })
}
