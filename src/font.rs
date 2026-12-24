//! Bitmap font rendering (8x8 font8x8, public domain).

mod font_data;
use crate::gop::{Color, Gfx};
use font_data::FONT8X8;

pub const CHAR_W: u32 = 8;
pub const CHAR_H: u32 = 8;

/// Draw a string of ASCII/UTF-8 bytes. Non-ASCII bytes render as '?'.
/// `scale` is integer pixel multiplier (1, 2, 3...).
pub unsafe fn draw_text(
    g: &Gfx,
    s: &[u8],
    x: i32,
    y: i32,
    scale: i32,
    color: Color,
) {
    let mut cx = x;
    for &b in s {
        let idx = if b < 128 { b as usize } else { b'?' as usize };
        let glyph = &FONT8X8[idx];
        for row in 0..8 {
            let bits = glyph[row];
            for col in 0..8 {
                if bits & (1 << col) != 0 {
                    let px = cx + col as i32 * scale;
                    let py = y + row as i32 * scale;
                    // fill scaled block
                    for sy in 0..scale {
                        for sx in 0..scale {
                            g.blend_pixel(
                                (px + sx) as u32,
                                (py + sy) as u32,
                                color,
                            );
                        }
                    }
                }
            }
        }
        cx += 8 * scale;
    }
}

/// Measure text width in pixels.
pub fn text_width(s: &[u8], scale: i32) -> i32 {
    s.len() as i32 * 8 * scale
}

/// Draw text centered horizontally at cx.
pub unsafe fn draw_text_center(
    g: &Gfx,
    s: &[u8],
    cx: i32,
    y: i32,
    scale: i32,
    color: Color,
) {
    let w = text_width(s, scale);
    draw_text(g, s, cx - w / 2, y, scale, color);
}

/// Draw text right-aligned ending at rx.
pub unsafe fn draw_text_right(
    g: &Gfx,
    s: &[u8],
    rx: i32,
    y: i32,
    scale: i32,
    color: Color,
) {
    let w = text_width(s, scale);
    draw_text(g, s, rx - w, y, scale, color);
}
