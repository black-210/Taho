//! Graphics Output Protocol wrapper and 2D drawing primitives.
//! Supports 32bpp RGBX/BGRX framebuffers with alpha blending.

use crate::uefi::{self, GraphicsOutput, GopMode, GopModeInfo, Uefi, PIXEL_BGRX, PIXEL_RGBX};

#[derive(Clone, Copy)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
    pub const BLACK: Color = Color::rgb(0x08, 0x0a, 0x14);
    pub const WHITE: Color = Color::rgb(0xf2, 0xf4, 0xfa);
    pub const DIM: Color = Color::rgb(0x9a, 0xa3, 0xb8);
}

#[derive(Clone, Copy)]
pub struct Gfx {
    pub fb: *mut u8,
    pub w: u32,
    pub h: u32,
    pub stride: usize, // bytes per scanline
    /// true if byte order is B,G,R,X (PixelBlueGreenRedReserved8BitPerColor)
    pub bgr: bool,
    pub bpp: u32,
}

impl Gfx {
    /// Initialize from GOP. Returns None if the mode is unsupported.
    pub unsafe fn from_gop(uefi: &Uefi) -> Option<Gfx> {
        let gop_ptr = uefi.locate_protocol(&uefi::GOP_GUID);
        if gop_ptr.is_null() {
            return None;
        }
        let gop: &mut GraphicsOutput = &mut *(gop_ptr as *mut GraphicsOutput);
        if gop.info.is_null() {
            return None;
        }
        let mode: &GopMode = &*gop.info;
        if mode.info.is_null() || mode.frame_buffer_base == 0 {
            return None;
        }
        let info: &GopModeInfo = &*mode.info;
        let (w, h, pf, stride) = (
            info.horizontal_resolution,
            info.vertical_resolution,
            info.pixel_format,
            info.pixels_per_scan_line,
        );
        let (bgr, bpp) = match pf {
            PIXEL_BGRX => (true, 4u32),
            PIXEL_RGBX => (false, 4u32),
            _ => return None, // masks / blt-only: unsupported
        };
        let _ = bpp;
        let stride_px = if stride == 0 { w } else { stride };
        Some(Gfx {
            fb: mode.frame_buffer_base as *mut u8,
            w,
            h,
            stride: stride_px as usize * 4,
            bgr,
            bpp: 32,
        })
    }

