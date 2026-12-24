//! Boot entry discovery.
//!  * Parses UEFI Boot#### variables (the real firmware boot entries:
//!    Windows Boot Manager, Linux shim, etc.)
//!  * Scans the EFI System Partition for *.efi files as extra entries.

use crate::uefi::{self, Handle, Uefi, FILE_MODE_READ, LOADED_IMAGE_DP_GUID, SFS_GUID};
use core::ffi::c_void;

pub const MAX_ENTRIES: usize = 24;
pub const MAX_LABEL: usize = 40;
pub const MAX_DP: usize = 2048;
pub const MAX_VAR_SIZE: usize = 16384;
pub const MAX_DEVPATH_INSTANCES: usize = 4;
const MAX_SCAN_DEPTH: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// Standard UEFI boot option (Boot#### variable)
    BootOption(u16),
    /// .efi file found on the ESP
    EspFile,
}

pub struct BootEntry {
    pub label: [u8; MAX_LABEL],
    pub label_len: usize,
    pub kind: EntryKind,
    /// Complete device path bytes (one or more instances, END_ENTIRE terminated)
    pub dp: [u8; MAX_DP],
    pub dp_len: usize,
    /// false when the boot option is marked inactive
    pub enabled: bool,
    /// ASCII path hint (for ESP files) or device-path tail, used for dedup
    pub path_hint: [u8; 96],
    pub path_len: usize,
}

impl BootEntry {
    pub fn label_str(&self) -> &[u8] {
        &self.label[..self.label_len]
    }
    pub fn path_str(&self) -> &[u8] {
        &self.path_hint[..self.path_len]
    }
}

pub struct EntryList {
    pub entries: [Option<BootEntry>; MAX_ENTRIES],
    pub len: usize,
}

