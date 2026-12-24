fn main() {
    let dir = std::path::Path::new("fonts/bitkodi");
    let files = bitkodi::project::read_dir(dir).unwrap();
    let (project, diags) = bitkodi::project::load(&files, "");
    for d in &diags {
        eprintln!("{d}");
    }
    let project = project.unwrap();
    let cache = Default::default();
    let start = std::time::Instant::now();
    let fonts = bitkodi::typeset::typeset(&project, &cache).unwrap();
    eprintln!("{:?}", start.elapsed());
    for f in &fonts {
        println!("== {}", f.variant.id);
        for c in std::env::args().nth(1).unwrap_or("를각한글뷁쀍괜의없읽홍춤".into()).chars() {
            println!("{c}\n{}", f.glyphs[c as usize - 0xAC00].bitmap.text());
        }
    }
}
