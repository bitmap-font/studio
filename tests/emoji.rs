//! Emoji: the pictures that come out of FreeType (COLR) and of the SVG documents are the PNGs, and
//! HarfBuzz reaches them through cmap 12 and 14 and the ligatures.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use bitkodi::check::check_dir;
use bitkodi::emoji::Picture;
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

fn write_png(path: &Path, image: &Image) {
    let (w, h) = (image[0].len() as u32, image.len() as u32);
    let data: Vec<u8> = image.iter().flatten().flat_map(|p| p.map_or([9, 9, 9, 0], |[r, g, b]| [r, g, b, 255])).collect();
    let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&data).unwrap();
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
        let folder = temp.0.join(format!("emoji/{size}x{size}"));
        std::fs::create_dir_all(&folder).unwrap();
        for (seed, name) in NAMES.iter().enumerate() {
            write_png(&folder.join(format!("{name}.png")), &picture(size, seed));
        }
    }
    write_png(&temp.0.join(format!("emoji/14x14/{ONE_SIZE}.png")), &picture(14, NAMES.len()));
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

#[test]
fn colr_and_svg_draw_the_pictures_and_shaping_reaches_them() {
    let temp = project("emoji");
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

            let drawn = paths(&shaper.svg(glyph));
            let mut image: Image = vec![vec![None; side]; side];
            for (y, row) in image.iter_mut().enumerate() {
                for (x, pixel) in row.iter_mut().enumerate() {
                    // the drawing area ends at the baseline
                    let (px, py) = ((x as f64 + 0.5) * unit as f64, (y as f64 + 0.5 - side as f64) * unit as f64);
                    let painted: Vec<bool> = drawn.iter().map(|p| inside(&p.1, px, py)).collect();
                    let top = painted.iter().rposition(|&p| p);
                    // no seams: whatever is painted is painted by every layer below as well
                    assert!(top.is_none_or(|top| painted[..top].iter().all(|&p| p)), "{text:?} ({x}, {y}) in {name}");
                    *pixel = top.map(|i| drawn[i].0);
                }
            }
            assert_eq!(image, want, "SVG of {text:?} in {name}");
        }

        // U+2764 is text unless U+FE0F asks for the picture
        let colour = shaper.glyph("\u{2764}\u{FE0F}");
        for text in ["\u{2764}", "\u{2764}\u{FE0E}"] {
            let mono = shaper.glyph(text);
            assert_ne!(mono, colour, "{text:?}");
            assert_eq!(shaper.svg(mono), "", "{text:?}");
            let silhouette: Image = expected(variant, "2764-fe0f").iter().map(|r| r.iter().map(|p| p.map(|_| [0; 3])).collect()).collect();
            assert_eq!(freetype_image(&face, mono, side), silhouette, "{text:?} in {name}");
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
    let folder = temp.0.join("emoji/14x14");
    std::fs::create_dir_all(&folder).unwrap();
    let halves: Image = (0..14).map(|y| (0..14).map(|x| Some(COLOURS[usize::from(x + y > 13)].1)).collect()).collect();
    write_png(&folder.join("1f600.png"), &halves);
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
fn bad_pictures_are_named_with_the_reason() {
    let check = |file: &str, image: &Image| {
        let temp = project("bad");
        let path = temp.0.join("emoji").join(file);
        write_png(&path, image);
        let out = run(&["check", temp.0.to_str().unwrap()]);
        let text = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(1), "{text}");
        let line = text.lines().find(|l| l.contains("error:")).unwrap().to_string();
        assert!(line.contains(file), "{line}");
        line
    };
    let wrong = check("14x14/1f601.png", &picture(7, 0));
    assert!(wrong.contains("is 7x7, the 14x14 folder takes 14x14"), "{wrong}");

    let temp = Temp::new("alpha");
    let translucent = temp.0.join("p.png");
    let mut encoder = png::Encoder::new(std::fs::File::create(&translucent).unwrap(), 7, 7);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&[128; 7 * 7 * 4]).unwrap();
    let project_with = project("translucent");
    std::fs::copy(&translucent, project_with.0.join("emoji/7x7/1f601.png")).unwrap();
    let out = run(&["check", project_with.0.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("7x7/1f601.png:1: error: pixel (0, 0) has alpha 128"), "{text}");

    let name = check("7x7/smile.png", &picture(7, 0));
    assert!(name.contains("`smile` is not a code point in hex"), "{name}");

    let twice = check("7x7/2764.png", &picture(7, 0));
    assert!(twice.contains("is the same emoji as") && twice.contains("2764-fe0f.png"), "{twice}");
}

