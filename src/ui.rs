//! Glass-morphism UI: themes, animated aurora background, particles,
//! frosted-glass panels rendered with a real backdrop blur.

use crate::font;
use crate::gop::{Color, Gfx};

// ---------------------------------------------------------------------------
// Themes
// ---------------------------------------------------------------------------

pub struct Theme {
    pub name: &'static [u8],
    pub bg_top: Color,
    pub bg_bot: Color,
    pub blob_a: Color,
    pub blob_b: Color,
    pub blob_c: Color,
    pub accent: Color,
    pub accent_dim: Color,
    pub glass: Color,   // tint over blurred backdrop
    pub glass_hi: Color, // top highlight
    pub text: Color,
    pub text_dim: Color,
    pub danger: Color,
    pub ok: Color,
}

pub static THEMES: [Theme; 3] = [
    // Nebula — deep indigo / cyan
    Theme {
        name: b"NEBULA",
        bg_top: Color::rgb(0x0a, 0x0e, 0x1f),
        bg_bot: Color::rgb(0x14, 0x0b, 0x2e),
        blob_a: Color::rgba(0x3b, 0x5b, 0xdb, 90),
        blob_b: Color::rgba(0x8b, 0x5c, 0xf6, 80),
        blob_c: Color::rgba(0x06, 0xb6, 0xd4, 70),
        accent: Color::rgb(0x67, 0xe8, 0xf9),
        accent_dim: Color::rgb(0x38, 0x9a, 0xc4),
        glass: Color::rgba(0x10, 0x16, 0x30, 110),
        glass_hi: Color::rgba(0xff, 0xff, 0xff, 26),
        text: Color::rgb(0xf1, 0xf5, 0xff),
        text_dim: Color::rgb(0x9c, 0xa8, 0xc4),
        danger: Color::rgb(0xf8, 0x71, 0x71),
        ok: Color::rgb(0x4a, 0xde, 0x9e),
    },
    // Ember — dark crimson / amber
    Theme {
        name: b"EMBER",
        bg_top: Color::rgb(0x16, 0x08, 0x0c),
        bg_bot: Color::rgb(0x24, 0x10, 0x08),
        blob_a: Color::rgba(0xf4, 0x3f, 0x5e, 85),
        blob_b: Color::rgba(0xfb, 0x92, 0x3c, 75),
        blob_c: Color::rgba(0xa8, 0x54, 0x00, 70),
        accent: Color::rgb(0xfd, 0xba, 0x74),
        accent_dim: Color::rgb(0xc2, 0x7d, 0x4a),
        glass: Color::rgba(0x28, 0x12, 0x14, 110),
        glass_hi: Color::rgba(0xff, 0xd9, 0xc0, 26),
        text: Color::rgb(0xff, 0xf3, 0xec),
        text_dim: Color::rgb(0xc4, 0x9a, 0x8a),
        danger: Color::rgb(0xef, 0x44, 0x44),
        ok: Color::rgb(0xa3, 0xe6, 0x35),
    },
    // Aurora — deep teal / mint
    Theme {
        name: b"AURORA",
        bg_top: Color::rgb(0x04, 0x14, 0x18),
        bg_bot: Color::rgb(0x08, 0x1e, 0x1c),
        blob_a: Color::rgba(0x10, 0xb9, 0x81, 85),
        blob_b: Color::rgba(0x34, 0xd3, 0x99, 70),
        blob_c: Color::rgba(0x06, 0xb6, 0xd4, 75),
        accent: Color::rgb(0x99, 0xf6, 0xe4),
        accent_dim: Color::rgb(0x4d, 0xa8, 0x96),
        glass: Color::rgba(0x0a, 0x20, 0x22, 110),
        glass_hi: Color::rgba(0xd0, 0xff, 0xf0, 26),
        text: Color::rgb(0xec, 0xff, 0xf5),
        text_dim: Color::rgb(0x93, 0xc4, 0xb4),
        danger: Color::rgb(0xfb, 0x71, 0x85),
        ok: Color::rgb(0x86, 0xef, 0xac),
    },
];

pub fn theme(idx: usize) -> &'static Theme {
    &THEMES[idx % THEMES.len()]
}

// ---------------------------------------------------------------------------
// Glow sprite (radial falloff), generated once into pool memory
// ---------------------------------------------------------------------------

pub const SPRITE_SIZE: u32 = 192;

