//! The TTF files, checked with FreeType and HarfBuzz against the engine's bitmaps.

mod common;

use std::ffi::c_void;

use bitkodi::check::check_dir;
use bitkodi::typeset::Font;
use common::{copy_without_emoji, run, Temp};
use freetype::face::LoadFlag;
use harfbuzz_sys as hb;

/// Cell rows (bit x = column x) as the engine means them: drawing area top-left, margins blank.
fn expected(font: &Font, index: usize) -> Vec<u32> {
    let mut rows = font.glyphs[index].bitmap.rows.clone();
    rows.resize(font.variant.cell.1, 0);
    rows
}

fn freetype_cell(face: &freetype::Face, font: &Font, c: char, advance: usize) -> Vec<u32> {
    let (cell, draw) = (font.variant.cell, font.variant.draw);
    let code = c as usize;
    assert!(face.get_char_index(code).is_some_and(|g| g > 0), "{c} is not mapped");
    face.load_char(code, LoadFlag::RENDER | LoadFlag::TARGET_MONO | LoadFlag::NO_HINTING).unwrap();
    let slot = face.glyph();
    assert_eq!((slot.advance().x >> 6) as usize, advance, "advance of {c}");
    let bitmap = slot.bitmap();
    let mut out = vec![0u32; cell.1];
    for row in 0..bitmap.rows() {
        for col in 0..bitmap.width() {
            let byte = bitmap.buffer()[(row * bitmap.pitch() + col / 8) as usize];
            if byte & (0x80 >> (col % 8)) != 0 {
                let x = slot.bitmap_left() + col;
                let y = draw.1 as i32 - slot.bitmap_top() + row;
                assert!(
                    x >= 0 && (x as usize) < draw.0 && y >= 0 && (y as usize) < draw.1,
                    "{c} inks ({x},{y}), outside the drawing area"
                );
                out[y as usize] |= 1 << x;
            }
        }
    }
    out
}

#[derive(Default)]
struct Pen {
    contours: Vec<Vec<(f32, f32)>>,
}

type Funcs = *mut c_void;
type Point = unsafe extern "C" fn(Funcs, *mut c_void, *mut c_void, f32, f32, *mut c_void);
type Close = unsafe extern "C" fn(Funcs, *mut c_void, *mut c_void, *mut c_void);

// hb-draw.h, missing from the bindings
extern "C" {
    fn hb_draw_funcs_create() -> Funcs;
    fn hb_draw_funcs_set_move_to_func(f: Funcs, func: Point, data: *mut c_void, destroy: *mut c_void);
    fn hb_draw_funcs_set_line_to_func(f: Funcs, func: Point, data: *mut c_void, destroy: *mut c_void);
    fn hb_draw_funcs_set_close_path_func(f: Funcs, func: Close, data: *mut c_void, destroy: *mut c_void);
    fn hb_font_draw_glyph(font: *mut hb::hb_font_t, glyph: u32, funcs: Funcs, data: *mut c_void);
}

unsafe extern "C" fn move_to(_: Funcs, pen: *mut c_void, _: *mut c_void, x: f32, y: f32, _: *mut c_void) {
    (*pen.cast::<Pen>()).contours.push(vec![(x, y)]);
}
unsafe extern "C" fn line_to(_: Funcs, pen: *mut c_void, _: *mut c_void, x: f32, y: f32, _: *mut c_void) {
    (*pen.cast::<Pen>()).contours.last_mut().unwrap().push((x, y));
}
unsafe extern "C" fn close(_: Funcs, _: *mut c_void, _: *mut c_void, _: *mut c_void) {}