    #[inline]
    pub fn inside(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as u32) < self.w && (y as u32) < self.h
    }

    #[inline]
    fn offset(&self, x: u32, y: u32) -> usize {
        y as usize * self.stride + x as usize * 4
    }

    /// Raw pixel write, no bounds check on alpha.
    #[inline]
    pub unsafe fn put_pixel(&self, x: u32, y: u32, c: Color) {
        let p = self.fb.add(self.offset(x, y));
        let (p0, p1, p2) = if self.bgr { (c.b, c.g, c.r) } else { (c.r, c.g, c.b) };
        *p = p0;
        *p.add(1) = p1;
        *p.add(2) = p2;
        *p.add(3) = 0xff;
    }

    /// Alpha-blended pixel write (over existing content).
    #[inline]
    pub unsafe fn blend_pixel(&self, x: u32, y: u32, c: Color) {
        if !self.inside(x as i32, y as i32) {
            return;
        }
        let p = self.fb.add(self.offset(x, y));
        let a = c.a as u32;
        if a == 255 {
            let (p0, p1, p2) = if self.bgr { (c.b, c.g, c.r) } else { (c.r, c.g, c.b) };
            *p = p0;
            *p.add(1) = p1;
            *p.add(2) = p2;
            *p.add(3) = 0xff;
            return;
        }
        if a == 0 {
            return;
        }
        let inv = 255 - a;
        let (p0, p1, p2) = if self.bgr { (c.b, c.g, c.r) } else { (c.r, c.g, c.b) };
        *p = ((*p as u32 * inv + p0 as u32 * a) / 255) as u8;
        *p.add(1) = ((*p.add(1) as u32 * inv + p1 as u32 * a) / 255) as u8;
        *p.add(2) = ((*p.add(2) as u32 * inv + p2 as u32 * a) / 255) as u8;
    }

    /// Additive-ish glow write: brightens toward color (for aurora/particles).
    #[inline]
    pub unsafe fn glow_pixel(&self, x: u32, y: u32, c: Color) {
        if !self.inside(x as i32, y as i32) {
            return;
        }
        let p = self.fb.add(self.offset(x, y));
        let a = c.a as u32;
        if a == 0 {
            return;
        }
        let (p0, p1, p2) = if self.bgr { (c.b, c.g, c.r) } else { (c.r, c.g, c.b) };
        *p = (*p as u32 + (p0 as u32 * a) / 255).min(255) as u8;
        *p.add(1) = (*p.add(1) as u32 + (p1 as u32 * a) / 255).min(255) as u8;
        *p.add(2) = (*p.add(2) as u32 + (p2 as u32 * a) / 255).min(255) as u8;
    }

    pub unsafe fn clear(&self, c: Color) {
        for y in 0..self.h {
            for x in 0..self.w {
                self.put_pixel(x, y, c);
            }
        }
    }

    /// Vertical gradient fill.
    pub unsafe fn vgrad(&self, top: Color, bottom: Color) {
        for y in 0..self.h {
            let t = y as u32;
            let c = Color::rgba(
                lerp(top.r, bottom.r, t, self.h),
                lerp(top.g, bottom.g, t, self.h),
                lerp(top.b, bottom.b, t, self.h),
                255,
            );
            let row = self.fb.add(y as usize * self.stride);
            for x in 0..self.w {
                let p = row.add(x as usize * 4);
                let (p0, p1, p2) = if self.bgr { (c.b, c.g, c.r) } else { (c.r, c.g, c.b) };
                *p = p0;
                *p.add(1) = p1;
                *p.add(2) = p2;
                *p.add(3) = 0xff;
            }
        }
    }

    pub unsafe fn fill_rect(&self, x: i32, y: i32, w: i32, h: i32, c: Color) {
        let x0 = x.max(0) as u32;
        let y0 = y.max(0) as u32;
        let x1 = (x + w).min(self.w as i32).max(0) as u32;
        let y1 = (y + h).min(self.h as i32).max(0) as u32;
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_pixel(px, py, c);
            }
        }
    }

    /// Filled rounded rectangle via scanline corner test.
    pub unsafe fn rounded_rect(&self, x: i32, y: i32, w: i32, h: i32, rad: i32, c: Color) {
        let r = rad.min(w / 2).min(h / 2).max(0);
        for py in y..(y + h) {
            for px in x..(x + w) {
                if !self.inside(px, py) {
                    continue;
                }
                // corner distance check
                let mut inside = true;
                if px < x + r && py < y + r {
                    inside = dist2(px, py, x + r, y + r) <= (r * r) as i64;
                } else if px >= x + w - r && py < y + r {
                    inside = dist2(px, py, x + w - 1 - r, y + r) <= (r * r) as i64;
                } else if px < x + r && py >= y + h - r {
                    inside = dist2(px, py, x + r, y + h - 1 - r) <= (r * r) as i64;
                } else if px >= x + w - r && py >= y + h - r {
                    inside = dist2(px, py, x + w - 1 - r, y + h - 1 - r) <= (r * r) as i64;
                }
                if inside {
                    self.blend_pixel(px as u32, py as u32, c);
                }
            }
        }
    }

    /// Rounded-rect outline (1px border).
    pub unsafe fn rounded_rect_border(
        &self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        rad: i32,
        c: Color,
    ) {
        self.rounded_rect(x, y, w, 1, rad.min(4), c);
        self.rounded_rect(x, y + h - 1, w, 1, rad.min(4), c);
        self.rounded_rect(x, y, 1, h, rad.min(4), c);
        self.rounded_rect(x + w - 1, y, 1, h, rad.min(4), c);
        // corner arcs
        let r = rad.min(w / 2).min(h / 2).max(1);
        self.arc(x + r, y + r, r, 180, 270, c);
        self.arc(x + w - 1 - r, y + r, r, 270, 360, c);
        self.arc(x + r, y + h - 1 - r, r, 90, 180, c);
        self.arc(x + w - 1 - r, y + h - 1 - r, r, 0, 90, c);
    }

    /// Draw arc segment (degrees) — used for borders & progress ring.
    pub unsafe fn arc(&self, cx: i32, cy: i32, r: i32, a0: i32, a1: i32, c: Color) {
        let mut a = a0;
        while a <= a1 {
            let rad = (a as f32) * core::f32::consts::PI / 180.0;
            let x = cx + (crate::math::cos(rad) * r as f32) as i32;
            let y = cy - (crate::math::sin(rad) * r as f32) as i32;
            self.blend_pixel(x as u32, y as u32, c);
            a += 2;
        }
    }

    /// Progress ring (0..=1000 permille).
    pub unsafe fn ring(&self, cx: i32, cy: i32, r: i32, thickness: i32, pct: u32, c: Color) {
        let sweep = (pct.min(1000) * 360 / 1000) as i32;
        for t in 0..thickness {
            self.arc(cx, cy, r - t, 0, sweep, c);
        }
    }

    pub unsafe fn line(&self, x0: i32, y0: i32, x1: i32, y1: i32, c: Color) {
        let dx = (x1 - x0).abs();
        let dy = (y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx - dy;
        let (mut x, mut y) = (x0, y0);
        loop {
            if self.inside(x, y) {
                self.blend_pixel(x as u32, y as u32, c);
            }
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 > -dy {
                err -= dy;
                x += sx;
            }
            if e2 < dx {
                err += dx;
                y += sy;
            }
        }
    }

    pub unsafe fn circle(&self, cx: i32, cy: i32, r: i32, c: Color) {
        let mut x = r;
        let mut y = 0;
        let mut err = 0i32;
        while x >= y {
            for (px, py) in [
                (cx + x, cy + y),
                (cx + y, cy + x),
                (cx - y, cy + x),
                (cx - x, cy + y),
                (cx - x, cy - y),
                (cx - y, cy - x),
                (cx + y, cy - x),
                (cx + x, cy - y),
            ] {
                if self.inside(px, py) {
                    self.blend_pixel(px as u32, py as u32, c);
                }
            }
            y += 1;
            if err <= 0 {
                err += 2 * y + 1;
            }
            if err > 0 {
                x -= 1;
                err -= 2 * x + 1;
            }
        }
    }

    /// Filled circle.
    pub unsafe fn fill_circle(&self, cx: i32, cy: i32, r: i32, c: Color) {
        let r2 = (r * r) as i64;
        for py in -r..=r {
            for px in -r..=r {
                if (px * px + py * py) as i64 <= r2 {
                    let x = cx + px;
                    let y = cy + py;
                    if self.inside(x, y) {
                        self.blend_pixel(x as u32, y as u32, c);
                    }
                }
            }
        }
    }

    /// Soft radial sprite blit: draws `sprite` (alpha mask, w*h bytes)
    /// tinted with color at (x,y). Sprite alpha 0..255.
    pub unsafe fn blit_sprite(&self, x: i32, y: i32, sprite: &[u8], sw: u32, sh: u32, c: Color) {
        for sy in 0..sh as i32 {
            for sx in 0..sw as i32 {
                let a = *sprite.get((sy as u32 * sw + sx as u32) as usize).unwrap_or(&0);
                if a == 0 {
                    continue;
                }
                let mut col = c;
                col.a = ((col.a as u32 * a as u32) / 255) as u8;
                self.blend_pixel((x + sx) as u32, (y + sy) as u32, col);
            }
        }
    }

    /// Copy raw framebuffer region (for frosted-glass backdrop sampling).
    pub unsafe fn copy_region_to(&self, dst: *mut u8, x: u32, y: u32, w: u32, h: u32) {
        for row in 0..h {
            let src = self.fb.add(((y + row) as usize) * self.stride + (x as usize) * 4);
            let d = dst.add((row as usize) * (w as usize) * 4);
            core::ptr::copy_nonoverlapping(src, d, (w as usize) * 4);
        }
    }

    /// Sample a pixel from a copied region buffer (w*h*4, tight packing).
    #[inline]
    pub unsafe fn sample_copy(&self, copy: *const u8, copy_w: u32, x: u32, y: u32) -> Color {
        let off = (y as usize) * (copy_w as usize) * 4 + (x as usize) * 4;
        let p = copy.add(off);
        let (b0, g0, r0) = if self.bgr {
            (*p, *p.add(1), *p.add(2))
        } else {
            (*p.add(2), *p.add(1), *p)
        };
        Color::rgb(r0, g0, b0)
    }
}

#[inline]
fn dist2(x: i32, y: i32, cx: i32, cy: i32) -> i64 {
    let dx = (x - cx) as i64;
    let dy = (y - cy) as i64;
    dx * dx + dy * dy
}

#[inline]
fn lerp(a: u8, b: u8, t: u32, total: u32) -> u8 {
    if total == 0 {
        return a;
    }
    let v = a as u32 + ((b as i32 - a as i32) * t as i32 / total.max(1) as i32) as u32;
    v.clamp(0, 255) as u8
}