pub unsafe fn make_glow_sprite(uefi: &crate::uefi::Uefi) -> *mut u8 {
    let n = (SPRITE_SIZE * SPRITE_SIZE) as usize;
    let buf = uefi.allocate_pool(crate::uefi::EfiLoaderData, n);
    if buf.is_null() {
        return core::ptr::null_mut();
    }
    let px = buf as *mut u8;
    let c = SPRITE_SIZE as i32 / 2;
    for y in 0..SPRITE_SIZE as i32 {
        for x in 0..SPRITE_SIZE as i32 {
            let dx = x - c;
            let dy = y - c;
            let d = crate::math::sqrt((dx * dx + dy * dy) as f32);
            let r = SPRITE_SIZE as f32 / 2.0;
            let t = if d >= r { 0.0 } else { 1.0 - d / r };
            // smooth falloff
            let a = (t * t * 255.0) as u8;
            *px.add((y as u32 * SPRITE_SIZE + x as u32) as usize) = a;
        }
    }
    px
}

// ---------------------------------------------------------------------------
// Particles
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub speed: f32,
    pub size: u8,
    pub phase: f32,
    pub drift: f32,
}

pub struct Particles {
    pub list: [Particle; 110],
}

impl Particles {
    pub fn new() -> Self {
        let mut list = [Particle {
            x: 0.0,
            y: 0.0,
            speed: 0.0,
            size: 1,
            phase: 0.0,
            drift: 0.0,
        }; 110];
        // deterministic LCG
        let mut s: u32 = 0x1234_5678;
        for p in list.iter_mut() {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            p.x = ((s >> 8) & 0xffff) as f32 / 65535.0;
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            p.y = ((s >> 8) & 0xffff) as f32 / 65535.0;
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            p.speed = 0.02 + ((s >> 8) & 0xff) as f32 / 255.0 * 0.08;
            p.size = 1 + ((s >> 20) & 3) as u8;
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            p.phase = ((s >> 8) & 0xffff) as f32 / 65535.0 * 6.28;
            p.drift = (((s >> 8) & 0xff) as f32 / 255.0 - 0.5) * 0.02;
        }
        Self { list }
    }
}

// ---------------------------------------------------------------------------
// Animated background: gradient + aurora blobs + particles
// ---------------------------------------------------------------------------

/// t_ms: milliseconds since UI start.
pub unsafe fn draw_background(
    g: &Gfx,
    theme: &Theme,
    t_ms: u32,
    particles: &Particles,
    sprite: *const u8,
) {
    g.vgrad(theme.bg_top, theme.bg_bot);

    if sprite.is_null() {
        return;
    }
    let t = t_ms as f32 / 1000.0;
    let (w, h) = (g.w as f32, g.h as f32);
    let blobs = [
        (theme.blob_a, 0.30f32, 0.35f32, 0.42f32, 0.0f32),
        (theme.blob_b, 0.70f32, 0.30f32, 0.38f32, 2.1f32),
        (theme.blob_c, 0.50f32, 0.75f32, 0.45f32, 4.2f32),
    ];
    let ss = SPRITE_SIZE as i32;
    for (col, bx, by, br, phase) in blobs.iter() {
        let cx = w * (bx + 0.18 * crate::math::sin(t * 0.11 + phase));
        let cy = h * (by + 0.15 * crate::math::cos(t * 0.13 + phase * 1.7));
        let rad = h * br * (1.0 + 0.08 * crate::math::sin(t * 0.2 + phase));
        // sprite is fixed size; scale by drawing with radius param approx:
        // we blit sprite scaled to rad*2 via simple nearest sampling
        blit_scaled(g, sprite, cx - rad, cy - rad, rad * 2.0, ss, ss, *col);
    }

    // particles
    for p in particles.list.iter() {
        let yy = crate::math::rem_euclid(p.y - t * p.speed * 0.05, 1.0);
        let xx = crate::math::rem_euclid(p.x + t * p.drift + crate::math::sin(p.phase * 0.01) * 0.01, 1.0);
        let tw = 0.55 + 0.45 * (crate::math::sin(t * 1.7 + p.phase));
        let a = (tw * 200.0) as u8;
        let px = (xx * w) as i32;
        let py = (yy * h) as i32;
        let c = Color::rgba(255, 255, 255, a);
        let s = p.size as i32;
        g.fill_rect(px, py, s, s, c);
    }
}

