use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bitkodi::audit::audit;
use bitkodi::check::{check_dir, duplicates, lowest};

const USAGE: &str = "usage:
  bitkodi build  [PROJECT] [--out DIR]
  bitkodi check  [PROJECT]
  bitkodi review [PROJECT] [--base REV] [--port PORT]
PROJECT defaults to fonts/bitkodi";

struct Args {
    command: String,
    project: PathBuf,
    out: PathBuf,
    base: String,
    port: u16,
}

fn parse() -> Option<Args> {
    let mut args = std::env::args().skip(1);
    let command = args.next()?;
    let mut parsed = Args {
        command,
        project: "fonts/bitkodi".into(),
        out: "out".into(),
        base: "HEAD".into(),
        port: 4173,
    };
    let mut positional = 0;
    while let Some(arg) = args.next() {
        match (parsed.command.as_str(), arg.as_str()) {
            ("build", "--out") => parsed.out = args.next()?.into(),
            ("review", "--base") => parsed.base = args.next()?,
            ("review", "--port") => parsed.port = args.next()?.parse().ok()?,
            (_, a) if !a.starts_with('-') && positional == 0 => {
                positional += 1;
                parsed.project = a.into();
            }
            _ => return None,
        }
    }
    Some(parsed)
}

fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// `numGlyphs` of the `maxp` table.
fn glyph_count(font: &[u8]) -> u16 {
    let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
    let record = font[12..12 + 16 * tables].chunks(16).find(|r| &r[..4] == b"maxp").expect("maxp");
    let at = u32::from_be_bytes([record[8], record[9], record[10], record[11]]) as usize;
    u16::from_be_bytes([font[at + 4], font[at + 5]])
}

fn run(args: &Args) -> Result<bool, String> {
    if args.command == "review" {
        bitkodi::review::serve(&args.project, &args.base, args.port)?;
        return Ok(true);
    }
    let checked = check_dir(&args.project, &Default::default());
    for d in &checked.diags {
        eprintln!("{d}");
    }
    let errors = checked.diags.iter().filter(|d| !d.warning).count();
    let Some((project, fonts)) = checked.result else {
        eprintln!("{errors} error(s), {} warning(s)", checked.diags.len() - errors);
        return Ok(false);
    };
    // a font too large to write is an error of `check` as much as of `build`
    let mut files = Vec::new();
    for font in &fonts {
        let v = &font.variant;
        let emoji = checked.emoji.scaled(v.emoji, v.draw.0);
        for (suffix, write) in [("", bitkodi::ttf::write as fn(_, _, _, _) -> _), ("-Proportional", bitkodi::ttf::write_proportional)] {
            let bytes = write(font, &emoji, &v.name, project.timestamp).map_err(|e| format!("variant `{}`: {e}", v.id))?;
            files.push((format!("{}-{}{suffix}.ttf", project.name, v.id), bytes));
        }
    }
    if args.command == "check" {
        println!("ok: {} variants x 11172 syllables, {} warning(s)", fonts.len(), checked.diags.len());
        for font in &fonts {
            let a = audit(font);
            // the engine judges readability only where there is a stroke to thin
            let unreadable = match bitkodi::engine::thick(font.variant.pen) {
                true => format!("{} unreadable", a.unreadable.len()),
                false => "unreadable not judged".to_string(),
            };
            println!(
                "{}: {} syllables with a thinned stroke, {} with a stroke not shown, {} identical to another, {unreadable}",
                font.variant.id,
                a.thinned.len(),
                a.dropped.len(),
                a.identical.len()
            );
        }
        return Ok(true);
    }
    std::fs::create_dir_all(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    for (file, bytes) in &files {
        let path = args.out.join(file);
        save(&path, bytes)?;
        println!("{} {} bytes, {} glyphs", path.display(), bytes.len(), glyph_count(bytes));
    }
    for font in &fonts {
        let v = &font.variant;

        let groups = duplicates(font);
        let syllables: usize = groups.iter().map(Vec::len).sum();
        let mut report = format!("{} groups, {syllables} syllables\n", groups.len());
        for g in &groups {
            writeln!(report, "{}", g.iter().collect::<String>()).unwrap();
        }
        let duplicates_path = args.out.join(format!("duplicates-{}.txt", v.id));
        save(&duplicates_path, report.as_bytes())?;

        let mut report = String::new();
        for i in lowest(font, 100) {
            let g = &font.glyphs[i];
            writeln!(report, "{} {:.2}\n{}", g.char, g.score, g.bitmap.text()).unwrap();
        }
        save(&args.out.join(format!("lowest-{}.txt", v.id)), report.as_bytes())?;
        println!("{}: identical: {} groups / {syllables} syllables ({})", v.id, groups.len(), duplicates_path.display());
    }
    Ok(true)
}

fn main() -> ExitCode {
    let Some(args) = parse().filter(|a| ["build", "check", "review"].contains(&a.command.as_str())) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
