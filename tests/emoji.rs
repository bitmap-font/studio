//! Emoji: the pictures that come out of FreeType (COLR) and of the SVG documents are those of the
//! sources, and HarfBuzz reaches them through cmap 12 and 14 and the ligatures.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::emoji::Picture;
use bitkodi::engine::Bitmap;
use common::{copy_project, run, source_project, Temp};
use freetype::face::LoadFlag;
use harfbuzz_sys as hb;

extern "C" {
    // hb-ot-color.h, missing from the bindings
    fn hb_ot_color_glyph_reference_svg(face: *mut hb::hb_face_t, glyph: u32) -> *mut hb::hb_blob_t;
}

type Rgb = [u8; 3];
/// rows of pixels, `None` transparent
type Image = Vec<Vec<Option<Rgb>>>;

const COLOURS: [(u8, Rgb); 5] = [(b'r', [220, 20, 40]), (b'g', [0, 160, 60]), (b'b', [10, 60, 230]), (b'y', [250, 200, 0]), (b'k', [1, 2, 3])];

/// A picture unlike that of any other `seed`, with several colours, holes and diagonal neighbours.
fn picture(size: usize, seed: usize) -> Image {
    (0..size)
        .map(|y| {
            (0..size)
                .map(|x| {
                    let v = (x * x + 3 * y + x * y * (seed + 1) + seed) % 7;
                    COLOURS.get(v).map(|c| c.1)
                })
                .collect()
        })
        .collect()
}

/// The palette of `COLOURS`; a file made of it has its first label on line 7.
fn palette() -> String {
    let colours: String = COLOURS.iter().map(|(c, [r, g, b])| format!("    {} #{r:02x}{g:02x}{b:02x}\n", *c as char)).collect();
    format!("color.palette:\n{colours}")
}

/// `1f44d-1f3fd` as a YAFF label.
fn label(name: &str) -> String {
    name.split('-').map(|c| format!("u+{c}")).collect::<Vec<_>>().join(", ")
}

/// A source file holding `image` as the bitmap of `name` in its size.
fn bitmap(name: &str, image: &Image) -> String {
    let rows: String = image
        .iter()
        .map(|row| {
            let letters = row.iter().map(|p| p.map_or('.', |rgb| COLOURS.iter().find(|c| c.1 == rgb).unwrap().0 as char));
            format!("    {}\n", letters.collect::<String>())
        })
        .collect();
    let size = image.len();
    format!("{}{}@{size}x{size}:\n{rows}", palette(), label(name))
}

fn write_source(project: &Path, file: &str, text: &str) {
    std::fs::create_dir_all(project.join("emoji")).unwrap();
    std::fs::write(project.join("emoji").join(file), text).unwrap();
}

/// `name` drawn as `image`, in `emoji/<name>.<size>.yaff`.
fn write_picture(project: &Path, name: &str, image: &Image) {
    write_source(project, &format!("{name}.{}.yaff", image.len()), &bitmap(name, image));
}

/// Drawn in both sizes. The keycap waits: there is no picture of U+20E3.
const NAMES: [&str; 21] = [
    "1f600",
    "2764-fe0f",
    "1f44d",
    "1f44d-1f3fd",
    "1f3fd",
    "1f1f0",
    "1f1f7",
    "1f1f0-1f1f7",
    "1f468",
    "1f468-200d-1f469-200d-1f467",
    "31-fe0f-20e3",
    "2764-fe0f-200d-1f525",
    "1f3f3-fe0f-200d-1f308",
    "2640",
    "1f3c3-200d-2640-fe0f",
    "1f3f3-fe0f",
    "1f469",
    "1f467",
    "1f525",
    "1f308",
    "1f3c3",
];
/// drawn in 14x14 only
const ONE_SIZE: &str = "1f680";

fn project(tag: &str) -> Temp {
    let temp = Temp::new(tag);
    copy_project(&temp.0);
    for size in [14, 7] {
        for (seed, name) in NAMES.iter().enumerate() {
            write_picture(&temp.0, name, &picture(size, seed));
        }
    }
    write_picture(&temp.0, ONE_SIZE, &picture(14, NAMES.len()));
    temp
}

/// The picture a variant shows: 7x7 doubled in `8x2`.
fn expected(variant: &str, name: &str) -> Image {
    let size = if variant == "16" { 14 } else { 7 };
    let seed = NAMES.iter().position(|&n| n == name).unwrap_or(NAMES.len());
    let factor = if variant == "8x2" { 2 } else { 1 };
    let small = picture(size, seed);
    (0..size * factor).map(|y| (0..size * factor).map(|x| small[y / factor][x / factor]).collect()).collect()
}

struct Shaper {
    blob: *mut hb::hb_blob_t,
    face: *mut hb::hb_face_t,
    font: *mut hb::hb_font_t,
    _file: Vec<u8>,
}

impl Shaper {
    fn new(file: Vec<u8>) -> Shaper {
        unsafe {
            let blob = hb::hb_blob_create(file.as_ptr().cast(), file.len() as u32, hb::HB_MEMORY_MODE_READONLY, std::ptr::null_mut(), None);
            let face = hb::hb_face_create(blob, 0);
            let font = hb::hb_font_create(face);
            Shaper { blob, face, font, _file: file }
        }
    }

    /// (glyph, advance) pairs
    fn shape(&self, text: &str) -> Vec<(u32, i32)> {
        unsafe {
            let buffer = hb::hb_buffer_create();
            hb::hb_buffer_add_utf8(buffer, text.as_ptr().cast(), text.len() as i32, 0, text.len() as i32);
            hb::hb_buffer_guess_segment_properties(buffer);
            hb::hb_shape(self.font, buffer, std::ptr::null(), 0);
            let mut n = 0;
            let infos = std::slice::from_raw_parts(hb::hb_buffer_get_glyph_infos(buffer, &mut n), n as usize);
            let positions = std::slice::from_raw_parts(hb::hb_buffer_get_glyph_positions(buffer, &mut n), n as usize);
            let out = infos.iter().zip(positions).map(|(i, p)| (i.codepoint, p.x_advance)).collect();
            hb::hb_buffer_destroy(buffer);
            out
        }
    }

    /// The one glyph the text becomes, as wide as a syllable.
    fn glyph(&self, text: &str) -> u32 {
        let shaped = self.shape(text);
        assert_eq!(shaped.len(), 1, "{text:?} shapes to {shaped:?}");
        assert_ne!(shaped[0].0, 0, "{text:?} is .notdef");
        assert_eq!(shaped[0].1, self.shape("가")[0].1, "advance of {text:?}");
        shaped[0].0
    }