/// Blit sprite scaled to (dw x dh) at (x,y) — nearest neighbor.
unsafe fn blit_scaled(
    g: &Gfx,
    sprite: *const u8,
    x: f32,
    y: f32,
    dw: f32,
    sw: i32,
    sh: i32,
    color: Color,
) {
    let xi = x as i32;
    let yi = y as i32;
    let wd = dw as i32;
    let hd = dw as i32; // square
    if wd <= 0 {
        return;
    }
    let step = (sw.max(sh) as f32) / (wd.max(hd) as f32);
    for oy in 0..hd {
        for ox in 0..wd {
            let sx = ((ox as f32) * step) as i32;
            let sy = ((oy as f32) * step) as i32;
            if sx < 0 || sy < 0 || sx >= sw || sy >= sh {
                continue;
            }
            let a = *sprite.add((sy as u32 * sw as u32 + sx as u32) as usize);
            if a == 0 {
                continue;
            }
            let mut c = color;
            c.a = ((c.a as u32 * a as u32) / 255) as u8;
            g.blend_pixel((xi + ox) as u32, (yi + oy) as u32, c);
        }
    }
}

// ---------------------------------------------------------------------------
// Frosted glass panel
// ---------------------------------------------------------------------------

/// Draw a rounded glass panel. `copy` is a tight-packed w*h*4 snapshot of the
/// framebuffer taken BEFORE panels are drawn (for the blur backdrop).
pub unsafe fn glass_panel(
    g: &Gfx,
    copy: *const u8,
    copy_w: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rad: i32,
    theme: &Theme,
) {
    let r = rad.min(w / 2).min(h / 2).max(0);
    let r2 = (r * r) as i64;
    let blur_r: i32 = 9;
    const BLK: i32 = 2; // blur computed per 2x2 block for speed

    // per-block blurred color, then per-pixel shape test + tint
    let mut by = y;
    while by < y + h {
        let mut bx = x;
        while bx < x + w {
            // blur sample at block center
            let cx = bx + BLK / 2;
            let cy = by + BLK / 2;
            let mut acc = [0u32; 3];
            let taps = [
                (cx, cy),
                (cx - blur_r, cy),
                (cx + blur_r, cy),
                (cx, cy - blur_r),
                (cx, cy + blur_r),
            ];
            let mut n = 0u32;
            for &(tx, ty) in taps.iter() {
                if tx < 0 || ty < 0 || tx as u32 >= g.w || ty as u32 >= g.h {
                    continue;
                }
                let c = g.sample_copy(copy, copy_w, tx as u32, ty as u32);
                acc[0] += c.r as u32;
                acc[1] += c.g as u32;
                acc[2] += c.b as u32;
                n += 1;
            }
            let bc = if n > 0 {
                Color::rgb(
                    (acc[0] / n) as u8,
                    (acc[1] / n) as u8,
                    (acc[2] / n) as u8,
                )
            } else {
                Color::BLACK
            };
            let c = blend(bc, theme.glass);
            // fill block pixels that are inside the rounded shape
            for py in by..(by + BLK).min(y + h) {
                for px in bx..(bx + BLK).min(x + w) {
                    if !g.inside(px, py) {
                        continue;
                    }
                    let mut inside = true;
                    if px < x + r && py < y + r {
                        inside = d2(px, py, x + r, y + r) <= r2;
                    } else if px >= x + w - r && py < y + r {
                        inside = d2(px, py, x + w - 1 - r, y + r) <= r2;
                    } else if px < x + r && py >= y + h - r {
                        inside = d2(px, py, x + r, y + h - 1 - r) <= r2;
                    } else if px >= x + w - r && py >= y + h - r {
                        inside = d2(px, py, x + w - 1 - r, y + h - 1 - r) <= r2;
                    }
                    if inside {
                        g.blend_pixel(px as u32, py as u32, c);
                    }
                }
            }
            bx += BLK;
        }
        by += BLK;
    }

    // top inner highlight line
    let hl = theme.glass_hi;
    for px in (x + r)..(x + w - r) {
        g.blend_pixel(px as u32, y as u32, hl);
        g.blend_pixel(px as u32, (y + 1) as u32, Color::rgba(hl.r, hl.g, hl.b, hl.a / 2));
    }
    // border
    g.rounded_rect_border(x, y, w, h, rad, Color::rgba(255, 255, 255, 34));
}

#[inline]
fn d2(x: i32, y: i32, cx: i32, cy: i32) -> i64 {
    let dx = (x - cx) as i64;
    let dy = (y - cy) as i64;
    dx * dx + dy * dy
}

#[inline]
fn blend(base: Color, over: Color) -> Color {
    let a = over.a as u32;
    let inv = 255 - a;
    Color::rgba(
        ((base.r as u32 * inv + over.r as u32 * a) / 255) as u8,
        ((base.g as u32 * inv + over.g as u32 * a) / 255) as u8,
        ((base.b as u32 * inv + over.b as u32 * a) / 255) as u8,
        255,
    )
}

