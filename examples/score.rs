//! Grades the engine (overrides off) against `testdata/ref`.
//! `cargo run --release --example score`

use std::collections::BTreeSet;
use std::path::Path;

use bitkodi::engine::Weights;
use bitkodi::project::{self, Project};
use bitkodi::typeset::{typeset, Cache, Form, Pieces};

struct Entry {
    jamo: char,
    width: usize,
    height: usize,
    rows: String,
    contexts: Vec<Form>,
}

fn entries(file: &str) -> Vec<Entry> {
    file.lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let contexts = f[4]
                .split(',')
                .map(|c| match c {
                    "side" => Form::Side,
                    "below" => Form::Below,
                    "coda" => Form::Coda,
                    other => panic!("unknown context {other}"),
                })
                .collect();
            Entry {
                jamo: f[0].chars().next().unwrap(),
                width: f[1].parse().unwrap(),
                height: f[2].parse().unwrap(),
                rows: f[3].into(),
                contexts,
            }
        })
        .collect()
}

struct Grade {
    any: bool,
    every: bool,
    drawn: Vec<(Form, String)>,
}

fn grade(project: &Project, weights: Weights, entries: &[Entry]) -> Vec<Grade> {
    let cache = Cache::with_weights(weights);
    let variant = project.variants.iter().find(|v| v.id == "8").expect("variant 8");
    let mut pieces = Pieces::new(project, variant, &cache);
    entries
        .iter()
        .map(|e| {
            let drawn: Vec<(Form, String)> = e
                .contexts
                .iter()
                .map(|&f| {
                    let piece = pieces.get(e.jamo, f, e.width, e.height);
                    let text = piece.bitmap().map_or(String::new(), |b| b.text().trim_end().replace('\n', "/"));
                    (f, text)
                })
                .collect();
            Grade {
                any: drawn.iter().any(|d| d.1 == e.rows),
                every: drawn.iter().all(|d| d.1 == e.rows),
                drawn,
            }
        })
        .collect()
}

fn grid() -> Vec<Weights> {
    let d = Weights::default();
    let mut out = vec![d];
    for straddle in [1.2, 1.6, 2.0] {
        for drop in [2.4, 3.0, 4.0] {
            for hidden in [0.5, 1.5, 2.5] {
                for blot in [0.0, 2.0] {
                    for relief in [0.2, 0.6, 1.0] {
                        for proportion in [2.0, 4.0, 8.0] {
                            out.push(Weights {
                                straddle,
                                thin: straddle + 0.3,
                                drop,
                                hidden,
                                blot,
                                relief,
                                proportion,
                                ..d
                            });
                        }
                    }
                }
            }
        }
    }
    out
}