    fn svg(&self, glyph: u32) -> String {
        unsafe {
            let blob = hb_ot_color_glyph_reference_svg(self.face, glyph);
            let mut length = 0;
            let data = hb::hb_blob_get_data(blob, &mut length);
            let text = match length {
                0 => String::new(),
                _ => std::str::from_utf8(std::slice::from_raw_parts(data.cast::<u8>(), length as usize)).unwrap().to_string(),
            };
            hb::hb_blob_destroy(blob);
            text
        }
    }
}

impl Drop for Shaper {
    fn drop(&mut self) {
        unsafe {
            hb::hb_font_destroy(self.font);
            hb::hb_face_destroy(self.face);
            hb::hb_blob_destroy(self.blob);
        }
    }
}

/// FreeType's picture of a glyph, COLR layers composited, as (column, row from the ascent, BGRA).
fn freetype_pixels(face: &freetype::Face, glyph: u32, ascent: i32) -> Vec<(i32, i32, [u8; 4])> {
    face.load_glyph(glyph, LoadFlag::RENDER | LoadFlag::COLOR | LoadFlag::NO_HINTING).unwrap();
    let slot = face.glyph();
    let bitmap = slot.bitmap();
    let colour = matches!(bitmap.pixel_mode().unwrap(), freetype::bitmap::PixelMode::Bgra);
    let mut out = Vec::new();
    for row in 0..bitmap.rows() {
        for col in 0..bitmap.width() {
            let at = (row * bitmap.pitch() + col * if colour { 4 } else { 1 }) as usize;
            let pixel = match colour {
                true => bitmap.buffer()[at..at + 4].try_into().unwrap(),
                // a glyph without layers is painted in the text colour, black here
                false => [0, 0, 0, bitmap.buffer()[at]],
            };
            if pixel[3] != 0 {
                out.push((slot.bitmap_left() + col, ascent - slot.bitmap_top() + row, pixel));
            }
        }
    }
    out
}

fn freetype_image(face: &freetype::Face, glyph: u32, side: usize) -> Image {
    let mut image: Image = vec![vec![None; side]; side];
    for (x, y, [b, g, r, a]) in freetype_pixels(face, glyph, side as i32) {
        assert_eq!(a, 255, "pixel ({x}, {y}) is partly covered");
        image[y as usize][x as usize] = Some([r, g, b]);
    }
    image
}

/// (colour, contours) of every `<path>`, in painting order, in font units with y down.
type Path2 = (Rgb, Vec<Vec<(i32, i32)>>);

fn paths(svg: &str) -> Vec<Path2> {
    svg.split("<path fill=\"#")
        .skip(1)
        .map(|p| {
            let rgb = [0, 2, 4].map(|i| u8::from_str_radix(&p[i..i + 2], 16).unwrap());
            let d = p.split("d=\"").nth(1).unwrap().split('"').next().unwrap();
            let contours = d
                .split_terminator('Z')
                .map(|contour| {
                    let numbers: Vec<i32> = contour.split(['M', 'L', ' ']).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect();
                    numbers.chunks(2).map(|c| (c[0], c[1])).collect()
                })
                .collect();
            (rgb, contours)
        })
        .collect()
}

/// Nonzero winding at a point, as SVG fills by default.
fn inside(contours: &[Vec<(i32, i32)>], x: f64, y: f64) -> bool {
    let mut winding = 0;
    for c in contours {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            let (ax, ay, bx, by) = (a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64);
            if (ay <= y) != (by <= y) && ax + (y - ay) / (by - ay) * (bx - ax) > x {
                winding += if by > ay { 1 } else { -1 };
            }
        }
    }
    winding != 0
}

/// The pixels of an SVG glyph, checking on the way that the layers leave no seam.
fn svg_image(svg: &str, side: usize, unit: i32) -> Image {
    let drawn = paths(svg);
    let mut image: Image = vec![vec![None; side]; side];
    for (y, row) in image.iter_mut().enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            // the drawing area ends at the baseline
            let (px, py) = ((x as f64 + 0.5) * unit as f64, (y as f64 + 0.5 - side as f64) * unit as f64);
            let painted: Vec<bool> = drawn.iter().map(|p| inside(&p.1, px, py)).collect();
            let top = painted.iter().rposition(|&p| p);
            // no seams: whatever is painted is painted by every layer below as well
            assert!(top.is_none_or(|top| painted[..top].iter().all(|&p| p)), "({x}, {y})");
            *pixel = top.map(|i| drawn[i].0);
        }
    }
    image
}