/// Shapes the text and rasterises HarfBuzz's outlines at pixel centres with the nonzero rule.
fn harfbuzz_cells(file: &[u8], font: &Font, text: &str, advance: usize) -> Vec<Vec<u32>> {
    let (cell, draw) = (font.variant.cell, font.variant.draw);
    let unit = (1024 / cell.1) as f32;
    unsafe {
        let blob = hb::hb_blob_create(file.as_ptr().cast(), file.len() as u32, hb::HB_MEMORY_MODE_READONLY, std::ptr::null_mut(), None);
        let face = hb::hb_face_create(blob, 0);
        let hb_font = hb::hb_font_create(face);
        let buffer = hb::hb_buffer_create();
        hb::hb_buffer_add_utf8(buffer, text.as_ptr().cast(), text.len() as i32, 0, text.len() as i32);
        hb::hb_buffer_guess_segment_properties(buffer);
        hb::hb_shape(hb_font, buffer, std::ptr::null(), 0);
        let mut n = 0;
        let infos = std::slice::from_raw_parts(hb::hb_buffer_get_glyph_infos(buffer, &mut n), n as usize);
        let positions = std::slice::from_raw_parts(hb::hb_buffer_get_glyph_positions(buffer, &mut n), n as usize);
        let funcs = hb_draw_funcs_create();
        hb_draw_funcs_set_move_to_func(funcs, move_to, std::ptr::null_mut(), std::ptr::null_mut());
        hb_draw_funcs_set_line_to_func(funcs, line_to, std::ptr::null_mut(), std::ptr::null_mut());
        hb_draw_funcs_set_close_path_func(funcs, close, std::ptr::null_mut(), std::ptr::null_mut());
        let cells = infos
            .iter()
            .zip(positions)
            .map(|(info, position)| {
                assert_ne!(info.codepoint, 0, "shaped to .notdef");
                assert_eq!(position.x_advance, (advance as f32 * unit) as i32);
                let mut pen = Pen::default();
                hb_font_draw_glyph(hb_font, info.codepoint, funcs, (&raw mut pen).cast());
                (0..cell.1)
                    .map(|row| {
                        let y = (draw.1 as f32 - row as f32 - 0.5) * unit;
                        (0..cell.0).fold(0u32, |bits, col| {
                            let x = (col as f32 + 0.5) * unit;
                            let mut winding = 0;
                            for c in &pen.contours {
                                for i in 0..c.len() {
                                    let (a, b) = (c[i], c[(i + 1) % c.len()]);
                                    if (a.1 <= y) != (b.1 <= y) && a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) > x {
                                        winding += if b.1 > a.1 { 1 } else { -1 };
                                    }
                                }
                            }
                            bits | u32::from(winding != 0) << col
                        })
                    })
                    .collect()
            })
            .collect();
        hb::hb_buffer_destroy(buffer);
        hb::hb_font_destroy(hb_font);
        hb::hb_face_destroy(face);
        hb::hb_blob_destroy(blob);
        cells
    }
}

#[test]
fn builds_are_byte_identical_and_render_like_the_engine() {
    let out = [Temp::new("build-a"), Temp::new("build-b")];
    let shipped = Temp::new("shipped");
    copy_without_emoji(&shipped.0);
    let project = shipped.0.clone();
    for dir in &out {
        let result = run(&["build", project.to_str().unwrap(), "--out", dir.0.to_str().unwrap()]);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    }
    let (_, fonts) = check_dir(&project, &Default::default()).result.unwrap();
    let library = freetype::Library::init().unwrap();
    let syllables: String = (0xAC00..=0xD7A3).map(|c| char::from_u32(c).unwrap()).collect();
    assert_eq!(fonts.len(), 3);
    for font in &fonts {
        let name = format!("Bitkodi-{}.ttf", font.variant.id);
        let file = std::fs::read(out[0].0.join(&name)).unwrap();
        assert_eq!(file, std::fs::read(out[1].0.join(&name)).unwrap(), "{name} differs between two builds");

        let face = library.new_memory_face(file.clone(), 0).unwrap();
        // 11172 syllables, .notdef, the 95 ASCII characters, 21 ligatures and their spacer
        assert_eq!(face.num_glyphs(), 11290);
        face.set_pixel_sizes(0, font.variant.cell.1 as u32).unwrap();
        for (i, c) in syllables.chars().enumerate() {
            assert_eq!(
                freetype_cell(&face, font, c, font.variant.cell.0),
                expected(font, i),
                "FreeType draws {c} differently in {name}"
            );
        }
        face.load_glyph(0, LoadFlag::RENDER | LoadFlag::TARGET_MONO).unwrap();
        assert!(face.glyph().bitmap().rows() > 0, ".notdef is blank");

        // a space is half as wide as a syllable and inks nothing, in both rasterisers
        let half = font.variant.cell.0 / 2;
        face.set_pixel_sizes(0, font.variant.cell.1 as u32).unwrap();
        let blank = vec![0; font.variant.cell.1];
        assert_eq!(freetype_cell(&face, font, ' ', half), blank, "{name}");
        assert_eq!(harfbuzz_cells(&file, font, " ", half), [blank], "{name}");

        let drawn = harfbuzz_cells(&file, font, &syllables, font.variant.cell.0);
        assert_eq!(drawn.len(), 11172);
        for (i, cell) in drawn.iter().enumerate() {
            assert_eq!(*cell, expected(font, i), "HarfBuzz draws {} differently in {name}", font.glyphs[i].char);
        }
    }
}
