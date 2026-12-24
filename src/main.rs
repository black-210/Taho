//! Taho — a from-scratch UEFI boot manager.
//! No external crates, no OS: talks to firmware directly.

#![no_std]
#![no_main]
#![allow(dead_code, unused_assignments)]

mod boot;
mod entries;
mod font;
mod gop;
mod math;
mod input;
mod ui;
mod uefi;

use entries::{EntryKind, EntryList};
use font::{draw_text, draw_text_right};
use gop::{Color, Gfx};
use input::{Input, NavKey};
use ui::Theme;
use uefi::{Handle, SystemTable, Uefi};

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    // Halt — firmware watchdog is disabled, so we just stop.
    loop {
        core::hint::spin_loop();
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "efiapi" fn efi_main(
    image_handle: Handle,
    system_table: *mut SystemTable,
) -> isize {
    if system_table.is_null() {
        return 1;
    }
    let uefi = Uefi {
        image_handle,
        st: system_table,
    };
    UEFI_CTX = &uefi as *const Uefi;
    app_main(&uefi);
    0
}

// ---------------------------------------------------------------------------
// App state
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum State {
    Splash,
    Menu,
    PowerMenu,
    Booting,
    Error,
}

struct App {
    state: State,
    state_frame: u32,
    frame: u32,
    t_ms: u32,
    gfx: Gfx,
    has_gop: bool,
    input: Input,
    entries: *mut EntryList,
    selected: usize,
    theme_idx: usize,
    settings: boot::Settings,
    // resources
    glow_sprite: *mut u8,
    backdrop: *mut u8, // w*h*4 tight-packed copy for glass blur
    backdrop_ok: bool,
    particles: ui::Particles,
    // layout cache for hit-testing
    row_rects: [(i32, i32, i32, i32); 12], // x,y,w,h per visible row
    row_entry: [usize; 12],               // entry index per visible row
    rows_shown: usize,
    scroll: usize,
    power_rects: [(i32, i32, i32, i32); 3],
    power_labels: [&'static [u8]; 3],
    // info strings (pre-rendered once)
    fw_vendor: [u8; 48],
    fw_vendor_len: usize,
    mem_mb: u64,
    res_w: u32,
    res_h: u32,
    secure: Option<bool>,
    setup_mode: Option<bool>,
    error_msg: [u8; 64],
    error_len: usize,
    countdown_cancelled: bool,
    last_countdown: u8,
    mouse_in_menu: bool,
    power_sel: usize,
}

unsafe fn app_main(uefi: &Uefi) {
    // Disable the firmware watchdog so long rendering can't reset us.
    disable_watchdog(uefi);

    let gfx = match Gfx::from_gop(uefi) {
        Some(g) => g,
        None => {
            text_fallback(uefi);
            return;
        }
    };

    let settings = boot::load_settings(uefi);
    // EntryList is large (~50KB); keep it off the stack in pool memory.
    let entries_ptr = uefi.allocate_pool(
        uefi::EfiLoaderData,
        core::mem::size_of::<EntryList>(),
    ) as *mut EntryList;
    if entries_ptr.is_null() {
        uefi.exit_app((0x8000_0000_0000_000cu64 as i64) as isize); // OUT_OF_RESOURCES
    }
    (*entries_ptr) = EntryList::new();
    entries::enumerate_into(uefi, &mut *entries_ptr);
    let entries = entries_ptr;
    let mem_mb = boot::total_memory_mb(uefi);
    let secure = boot::secure_boot_state(uefi);
    let setup_mode = boot::setup_mode(uefi);

    // vendor string
    let mut fw_vendor = [0u8; 48];
    let fw_vendor_len = uefi.firmware_vendor(&mut fw_vendor);

    // resources
    let glow_sprite = ui::make_glow_sprite(uefi);
    let px_count = (gfx.w as usize) * (gfx.h as usize) * 4;
    let backdrop = uefi.allocate_pool(uefi::EfiLoaderData, px_count) as *mut u8;
    let backdrop_ok = !backdrop.is_null();

    let mut app = App {
        state: State::Splash,
        state_frame: 0,
        frame: 0,
        t_ms: 0,
        gfx,
        has_gop: true,
        input: Input::new(uefi),
        entries,
        selected: 0,
        theme_idx: settings.theme as usize,
        settings,
        glow_sprite,
        backdrop,
        backdrop_ok,
        particles: ui::Particles::new(),
        row_rects: [(0, 0, 0, 0); 12],
        row_entry: [0; 12],
        rows_shown: 0,
        scroll: 0,
        power_rects: [(0, 0, 0, 0); 3],
        power_labels: [b"RESTART", b"SHUTDOWN", b"EXIT FW"],
        fw_vendor,
        fw_vendor_len,
        mem_mb,
        res_w: gfx.w,
        res_h: gfx.h,
        secure,
        setup_mode,
        error_msg: [0u8; 64],
        error_len: 0,
        countdown_cancelled: false,
        last_countdown: 0,
        mouse_in_menu: false,
        power_sel: 0,
    };

    // pick initial selection: persisted default if valid
    if app.settings.default_entry < app.ents().len as u16
        && app.ents().get(app.settings.default_entry as usize).map(|e| e.enabled).unwrap_or(false)
    {
        app.selected = app.settings.default_entry as usize;
    } else {
        app.selected = first_enabled(app.ents()).unwrap_or(0);
    }

    loop {
        app.frame();
        uefi.stall(16_000); // ~60fps cap
        app.t_ms = app.t_ms.wrapping_add(16);
        app.frame = app.frame.wrapping_add(1);
    }
}

fn first_enabled(list: &EntryList) -> Option<usize> {
    for i in 0..list.len {
        if let Some(e) = list.get(i) {
            if e.enabled {
                return Some(i);
            }
        }
    }
    None
}

unsafe fn disable_watchdog(uefi: &Uefi) {
    let bs = uefi.bs();
    let f: unsafe extern "efiapi" fn(u64, u64, usize, *const u16) -> isize =
        core::mem::transmute((*bs).set_watchdog_timer);
    f(0, 0, 0, core::ptr::null());
}

// ---------------------------------------------------------------------------
// Frame dispatch
// ---------------------------------------------------------------------------

impl App {
    // Pool memory is never freed, so 'static is sound here and avoids
    // borrow conflicts with the rest of the UI state.
    #[inline]
    fn ents(&self) -> &'static EntryList {
        unsafe { &*self.entries }
    }
    #[inline]
    fn ents_mut(&mut self) -> &'static mut EntryList {
        unsafe { &mut *self.entries }
    }

    unsafe fn frame(&mut self) {
        let uefi = current_uefi();
        self.input.poll();
        self.input.update_mouse_screen(self.gfx.w, self.gfx.h);

        match self.state {
            State::Splash => self.frame_splash(),
            State::Menu => self.frame_menu(),
            State::PowerMenu => self.frame_power(),
            State::Booting => self.frame_booting(uefi),
            State::Error => self.frame_error(uefi),
        }
        self.draw_cursor();
    }

    // -- Splash -------------------------------------------------------------

    unsafe fn frame_splash(&mut self) {
        let g = &self.gfx;
        let th = ui::theme(self.theme_idx);
        g.vgrad(th.bg_top, th.bg_bot);
        if !self.glow_sprite.is_null() {
            let t = self.t_ms as f32 / 1000.0;
            blit_centered_scaled(g, self.glow_sprite, g.w as i32 / 2, g.h as i32 * 2 / 5, (g.h as f32 * 0.9) as i32, th.accent);
            let _ = t;
        }

        let fs = font_scale(self.gfx.w, self.gfx.h);
        let logo_scale = fs + 2;
        let cx = self.gfx.w as i32 / 2;
        let cy = self.gfx.h as i32 / 2 - (fs as i32 * 8);

        // "TAHO" letters animate in one by one
        let word = b"TAHO";
        let spacing = 10 * logo_scale;
        let total_w = 4 * 8 * logo_scale + 3 * spacing;
        let mut lx = cx - total_w / 2;
        let ly = cy - 4 * logo_scale;
        for (i, &ch) in word.iter().enumerate() {
            let start = 200 + i as u32 * 140;
            let p = ((self.t_ms.saturating_sub(start)) as f32 / 260.0).clamp(0.0, 1.0);
            if p <= 0.0 {
                lx += 8 * logo_scale + spacing;
                continue;
            }
            let ease = 1.0 - (1.0 - p) * (1.0 - p);
            let yoff = ((1.0 - ease) * 26.0) as i32;
            let alpha = (ease * 255.0) as u8;
            let mut buf = [0u8; 2];
            buf[0] = ch;
            draw_text(
                g,
                &buf[..1],
                lx,
                ly + yoff,
                logo_scale,
                Color::rgba(th.accent.r, th.accent.g, th.accent.b, alpha),
            );
            lx += 8 * logo_scale + spacing;
        }

        // subtitle fade
        let sub_p = ((self.t_ms.saturating_sub(900)) as f32 / 500.0).clamp(0.0, 1.0);
        if sub_p > 0.0 {
            draw_text(
                g,
                b"U E F I   B O O T   M A N A G E R",
                cx - (26 * 8 * fs) / 2,
                cy + 6 * logo_scale,
                fs,
                Color::rgba(th.text_dim.r, th.text_dim.g, th.text_dim.b, (sub_p * 255.0) as u8),
            );
        }

        // loading bar
        let bar_w = (self.gfx.w as i32) / 3;
        let bar_x = cx - bar_w / 2;
        let bar_y = self.gfx.h as i32 - (self.gfx.h as i32) / 5;
        let p = (self.t_ms as f32 / 1500.0).clamp(0.0, 1.0);
        ui::progress_bar(g, bar_x, bar_y, bar_w, 6, (p * 1000.0) as u32, th, self.t_ms);

        // version
        draw_text(
            g,
            b"TAHO v1.0 - FROM SCRATCH",
            cx - (22 * 8 * fs) / 2,
            bar_y + 18,
            fs,
            Color::rgba(th.text_dim.r, th.text_dim.g, th.text_dim.b, 160),
        );

        // skip on any key
        let mut skip = false;
        for _ in 0..8 {
            if self.input.pop_key() != NavKey::None {
                skip = true;
            }
        }
        if self.t_ms > 1700 || skip {
            self.state = State::Menu;
            self.state_frame = 0;
        }
    }

    // -- Main menu ----------------------------------------------------------

    unsafe fn frame_menu(&mut self) {
        self.render_menu();
        self.handle_menu_input();
    }

    unsafe fn render_menu(&mut self) {
        let g = &self.gfx;
        let th = ui::theme(self.theme_idx);
        let fs = font_scale(g.w, g.h);
        let t = self.t_ms;

        // 1. background
        ui::draw_background(g, th, t, &self.particles, self.glow_sprite);

        // 2. snapshot for glass blur
        if self.backdrop_ok {
            g.copy_region_to(self.backdrop, 0, 0, g.w, g.h);
        }

        // 3. layout
        let m = (g.w as i32 * 35) / 1000;
        let header_h = (g.h as i32 * 110) / 1000;
        let footer_h = (g.h as i32 * 80) / 1000;
        let panel_y = m + header_h;
        let panel_h = g.h as i32 - panel_y - footer_h - m / 2;
        let left_w = (g.w as i32 * 560) / 1000;
        let right_w = g.w as i32 - m - left_w - (m * 2) / 3;
        let right_x = g.w as i32 - m - right_w;

        // 4. panels
        if self.backdrop_ok {
            ui::glass_panel(g, self.backdrop, g.w, m, panel_y, left_w, panel_h, 18, th);
            ui::glass_panel(g, self.backdrop, g.w, right_x, panel_y, right_w, panel_h, 18, th);
        } else {
            g.rounded_rect(m, panel_y, left_w, panel_h, 18, Color::rgba(10, 14, 30, 160));
            g.rounded_rect(right_x, panel_y, right_w, panel_h, 18, Color::rgba(10, 14, 30, 160));
        }

        // 5. header
        self.draw_header(fs, th);

        // 6. entries list (left panel)
        self.draw_entries(fs, th, m, panel_y, left_w, panel_h);

        // 7. system info (right panel)
        self.draw_sysinfo(fs, th, right_x, panel_y, right_w, panel_h);

        // 8. footer + countdown
        self.draw_footer(fs, th, footer_h);
    }

    unsafe fn draw_header(&mut self, fs: i32, th: &Theme) {
        let g = &self.gfx;
        let m = (g.w as i32 * 35) / 1000;
        let cx = g.w as i32 / 2;

        // Logo "TAHO" — big, accent colored with glow
        let logo_scale = fs + 2;
        let logo = b"TAHO";
        let spacing = 8 * logo_scale;
        let total_w = 4 * 8 * logo_scale + 3 * spacing;
        let mut lx = cx - total_w / 2;
        let ly = m / 2;
        for &ch in logo.iter() {
            let mut b = [0u8; 1];
            b[0] = ch;
            draw_text(g, &b, lx, ly, logo_scale, th.accent);
            lx += 8 * logo_scale + spacing;
        }
        // tagline under logo
        draw_text(
            g,
            b"U E F I   B O O T   M A N A G E R",
            cx - (26 * 8 * fs) / 2,
            ly + 8 * logo_scale + 4,
            fs,
            th.text_dim,
        );

        // right side: clock + secure chip
        let mut tb = [0u8; 9];
        if let Some(tm) = current_uefi().get_time() {
            let n = ui::time_str(&tm, &mut tb);
            draw_text(g, &tb[..n], g.w as i32 - m - 8 * fs * 8, m, fs, th.text);
        }
        // secure chip
        let chip = match self.secure {
            Some(true) => (b"SECURE BOOT: ON".as_slice(), th.ok),
            Some(false) => (b"SECURE BOOT: OFF".as_slice(), th.danger),
            None => (b"SECURE BOOT: N/A".as_slice(), th.text_dim),
        };
        let cw = chip.0.len() as i32 * 8 * fs + 16;
        let chx = g.w as i32 - m - cw;
        let chy = m + 8 * fs + 8;
        g.rounded_rect(chx, chy, cw, 8 * fs + 10, 6, Color::rgba(chip.1.r, chip.1.g, chip.1.b, 60));
        draw_text(g, chip.0, chx + 8, chy + 5, fs, chip.1);
    }

    unsafe fn draw_entries(&mut self, fs: i32, th: &Theme, px: i32, py: i32, pw: i32, ph: i32) {
        let g = &self.gfx;
        let pad = 14 * fs / 2 + 8;
        let title_h = 8 * fs + 14;
        draw_text(g, b"BOOT ENTRIES", px + pad, py + 10, fs, th.text_dim);
        // count badge
        let mut nb = [0u8; 20];
        let nn = ui::u64_str(self.ents().len as u64, &mut nb);
        draw_text_right(g, &nb[..nn], px + pw - pad, py + 10, fs, th.accent);

        let list_top = py + title_h + 8;
        let list_h = py + ph - list_top - pad;
        let rh = ((list_h as i32) / 9).clamp(44, 78);
        let visible = ((list_h / rh).max(1) as usize).min(12);

        // scroll to keep selection visible
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if self.selected >= self.scroll + visible {
            self.scroll = self.selected + 1 - visible;
        }

        self.rows_shown = 0;
        for vi in 0..visible.min(12) {
            let idx = self.scroll + vi;
            let Some(e) = self.ents().get(idx) else { break };
            let ry = list_top + vi as i32 * rh;
            let rx = px + pad;
            let rw = pw - pad * 2;
            let is_sel = idx == self.selected;
            let dimmed = !e.enabled;

            // row background
            let row_bg = if is_sel {
                Color::rgba(255, 255, 255, 26)
            } else {
                Color::rgba(255, 255, 255, 8)
            };
            g.rounded_rect(rx, ry, rw, rh - 8, 10, row_bg);
            if is_sel {
                ui::selection_glow(g, rx, ry, rw, rh - 8, 10, self.t_ms, th.accent);
            }

            // index chip
            let mut ib = [0u8; 4];
            let mut label_off = 0i32;
            if idx < 9 {
                ib[0] = b'0' + idx as u8;
                draw_text(g, &ib[..1], rx + 10, ry + (rh - 8 - 8 * fs) / 2, fs, if is_sel { th.accent } else { th.text_dim });
                label_off = 8 * fs + 14;
            }
            let _ = label_off;

            // label
            let text_y = ry + (rh - 8 - 8 * fs) / 2;
            let text_c = if dimmed { th.text_dim } else { th.text };
            draw_text(g, e.label_str(), rx + 12 + 8 * fs + 10, text_y, fs, text_c);

            // kind tag right
            let kind = match e.kind {
                EntryKind::BootOption(_) => b"UEFI".as_slice(),
                EntryKind::EspFile => b"FILE".as_slice(),
            };
            let _kw = kind.len() as i32 * 8 * fs / 2 + 12;
            draw_text_right(g, kind, rx + rw - 10, text_y, fs / 2 + 1, th.text_dim);

            // disabled marker
            if dimmed {
                draw_text(g, b"(disabled)", rx + 12 + 8 * fs + 10 + e.label_str().len() as i32 * 8 * fs + 12, text_y, fs, th.danger);
            }

            // store hit rect
            self.row_rects[vi] = (rx, ry, rw, rh - 8);
            self.row_entry[vi] = idx;
            self.rows_shown = vi + 1;
        }

        // scroll indicator
        if self.ents().len > visible {
            let track_x = px + pw - pad + 4;
            let track_y = list_top;
            let track_h = list_h;
            g.fill_rect(track_x, track_y, 3, track_h, Color::rgba(255, 255, 255, 20));
            let thumb_h = (track_h as u32 * visible as u32 / self.ents().len as u32).max(20);
            let max_scroll = self.ents().len - visible;
            let thumb_y = track_y + (track_h as i32 - thumb_h as i32) * self.scroll as i32 / max_scroll.max(1) as i32;
            g.fill_rect(track_x, thumb_y, 3, thumb_h as i32, th.accent);
        }
    }

    unsafe fn draw_sysinfo(&mut self, fs: i32, th: &Theme, px: i32, py: i32, pw: i32, ph: i32) {
        let g = &self.gfx;
        let pad = 14 * fs / 2 + 8;
        draw_text(g, b"SYSTEM", px + pad, py + 10, fs, th.text_dim);

        let mut y = py + 8 * fs + 26;
        let row_h = 8 * fs + 16;
        let val_x = px + pw - pad;

        // Firmware
        let mut vb = [0u8; 48];
        let vn = self.fw_vendor_len.min(40);
        vb[..vn].copy_from_slice(&self.fw_vendor[..vn]);
        ui::info_row(g, b"Firmware", &vb[..vn], px + pad, y, pw - pad * 2, fs, th);
        y += row_h;

        // Resolution
        let mut rb = [0u8; 16];
        let rn = fmt_res(self.res_w, self.res_h, &mut rb);
        ui::info_row(g, b"Display", &rb[..rn], px + pad, y, pw - pad * 2, fs, th);
        y += row_h;

        // Memory
        let mut mb = [0u8; 20];
        let mn = ui::u64_str(self.mem_mb, &mut mb);
        let mut mstr = [0u8; 24];
        mstr[..mn].copy_from_slice(&mb[..mn]);
        let ml = mn;
        mstr[ml..ml + 3].copy_from_slice(b" MB");
        ui::info_row(g, b"Memory", &mstr[..ml + 3], px + pad, y, pw - pad * 2, fs, th);
        y += row_h;

        // Secure boot
        let sb: &[u8] = match self.secure {
            Some(true) => b"ENABLED",
            Some(false) => b"DISABLED",
            None => b"N/A",
        };
        let sbc = match self.secure {
            Some(true) => th.ok,
            Some(false) => th.danger,
            None => th.text_dim,
        };
        draw_text(g, b"Secure Boot", px + pad, y, fs, th.text_dim);
        draw_text_right(g, sb, val_x, y, fs, sbc);
        y += row_h;

        // Setup mode
        if let Some(sm) = self.setup_mode {
            let sv: &[u8] = if sm { b"SETUP" } else { b"USER" };
            ui::info_row(g, b"Mode", sv, px + pad, y, pw - pad * 2, fs, th);
            y += row_h;
        }

        // Theme
        let tn = ui::theme(self.theme_idx).name;
        ui::info_row(g, b"Theme", tn, px + pad, y, pw - pad * 2, fs, th);
        y += row_h;

        // Timeout
        let mut tb = [0u8; 20];
        let mut tlab = [0u8; 24];
        if self.settings.timeout_secs == 0 {
            tlab[..5].copy_from_slice(b"MANUAL");
        } else {
            let n = ui::u64_str(self.settings.timeout_secs as u64, &mut tb);
            tlab[..n].copy_from_slice(&tb[..n]);
            tlab[n..n + 2].copy_from_slice(b" s");
        }
        let tlen = if self.settings.timeout_secs == 0 { 6 } else { ui::u64_str(self.settings.timeout_secs as u64, &mut tb) + 2 };
        ui::info_row(g, b"Timeout", &tlab[..tlen], px + pad, y, pw - pad * 2, fs, th);
        y += row_h + 10;

        // Power buttons
        let bw = (pw - pad * 2 - 20) / 3;
        let bh = 8 * fs + 14;
        for i in 0..3 {
            let bx = px + pad + i as i32 * (bw + 10);
            let by = py + ph - pad - bh;
            let hover = self.input.mouse_x >= bx && self.input.mouse_x < bx + bw
                && self.input.mouse_y >= by && self.input.mouse_y < by + bh;
            let bg = if hover { Color::rgba(255, 255, 255, 40) } else { Color::rgba(255, 255, 255, 16) };
            g.rounded_rect(bx, by, bw, bh, 8, bg);
            g.rounded_rect_border(bx, by, bw, bh, 8, Color::rgba(255, 255, 255, 40));
            let label = self.power_labels[i];
            let lw = label.len() as i32 * 8 * (fs / 2 + 1);
            draw_text(g, label, bx + (bw - lw) / 2, by + (bh - 8 * (fs / 2 + 1)) / 2, fs / 2 + 1, th.text);
            self.power_rects[i] = (bx, by, bw, bh);
        }
    }

    unsafe fn draw_footer(&mut self, fs: i32, th: &Theme, footer_h: i32) {
        let g = &self.gfx;
        let m = (g.w as i32 * 35) / 1000;
        let fy = g.h as i32 - footer_h;
        // separator line
        g.fill_rect(m, fy, g.w as i32 - 2 * m, 1, Color::rgba(255, 255, 255, 22));

        // hints
        let hints = b"UP/DOWN navigate   ENTER boot   T theme   P power   F5 refresh   +/- timeout";
        let hw = hints.len() as i32 * 8 * (fs / 2 + 1);
        draw_text(g, hints, (g.w as i32 - hw) / 2, fy + 10, fs / 2 + 1, th.text_dim);

        // countdown
        if self.settings.timeout_secs > 0 && self.state == State::Menu {
            let timeout_frames = self.settings.timeout_secs as u32 * 60;
            if !self.countdown_cancelled {
                let elapsed = self.state_frame.min(timeout_frames);
                let remain = timeout_frames - elapsed;
                let secs = (remain + 59) / 60;
                if let Some(e) = self.ents().get(self.selected) {
                    if e.enabled {
                        let secs = secs.min(99);
                        let mut lb = [0u8; 96];
                        let mut ll = 0usize;
                        lb[ll..ll + 5].copy_from_slice(b"BOOT ");
                        ll += 5;
                        let nl = e.label_str().len().min(40);
                        lb[ll..ll + nl].copy_from_slice(&e.label_str()[..nl]);
                        ll += nl;
                        lb[ll..ll + 3].copy_from_slice(b" in ");
                        ll += 3;
                        if secs >= 10 {
                            lb[ll] = b'0' + (secs / 10) as u8;
                            ll += 1;
                        }
                        lb[ll] = b'0' + (secs % 10) as u8;
                        ll += 1;
                        lb[ll] = b's';
                        ll += 1;
                        let small = fs / 2 + 1;
                        let tw = ll as i32 * 8 * small;
                        draw_text(g, &lb[..ll], (g.w as i32 - tw) / 2, fy + footer_h - 26, small, th.text);
                        let pct = elapsed * 1000 / timeout_frames;
                        let bar_y = fy + footer_h - 12;
                        let bar_w = g.w as i32 / 3;
                        ui::progress_bar(g, (g.w as i32 - bar_w) / 2, bar_y, bar_w, 4, pct, th, self.t_ms);
                    }
                }
            }
        }
    }

    unsafe fn handle_menu_input(&mut self) {
        let mut any_key = false;
        let mut keys = [NavKey::None; 16];
        let mut nk = 0usize;
        for _ in 0..16 {
            let k = self.input.pop_key();
            if k == NavKey::None {
                break;
            }
            keys[nk] = k;
            nk += 1;
            any_key = true;
        }

        // countdown cancel on any key
        if any_key && self.settings.timeout_secs > 0 && !self.countdown_cancelled {
            self.countdown_cancelled = true;
        }

        // keyboard nav
        let _count = self.ents().len;
        for &k in keys[..nk].iter() {
            match k {
                NavKey::Up => self.move_sel(-1),
                NavKey::Down => self.move_sel(1),
                NavKey::Enter | NavKey::Space => self.try_boot_selected(),
                NavKey::Char(b't') | NavKey::Char(b'T') => self.cycle_theme(),
                NavKey::Char(b'p') | NavKey::Char(b'P') | NavKey::Escape => {
                    self.state = State::PowerMenu;
                    self.state_frame = 0;
                }
                NavKey::F5 => self.refresh_entries(),
                NavKey::Plus => self.adjust_timeout(1),
                NavKey::Minus => self.adjust_timeout(-1),
                NavKey::F1 => {}
                _ => {}
            }
        }

        // mouse: hover selects, click boots
        if self.input.mouse_x >= 0 {
            for vi in 0..self.rows_shown {
                let (rx, ry, rw, rh) = self.row_rects[vi];
                let idx = self.row_entry[vi];
                if self.input.mouse_x >= rx && self.input.mouse_x < rx + rw
                    && self.input.mouse_y >= ry && self.input.mouse_y < ry + rh
                {
                    self.selected = idx;
                    self.mouse_in_menu = true;
                    if self.input.consume_click() {
                        self.try_boot_selected();
                        return;
                    }
                    break;
                }
            }
            // power buttons hover/click handled in power state; in menu they
            // act as shortcuts too
            for i in 0..3 {
                let (bx, by, bw, bh) = self.power_rects[i];
                if self.input.mouse_x >= bx && self.input.mouse_x < bx + bw
                    && self.input.mouse_y >= by && self.input.mouse_y < by + bh
                    && self.input.consume_click()
                {
                    match i {
                        0 => current_uefi().reset(uefi::RESET_WARM),
                        1 => current_uefi().reset(uefi::RESET_SHUTDOWN),
                        _ => current_uefi().exit_app(uefi::SUCCESS),
                    }
                }
            }
        }

        // countdown auto-boot
        if self.settings.timeout_secs > 0 && !self.countdown_cancelled {
            self.state_frame += 1;
            let timeout_frames = self.settings.timeout_secs as u32 * 60;
            if self.state_frame >= timeout_frames {
                self.try_boot_selected();
            }
        }
    }

    fn move_sel(&mut self, dir: i32) {
        let count = self.ents().len;
        if count == 0 {
            return;
        }
        let mut idx = self.selected as i32;
        for _ in 0..count {
            idx = (idx + dir + count as i32) % count as i32;
            if let Some(e) = self.ents().get(idx as usize) {
                if e.enabled {
                    self.selected = idx as usize;
                    return;
                }
            }
        }
    }

    unsafe fn try_boot_selected(&mut self) {
        let Some(e) = self.ents().get(self.selected) else { return };
        if !e.enabled {
            self.show_error(b"Entry is disabled");
            return;
        }
        self.settings.default_entry = self.selected as u16;
        boot::save_settings(current_uefi(), &self.settings);
        self.state = State::Booting;
        self.state_frame = 0;
    }

    fn cycle_theme(&mut self) {
        self.theme_idx = (self.theme_idx + 1) % ui::THEMES.len();
        self.settings.theme = self.theme_idx as u8;
        unsafe { boot::save_settings(current_uefi(), &self.settings) };
    }

    fn adjust_timeout(&mut self, delta: i32) {
        let v = self.settings.timeout_secs as i32 + delta;
        self.settings.timeout_secs = v.clamp(0, 60) as u8;
        unsafe { boot::save_settings(current_uefi(), &self.settings) };
    }

    unsafe fn refresh_entries(&mut self) {
        entries::enumerate_into(current_uefi(), self.ents_mut());
        if self.selected >= self.ents().len {
            self.selected = first_enabled(self.ents()).unwrap_or(0);
        }
    }

    fn show_error(&mut self, msg: &[u8]) {
        let n = msg.len().min(63);
        self.error_msg[..n].copy_from_slice(&msg[..n]);
        self.error_len = n;
        self.state = State::Error;
        self.state_frame = 0;
    }

    // -- Power menu ---------------------------------------------------------

    unsafe fn frame_power(&mut self) {
        // reuse menu render then overlay
        self.render_menu();

        let g = &self.gfx;
        let th = ui::theme(self.theme_idx);
        let fs = font_scale(g.w, g.h);

        // dim background
        g.fill_rect(0, 0, g.w as i32, g.h as i32, Color::rgba(0, 0, 0, 110));

        let pw = (g.w as i32 * 34).min(560);
        let ph = 8 * fs * 5 + 60;
        let px = (g.w as i32 - pw) / 2;
        let py = (g.h as i32 - ph) / 2;
        if self.backdrop_ok {
            ui::glass_panel(g, self.backdrop, g.w, px, py, pw, ph, 16, th);
        } else {
            g.rounded_rect(px, py, pw, ph, 16, Color::rgba(10, 14, 30, 200));
        }

        draw_text_center(g, b"POWER", g.w as i32 / 2, py + 16, fs + 1, th.text);

        let opts: [&[u8]; 3] = [b"RESTART", b"SHUTDOWN", b"EXIT FIRMWARE"];
        for _ in 0..8 {
            match self.input.pop_key() {
                NavKey::Up => self.power_sel = (self.power_sel + 2) % 3,
                NavKey::Down => self.power_sel = (self.power_sel + 1) % 3,
                NavKey::Left => self.power_sel = (self.power_sel + 2) % 3,
                NavKey::Right => self.power_sel = (self.power_sel + 1) % 3,
                NavKey::Enter => {
                    match self.power_sel {
                        0 => current_uefi().reset(uefi::RESET_WARM),
                        1 => current_uefi().reset(uefi::RESET_SHUTDOWN),
                        _ => current_uefi().exit_app(uefi::SUCCESS),
                    }
                }
                NavKey::Escape => {
                    self.state = State::Menu;
                    self.state_frame = 0;
                }
                NavKey::None => break,
                _ => {}
            }
        }

        for i in 0..3 {
            let oy = py + 8 * fs * 2 + i as i32 * (8 * fs + 12);
            let ow = pw - 60;
            let ox = px + 30;
            let sel = i == self.power_sel;
            let row_bg = if sel { Color::rgba(255, 255, 255, 30) } else { Color::rgba(255, 255, 255, 8) };
            g.rounded_rect(ox, oy - 4, ow, 8 * fs + 8, 8, row_bg);
            if sel {
                ui::selection_glow(g, ox, oy - 4, ow, 8 * fs + 8, 8, self.t_ms, th.accent);
            }
            let c = if sel { th.text } else { th.text_dim };
            draw_text(g, opts[i], ox + 14, oy, fs, c);
        }
        draw_text(g, b"ESC back", px + 30, py + ph - 8 * fs - 10, fs / 2 + 1, th.text_dim);
        self.state_frame += 1;
    }

    // -- Booting ------------------------------------------------------------

    unsafe fn frame_booting(&mut self, uefi: &Uefi) {
        let g = &self.gfx;
        let th = ui::theme(self.theme_idx);
        let fs = font_scale(g.w, g.h);

        // dark overlay
        g.fill_rect(0, 0, g.w as i32, g.h as i32, Color::rgba(4, 6, 12, 220));

        let cx = g.w as i32 / 2;
        let cy = g.h as i32 / 2;

        // spinner arc
        let ang = (self.state_frame as i32 * 6) % 360;
        g.arc(cx, cy - 30, 26, ang, ang + 240, th.accent);
        g.arc(cx, cy - 30, 26, ang + 240, ang + 300, Color::rgba(255, 255, 255, 40));

        let idx = self.selected;
        let label: &[u8] = self.ents().get(idx).map(|e| e.label_str()).unwrap_or(b"...");
        let mut msg = [0u8; 64];
        let mut ml = 0usize;
        msg[..7].copy_from_slice(b"STARTING");
        ml = 7;
        msg[ml] = b' ';
        ml += 1;
        let nl = label.len().min(40);
        msg[ml..ml + nl].copy_from_slice(&label[..nl]);
        ml += nl;
        draw_text_center(g, &msg[..ml], cx, cy + 16, fs + 1, th.text);

        draw_text_center(
            g,
            b"Handing off to firmware...",
            cx,
            cy + 16 + 8 * (fs + 1) + 8,
            fs,
            th.text_dim,
        );

        self.state_frame += 1;
        if self.state_frame == 45 {
            // actually boot
            let e = match self.ents().get(idx) {
                Some(e) => e,
                None => {
                    self.state = State::Menu;
                    return;
                }
            };
            let ok = boot::boot_entry(uefi, e);
            if !ok {
                self.show_error_from(b"BOOT FAILED - image not found", uefi);
            } else {
                // the image returned control to us — back to the menu
                self.state = State::Menu;
                self.state_frame = 0;
            }
        }
    }

    unsafe fn frame_error(&mut self, uefi: &Uefi) {
        self.render_menu();
        let g = &self.gfx;
        let th = ui::theme(self.theme_idx);
        let fs = font_scale(g.w, g.h);
        let _ = uefi;
        let bw = self.error_len as i32 * 8 * fs + 40;
        let bh = 8 * fs + 30;
        let bx = (g.w as i32 - bw) / 2;
        let by = g.h as i32 - 30 - bh - (g.h as i32 * 80) / 1000;
        g.rounded_rect(bx, by, bw, bh, 10, Color::rgba(60, 10, 16, 200));
        g.rounded_rect_border(bx, by, bw, bh, 10, th.danger);
        draw_text_center(g, &self.error_msg[..self.error_len], g.w as i32 / 2, by + 15, fs, th.danger);
        self.state_frame += 1;
        if self.state_frame > 150 {
            self.state = State::Menu;
            self.state_frame = 0;
        }
    }

    unsafe fn show_error_from(&mut self, msg: &[u8], _uefi: &Uefi) {
        self.show_error(msg);
    }

    // -- Mouse cursor ---------------------------------------------------------

    unsafe fn draw_cursor(&mut self) {
        let g = &self.gfx;
        let (mx, my) = (self.input.mouse_x, self.input.mouse_y);
        if mx < 0 || my < 0 {
            return;
        }
        let th = ui::theme(self.theme_idx);
        // arrow cursor
        let c = th.accent;
        let dark = Color::rgb(10, 12, 20);
        let pts = [
            (mx, my), (mx, my + 16), (mx + 5, my + 12), (mx + 9, my + 18),
            (mx + 12, my + 16), (mx + 8, my + 10), (mx + 13, my + 10),
        ];
        // simple filled polygon via rows
        for i in 0..pts.len() - 1 {
            g.line(pts[i].0, pts[i].1, pts[i + 1].0, pts[i + 1].1, dark);
        }
        g.line(pts[pts.len() - 1].0, pts[pts.len() - 1].1, pts[0].0, pts[0].1, dark);
        for i in 0..pts.len() - 1 {
            g.line(pts[i].0, pts[i].1, pts[i + 1].0, pts[i + 1].1, c);
        }
        g.line(pts[pts.len() - 1].0, pts[pts.len() - 1].1, pts[0].0, pts[0].1, c);
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn font_scale(w: u32, h: u32) -> i32 {
    let s = crate::math::round((w as f32 / 800.0).min(h as f32 / 450.0)) as i32;
    s.clamp(1, 3)
}

fn fmt_res(w: u32, h: u32, buf: &mut [u8; 16]) -> usize {
    let mut n = 0usize;
    let mut x = w as u64;
    let mut tmp = [0u8; 8];
    let mut tn = 0usize;
    if x == 0 {
        tmp[0] = b'0';
        tn = 1;
    }
    while x > 0 {
        tmp[tn] = b'0' + (x % 10) as u8;
        x /= 10;
        tn += 1;
    }
    for i in 0..tn {
        buf[n] = tmp[tn - 1 - i];
        n += 1;
    }
    buf[n] = b'x';
    n += 1;
    x = h as u64;
    tn = 0;
    if x == 0 {
        tmp[0] = b'0';
        tn = 1;
    }
    while x > 0 {
        tmp[tn] = b'0' + (x % 10) as u8;
        x /= 10;
        tn += 1;
    }
    for i in 0..tn {
        buf[n] = tmp[tn - 1 - i];
        n += 1;
    }
    n
}

unsafe fn blit_centered_scaled(g: &Gfx, sprite: *const u8, cx: i32, cy: i32, size: i32, color: Color) {
    // reuse ui's blit via draw_background-like path: approximate with glow pixels
    // Simple approach: draw concentric soft circles using sprite rows is costly;
    // instead call ui helper indirectly — we expose blit through draw_background only.
    // Here: draw a few translucent circles for the splash glow.
    let _ = sprite;
    for i in (0..6).rev() {
        let r = size / 2 - i * (size / 14);
        if r > 0 {
            g.circle(cx, cy, r, Color::rgba(color.r, color.g, color.b, 12));
        }
    }
}

unsafe fn draw_text_center(g: &Gfx, s: &[u8], cx: i32, y: i32, scale: i32, color: Color) {
    let w = font::text_width(s, scale);
    font::draw_text(g, s, cx - w / 2, y, scale, color);
}

// The Uefi context is created once in efi_main; we stash it in a static so
// helper methods can reach firmware services without threading it everywhere.
static mut UEFI_CTX: *const Uefi = core::ptr::null();

unsafe fn current_uefi() -> &'static Uefi {
    &*UEFI_CTX
}

// ---------------------------------------------------------------------------
// Text-mode fallback (no GOP available)
// ---------------------------------------------------------------------------

unsafe fn text_fallback(uefi: &Uefi) {
    let con = uefi.con_out();
    let clear: uefi::ClearScreenFn = core::mem::transmute((*con).clear_screen);
    let out: uefi::OutputStringFn = core::mem::transmute((*con).output_string);
    let attr: uefi::SetAttributeFn = core::mem::transmute((*con).set_attribute);

    clear(con);
    attr(con, 0x0f);
    let mut line = [0u16; 128];
    let print = |s: &[u8], con: &mut uefi::SimpleTextOutput, out: uefi::OutputStringFn, line: &mut [u16; 128]| {
        for (i, &b) in s.iter().enumerate() {
            line[i] = b as u16;
        }
        line[s.len()] = b'\r' as u16;
        line[s.len() + 1] = 0;
        out(con, line.as_ptr());
    };

    print(b"TAHO UEFI Boot Manager v1.0", con, out, &mut line);
    print(b"-------------------------------", con, out, &mut line);
    let mut list = EntryList::new();
    entries::enumerate_into(uefi, &mut list);
    let mut idx = 0usize;
    for e in list.iter() {
        let mut l = [0u8; 64];
        let n = e.label_str().len().min(50);
        l[..n].copy_from_slice(&e.label_str()[..n]);
        let suffix: &[u8] = if e.enabled { b"" } else { b" (disabled)" };
        for (i, &b) in suffix.iter().enumerate() {
            l[n + i] = b;
        }
        let total = n + suffix.len();
        l[total] = b'\r' as u8;
        // OutputString needs UTF-16; build properly
        let mut u16l = [0u16; 80];
        for i in 0..total {
            u16l[i] = l[i] as u16;
        }
        u16l[total] = 0x0d;
        u16l[total + 1] = 0;
        out(con, u16l.as_ptr());
        idx += 1;
        if idx > 20 {
            break;
        }
    }
    print(b"", con, out, &mut line);
    print(b"Use firmware boot menu or reinstall with GOP for GUI.", con, out, &mut line);

    // wait for a key then exit
    if (*uefi.st).con_in.is_null() {
        uefi.exit_app(uefi::SUCCESS);
    }
    let mut key = uefi::InputKey { scan_code: 0, unicode_char: 0 };
    let read: uefi::ReadKeyStrokeFn = core::mem::transmute((*(*uefi.st).con_in).read_key_stroke);
    let mut waited = 0usize;
    while waited < 600 {
        if read(uefi.con_in(), &mut key) == uefi::SUCCESS {
            break;
        }
        uefi.stall(100_000);
        waited += 1;
    }
    uefi.exit_app(uefi::SUCCESS);
}
