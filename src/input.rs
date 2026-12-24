//! Keyboard + mouse input polling (UEFI SimpleTextInput / SimplePointer).

use crate::uefi::{self, InputKey, PointerState, SimplePointer, SimpleTextInput, Uefi, NOT_READY};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavKey {
    None,
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Backspace,
    Space,
    Tab,
    Char(u8),
    F1,
    F2,
    F5,
    F10,
    F12,
    Plus,
    Minus,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Insert,
}

pub struct Input {
    con_in: *mut SimpleTextInput,
    pointer: *mut SimplePointer,
    /// accumulated relative position when device is relative-mode
    rel_x: i32,
    rel_y: i32,
    /// last absolute position reported
    abs_x: i32,
    abs_y: i32,
    pointer_abs_mode: bool,
    has_pointer: bool,
    pointer_valid: bool,
    prev_left: bool,
    pub mouse_x: i32,
    pub mouse_y: i32,
    pub mouse_left: bool,
    pub mouse_left_pressed: bool, // edge-triggered
    pub mouse_right: bool,
    /// queue of nav keys pressed since last poll
    pending: [NavKey; 16],
    pending_len: usize,
}

impl Input {
    pub unsafe fn new(uefi: &Uefi) -> Input {
        let con_in = (*uefi.st).con_in;
        let pointer = uefi.locate_protocol(&uefi::SIMPLE_POINTER_GUID) as *mut SimplePointer;
        let pointer_abs_mode = if !pointer.is_null() {
            (*pointer).mode == uefi::POINTER_MODE_ABSOLUTE
        } else {
            false
        };
        Input {
            con_in,
            pointer,
            rel_x: 0,
            rel_y: 0,
            abs_x: 0,
            abs_y: 0,
            pointer_abs_mode,
            has_pointer: !pointer.is_null(),
            pointer_valid: false,
            prev_left: false,
            mouse_x: -1,
            mouse_y: -1,
            mouse_left: false,
            mouse_left_pressed: false,
            mouse_right: false,
            pending: [NavKey::None; 16],
            pending_len: 0,
        }
    }

    /// Drain all pending keyboard events into the queue.
    /// Call once per frame before handling.
    pub unsafe fn poll(&mut self) {
        if !self.pointer.is_null() {
            let f: uefi::GetStateFn = core::mem::transmute((*self.pointer).get_state);
            let mut st = PointerState {
                relative_movement_x: 0,
                relative_movement_y: 0,
                absolute_movement_x: 0,
                absolute_movement_y: 0,
                buttons: 0,
            };
            let status = f(self.pointer, &mut st);
            if status == uefi::SUCCESS {
                self.pointer_valid = true;
                let left = st.buttons & uefi::PTR_LEFT != 0;
                self.mouse_left_pressed = left && !self.prev_left;
                self.prev_left = left;
                self.mouse_left = left;
                self.mouse_right = st.buttons & 0x02 != 0;
                if self.pointer_abs_mode {
                    self.abs_x = st.absolute_movement_x;
                    self.abs_y = st.absolute_movement_y;
                } else {
                    self.rel_x += st.relative_movement_x;
                    self.rel_y += st.relative_movement_y;
                    self.abs_x = self.rel_x;
                    self.abs_y = self.rel_y;
                }
            }
        }

        // drain keyboard
        if self.con_in.is_null() {
            return;
        }
        let read: uefi::ReadKeyStrokeFn =
            core::mem::transmute((*self.con_in).read_key_stroke);
        let mut key = InputKey {
            scan_code: 0,
            unicode_char: 0,
        };
        for _ in 0..32 {
            let status = read(self.con_in, &mut key);
            if status != uefi::SUCCESS {
                break;
            }
            if let Some(k) = map_key(&key) {
                if self.pending_len < self.pending.len() {
                    self.pending[self.pending_len] = k;
                    self.pending_len += 1;
                }
            }
        }
        let _ = NOT_READY;
    }

    /// Pop next queued key (FIFO).
    pub fn pop_key(&mut self) -> NavKey {
        if self.pending_len == 0 {
            return NavKey::None;
        }
        let k = self.pending[0];
        self.pending_len -= 1;
        self.pending.copy_within(1..self.pending_len + 1, 0);
        k
    }

    /// Peek whether a specific key is queued (without consuming).
    pub fn has_key(&self, k: NavKey) -> bool {
        for i in 0..self.pending_len {
            if self.pending[i] == k {
                return true;
            }
        }
        false
    }

    /// Convert mouse absolute coords to screen coords.
    /// Caller supplies screen w/h; we cache last result in mouse_x/y.
    pub fn update_mouse_screen(&mut self, w: u32, h: u32) {
        // AbsoluteMovement on most UEFI firmware is already in pixels,
        // but some devices report a smaller range — scale by screen size
        // proportionally if the reported value is small.
        if !self.has_pointer || !self.pointer_valid {
            self.mouse_x = -1;
            self.mouse_y = -1;
            return;
        }
        let mut x = self.abs_x;
        let mut y = self.abs_y;
        if x < 0 {
            x = 0;
        }
        if y < 0 {
            y = 0;
        }
        self.mouse_x = (x as u32).min(w.saturating_sub(1)) as i32;
        self.mouse_y = (y as u32).min(h.saturating_sub(1)) as i32;
    }

    /// Whether the left mouse button was pressed this frame (edge).
    pub fn consume_click(&mut self) -> bool {
        let c = self.mouse_left_pressed;
        self.mouse_left_pressed = false;
        c
    }
}

fn map_key(key: &InputKey) -> Option<NavKey> {
    // EFI scan codes (PC set-1 style)
    match key.scan_code {
        0x48 => return Some(NavKey::Up),
        0x50 => return Some(NavKey::Down),
        0x4d => return Some(NavKey::Right),
        0x4b => return Some(NavKey::Left),
        0x47 => return Some(NavKey::Home),
        0x4f => return Some(NavKey::End),
        0x49 => return Some(NavKey::PageUp),
        0x51 => return Some(NavKey::PageDown),
        0x52 => return Some(NavKey::Insert),
        0x53 => return Some(NavKey::Delete),
        0x3b => return Some(NavKey::F1),
        0x3c => return Some(NavKey::F2),
        0x3f => return Some(NavKey::F5),
        0x44 => return Some(NavKey::F10),
        0x58 => return Some(NavKey::F12),
        0x4a => return Some(NavKey::Minus), // keypad minus
        0x4e => return Some(NavKey::Plus),  // keypad plus
        0x17 => return Some(NavKey::Escape),
        _ => {}
    }
    let u = key.unicode_char;
    match u {
        0x000d | 0x000a => Some(NavKey::Enter), // CR / LF
        0x001b => Some(NavKey::Escape),
        0x0008 => Some(NavKey::Backspace),
        0x0020 => Some(NavKey::Space),
        0x0009 => Some(NavKey::Tab),
        0x002b => Some(NavKey::Plus),
        0x002d => Some(NavKey::Minus),
        0x0030..=0x0039 | 0x0041..=0x005a | 0x0061..=0x007a | 0x0021..=0x007e => {
            Some(NavKey::Char(u as u8))
        }
        _ => None,
    }
}
