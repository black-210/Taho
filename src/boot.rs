//! Boot execution, system info queries, and persisted settings.

use crate::entries::{device_path_instances, BootEntry, EntryKind, MAX_DEVPATH_INSTANCES};
use crate::uefi::{self, Uefi};

// EFI_BOOT_POLICY values
const BOOT_POLICY_EXACT_MATCH: u8 = 1;
const BOOT_POLICY_BOOT_SELECTION: u8 = 0;

/// Try to boot an entry. Returns true if an image was started
/// (start_image returns only if the image exits back to us).
pub unsafe fn boot_entry(uefi: &Uefi, entry: &BootEntry) -> bool {
    let mut inst = [(0usize, 0usize); MAX_DEVPATH_INSTANCES];
    let n = device_path_instances(&entry.dp[..entry.dp_len], &mut inst);
    for i in 0..n {
        let (off, len) = inst[i];
        if len > 2048 {
            continue;
        }
        // Copy the instance; if it ends with END_INSTANCE, patch the
        // subtype to END_ENTIRE so LoadImage sees a complete device path.
        let mut buf = [0u8; 2048];
        buf[..len].copy_from_slice(&entry.dp[off..off + len]);
        if len >= 4 && buf[len - 4] == 0x7f && buf[len - 3] == 0x01 {
            buf[len - 3] = 0xff;
        }
        let dp_ptr = buf.as_ptr();
        // try ExactMatch first, then BootSelection
        for policy in [BOOT_POLICY_EXACT_MATCH, BOOT_POLICY_BOOT_SELECTION] {
            match uefi.load_image_from_path(dp_ptr, policy) {
                Ok(image) => {
                    let _ = uefi.start_image(image);
                    return true;
                }
                Err(_) => continue,
            }
        }
    }
    false
}

/// Total conventional memory in MiB (via GetMemoryMap).
pub unsafe fn total_memory_mb(uefi: &Uefi) -> u64 {
    let bs = uefi.bs();
    let f: uefi::GetMemoryMapFn = core::mem::transmute((*bs).get_memory_map);

    let mut map_size: usize = 0;
    let mut map_key: usize = 0;
    let mut desc_size: usize = 0;
    let mut desc_ver: u32 = 0;
    // first call: get required size (returns BUFFER_TOO_SMALL)
    let _ = f(
        &mut map_size,
        core::ptr::null_mut(),
        &mut map_key,
        &mut desc_size,
        &mut desc_ver,
    );
    if map_size == 0 || desc_size == 0 {
        return 0;
    }
    let buf = uefi.allocate_pool(uefi::EfiLoaderData, map_size + 4096);
    if buf.is_null() {
        return 0;
    }
    let status = f(
        &mut map_size,
        buf as *mut uefi::MemoryDescriptor,
        &mut map_key,
        &mut desc_size,
        &mut desc_ver,
    );
    let mut total_pages: u64 = 0;
    if status == uefi::SUCCESS {
        let count = map_size / desc_size;
        let descs = core::slice::from_raw_parts(buf as *const uefi::MemoryDescriptor, count);
        for d in descs {
            if d.type_ == uefi::EfiConventionalMemory {
                total_pages += d.number_of_pages;
            }
        }
    }
    uefi.free_pool(buf);
    total_pages * 4096 / (1024 * 1024)
}

/// Secure Boot state: Some(true/false) if the variable exists.
pub unsafe fn secure_boot_state(uefi: &Uefi) -> Option<bool> {
    let mut name = [0u16; 16];
    uefi::ascii_to_utf16(b"SecureBoot", &mut name);
    let mut buf = [0u8; 1];
    uefi.read_variable(&name, &uefi::GLOBAL_VAR_GUID, &mut buf).map(|_| buf[0] != 0)
}

/// SetupMode: Some(true) means firmware is in setup/user mode without PK.
pub unsafe fn setup_mode(uefi: &Uefi) -> Option<bool> {
    let mut name = [0u16; 16];
    uefi::ascii_to_utf16(b"SetupMode", &mut name);
    let mut buf = [0u8; 1];
    uefi.read_variable(&name, &uefi::GLOBAL_VAR_GUID, &mut buf).map(|_| buf[0] != 0)
}

// ---------------------------------------------------------------------------
// Persisted Taho settings (UEFI variable "TahoCfg")
// ---------------------------------------------------------------------------

pub const SETTINGS_MAGIC: u32 = 0x5441484f; // "TAHO"
pub const SETTINGS_VERSION: u8 = 1;

#[derive(Clone, Copy)]
pub struct Settings {
    pub theme: u8,        // 0..2
    pub timeout_secs: u8, // 0 = wait forever
    pub default_entry: u16,
    pub animations: bool,
}

impl Settings {
    pub fn default() -> Self {
        Self {
            theme: 0,
            timeout_secs: 6,
            default_entry: 0,
            animations: true,
        }
    }

    fn to_bytes(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&SETTINGS_MAGIC.to_le_bytes());
        b[4] = SETTINGS_VERSION;
        b[5] = self.theme;
        b[6] = self.timeout_secs;
        b[7] = self.animations as u8;
        b[8..10].copy_from_slice(&self.default_entry.to_le_bytes());
        b
    }

    fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < 10 {
            return None;
        }
        if u32::from_le_bytes([b[0], b[1], b[2], b[3]]) != SETTINGS_MAGIC {
            return None;
        }
        if b[4] != SETTINGS_VERSION {
            return None;
        }
        Some(Settings {
            theme: b[5].min(2),
            timeout_secs: b[6].min(60),
            default_entry: u16::from_le_bytes([b[8], b[9]]),
            animations: b[7] != 0,
        })
    }
}

pub unsafe fn load_settings(uefi: &Uefi) -> Settings {
    let mut name = [0u16; 16];
    uefi::ascii_to_utf16(b"TahoCfg", &mut name);
    let mut buf = [0u8; 16];
    match uefi.read_variable(&name, &uefi::TAHO_VAR_GUID, &mut buf) {
        Some(n) if n >= 10 => Settings::from_bytes(&buf[..n]).unwrap_or_else(Settings::default),
        _ => Settings::default(),
    }
}

pub unsafe fn save_settings(uefi: &Uefi, s: &Settings) {
    let mut name = [0u16; 16];
    uefi::ascii_to_utf16(b"TahoCfg", &mut name);
    let data = s.to_bytes();
    // NV + BS + RT = 0x07
    let _ = uefi.set_variable(&name, &uefi::TAHO_VAR_GUID, 0x07, &data);
}

/// Display name of an entry kind for status text.
pub fn kind_name(e: &BootEntry) -> &'static str {
    match e.kind {
        EntryKind::BootOption(_) => "UEFI ENTRY",
        EntryKind::EspFile => "EFI FILE",
    }
}