#[test]
fn colr_and_svg_draw_the_pictures_and_shaping_reaches_them() {
    let temp = project("emoji");
    // what U+2764 is without U+FE0F: drawn by hand here, so that it can be told from the silhouette
    for size in [14, 7] {
        let rows = "    @......\n".repeat(7);
        let rows = if size == 7 { rows } else { "    @@............\n".repeat(14) };
        write_source(&temp.0, &format!("heart-mono.{size}.yaff"), &format!("u+2764@{size}x{size}.mono:\n{rows}"));
    }
    let dirs = [Temp::new("emoji-a"), Temp::new("emoji-b")];
    for dir in &dirs {
        let result = run(&["build", temp.0.to_str().unwrap(), "--out", dir.0.to_str().unwrap()]);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    }
    let library = freetype::Library::init().unwrap();
    let cases = [
        ("\u{1F600}", "1f600"),
        ("\u{1F600}\u{FE0F}", "1f600"),
        ("\u{2764}\u{FE0F}", "2764-fe0f"),
        ("\u{1F44D}", "1f44d"),
        ("\u{1F44D}\u{1F3FD}", "1f44d-1f3fd"),
        ("\u{1F1F0}\u{1F1F7}", "1f1f0-1f1f7"),
        ("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", "1f468-200d-1f469-200d-1f467"),
        ("\u{2764}\u{FE0F}\u{200D}\u{1F525}", "2764-fe0f-200d-1f525"),
        ("\u{2764}\u{200D}\u{1F525}", "2764-fe0f-200d-1f525"),
        ("\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}", "1f3f3-fe0f-200d-1f308"),
        ("\u{1F3C3}\u{200D}\u{2640}\u{FE0F}", "1f3c3-200d-2640-fe0f"),
    ];
    for (variant, side, cell) in [("8", 7, 8), ("8x2", 14, 16), ("16", 14, 16)] {
        let name = format!("Bitkodi-{variant}.ttf");
        let file = std::fs::read(dirs[0].0.join(&name)).unwrap();
        assert_eq!(file, std::fs::read(dirs[1].0.join(&name)).unwrap(), "{name} differs between two builds");
        let face = library.new_memory_face(file.clone(), 0).unwrap();
        face.set_pixel_sizes(0, cell).unwrap();
        let shaper = Shaper::new(file);
        let unit = 1024 / cell as i32;

        for (text, emoji) in cases {
            let glyph = shaper.glyph(text);
            let want = expected(variant, emoji);
            assert_eq!(freetype_image(&face, glyph, side), want, "COLR of {text:?} in {name}");

            let image = svg_image(&shaper.svg(glyph), side, unit);
            assert_eq!(image, want, "SVG of {text:?} in {name}");
        }

        // U+2764 is text unless U+FE0F asks for the picture
        let colour = shaper.glyph("\u{2764}\u{FE0F}");
        for text in ["\u{2764}", "\u{2764}\u{FE0E}"] {
            let mono = shaper.glyph(text);
            assert_ne!(mono, colour, "{text:?}");
            assert_eq!(shaper.svg(mono), "", "{text:?}");
            // the left column, two pixels wide at 14 and in the doubled 7 of 8x2
            let thick = side / 7;
            let column: Image = (0..side).map(|_| (0..side).map(|x| (x < thick).then_some([0; 3])).collect()).collect();
            assert_eq!(freetype_image(&face, mono, side), column, "{text:?} in {name}");
        }
        // cmap 12 and 14 as FreeType reads them
        assert!(face.get_char_index(0x1F600).is_some());
        assert_eq!(shaper.shape("\u{1F1F7}\u{1F1F0}").len(), 2, "not the flag");

        // drawn in one size only
        let rocket = shaper.shape("\u{1F680}")[0].0;
        match variant {
            "16" => assert_eq!(freetype_image(&face, rocket, side), expected(variant, ONE_SIZE)),
            _ => assert_eq!(rocket, 0, "{name} has no 7x7 rocket"),
        }
    }
}

/// Where two colours meet, the lower layer goes on under the upper one, so no background shows at
/// sizes that do not divide into pixels.
#[test]
fn colours_that_touch_leave_no_seam() {
    let temp = Temp::new("seam");
    copy_project(&temp.0);
    let halves: Image = (0..14).map(|y| (0..14).map(|x| Some(COLOURS[usize::from(x + y > 13)].1)).collect()).collect();
    write_picture(&temp.0, "1f600", &halves);
    let out = Temp::new("seam-out");
    assert!(run(&["build", temp.0.to_str().unwrap(), "--out", out.0.to_str().unwrap()]).status.success());
    let library = freetype::Library::init().unwrap();
    let face = library.new_face(out.0.join("Bitkodi-16.ttf"), 0).unwrap();
    for size in [17, 23, 31] {
        face.set_pixel_sizes(0, size).unwrap();
        let glyph = face.get_char_index(0x1F600).unwrap();
        let pixels: BTreeMap<(i32, i32), u8> = freetype_pixels(&face, glyph, size as i32).into_iter().map(|p| ((p.0, p.1), p.2[3])).collect();
        let around = |x, y| [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().all(|d| pixels.contains_key(&(x + d.0, y + d.1)));
        let holes: Vec<_> = pixels.iter().filter(|(&(x, y), &a)| a < 255 && around(x, y)).collect();
        assert!(holes.is_empty(), "size {size}: {holes:?}");
    }
}

#[test]
fn bad_sources_are_named_by_file_and_line() {
    let check = |text: &str| {
        let temp = project("bad");
        write_source(&temp.0, "zz.yaff", text);
        let out = run(&["check", temp.0.to_str().unwrap()]);
        let all = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(1), "{all}");
        let line = all.lines().find(|l| l.contains("error:")).unwrap().to_string();
        println!("{}", line.split_once("emoji/").map_or(line.as_str(), |l| l.1));
        line
    };
    let head = "color.palette:\n    Y #ffcc33\ncolor.canvas: 16 16\n";
    let shapes = |label: &str, shape: &str| format!("{head}{label}:\n    -\n\n    color.shapes:\n        {shape}\n");
    let rows = |label: &str, odd: &str| format!("{head}{label}:\n{}    {odd}\n", "    YYYYYYY\n".repeat(6));
    let square = "Y fill path d=\"M0 0 H16 V16 H0 Z\"";
    for (text, line, why) in [
        (shapes("u+1f601", "Q fill ellipse cx=8 cy=8 rx=8 ry=8"), 8, "no colour `Q` in color.palette"),
        (rows("u+1f601@7x7", "YYYQYYY"), 11, "no colour `Q` in color.palette"),
        (rows("u+1f601@7x7", "YYYYYY"), 11, "this row is 6 long, a `@7x7` row is 7"),
        (rows("u+1f601@14x14", "YYYYYYY"), 4, "a `@14x14` bitmap has 14 rows, this one 7"),
        (shapes("u+1f601", "Y line path d=\"M0 0 H17\""), 8, "point (17, 0) is outside the 16x16 canvas"),
        (shapes("u+1f601", "Y fill ellipse cx=2 cy=8 rx=4 ry=4"), 8, "point (-2, 4) is outside the 16x16 canvas"),
        (
            shapes("'❤️'", square) + "u+2764:\n    -\n\n    color.shapes:\n        Y fill path d=\"M0 0 H16 Z\"\n",
            9,
            "is the same emoji as",
        ),
        (rows("u+1f601@8x8", "YYYYYYY"), 4, "`@8x8` is not a picture size"),
        (rows("u+1f601@7x7@7x7", "YYYYYYY"), 4, "`@7x7@7x7` is not a picture size"),
        (shapes("smile", square), 4, "is not a character label"),
        (format!("{head}u+1f601:\n    YY\n    YY\n"), 5, "a bitmap needs its size in the label"),
        (format!("{head}u+1f601@7x7:\n{}", "    .......\n".repeat(7)), 4, "every pixel is transparent"),
        (format!("{head}u+1f601:\n    -\n    color.shapes:\n        {square}\n"), 6, "a blank line parts"),
        (
            format!("{head}u+1f601:\n    -\n\n    color.shapes:\n        # no\n        {square}\n"),
            8,
            "a comment starts in the first column",
        ),
        ("color.palette:\n    Y yellow\n".to_string(), 2, "a colour is a letter or digit and `#rrggbb`"),
    ] {
        let got = check(&text);
        assert!(got.contains(&format!("emoji/zz.yaff:{line}: error: ")) && got.contains(why), "{why} at {line}: {got}");
    }

    // and the same emoji in two files
    let twice = check(&format!("{}{}@7x7:\n{}", head, "u+2764", "    YYYYYYY\n".repeat(7)));
    assert!(twice.contains("zz.yaff:4: error: is the same emoji as") && twice.contains("2764-fe0f.7.yaff:7"), "{twice}");
}