/// Combinations outside the graded set: compared and reported, never tuned on.
fn other_pieces(project: &Project) {
    let entries = entries(include_str!("../testdata/ref/dalmoori-other.txt"));
    let graded = grade(project, Weights::default(), &entries);
    println!("\n== other dalmoori pieces: {}/{} identical", graded.iter().filter(|g| g.any).count(), entries.len());
    let groups = [
        ("graded consonants, other widths", "ㄱㄴㄷㄹㅁㅂㅋㅌ"),
        ("ㅍ", "ㅍ"),
        ("slants and circles ㅅㅇㅈㅊㅎ", "ㅅㅇㅈㅊㅎ"),
        ("double consonants", "ㄲㄸㅃㅆㅉ"),
        ("compound codas", "ㄳㄵㄶㄺㄻㄼㄽㄾㄿㅀㅄ"),
    ];
    for (name, set) in groups {
        let of: Vec<usize> = (0..entries.len()).filter(|&i| set.contains(entries[i].jamo)).collect();
        // pixel agreement of the first context, so that near misses show
        let (mut same, mut all) = (0, 0);
        for &i in &of {
            let want = entries[i].rows.replace('/', "");
            let got = graded[i].drawn[0].1.replace('/', "");
            same += want.chars().zip(got.chars()).filter(|(a, b)| a == b).count();
            all += want.len();
        }
        println!(
            "{name}: {}/{} identical, {:.0}% of pixels equal",
            of.iter().filter(|&&i| graded[i].any).count(),
            of.len(),
            100.0 * same as f64 / all as f64
        );
    }
    let mut report = String::new();
    for (e, g) in entries.iter().zip(&graded).filter(|(_, g)| !g.any) {
        let (form, got) = &g.drawn[0];
        report += &format!("{} {}x{} {}: dalmoori | engine\n", e.jamo, e.width, e.height, form.name());
        for (a, b) in e.rows.split('/').zip(got.split('/')) {
            report += &format!("    {a} | {b}\n");
        }
    }
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("dalmoori-other-mismatches.txt"), report).unwrap();
    println!("mismatches: out/dalmoori-other-mismatches.txt");
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi");
    let (project, diags) = project::load(&project::read_dir(&dir).expect("project files"), "fonts/bitkodi/");
    let mut project = project.unwrap_or_else(|| panic!("{diags:?}"));
    project.overrides.clear();
    let entries = entries(include_str!("../testdata/ref/dalmoori-graded.txt"));

    let graded = grade(&project, Weights::default(), &entries);
    let any = graded.iter().filter(|g| g.any).count();
    let all = graded.iter().filter(|g| g.every).count();
    let short: Vec<usize> = (0..entries.len()).filter(|&i| entries[i].height <= 5).collect();
    let distinct: BTreeSet<&str> = entries.iter().zip(&graded).filter(|(_, g)| g.any).map(|(e, _)| e.rows.as_str()).collect();
    println!("== dalmoori consonants (variant 8, overrides off)");
    println!("entries matched (any context): {any}/{}", entries.len());
    println!(
        "distinct bitmaps matched:      {}/{}",
        distinct.len(),
        entries.iter().map(|e| &e.rows).collect::<BTreeSet<_>>().len()
    );
    println!("matched in every context:      {all}/{}", entries.len());
    println!("heights 2..5 only:             {}/{}", short.iter().filter(|&&i| graded[i].any).count(), short.len());
    for (e, g) in entries.iter().zip(&graded).filter(|(_, g)| !g.every) {
        println!("\n{} height {} {}", e.jamo, e.height, if g.any { "(matched in some context only)" } else { "MISMATCH" });
        for (form, drawn) in g.drawn.iter().filter(|d| d.1 != e.rows) {
            println!("  context {}: want | got", form.name());
            for (a, b) in e.rows.split('/').zip(drawn.split('/')) {
                println!("    {a} | {b}");
            }
        }
    }

    other_pieces(&project);

    println!("\n== leave one consonant out");
    let results: Vec<Vec<bool>> = std::thread::scope(|s| {
        let grid = grid();
        let (project, entries) = (&project, &entries);
        let threads: Vec<_> = grid
            .chunks(grid.len().div_ceil(8))
            .map(|chunk| {
                let chunk = chunk.to_vec();
                s.spawn(move || {
                    chunk
                        .into_iter()
                        .map(|w| grade(project, w, entries).into_iter().map(|g| g.any).collect())
                        .collect::<Vec<Vec<bool>>>()
                })
            })
            .collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    println!("weight sets tried: {}", results.len());
    // weight sets tied on the other seven are equally defensible, so none of them may be picked
    // for the held out one: the totals are the worst and the mean over each tie
    let (mut worst_total, mut mean_total) = (0, 0.0);
    for jamo in "ㄱㄴㄷㄹㅁㅂㅋㅌ".chars() {
        let count = |r: &Vec<bool>, held: bool| entries.iter().zip(r).filter(|(e, ok)| (e.jamo == jamo) == held && **ok).count();
        let top = results.iter().map(|r| count(r, false)).max().unwrap();
        let tied: Vec<usize> = results.iter().filter(|r| count(r, false) == top).map(|r| count(r, true)).collect();
        let worst = *tied.iter().min().unwrap();
        let mean = tied.iter().sum::<usize>() as f64 / tied.len() as f64;
        worst_total += worst;
        mean_total += mean;
        let of = entries.iter().filter(|e| e.jamo == jamo).count();
        println!(
            "{jamo}: trained {top}/{} | held out of {of}: worst {worst}, mean {mean:.1}, best {} (tied weight sets: {})",
            entries.len() - of,
            tied.iter().max().unwrap(),
            tied.len()
        );
    }
    println!("held out total: worst {worst_total}/{n}, mean {mean_total:.1}/{n}", n = entries.len());
    println!(
        "only straddle, thin, drop, hidden, blot, relief and proportion move in the grid. squeeze, merge, shorten, \
         symmetry, broken, counter, thin_inner, thin_vertical, thin_flat, share, fused and distinct are fixed, \
         so this says nothing about them."
    );

    println!("\n== DOSIyagi Boldface 16 (variant 16 and 8x2)");
    let iyagi: Vec<Vec<u32>> = include_str!("../testdata/ref/iyagi-bold-16.txt")
        .lines()
        .map(|l| {
            let hex = &l[5..];
            // bit x = column x
            (0..16)
                .map(|y| u32::from(u16::from_str_radix(&hex[y * 4..y * 4 + 4], 16).unwrap().reverse_bits()))
                .collect()
        })
        .collect();
    for corner in [true, false] {
        let mut styled = project.clone();
        styled.variants.iter_mut().filter(|v| v.id == "16").for_each(|v| v.iyagi_corner = corner);
        for font in typeset(&styled, &Cache::default()).expect("typeset") {
            if font.variant.id == "8" || (!corner && font.variant.id != "16") {
                continue;
            }
            let measure = |dx: usize, dy: usize| {
                let (mut exact, mut both, mut either, mut same) = (0usize, 0u64, 0u64, 0u64);
                for (glyph, want) in font.glyphs.iter().zip(&iyagi) {
                    let mut got = vec![0u32; 16];
                    for (y, row) in glyph.bitmap.rows.iter().enumerate() {
                        got[y + dy] = row << dx;
                    }
                    exact += usize::from(got == *want);
                    for (a, b) in got.iter().zip(want) {
                        both += u64::from((a & b).count_ones());
                        either += u64::from((a | b).count_ones());
                        same += u64::from(16 - ((a ^ b) & 0xffff).count_ones());
                    }
                }
                (exact, both as f64 / either as f64, same as f64 / (11172.0 * 256.0))
            };
            // one global alignment of our 14x14 area inside their 16x16 cell
            let (dx, dy) = (0..3)
                .flat_map(|x| (0..3).map(move |y| (x, y)))
                .max_by(|a, b| measure(a.0, a.1).1.total_cmp(&measure(b.0, b.1).1))
                .unwrap();
            let (exact, iou, same) = measure(dx, dy);
            println!(
                "variant {} corner={corner} offset=({dx},{dy}): identical syllables {exact}/11172, ink overlap (both/either) {:.1}%, equal pixels of 16x16 {:.1}%",
                font.variant.id,
                iou * 100.0,
                same * 100.0
            );
        }
    }
}