#[test]
fn check_tells_what_is_not_drawn_and_passes() {
    let temp = project("notices");
    let checked = check_dir(&temp.0, &Default::default());
    assert!(checked.result.is_some());
    let all: Vec<String> = checked.diags.iter().map(ToString::to_string).collect();
    let all = all.join("\n");
    assert!(all.contains("14x14/1f680.png:1: warning: no 7x7 picture"), "{all}");
    for size in ["7x7", "14x14"] {
        let keycap = format!("{size}/31-fe0f-20e3.png:1: warning: skipped: no picture or text glyph of its own for U+20E3;");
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

/// (sequence file, how it is typed, the parts it waits for)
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
                    let (sequence, mut picture) = solid(bitkodi::emoji::parse_name(n).unwrap());
                    picture.size = font.variant.draw.0;
                    picture.pixels = vec![Some([1, 2, 3]); picture.size * picture.size];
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
                let part = bitkodi::emoji::parse_name(part_name).unwrap()[0];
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
        let folder = temp.0.join(format!("emoji/{size}x{size}"));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["1f44d-1f3fd", "1f44d", "1f3fd"] {
            if (size, name) != (7, "1f3fd") {
                write_png(&folder.join(format!("{name}.png")), &picture(size, 0));
            }
        }
    }
    let checked = check_dir(&temp.0, &Default::default());
    let skipped: Vec<String> = checked.diags.iter().map(ToString::to_string).filter(|d| d.contains("skipped")).collect();
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert!(skipped[0].contains("7x7/1f44d-1f3fd.png") && skipped[0].contains("U+1F3FD"), "{skipped:?}");
}

fn solid(sequence: Vec<u32>) -> (Vec<u32>, Picture) {
    let picture = Picture {
        file: String::new(),
        size: 14,
        pixels: vec![Some([1, 2, 3]); 196],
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

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let body = [kind.as_slice(), data].concat();
    let mut crc = flate2::Crc::new();
    crc.update(&body);
    [&(data.len() as u32).to_be_bytes()[..], &body, &crc.sum().to_be_bytes()].concat()
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut out, data).unwrap();
    out.finish().unwrap()
}

/// The filtered rows of a 7x7 palette image, `index(x, y)` packed at `depth` bits.
fn rows(depth: usize, interlaced: bool, index: &dyn Fn(usize, usize) -> u8) -> Vec<u8> {
    let passes: &[(usize, usize, usize, usize)] = match interlaced {
        true => &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)],
        false => &[(0, 0, 1, 1)],
    };
    let mut out = Vec::new();
    for &(x0, y0, dx, dy) in passes {
        for y in (y0..7).step_by(dy) {
            let xs: Vec<usize> = (x0..7).step_by(dx).collect();
            if xs.is_empty() {
                continue;
            }
            let mut row = vec![0u8; (xs.len() * depth).div_ceil(8)];
            for (i, &x) in xs.iter().enumerate() {
                row[i * depth / 8] |= index(x, y) << (8 - depth - i * depth % 8);
            }
            out.push(0);
            out.extend(row);
        }
    }
    out
}

/// A 7x7 palette PNG of the given chunks between the header and the end.
fn palette_png(depth: usize, interlaced: bool, chunks: &[Vec<u8>]) -> Vec<u8> {
    let header = [0, 0, 0, 7, 0, 0, 0, 7, depth as u8, 3, 0, 0, u8::from(interlaced)];
    [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &header), chunks.concat(), chunk(b"IEND", &[])].concat()
}

fn load_one(file: &[u8]) -> (Option<Picture>, String) {
    let temp = Temp::new("png");
    std::fs::create_dir_all(temp.0.join("emoji/7x7")).unwrap();
    std::fs::write(temp.0.join("emoji/7x7/1f600.png"), file).unwrap();
    let (mut emoji, diags) = bitkodi::emoji::load(&temp.0, "");
    let errors: Vec<String> = diags.iter().filter(|d| !d.warning).map(ToString::to_string).collect();
    let picture = emoji.sizes.remove(&7).and_then(|mut p| p.remove(&vec![0x1F600]));
    (picture, errors.join("\n"))
}

const RED: [u8; 3] = [200, 10, 20];
const BLUE: [u8; 3] = [10, 20, 200];