/// Shapes give both sizes; a bitmap replaces them in its own size only. Labels may be quoted, stacked
/// or spelled out, and comments may stand anywhere in the first column.
#[test]
fn a_sized_bitmap_covers_the_shapes_in_that_size_only() {
    let temp = Temp::new("override");
    let shapes = "color.palette:\n    Y #ffcc33\n    K #332200\ncolor.canvas: 16 16\n\n\
                  '😀':\nu+1f601:\n    -\n\n    color.shapes:\n# between the shapes\n        \
                  Y fill ellipse cx=8 cy=8 rx=8 ry=8\n        K line path d=\"M5 5 V7\"\n";
    write_source(&temp.0, "a.yaff", shapes);
    let load = || {
        let (emoji, diags) = bitkodi::emoji::load(&temp.0, "");
        assert_eq!(diags, []);
        emoji
    };
    let drawn = load();
    let sevens = |e: &bitkodi::emoji::Emoji| e.sizes[&7][&vec![0x1F600]].pixels.clone();
    let fourteens = |e: &bitkodi::emoji::Emoji| e.sizes[&14][&vec![0x1F600]].pixels.clone();
    assert_eq!(sevens(&drawn), drawn.sizes[&7][&vec![0x1F601]].pixels);

    // one colour only: it cannot be what the shapes give
    let palette = "color.palette:\n    Y #ffcc33\n";
    write_source(&temp.0, "b.yaff", &format!("{palette}u+1f600@7x7:\n{}", "    Y.....Y\n".repeat(7)));
    let covered = load();
    let row = [Some([255, 204, 51]), None, None, None, None, None, Some([255, 204, 51])];
    assert_eq!(sevens(&covered), row.repeat(7));
    assert_eq!(fourteens(&covered), fourteens(&drawn));
    assert_eq!(covered.sizes[&7][&vec![0x1F601]].pixels, sevens(&drawn));
}

/// A shape a size cannot show is named with that size, unless a bitmap stands in for it there or
/// the drawing hides it itself.
#[test]
fn a_shape_that_a_size_loses_is_a_warning() {
    let temp = Temp::new("lost");
    // the dot is on the same lattice line as the edge of the bar over it at 7, not at 14
    let text = "color.palette:\n    Y #ffcc33\n    K #332200\ncolor.canvas: 16 16\nu+1f600:\n    -\n\n    color.shapes:\n        \
                Y fill path d=\"M0 0 H16 V16 H0 Z\"\n        \
                K fill path d=\"M7 7 H8 V8 H7 Z\"\n        \
                Y fill path d=\"M8.5 6 H10 V9 H8.5 Z\"\n        \
                Y fill path d=\"M2 2 H4 V4 H2 Z\"\n";
    write_source(&temp.0, "a.yaff", text);
    let messages = || bitkodi::emoji::load(&temp.0, "").1.iter().map(ToString::to_string).collect::<Vec<_>>();
    // the last shape repaints what is there already, which the drawing does not show either
    assert_eq!(messages(), ["emoji/a.yaff:10: warning: this shape does not show at 7x7; change it or draw a `@7x7` bitmap"]);
    let palette = "color.palette:\n    Y #ffcc33\n";
    write_source(&temp.0, "b.yaff", &format!("{palette}u+1f600@7x7:\n{}", "    YYYYYYY\n".repeat(7)));
    assert_eq!(messages(), [""; 0]);
}