impl EntryList {
    pub fn new() -> Self {
        Self {
            entries: core::array::from_fn(|_| None),
            len: 0,
        }
    }
    pub fn count(&self) -> usize {
        self.len
    }
    pub fn get(&self, i: usize) -> Option<&BootEntry> {
        if i < self.len {
            self.entries[i].as_ref()
        } else {
            None
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = &BootEntry> {
        self.entries[..self.len].iter().filter_map(|e| e.as_ref())
    }
    fn push(&mut self, e: BootEntry) {
        if self.len < MAX_ENTRIES {
            self.entries[self.len] = Some(e);
            self.len += 1;
        }
    }
}

// ---------------------------------------------------------------------------
// Device path helpers
// ---------------------------------------------------------------------------

#[inline]
fn node_len(dp: &[u8], pos: usize) -> usize {
    if pos + 4 > dp.len() {
        return 0;
    }
    let l = u16::from_le_bytes([dp[pos + 2], dp[pos + 3]]) as usize;
    if l < 4 {
        return 0;
    }
    l
}

/// Iterate over device path *instances* inside `dp`.
/// Each instance is (offset, length) covering a complete path incl. END node.
pub fn device_path_instances(dp: &[u8], out: &mut [(usize, usize); MAX_DEVPATH_INSTANCES]) -> usize {
    let mut count = 0usize;
    let mut pos = 0usize;
    let mut start = 0usize;
    while pos + 4 <= dp.len() && count < out.len() {
        let len = node_len(dp, pos);
        if len == 0 || pos + len > dp.len() {
            break;
        }
        let ty = dp[pos];
        let sub = dp[pos + 1];
        // END_ENTIRE (0x7f/0xff) or END_INSTANCE (0x7f/0x01) both end an instance
        if ty == 0x7f && (sub == 0xff || sub == 0x01) {
            out[count] = (start, pos + len - start);
            count += 1;
            pos += len;
            start = pos;
            if pos >= dp.len() {
                break;
            }
            continue;
        }
        pos += len;
    }
    count
}

/// Find offset of first MEDIA_FILEPATH node (type 4, sub 4).
pub fn first_filepath_offset(dp: &[u8]) -> Option<usize> {
    let mut pos = 0usize;
    while pos + 4 <= dp.len() {
        let len = node_len(dp, pos);
        if len == 0 || pos + len > dp.len() {
            return None;
        }
        if dp[pos] == 0x04 && dp[pos + 1] == 0x04 {
            return Some(pos);
        }
        if dp[pos] == 0x7f {
            return None;
        }
        pos += len;
    }
    None
}

/// Extract the last FILEPATH node's UTF-16 text as lowercase ASCII.
pub fn last_filepath_ascii(dp: &[u8], out: &mut [u8]) -> usize {
    let mut pos = 0usize;
    let mut last: Option<(usize, usize)> = None;
    while pos + 4 <= dp.len() {
        let len = node_len(dp, pos);
        if len == 0 || pos + len > dp.len() {
            break;
        }
        if dp[pos] == 0x04 && dp[pos + 1] == 0x04 {
            last = Some((pos, len));
        }
        pos += len;
    }
    let n = match last {
        Some((p, l)) => {
            let data = &dp[p + 4..p + l];
            let mut i = 0usize;
            while i + 1 < data.len() && i / 2 < out.len() - 1 {
                let c = u16::from_le_bytes([data[i], data[i + 1]]);
                if c == 0 {
                    break;
                }
                out[i / 2] = if c < 0x80 {
                    (c as u8).to_ascii_lowercase()
                } else {
                    b'?'
                };
                i += 2;
            }
            i / 2
        }
        None => 0,
    };
    out[n] = 0;
    n
}

// ---------------------------------------------------------------------------
// Enumeration
// ---------------------------------------------------------------------------

pub unsafe fn enumerate_into(uefi: &Uefi, list: &mut EntryList) {
    enumerate_boot_options(uefi, list);
    enumerate_esp_files(uefi, list);
}

unsafe fn enumerate_boot_options(uefi: &Uefi, list: &mut EntryList) {
    let mut order: [u16; 64] = [0u16; 64];
    let mut order_len = 0usize;

    let mut name_buf = [0u16; 16];
    uefi::ascii_to_utf16(b"BootOrder", &mut name_buf);
    let mut data = [0u8; 256];
    if let Some(n) = uefi.read_variable(&name_buf, &uefi::GLOBAL_VAR_GUID, &mut data) {
        let count = n / 2;
        for i in 0..count.min(64) {
            order[i] = u16::from_le_bytes([data[i * 2], data[i * 2 + 1]]);
        }
        order_len = count.min(64);
    }

    unsafe fn add_boot_var(uefi: &Uefi, list: &mut EntryList, num: u16) {
        if list.len >= MAX_ENTRIES {
            return;
        }
        let mut nb = [0u16; 12];
        let hex = b"0123456789ABCDEF";
        nb[0] = 'B' as u16;
        nb[1] = 'o' as u16;
        nb[2] = 'o' as u16;
        nb[3] = 't' as u16;
        nb[4] = hex[((num >> 12) & 0xf) as usize] as u16;
        nb[5] = hex[((num >> 8) & 0xf) as usize] as u16;
        nb[6] = hex[((num >> 4) & 0xf) as usize] as u16;
        nb[7] = hex[(num & 0xf) as usize] as u16;
        nb[8] = 0;

        // Boot option data can be large; read via pool.
        let mut nv = [0u16; 12];
        nv.copy_from_slice(&nb);
        let (var_ptr, var_len) = match uefi.read_variable_pool(&nv, &uefi::GLOBAL_VAR_GUID, MAX_VAR_SIZE) {
            Some(r) => r,
            None => return,
        };
        let data = core::slice::from_raw_parts(var_ptr, var_len);
        let n = data.len();
        if n < 6 {
            uefi.free_pool(var_ptr as *mut c_void);
            return;
        }
        let attrs = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let fpl_len = u16::from_le_bytes([data[4], data[5]]) as usize;

        // description: UTF-16, NUL-terminated, starts at offset 6
        let mut desc = [0u8; MAX_LABEL];
        let mut desc_len = 0usize;
        let mut off = 6usize;
        while off + 1 < n && desc_len < MAX_LABEL - 1 {
            let c = u16::from_le_bytes([data[off], data[off + 1]]);
            off += 2;
            if c == 0 {
                break;
            }
            desc[desc_len] = if c < 0x80 { c as u8 } else { b'?' };
            desc_len += 1;
        }

        if off + fpl_len > n || fpl_len == 0 || fpl_len > MAX_DP {
            uefi.free_pool(var_ptr as *mut c_void);
            return;
        }
        let fpl = &data[off..off + fpl_len];

        // sanity: must contain an END_ENTIRE node
        let mut ok = false;
        let mut p = 0usize;
        while p + 4 <= fpl.len() {
            let l = node_len(fpl, p);
            if l == 0 || p + l > fpl.len() {
                break;
            }
            if fpl[p] == 0x7f && fpl[p + 1] == 0xff {
                ok = true;
                break;
            }
            p += l;
        }
        if !ok {
            uefi.free_pool(var_ptr as *mut c_void);
            return;
        }

        let mut e = BootEntry {
            label: [0u8; MAX_LABEL],
            label_len: 0,
            kind: EntryKind::BootOption(num),
            dp: [0u8; MAX_DP],
            dp_len: 0,
            enabled: attrs & 1 != 0,
            path_hint: [0u8; 96],
            path_len: 0,
        };
        e.label[..desc_len].copy_from_slice(&desc[..desc_len]);
        e.label_len = desc_len;
        e.dp[..fpl_len].copy_from_slice(fpl);
        e.dp_len = fpl_len;
        e.path_len = last_filepath_ascii(fpl, &mut e.path_hint);
        list.push(e);
        uefi.free_pool(var_ptr as *mut c_void);
    }

    for i in 0..order_len {
        add_boot_var(uefi, list, order[i]);
    }
    for num in 0u16..=0x00FF {
        let mut seen = false;
        for i in 0..order_len {
            if order[i] == num {
                seen = true;
                break;
            }
        }
        if !seen {
            add_boot_var(uefi, list, num);
        }
        if list.len >= MAX_ENTRIES {
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// ESP file scan
// ---------------------------------------------------------------------------

/// Extract our image's file path (portion after device nodes) as ASCII.
unsafe fn image_relpath(dp: &[u8], start: usize, out: &mut [u8]) -> usize {
    let mut n = 0usize;
    let mut pos = start;
    let mut first = true;
    while pos + 4 <= dp.len() {
        let len = node_len(dp, pos);
        if len == 0 || pos + len > dp.len() {
            break;
        }
        if dp[pos] == 0x7f {
            break;
        }
        if dp[pos] == 0x04 && dp[pos + 1] == 0x04 {
            let data = &dp[pos + 4..pos + len];
            let mut tmp = [0u8; 200];
            let mut i = 0usize;
            let mut tn = 0usize;
            while i + 1 < data.len() && tn < 199 {
                let c = u16::from_le_bytes([data[i], data[i + 1]]);
                if c == 0 {
                    break;
                }
                tmp[tn] = if c < 0x80 { c as u8 } else { b'?' };
                tn += 1;
                i += 2;
            }
            if !first && n > 0 && out[n - 1] != b'\\' && tn > 0 && tmp[0] != b'\\' {
                out[n] = b'\\';
                n += 1;
            }
            for j in 0..tn {
                if n >= out.len() - 1 {
                    break;
                }
                out[n] = tmp[j];
                n += 1;
            }
            first = false;
        }
        pos += len;
    }
    out[n] = 0;
    n
}

unsafe fn enumerate_esp_files(uefi: &Uefi, list: &mut EntryList) {
    // Our own image device path → device prefix + relative file path.
    let lidp_iface = uefi.handle_protocol(uefi.image_handle, &LOADED_IMAGE_DP_GUID);
    if lidp_iface.is_null() {
        return;
    }
    let lidp = &*(lidp_iface as *const uefi::LoadedImageDevicePath);
    if lidp.device_path.is_null() {
        return;
    }
    let our_dp = core::slice::from_raw_parts(lidp.device_path, dp_total_len(lidp.device_path));
    let prefix_len = match first_filepath_offset(our_dp) {
        Some(o) if o > 0 && o <= MAX_DP => o,
        _ => return,
    };
    let mut prefix_buf = [0u8; MAX_DP];
    prefix_buf[..prefix_len].copy_from_slice(&our_dp[..prefix_len]);
    let prefix_slice = &prefix_buf[..prefix_len];

    // Our image's path on the ESP (e.g. "\EFI\TAHO\TAHO.EFI")
    let mut rel = [0u8; 200];
    let rel_len = image_relpath(our_dp, prefix_len, &mut rel);
    if rel_len == 0 {
        return;
    }

    let bs = uefi.bs();
    let f: uefi::LocateHandleBufferFn =
        core::mem::transmute((*bs).locate_handle_buffer);
    let mut count: usize = 0;
    let mut buf: *mut Handle = core::ptr::null_mut();
    let status = f(2 /* ByProtocol */, &SFS_GUID, core::ptr::null(), &mut count, &mut buf);
    if status != uefi::SUCCESS || buf.is_null() || count == 0 {
        return;
    }
    let handles = core::slice::from_raw_parts(buf, count);

    // Find the volume that actually contains our image — only that ESP's
    // files can be addressed with our device-path prefix.
    let mut matched = false;
    let mut fallback_vol: *mut uefi::File = core::ptr::null_mut();
    for &h in handles {
        let sfs_ptr = uefi.handle_protocol(h, &SFS_GUID);
        if sfs_ptr.is_null() {
            continue;
        }
        let sfs = &mut *(sfs_ptr as *mut uefi::SimpleFileSystem);
        let open_vol: uefi::OpenVolumeFn = core::mem::transmute((*sfs).open_volume);
        let mut vol: *mut uefi::File = core::ptr::null_mut();
        if open_vol(sfs, &mut vol) != uefi::SUCCESS || vol.is_null() {
            continue;
        }
        if fallback_vol.is_null() {
            fallback_vol = vol; // keep first volume open as fallback
        }
        // does this volume contain our image?
        let open_fn: uefi::FileOpenFn = core::mem::transmute((*vol).open);
        let mut p16 = [0u16; 220];
        let mut pn = 0usize;
        for i in 0..rel_len {
            if pn < 218 {
                p16[pn] = rel[i] as u16;
                pn += 1;
            }
        }
        p16[pn] = 0;
        let mut self_file: *mut uefi::File = core::ptr::null_mut();
        let st = open_fn(vol, &mut self_file, p16.as_ptr(), FILE_MODE_READ, 0);
        if st == uefi::SUCCESS && !self_file.is_null() {
            let close: uefi::FileCloseFn = core::mem::transmute((*self_file).close);
            close(self_file);
            matched = true;
            scan_volume_root(uefi, vol, prefix_slice, &rel[..rel_len], list);
            let close: uefi::FileCloseFn = core::mem::transmute((*vol).close);
            close(vol);
            if vol == fallback_vol {
                fallback_vol = core::ptr::null_mut();
            }
            break;
        }
        if vol != fallback_vol {
            let close: uefi::FileCloseFn = core::mem::transmute((*vol).close);
            close(vol);
        }
    }

    if !matched && !fallback_vol.is_null() {
        // Couldn't identify our ESP — scan first volume as a best effort.
        scan_volume_root(uefi, fallback_vol, prefix_slice, &rel[..rel_len], list);
        let close: uefi::FileCloseFn = core::mem::transmute((*fallback_vol).close);
        close(fallback_vol);
    } else if matched && !fallback_vol.is_null() {
        let close: uefi::FileCloseFn = core::mem::transmute((*fallback_vol).close);
        close(fallback_vol);
    }
    uefi.free_pool(buf as *mut c_void);
}

/// Scan \EFI (or volume root) of an already-open volume for .efi files.
unsafe fn scan_volume_root(
    uefi: &Uefi,
    vol: *mut uefi::File,
    prefix: &[u8],
    self_path: &[u8],
    list: &mut EntryList,
) {
    let open_fn: uefi::FileOpenFn = core::mem::transmute((*vol).open);
    let mut p16 = [0u16; 8];
    p16[0] = '\\' as u16;
    p16[1] = 'E' as u16;
    p16[2] = 'F' as u16;
    p16[3] = 'I' as u16;
    p16[4] = 0;
    let mut efi_dir: *mut uefi::File = core::ptr::null_mut();
    let st = open_fn(vol, &mut efi_dir, p16.as_ptr(), FILE_MODE_READ, 0);
    if st == uefi::SUCCESS && !efi_dir.is_null() {
        let mut path = [0u8; 220];
        path[0] = b'\\';
        path[1] = b'E';
        path[2] = b'F';
        path[3] = b'I';
        scan_volume_with_path(uefi, vol, vol, prefix, self_path, list, &mut path, 4, 0);
        let close: uefi::FileCloseFn = core::mem::transmute((*efi_dir).close);
        close(efi_dir);
    } else {
        let mut path = [0u8; 220];
        scan_volume_with_path(uefi, vol, vol, prefix, self_path, list, &mut path, 0, 0);
    }
}

fn dp_total_len(dp: *const u8) -> usize {
    unsafe {
        let mut pos = 0usize;
        loop {
            if pos + 4 > 65536 {
                return pos;
            }
            let l = u16::from_le_bytes([*dp.add(pos + 2), *dp.add(pos + 3)]) as usize;
            if l < 4 {
                return pos;
            }
            pos += l;
            let ty = *dp.add(pos - l);
            let sub = *dp.add(pos - l + 1);
            if ty == 0x7f && sub == 0xff {
                return pos;
            }
        }
    }
}

/// Scan an open directory handle for .efi files; `path` holds the
/// directory's absolute path (e.g. "\EFI\BOOT") used to build device paths.
unsafe fn scan_volume_with_path(
    uefi: &Uefi,
    vol: *mut uefi::File,
    dir: *mut uefi::File,
    prefix: &[u8],
    self_path: &[u8],
    list: &mut EntryList,
    path: &mut [u8; 220],
    path_len: usize,
    depth: u32,
) {
    let read_fn: uefi::FileReadFn = core::mem::transmute((*dir).read);
    let mut buf = [0u8; 8192];
    loop {
        let mut size = buf.len();
        let status = read_fn(dir, &mut size, buf.as_mut_ptr() as *mut c_void);
        if status != uefi::SUCCESS || size == 0 {
            break;
        }
        let mut off = 0usize;
        while off + 76 <= size {
            let info_size = u64::from_le_bytes([
                buf[off], buf[off + 1], buf[off + 2], buf[off + 3],
                buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7],
            ]) as usize;
            if info_size < 76 || off + info_size > size {
                break;
            }
            let attr = u32::from_le_bytes([
                buf[off + 72], buf[off + 73], buf[off + 74], buf[off + 75],
            ]);
            let is_dir = attr & uefi::FILE_ATTRIBUTE_DIRECTORY != 0;
            let name_ptr = buf[off + 76..].as_ptr() as *const u8;
            let mut name = [0u8; 96];
            let name_len = uefi::utf16_to_ascii(name_ptr, &mut name);

            if is_dir {
                if depth < MAX_SCAN_DEPTH
                    && name_len > 0
                    && name_len < 90
                    && !(name_len == 1 && name[0] == b'.')
                    && !(name_len == 2 && name[0] == b'.' && name[1] == b'.')
                {
                    // open subdirectory by absolute path on same volume
                    let mut child_len = path_len;
                    if child_len + 1 + name_len < path.len() {
                        if child_len > 0 && path[child_len - 1] != b'\\' {
                            path[child_len] = b'\\';
                            child_len += 1;
                        }
                        path[child_len..child_len + name_len]
                            .copy_from_slice(&name[..name_len]);
                        child_len += name_len;

                        let mut sub: *mut uefi::File = core::ptr::null_mut();
                        let open_fn: uefi::FileOpenFn =
                            core::mem::transmute((*vol).open);
                        let mut p16 = [0u16; 256];
                        let mut pn = 0usize;
                        for i in 0..child_len {
                            if pn >= 254 {
                                break;
                            }
                            p16[pn] = path[i] as u16;
                            pn += 1;
                        }
                        p16[pn] = 0;
                        let st = open_fn(dir, &mut sub, p16.as_ptr(), FILE_MODE_READ, 0);
                        if st == uefi::SUCCESS && !sub.is_null() {
                            scan_volume_with_path(
                                uefi, vol, sub, prefix, self_path, list, path, child_len, depth + 1,
                            );
                            let close: uefi::FileCloseFn =
                                core::mem::transmute((*sub).close);
                            close(sub);
                        }
                    }
                }
            } else if name_len > 4 && uefi::utf16_ends_with_ci(name_ptr, b".efi") {
                // full path = dir path + '\' + name
                let mut full = [0u8; 220];
                let mut fl = 0usize;
                for i in 0..path_len {
                    full[fl] = path[i];
                    fl += 1;
                }
                if fl == 0 || full[fl - 1] != b'\\' {
                    full[fl] = b'\\';
                    fl += 1;
                }
                for i in 0..name_len {
                    if fl >= full.len() - 1 {
                        break;
                    }
                    full[fl] = name[i];
                    fl += 1;
                }
                // Skip our own image — booting it would just reopen this menu.
                if !path_eq_ci(&full[..fl], self_path) {
                    add_esp_entry(uefi, list, prefix, &full[..fl]);
                }
            }
            off += info_size;
        }
    }
}

fn path_eq_ci(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        if a[i].to_ascii_lowercase() != b[i].to_ascii_lowercase() {
            return false;
        }
    }
    true
}

unsafe fn add_esp_entry(uefi: &Uefi, list: &mut EntryList, prefix: &[u8], path: &[u8]) {
    if list.len >= MAX_ENTRIES || path.is_empty() || path.len() > 200 {
        return;
    }

    // Dedup: skip if a BootOption already points at the same file tail.
    for i in 0..list.len {
        if let Some(existing) = list.entries[i].as_ref() {
            if existing.kind == EntryKind::BootOption(0) {
                continue;
            }
            let mut tail = [0u8; 96];
            let tl = last_filepath_ascii(&existing.dp[..existing.dp_len], &mut tail);
            // compare tail ("\efi\...\file.efi") with our path
            if tl > 0 && path_eq_ci(&tail[..tl], path) {
                return;
            }
        }
    }

    // Build device path: prefix + FILEPATH node + END_ENTIRE
    let mut u16path = [0u16; 208];
    let mut un = 0usize;
    for &b in path {
        if un >= 205 {
            break;
        }
        u16path[un] = b as u16;
        un += 1;
    }
    u16path[un] = 0;
    un += 1;
    let node_len = 4 + un * 2;

    let total = prefix.len() + node_len + 4;
    if total > MAX_DP {
        return;
    }

    let mut e = BootEntry {
        label: [0u8; MAX_LABEL],
        label_len: 0,
        kind: EntryKind::EspFile,
        dp: [0u8; MAX_DP],
        dp_len: 0,
        enabled: true,
        path_hint: [0u8; 96],
        path_len: 0,
    };
    e.dp[..prefix.len()].copy_from_slice(prefix);
    let mut p = prefix.len();
    e.dp[p] = 0x04; // MEDIA_DEVICE_PATH
    e.dp[p + 1] = 0x04; // MEDIA_FILEPATH_DP
    e.dp[p + 2] = (node_len & 0xff) as u8;
    e.dp[p + 3] = ((node_len >> 8) & 0xff) as u8;
    p += 4;
    for i in 0..un {
        e.dp[p] = (u16path[i] & 0xff) as u8;
        e.dp[p + 1] = ((u16path[i] >> 8) & 0xff) as u8;
        p += 2;
    }
    e.dp[p] = 0x7f; // END_ENTIRE
    e.dp[p + 1] = 0xff;
    e.dp[p + 2] = 0x04;
    e.dp[p + 3] = 0x00;
    p += 4;
    e.dp_len = p;

    // label = file name without extension
    let mut name_start = 0usize;
    for i in 0..path.len() {
        if path[i] == b'\\' {
            name_start = i + 1;
        }
    }
    let fname = &path[name_start..];
    let mut lbl_len = fname.len().min(MAX_LABEL - 1);
    if lbl_len > 4 {
        lbl_len -= 4; // strip ".efi"
    }
    e.label[..lbl_len].copy_from_slice(&fname[..lbl_len]);
    e.label_len = lbl_len;

    e.path_len = path.len().min(95);
    e.path_hint[..e.path_len].copy_from_slice(&path[..e.path_len]);
    let _ = uefi;

    list.push(e);
}