// ---------------------------------------------------------------------------
// Small widgets
// ---------------------------------------------------------------------------

/// Animated selection highlight behind a rect (pulsing border glow).
pub unsafe fn selection_glow(
    g: &Gfx,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rad: i32,
    t_ms: u32,
    accent: Color,
) {
    let pulse = crate::math::sin(t_ms as f32 / 600.0) * 0.5 + 0.5;
    let a = (90.0 + pulse * 90.0) as u32;
    // outer soft glow (two expanding borders)
    g.rounded_rect_border(x - 2, y - 2, w + 4, h + 4, rad + 2, Color::rgba(accent.r, accent.g, accent.b, (a / 3) as u8));
    g.rounded_rect_border(x - 1, y - 1, w + 2, h + 2, rad + 1, Color::rgba(accent.r, accent.g, accent.b, (a / 2) as u8));
    g.rounded_rect_border(x, y, w, h, rad, Color::rgba(accent.r, accent.g, accent.b, a as u8));
    // left accent bar
    g.fill_rect(x, y + 6, 3, h - 12, Color::rgba(accent.r, accent.g, accent.b, 220));
}

/// Horizontal progress bar (0..=1000 permille) with animated sheen.
pub unsafe fn progress_bar(
    g: &Gfx,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    pct: u32,
    theme: &Theme,
    t_ms: u32,
) {
    g.rounded_rect(x, y, w, h, h / 2, Color::rgba(255, 255, 255, 18));
    let fill_w = (w as u32 * pct.min(1000) / 1000) as i32;
    if fill_w > 0 {
        // gradient-ish fill: accent -> accent_dim
        for px in 0..fill_w {
            let t = px as u32 * 1000 / w.max(1) as u32;
            let c = Color::rgb(
                lerp8(theme.accent_dim.r, theme.accent.r, t),
                lerp8(theme.accent_dim.g, theme.accent.g, t),
                lerp8(theme.accent_dim.b, theme.accent.b, t),
            );
            g.fill_rect(x + px, y, 1, h, c);
        }
        // sheen
        let sheen_x = x + ((t_ms / 30) as i32 % (w + 80)) - 40;
        g.fill_rect(sheen_x, y, 30, h, Color::rgba(255, 255, 255, 40));
    }
}

#[inline]
fn lerp8(a: u8, b: u8, t: u32) -> u8 {
    (a as i32 + (b as i32 - a as i32) * t.min(1000) as i32 / 1000).clamp(0, 255) as u8
}

/// Small filled circle (status dot).
pub unsafe fn dot(g: &Gfx, cx: i32, cy: i32, r: i32, c: Color) {
    g.fill_circle(cx, cy, r, c);
}

/// itoa for u64/u32 into buffer; returns len.
pub fn u64_str(v: u64, buf: &mut [u8; 20]) -> usize {
    if v == 0 {
        buf[0] = b'0';
        return 1;
    }
    let mut tmp = [0u8; 20];
    let mut n = 0usize;
    let mut x = v;
    while x > 0 {
        tmp[n] = b'0' + (x % 10) as u8;
        x /= 10;
        n += 1;
    }
    for i in 0..n {
        buf[i] = tmp[n - 1 - i];
    }
    n
}

pub fn u32_str(v: u32, buf: &mut [u8; 12]) -> usize {
    u64_str(v as u64, unsafe { &mut *(buf as *mut [u8; 12] as *mut [u8; 20]) })
}

/// Format "HH:MM:SS" from Time fields.
pub fn time_str(t: &crate::uefi::Time, buf: &mut [u8; 9]) -> usize {
    fn two(v: u16, buf: &mut [u8], i: usize) {
        buf[i] = b'0' + (v / 10) as u8;
        buf[i + 1] = b'0' + (v % 10) as u8;
    }
    two(t.hour, buf, 0);
    buf[2] = b':';
    two(t.minute, buf, 3);
    buf[5] = b':';
    two(t.second, buf, 6);
    8
}

/// Draw a labeled row: dim label left, bright value right.
pub unsafe fn info_row(
    g: &Gfx,
    label: &[u8],
    value: &[u8],
    x: i32,
    y: i32,
    w: i32,
    scale: i32,
    theme: &Theme,
) {
    font::draw_text(g, label, x, y, scale, theme.text_dim);
    font::draw_text_right(g, value, x + w, y, scale, theme.text);
}