#[test]
fn palette_pictures_are_read_and_an_index_outside_the_palette_is_refused() {
    for depth in [1, 2, 4, 8] {
        for interlaced in [false, true] {
            for transparent in [false, true] {
                let at = format!("{depth} bits, interlaced {interlaced}, tRNS {transparent}");
                let png = |index: &dyn Fn(usize, usize) -> u8, entries: &[[u8; 3]]| {
                    let mut chunks = vec![chunk(b"PLTE", &entries.concat())];
                    chunks.extend(transparent.then(|| chunk(b"tRNS", &[0])));
                    chunks.push(chunk(b"IDAT", &zlib(&rows(depth, interlaced, index))));
                    load_one(&palette_png(depth, interlaced, &chunks))
                };
                let checker = |x: usize, y: usize| ((x * 3 + y) % 2) as u8;
                let (picture, errors) = png(&checker, &[RED, BLUE]);
                assert_eq!(errors, "", "{at}");
                let want: Vec<Option<[u8; 3]>> = (0..49)
                    .map(|i| match checker(i % 7, i / 7) {
                        0 => (!transparent).then_some(RED),
                        _ => Some(BLUE),
                    })
                    .collect();
                assert_eq!(picture.unwrap().pixels, want, "{at}");

                // one entry: the second colour is outside
                let (picture, errors) = png(&|x, y| u8::from((x, y) == (5, 3)), &[RED]);
                assert!(picture.is_none(), "{at}");
                assert!(
                    errors.contains("emoji/7x7/1f600.png:1: error: pixel (5, 3) has colour 1, the palette has 1"),
                    "{at}: {errors}"
                );
            }
        }
    }
}

#[test]
fn damage_the_decoder_would_read_past_is_refused() {
    let index = |x: usize, y: usize| u8::from(x > y);
    let data = rows(8, false, &index);
    let plte = chunk(b"PLTE", &[RED, BLUE].concat());
    let trns = chunk(b"tRNS", &[0]);
    let idat = chunk(b"IDAT", &zlib(&data));
    let broken = |mut c: Vec<u8>| {
        *c.last_mut().unwrap() ^= 1;
        c
    };
    let refused = |chunks: &[Vec<u8>], why: &str| {
        let (_, errors) = load_one(&palette_png(8, false, chunks));
        assert!(
            errors.starts_with("emoji/7x7/1f600.png:1: error: not a readable PNG") && errors.contains(why),
            "{why}: {errors:?}"
        );
    };
    assert_eq!(load_one(&palette_png(8, false, &[plte.clone(), trns.clone(), idat.clone()])).1, "");

    refused(std::slice::from_ref(&idat), "");
    refused(&[chunk(b"PLTE", &[1, 2, 3, 4]), idat.clone()], "PLTE chunk is malformed");
    refused(&[plte.clone(), broken(trns.clone()), idat.clone()], "checksum of its tRNS");
    refused(&[trns.clone(), plte.clone(), idat.clone()], "tRNS chunk is malformed or misplaced");
    refused(&[plte.clone(), idat.clone(), trns.clone()], "tRNS chunk is malformed or misplaced");
    refused(&[plte.clone(), trns.clone(), trns.clone(), idat.clone()], "tRNS chunk is malformed or misplaced");
    refused(&[plte.clone(), chunk(b"tRNS", &[0, 0, 0]), idat.clone()], "tRNS chunk is malformed or misplaced");
    refused(&[broken(plte.clone()), idat.clone()], "");
    refused(&[plte.clone(), broken(idat.clone())], "checksum of its IDAT");

    let stream = zlib(&data);
    let mut wrong_sum = stream.clone();
    *wrong_sum.last_mut().unwrap() ^= 1;
    for (name, stream) in [
        ("wrong Adler-32", wrong_sum),
        ("no Adler-32", stream[..stream.len() - 4].to_vec()),
        ("too few rows", zlib(&data[..data.len() - 8])),
        ("too many rows", zlib(&[data.clone(), data[..8].to_vec()].concat())),
        ("bytes after the stream", [stream.clone(), vec![0; 3]].concat()),
    ] {
        let (_, errors) = load_one(&palette_png(8, false, &[plte.clone(), chunk(b"IDAT", &stream)]));
        assert!(errors.contains("emoji/7x7/1f600.png:1: error: not a readable PNG"), "{name}: {errors:?}");
    }
    let whole = palette_png(8, false, &[plte, idat]);
    let (_, errors) = load_one(&whole[..whole.len() - 12]);
    assert!(errors.contains("ends before IEND"), "{errors:?}");
}

#[test]
fn noncharacters_are_not_emoji_names() {
    for name in ["ffff", "fffe", "fdd0", "1fffe", "10ffff", "1f600-200d-ffff"] {
        let error = bitkodi::emoji::parse_name(name).unwrap_err();
        assert!(error.contains("noncharacter"), "{name}: {error}");
    }
    assert!(bitkodi::emoji::parse_name("fffd").is_ok());
}