/// The shapes of the test drawings through the CLI: COLR and SVG show what the rasteriser drew.
#[test]
fn a_font_built_from_shapes_shows_the_rasterised_pictures() {
    let temp = Temp::new("shapes");
    copy_project(&temp.0);
    write_source(&temp.0, "fixtures.yaff", include_str!("../testdata/emoji/fixtures.yaff"));
    let out = Temp::new("shapes-out");
    let result = run(&["build", temp.0.to_str().unwrap(), "--out", out.0.to_str().unwrap()]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let (emoji, _) = bitkodi::emoji::load(&temp.0, "");
    assert!(emoji.sizes[&7].len() >= 6);
    let library = freetype::Library::init().unwrap();
    let mut compared = 0;
    for (variant, side, cell, size) in [("8", 7, 8, 7), ("8x2", 14, 16, 7), ("16", 14, 16, 14)] {
        let file = std::fs::read(out.0.join(format!("Bitkodi-{variant}.ttf"))).unwrap();
        let face = library.new_memory_face(file.clone(), 0).unwrap();
        face.set_pixel_sizes(0, cell).unwrap();
        let shaper = Shaper::new(file);
        for (sequence, picture) in &emoji.sizes[&size] {
            let mut text: String = sequence.iter().map(|&c| char::from_u32(c).unwrap()).collect();
            // U+2764 is text until U+FE0F asks
            if sequence == &[0x2764] {
                text.push('\u{FE0F}');
            }
            let glyph = shaper.glyph(&text);
            let factor = side / size;
            let want: Image = (0..side).map(|y| (0..side).map(|x| picture.get(x / factor, y / factor)).collect()).collect();
            assert_eq!(freetype_image(&face, glyph, side), want, "COLR of {text} in {variant}");
            assert_eq!(svg_image(&shaper.svg(glyph), side, 1024 / cell as i32), want, "SVG of {text} in {variant}");
            // without the colour tables the outline is what shows: the monochrome picture
            assert!(picture.mono.rows.iter().any(|&r| r != 0), "{text} is empty in monochrome at {size}");
            face.load_glyph(glyph, LoadFlag::NO_HINTING | LoadFlag::NO_BITMAP).unwrap();
            face.glyph().render_glyph(freetype::RenderMode::Mono).unwrap();
            let slot = face.glyph();
            let bitmap = slot.bitmap();
            let mut drawn = Bitmap::new(side, side);
            for row in 0..bitmap.rows() {
                for column in 0..bitmap.width() {
                    if bitmap.buffer()[(row * bitmap.pitch() + column / 8) as usize] >> (7 - column % 8) & 1 == 1 {
                        drawn.set((slot.bitmap_left() + column) as usize, (side as i32 - slot.bitmap_top() + row) as usize);
                    }
                }
            }
            assert_eq!(drawn, picture.mono.scaled(factor), "outline of {text} in {variant}");
            compared += 1;
        }
    }
    println!("{compared} glyphs: COLR and SVG equal the rasterised pictures");
}

#[test]
fn check_tells_what_is_not_drawn_and_passes() {
    let temp = project("notices");
    let checked = check_dir(&temp.0, &Default::default());
    assert!(checked.result.is_some());
    let all: Vec<String> = checked.diags.iter().map(ToString::to_string).collect();
    let all = all.join("\n");
    assert!(all.contains("emoji/1f680.14.yaff:7: warning: no 7x7 picture"), "{all}");
    for size in [7, 14] {
        let keycap = format!("emoji/31-fe0f-20e3.{size}.yaff:7: warning: skipped: no picture or text glyph of its own for U+20E3;");
        assert!(all.contains(&keycap), "{all}");
    }
    let flags: Vec<&str> = all.lines().filter(|l| l.contains("flags take")).collect();
    assert_eq!(flags.len(), 1, "{all}");
    assert!(flags[0].ends_with("U+1F1F0, U+1F1F7"), "{all}");
}

/// The code points `file` maps beyond those of a font without emoji, and whether each shows the box.
fn added(file: Vec<u8>, plain: &[u8]) -> BTreeMap<u32, bool> {
    let library = freetype::Library::init().unwrap();
    let plain = library.new_memory_face(plain.to_vec(), 0).unwrap();
    let face = library.new_memory_face(file, 0).unwrap();
    face.set_pixel_sizes(0, 16).unwrap();
    let ink = |glyph| freetype_pixels(&face, glyph, 16);
    let missing = ink(0);
    (0..=0x10FFFF)
        .filter(|&c| plain.get_char_index(c as usize).is_none())
        .filter_map(|c| Some((c, ink(face.get_char_index(c as usize)?) == missing)))
        .collect()
}

fn parse(name: &str) -> Vec<u32> {
    bitkodi::emoji::parse_label(&label(name)).unwrap().0
}

/// (sequence, how it is typed, the parts it waits for)
const WAITING: [(&str, &str, &[&str]); 4] = [
    ("1f468-200d-1f469-200d-1f467", "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", &["1f468", "1f469", "1f467"]),
    ("1f44d-1f3fd", "\u{1F44D}\u{1F3FD}", &["1f44d", "1f3fd"]),
    ("2764-fe0f-200d-1f525", "\u{2764}\u{FE0F}\u{200D}\u{1F525}", &["2764", "1f525"]),
    (
        "1f3f4-e0067-e0062-e0065-e006e-e0067-e007f",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
        &["1f3f4"],
    ),
];

/// A font builds without the parts of a sequence and maps none of them; drawing them revives it.
/// Each size decides for itself, and only the letters of a drawn flag are ever boxes.
#[test]
fn a_sequence_waits_for_its_parts_and_only_flag_letters_are_boxes() {
    let (project, fonts) = check_dir(&source_project(), &Default::default()).result.unwrap();
    for (variant, size) in [("16", 14), ("8", 7)] {
        let font = fonts.iter().find(|f| f.variant.id == variant).unwrap();
        let write = |names: &[&str]| {
            let pictures = names
                .iter()
                .map(|n| {
                    let (sequence, mut picture) = solid(parse(n));
                    picture.size = font.variant.draw.0;
                    picture.pixels = vec![Some([1, 2, 3]); picture.size * picture.size];
                    picture.mono = solid_bitmap(picture.size);
                    (sequence, picture)
                })
                .collect();
            bitkodi::ttf::write(font, &pictures, "Parts", project.timestamp).unwrap()
        };
        let plain = write(&[]);
        for (name, text, parts) in WAITING {
            assert_eq!(write(&[name]), plain, "{name} alone changes the {size}px font");
            let all: Vec<&str> = parts.iter().copied().chain([name]).collect();
            let file = write(&all);
            Shaper::new(file.clone()).glyph(text);
            assert!(added(file, &plain).values().all(|&boxed| !boxed), "{name} in {size}px");
            for (i, part_name) in parts.iter().enumerate() {
                let mut short = all.clone();
                short.remove(i);
                let map = added(write(&short), &plain);
                let part = parse(part_name)[0];
                assert!(!map.contains_key(&part) && map.values().all(|&boxed| !boxed), "{name} without {part_name}");
            }
        }
        let file = write(&["1f1f0-1f1f7", "31-fe0f-20e3"]);
        Shaper::new(file.clone()).glyph("\u{1F1F0}\u{1F1F7}");
        let map = added(file, &plain);
        let boxes: Vec<u32> = map.iter().filter(|e| *e.1).map(|e| *e.0).collect();
        assert_eq!(boxes, [0x1F1F0, 0x1F1F7]);
        assert_eq!(map.keys().copied().collect::<Vec<_>>(), [0xFE0F, 0x1F1F0, 0x1F1F7], "nothing for the keycap");
    }

    // drawn in 14x14 only: the 7x7 family still waits
    let temp = Temp::new("sizes");
    copy_project(&temp.0);
    for size in [14, 7] {
        for name in ["1f44d-1f3fd", "1f44d", "1f3fd"] {
            if (size, name) != (7, "1f3fd") {
                write_picture(&temp.0, name, &picture(size, 0));
            }
        }
    }
    let checked = check_dir(&temp.0, &Default::default());
    let skipped: Vec<String> = checked.diags.iter().map(ToString::to_string).filter(|d| d.contains("skipped")).collect();
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert!(skipped[0].contains("emoji/1f44d-1f3fd.7.yaff") && skipped[0].contains("U+1F3FD"), "{skipped:?}");
}

fn solid_bitmap(size: usize) -> Bitmap {
    let mut bitmap = Bitmap::new(size, size);
    (0..size * size).for_each(|i| bitmap.set(i % size, i / size));
    bitmap
}

fn solid(sequence: Vec<u32>) -> (Vec<u32>, Picture) {
    let picture = Picture {
        file: String::new(),
        line: 1,
        size: 14,
        pixels: vec![Some([1, 2, 3]); 196],
        mono: solid_bitmap(14),
    };
    (sequence, picture)
}

#[test]
fn a_font_past_its_limits_is_an_error_and_a_large_ligature_table_still_shapes() {
    let (project, fonts) = check_dir(&source_project(), &Default::default()).result.unwrap();
    let font = &fonts[2];
    let too_many = (0..55_000).map(|i| solid(vec![0x20000 + i])).collect();
    let error = bitkodi::ttf::write(font, &too_many, "Big", project.timestamp).unwrap_err();
    assert!(error.contains("65535 glyphs"), "{error}");

    // 100 first characters with 80 sequences each: more than one 64 KiB subtable of ligatures
    let many = (0..100)
        .flat_map(|a| (0..80).map(move |b| solid(vec![0x20000 + a, 0x200D, 0x21000 + b])))
        .chain((0..100).map(|a| solid(vec![0x20000 + a])))
        .chain((0..80).map(|b| solid(vec![0x21000 + b])))
        .collect();
    let file = bitkodi::ttf::write(font, &many, "Big", project.timestamp).unwrap();
    let shaper = Shaper::new(file);
    let mut seen = std::collections::HashSet::new();
    for a in 0..100 {
        for b in 0..80 {
            let text: String = [0x20000 + a, 0x200D, 0x21000 + b].map(|c| char::from_u32(c).unwrap()).iter().collect();
            assert!(seen.insert(shaper.glyph(&text)), "{text:?} shares a glyph");
        }
    }
}

/// The pictures that ship are checked here, whatever the Hangul tests leave out. Notices, such as an
/// emoji drawn in one size only, are not failures.
#[test]
fn the_shipped_pictures_have_no_error() {
    let out = run(&["check", source_project().to_str().unwrap()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// A `♀` this font does not draw stays with the fonts behind it, so the sequences that need
/// it are left out; they come back once the font has the character.
#[test]
fn a_sequence_waits_for_the_text_character_it_is_built_on() {
    let (project, mut fonts) = check_dir(&source_project(), &Default::default()).result.unwrap();
    let mut font = fonts.pop().unwrap();
    let pictures: BTreeMap<_, _> = [vec![0x31, 0x20E3], vec![0x20E3], vec![0x1F3C3, 0x200D, 0x2640], vec![0x1F600]]
        .into_iter()
        .map(solid)
        .collect();
    let library = freetype::Library::init().unwrap();
    let write = |font: &_| bitkodi::ttf::write(font, &pictures, "Keys", project.timestamp).unwrap();

    let file = write(&font);
    let face = library.new_memory_face(file, 0).unwrap();
    for c in ['\u{2640}', '\u{1F3C3}', '\u{200D}'] {
        assert_eq!(face.get_char_index(c as usize), None, "{c:?} is taken from other fonts");
    }
    assert!(face.get_char_index(0x1F600).is_some());

    // as if the font had learnt to write `♀`
    let mut female = font.glyphs.pop().unwrap();
    female.char = '\u{2640}';
    font.glyphs.insert(0, female);
    let file = write(&font);
    let face = library.new_memory_face(file.clone(), 0).unwrap();
    assert_eq!(face.get_char_index(0x2640), Some(1), "`♀` keeps the text glyph");
    let one = face.get_char_index('1' as usize).expect("the font draws `1`");
    let shaper = Shaper::new(file);
    let keycap = shaper.glyph("1\u{FE0F}\u{20E3}");
    assert_eq!(shaper.glyph("1\u{20E3}"), keycap);
    assert!(!shaper.svg(keycap).is_empty());
    assert_eq!(shaper.shape("1")[0].0, one, "`1` keeps the text glyph");
    assert_eq!(shaper.svg(one), "");
}

#[test]
fn noncharacters_are_not_emoji_names() {
    for name in ["ffff", "fffe", "fdd0", "1fffe", "10ffff", "1f600-200d-ffff"] {
        let error = bitkodi::emoji::parse_label(&label(name)).unwrap_err();
        assert!(error.contains("noncharacter"), "{name}: {error}");
    }
    assert!(bitkodi::emoji::parse_label("u+fffd").is_ok());
}

/// What loading a single source file with this text says.
fn said(text: &str) -> Vec<String> {
    let temp = Temp::new("said");
    write_source(&temp.0, "a.yaff", text);
    bitkodi::emoji::load(&temp.0, "").1.iter().map(ToString::to_string).collect()
}

/// A file of one emoji with these shapes; the first shape is on line 8.
fn drawn(canvas: &str, shapes: &[&str]) -> String {
    let shapes: String = shapes.iter().map(|s| format!("        {s}\n")).collect();
    format!("color.palette:\n    Y #ffcc33\ncolor.canvas: {canvas}\nu+1f600:\n    -\n\n    color.shapes:\n{shapes}")
}

/// Coordinates are compared in thousandths: a finer one could round one way and its mirror image the
/// other, so it is refused.
#[test]
fn a_coordinate_finer_than_a_thousandth_is_refused() {
    let oval = |top: f64, bottom: f64| {
        let shape = format!("Y fill ellipse cx=7.24 cy={} rx=2.3614 ry={}", (top + bottom) / 2.0, (bottom - top) / 2.0);
        said(&drawn("16 16", &[&shape]))
    };
    for got in [oval(1.0712, 4.6665), oval(11.3335, 14.9288)] {
        assert!(got[0].starts_with("emoji/a.yaff:8: error: ") && got[0].contains("more than 3 decimals"), "{got:?}");
    }
    assert_eq!(said(&drawn("16 16", &["Y fill ellipse cx=7.24 cy=2.869 rx=2.361 ry=1.797"])), [""; 0]);
}

/// A canvas so large that the thousandths overflow, and a second canvas that would silently win.
#[test]
fn a_canvas_is_bounded_and_declared_once() {
    let huge = "10000000000000000 10000000000000000";
    let got = said(&drawn(
        huge,
        &["Y fill ellipse cx=4000000000000000 cy=4000000000000000 rx=4000000000000000 ry=4000000000000000"],
    ));
    assert!(got[0].starts_with("emoji/a.yaff:3: error: color.canvas is"), "{got:?}");
    for canvas in ["1001 16", "16 0.5", "16.00001 16", "nan 16", "inf 16"] {
        assert!(
            said(&drawn(canvas, &["Y line path d=\"M0 0 H1\""]))[0].starts_with("emoji/a.yaff:3: error: color.canvas is"),
            "{canvas}"
        );
    }
    let twice = said("color.palette:\n    Y #ffcc33\ncolor.canvas: 16 16\ncolor.canvas: 32 32\n");
    assert_eq!(twice, ["emoji/a.yaff:4: error: color.canvas is declared twice"]);
    assert_eq!(said(&drawn("1000 1000", &["Y line path d=\"M0 0 L1000 1000\""])), [""; 0]);
}

/// Each copy of a shape hides behind the other, but the drawing shows the dot, so losing it is told:
/// however the second copy is written, and once.
#[test]
fn a_lost_shape_written_twice_is_still_named() {
    let block = |x: f64, y: f64, x1: f64, y1: f64| format!("Y fill path d=\"M{x} {y} H{x1} V{y1} H{x} Z\"");
    let under = "K fill path d=\"M0 0 H16 V16 H0 Z\"";
    let dot = "Y fill path d=\"M7 7 H8 V8 H7 Z\"";
    let again = "Y fill path d=\"M8 8 H7 V7 H8 Z\"";
    let (cover, corner) = (block(8.5, 6.0, 10.0, 9.0).replacen('Y', "K", 1), block(2.0, 2.0, 4.0, 4.0));
    let file = |dots: &[&str]| {
        let shapes: Vec<&str> = [under].into_iter().chain(dots.iter().copied()).chain([cover.as_str(), corner.as_str()]).collect();
        said(&drawn("16 16", &shapes).replace("Y #ffcc33", "Y #ffcc33\n    K #332200"))
    };
    let lost = |line: usize| vec![format!("emoji/a.yaff:{line}: warning: this shape does not show at 7x7; change it or draw a `@7x7` bitmap")];
    assert_eq!(file(&[dot]), lost(10));
    assert_eq!(file(&[dot, dot]), lost(11));
    assert_eq!(file(&[dot, again]), lost(11));
}

/// A dot shown twice is not a lost shape.
#[test]
fn a_shape_written_twice_that_shows_is_not_named() {
    let dot = "Y fill path d=\"M7 7 H9 V9 H7 Z\"";
    assert_eq!(said(&drawn("16 16", &[dot, dot])), [""; 0]);
}

/// A lone `M` would be dropped without a word.
#[test]
fn a_part_of_a_path_that_draws_nothing_is_refused() {
    for path in ["M0 0 H16 V16 Z M5 5", "M5 5 M0 0 H16", "M0 0 H16 M3 3 L3 3"] {
        let got = said(&drawn("16 16", &[&format!("Y fill path d=\"{path}\"")]));
        assert!(got[0].starts_with("emoji/a.yaff:8: error: ") && got[0].contains("draws nothing"), "{path}: {got:?}");
    }
}

/// Monochrome and colour pictures of `u+1f600` at 7, on a canvas of 6 where each coordinate is its
/// own pixel line: `#` inked.
fn sevens(palette: &str, rest: &str) -> (Vec<String>, Vec<String>) {
    let temp = Temp::new("mono");
    let text = format!("color.palette:\n{palette}color.canvas: 6 6\nu+1f600:\n    -\n\n{rest}");
    write_source(&temp.0, "a.yaff", &text);
    let (emoji, diags) = bitkodi::emoji::load(&temp.0, "");
    assert!(diags.iter().all(|d| d.warning), "{diags:?}");
    let picture = &emoji.sizes[&7][&vec![0x1F600]];
    let colour = (0..7).map(|y| (0..7).map(|x| if picture.get(x, y).is_some() { '#' } else { '.' }).collect()).collect();
    (picture.mono.text().lines().map(str::to_string).collect(), colour)
}

const TWO: &str = "    Y #ffcc33\n    K #332200\n";

fn square(colour: char, paint: &str, from: u32, to: u32) -> String {
    format!("        {colour} {paint} path d=\"M{from} {from} H{to} V{to} H{from} Z\"\n")
}

/// A fill is its outline, and a later fill hides what is under its whole area.
#[test]
fn a_later_fill_hides_the_outline_under_it() {
    let shapes = format!("    color.shapes:\n{}{}", square('Y', "fill", 0, 4), square('K', "fill", 2, 6));
    let (mono, colour) = sevens(TWO, &shapes);
    assert_eq!(mono, ["#####..", "#...#..", "#.#####", "#.#...#", "###...#", "..#...#", "..#####"]);
    assert_eq!(colour, ["#####..", "#####..", "#######", "#######", "#######", "..#####", "..#####"]);
}

/// Fills of one colour drawn in a row are one area: no edge runs inside it.
#[test]
fn fills_of_one_colour_are_outlined_together() {
    let shapes = format!("    color.shapes:\n{}{}", square('Y', "fill", 0, 4), square('Y', "fill", 2, 6));
    assert_eq!(sevens(TWO, &shapes).0, ["#####..", "#...#..", "#...###", "#.....#", "###...#", "..#...#", "..#####"]);
}

/// Lines are drawn as they are, and a fill drawn later hides them too.
#[test]
fn lines_are_kept_unless_a_later_fill_covers_them() {
    let line = "        K line path d=\"M0 3 H6\"\n";
    let shapes = format!("    color.shapes:\n{}{line}{}", square('Y', "fill", 0, 6), square('K', "fill", 2, 4));
    assert_eq!(sevens(TWO, &shapes).0, ["#######", "#.....#", "#.###.#", "###.###", "#.###.#", "#.....#", "#######"]);
}

/// `knockout` inks the colour of the first shape and leaves every other colour empty; the colour
/// picture is the same with and without it.
#[test]
fn knockout_cuts_the_drawing_out_of_a_solid_ground() {
    let shapes = format!("    color.shapes:\n{}        K line path d=\"M1 3 H5\"\n", square('Y', "fill", 0, 6));
    let (mono, colour) = sevens(TWO, &format!("    color.mono: knockout\n{shapes}"));
    assert_eq!(mono, ["#######", "#######", "#######", "#.....#", "#######", "#######", "#######"]);
    assert_eq!(colour, sevens(TWO, &shapes).1);
    assert_eq!(colour, ["#######"; 7]);
}

/// Without shapes the monochrome picture is the outer edge and the rarer side of each border.
#[test]
fn a_bitmap_alone_is_outlined_along_its_colour_borders() {
    let temp = Temp::new("mono-bitmap");
    let rows = |dot: &str| format!("{}    {dot}\n{}", "    YYYYYYY\n".repeat(3), "    YYYYYYY\n".repeat(3));
    write_source(&temp.0, "a.yaff", &format!("color.palette:\n{TWO}u+1f600@7x7:\n{}", rows("YYYKYYY")));
    let (emoji, _) = bitkodi::emoji::load(&temp.0, "");
    let mono = emoji.sizes[&7][&vec![0x1F600]].mono.text();
    assert_eq!(
        mono.lines().collect::<Vec<_>>(),
        ["#######", "#.....#", "#.....#", "#..#..#", "#.....#", "#.....#", "#######"]
    );
}

/// A `.mono` bitmap replaces the monochrome picture of its size and nothing else.
#[test]
fn a_mono_bitmap_covers_the_monochrome_picture_of_its_size_only() {
    let temp = Temp::new("mono-over");
    let shapes = drawn("16 16", &["Y fill ellipse cx=8 cy=8 rx=8 ry=8"]);
    write_source(&temp.0, "a.yaff", &shapes);
    let load = || bitkodi::emoji::load(&temp.0, "").0;
    let before = load();
    write_source(&temp.0, "b.yaff", &format!("u+1f600@7x7.mono:\n{}", "    @.....@\n".repeat(7)));
    let after = load();
    let of = |e: &bitkodi::emoji::Emoji, size: usize| e.sizes[&size][&vec![0x1F600]].clone();
    assert_eq!(of(&after, 7).mono.text(), "#.....#\n".repeat(7));
    assert_eq!(of(&after, 7).pixels, of(&before, 7).pixels);
    assert_eq!((of(&after, 14).pixels, of(&after, 14).mono), (of(&before, 14).pixels, of(&before, 14).mono));
}

#[test]
fn bad_monochrome_sources_are_named_by_file_and_line() {
    let shapes = drawn("16 16", &["Y line path d=\"M0 0 H16\""]);
    for (text, line, why) in [
        (format!("u+1f600@7x7.mono:\n{}", "    @......\n".repeat(7)), 1, "goes with a colour picture"),
        (
            format!("color.palette:\n    Y #ffcc33\nu+1f600@7x7.mono:\n{}", "    Y......\n".repeat(7)),
            4,
            "is made of `@` and `.`",
        ),
        (shapes.replace("    color.shapes", "    color.mono: knockout\n    color.shapes"), 7, "has to be a `fill`"),
        (
            shapes.replace("    color.shapes", "    color.mono: solid\n    color.shapes"),
            7,
            "may take `color.mono: knockout`",
        ),
    ] {
        let got = said(&text);
        assert!(got[0].starts_with(&format!("emoji/a.yaff:{line}: error: ")) && got[0].contains(why), "{why}: {got:?}");
    }
}

/// What the monochrome picture loses is told like a lost shape of the colour one, unless a `.mono`
/// bitmap stands in; so is a monochrome picture with nothing in it.
#[test]
fn what_monochrome_loses_is_a_warning() {
    let two = |text: String| text.replace("Y #ffcc33", "Y #ffcc33\n    K #332200");
    let all = "M0 0 H16 V16 H0 Z";
    // knockout, and the second colour covers the whole ground: colour shows it, monochrome nothing
    let empty =
        two(drawn("16 16", &[&format!("Y fill path d=\"{all}\""), &format!("K fill path d=\"{all}\"")])).replace("    color.shapes", "    color.mono: knockout\n    color.shapes");
    assert_eq!(
        said(&empty),
        [14, 7].map(|n| format!("emoji/a.yaff:5: warning: the monochrome {n}x{n} picture is empty; draw a `@{n}x{n}.mono` bitmap"))
    );
    // two concentric rings of different colours fall on one lattice line at 7: the outer one is hidden
    let rings = two(drawn("16 16", &["Y fill path d=\"M0 0 H16 V16 H0 Z\"", "K fill path d=\"M0.5 0.5 H15.5 V15.5 H0.5 Z\""]));
    let got = said(&rings);
    assert!(
        got.contains(&"emoji/a.yaff:9: warning: this shape does not show at the monochrome 7x7; change it or draw a `@7x7.mono` bitmap".to_string()),
        "{got:?}"
    );
    let temp = Temp::new("mono-stands-in");
    write_source(&temp.0, "a.yaff", &rings);
    write_source(&temp.0, "b.yaff", &format!("u+1f600@7x7.mono:\n{}", "    @@@@@@@\n".repeat(7)));
    let told: Vec<String> = bitkodi::emoji::load(&temp.0, "").1.iter().map(ToString::to_string).collect();
    assert!(told.iter().all(|d| !d.contains("monochrome 7x7")), "{told:?}");
}

/// U+FE0E after an emoji that the Unicode list gives a text style gets a glyph without colour; after
/// one the list does not have, and everywhere else, the colour stays.
#[test]
fn fe0e_asks_a_listed_emoji_for_its_monochrome_glyph() {
    let temp = Temp::new("vs15");
    copy_project(&temp.0);
    // U+2B50 is in emoji-variation-sequences.txt, U+1F600 is not
    let text = "color.palette:\n    Y #ffcc33\ncolor.canvas: 6 6\nu+2b50:\nu+1f600:\n    -\n\n    color.shapes:\n        Y fill path d=\"M0 0 H6 V6 H0 Z\"\n";
    write_source(&temp.0, "a.yaff", text);
    let out = Temp::new("vs15-out");
    let result = run(&["build", temp.0.to_str().unwrap(), "--out", out.0.to_str().unwrap()]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let library = freetype::Library::init().unwrap();
    for (variant, side, cell) in [("8", 7, 8), ("8x2", 14, 16), ("16", 14, 16)] {
        let file = std::fs::read(out.0.join(format!("Bitkodi-{variant}.ttf"))).unwrap();
        let face = library.new_memory_face(file.clone(), 0).unwrap();
        face.set_pixel_sizes(0, cell).unwrap();
        let shaper = Shaper::new(file);
        let colour = shaper.glyph("\u{2B50}");
        assert_eq!(shaper.glyph("\u{2B50}\u{FE0F}"), colour);
        let mono = shaper.glyph("\u{2B50}\u{FE0E}");
        assert_ne!(mono, colour, "{variant}");
        assert_eq!(shaper.svg(mono), "", "{variant}");
        // the square outline, one lattice line wide
        let ring = |x: usize, y: usize| {
            let factor = side / 7;
            let line = |v: usize| v < factor || v >= side - factor;
            (line(x) || line(y)).then_some([0; 3])
        };
        let want: Image = (0..side).map(|y| (0..side).map(|x| ring(x, y)).collect()).collect();
        if variant != "16" {
            assert_eq!(freetype_image(&face, mono, side), want, "{variant}");
        }
        assert!(freetype_image(&face, colour, side).iter().flatten().all(|&p| p == Some([255, 204, 51])), "{variant}");
        let face_glyph = shaper.shape("\u{1F600}")[0].0;
        assert_eq!(shaper.shape("\u{1F600}\u{FE0E}")[0].0, face_glyph, "{variant}: not in the list");
        assert!(!shaper.svg(face_glyph).is_empty());
    }
}
