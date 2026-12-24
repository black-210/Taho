//! Raw UEFI firmware interface — written from scratch, zero dependencies.
//! Provides the minimal EFI System Table / Boot Services / Runtime Services
//! bindings needed by Taho.

#![allow(non_camel_case_types, non_upper_case_globals, dead_code)]

use core::ffi::c_void;

pub type Status = isize;
pub const SUCCESS: Status = 0;
/// EFI_NOT_READY
pub const NOT_READY: Status = 0x8000_0000_0000_0003u64 as isize;
/// EFI_LOAD_ERROR
pub const LOAD_ERROR: Status = 0x8000_0000_0000_0001u64 as isize;

#[inline]
pub fn is_error(status: Status) -> bool {
    status != SUCCESS
}

pub type Handle = *mut c_void;

// ---------------------------------------------------------------------------
// GUID
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}

// EFI_GUID memory layout = fields stored little-endian, matching the
// standard string representation when parsed field-by-field.
pub const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Guid {
    Guid { d1, d2, d3, d4 }
}

pub const GOP_GUID: Guid = guid(0x9042a9de, 0x23dc, 0x4a38, [0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a]);
pub const SFS_GUID: Guid = guid(0x964e5b22, 0x6459, 0x11d2, [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
pub const SIMPLE_POINTER_GUID: Guid = guid(0x31878c87, 0x0b75, 0x11d3, [0x9a, 0x66, 0x00, 0x08, 0x78, 0x14, 0xf0, 0xd4]);
pub const LOADED_IMAGE_GUID: Guid = guid(0x5b1b31a1, 0x9562, 0x11d2, [0x8e, 0x3f, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
pub const LOADED_IMAGE_DP_GUID: Guid = guid(0xbc62157e, 0x65f4, 0x11d6, [0x9d, 0x2c, 0x00, 0x60, 0x08, 0x2a, 0xe1, 0x67]);
pub const FILE_INFO_GUID: Guid = guid(0x09576e92, 0x6d3f, 0x11d2, [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
/// Global variable namespace (Microsoft-defined variables like SecureBoot).
pub const GLOBAL_VAR_GUID: Guid = guid(0x8be4df61, 0x93ca, 0x11d2, [0xaa, 0x0d, 0x00, 0xe0, 0x98, 0x03, 0x2b, 0x8c]);
/// Taho's own variable namespace for persisted settings.
pub const TAHO_VAR_GUID: Guid = guid(0x7e57c0de, 0x1b2a, 0x4d3e, [0x9a, 0x8f, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);

// ---------------------------------------------------------------------------
// Table header / system table
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TableHeader {
    pub signature: u64,
    pub revision: u32,
    pub header_size: u32,
    pub crc32: u32,
    pub reserved: u32,
}

#[repr(C)]
pub struct SystemTable {
    pub hdr: TableHeader,
    pub firmware_vendor: *const u16,
    pub firmware_revision: u32,
    pub _pad0: u32,
    pub console_in_handle: Handle,
    pub con_in: *mut SimpleTextInput,
    pub console_out_handle: Handle,
    pub con_out: *mut SimpleTextOutput,
    pub standard_error_handle: Handle,
    pub std_err: *mut SimpleTextOutput,
    pub runtime_services: *mut RuntimeServices,
    pub boot_services: *mut BootServices,
    pub number_of_table_entries: usize,
    pub configuration_table: *mut c_void,
}

// ---------------------------------------------------------------------------
// Runtime services
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Time {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub pad1: u8,
    pub nanosecond: u32,
    pub time_zone: i16,
    pub daylight: u8,
    pub pad2: u8,
}

#[repr(C)]
pub struct RuntimeServices {
    pub hdr: TableHeader,
    pub get_time: *const c_void,
    pub set_time: *const c_void,
    pub get_wakeup_time: *const c_void,
    pub set_wakeup_time: *const c_void,
    pub set_virtual_address_map: *const c_void,
    pub convert_pointer: *const c_void,
    pub get_variable: *const c_void,
    pub get_next_variable_name: *const c_void,
    pub set_variable: *const c_void,
    pub get_next_high_monotonic_count: *const c_void,
    pub reset_system: *const c_void,
}

pub type GetTimeFn = unsafe extern "efiapi" fn(*mut Time, *mut c_void) -> Status;
pub type GetVariableFn =
    unsafe extern "efiapi" fn(*const u16, *const Guid, *mut u32, *mut usize, *mut c_void) -> Status;
pub type SetVariableFn =
    unsafe extern "efiapi" fn(*const u16, *const Guid, u32, usize, *const c_void) -> Status;
pub type ResetSystemFn = unsafe extern "efiapi" fn(u32, Status, usize, *const u16) -> Status;
pub type GetNextVarNameFn =
    unsafe extern "efiapi" fn(*mut usize, *mut u16, *mut Guid) -> Status;

pub const RESET_COLD: u32 = 0;
pub const RESET_WARM: u32 = 1;
pub const RESET_SHUTDOWN: u32 = 2;

// ---------------------------------------------------------------------------
// Boot services
// ---------------------------------------------------------------------------

/// All fields are raw pointers; we transmute to typed signatures at call sites.
#[repr(C)]
pub struct BootServices {
    pub hdr: TableHeader,
    pub raise_tpl: *const c_void,
    pub restore_tpl: *const c_void,
    pub allocate_pages: *const c_void,
    pub free_pages: *const c_void,
    pub get_memory_map: *const c_void,
    pub allocate_pool: *const c_void,
    pub free_pool: *const c_void,
    pub create_event: *const c_void,
    pub set_timer: *const c_void,
    pub wait_for_event: *const c_void,
    pub signal_event: *const c_void,
    pub close_event: *const c_void,
    pub check_event: *const c_void,
    pub install_protocol_interface: *const c_void,
    pub reinstall_protocol_interface: *const c_void,
    pub uninstall_protocol_interface: *const c_void,
    pub handle_protocol: *const c_void,
    pub reserved: *const c_void,
    pub register_protocol_notify: *const c_void,
    pub locate_handle: *const c_void,
    pub locate_device_path: *const c_void,
    pub install_configuration_table: *const c_void,
    pub load_image: *const c_void,
    pub start_image: *const c_void,
    pub exit: *const c_void,
    pub unload_image: *const c_void,
    pub exit_boot_services: *const c_void,
    pub get_next_monotonic_count: *const c_void,
    pub stall: *const c_void,
    pub set_watchdog_timer: *const c_void,
    pub connect_controller: *const c_void,
    pub disconnect_controller: *const c_void,
    pub open_protocol: *const c_void,
    pub close_protocol: *const c_void,
    pub open_protocol_information: *const c_void,
    pub protocols_per_handle: *const c_void,
    pub locate_handle_buffer: *const c_void,
    pub locate_protocol: *const c_void,
    pub install_multiple_protocol_interfaces: *const c_void,
    pub uninstall_multiple_protocol_interfaces: *const c_void,
    pub calculate_crc32: *const c_void,
    pub copy_mem: *const c_void,
    pub set_mem: *const c_void,
    pub create_event_ex: *const c_void,
}

pub type StallFn = unsafe extern "efiapi" fn(microseconds: usize) -> Status;
pub type LocateProtocolFn =
    unsafe extern "efiapi" fn(*const Guid, *mut c_void, *mut *mut c_void) -> Status;
pub type HandleProtocolFn =
    unsafe extern "efiapi" fn(Handle, *const Guid, *mut *mut c_void) -> Status;
pub type LocateHandleBufferFn = unsafe extern "efiapi" fn(
    u32,
    *const Guid,
    *const c_void,
    *mut usize,
    *mut *mut Handle,
) -> Status;
pub type AllocatePoolFn =
    unsafe extern "efiapi" fn(u32, usize, *mut *mut c_void) -> Status;
pub type FreePoolFn = unsafe extern "efiapi" fn(*mut c_void) -> Status;
pub type LoadImageFn = unsafe extern "efiapi" fn(
    u8, // BootPolicy boolean
    Handle,
    *const u8, // DevicePath
    *const c_void,
    usize,
    *mut Handle,
) -> Status;
pub type StartImageFn =
    unsafe extern "efiapi" fn(Handle, *mut usize, *mut *mut u16) -> Status;
pub type ExitFn =
    unsafe extern "efiapi" fn(Handle, Status, usize, *const u16) -> !;
pub type GetMemoryMapFn = unsafe extern "efiapi" fn(
    *mut usize,
    *mut MemoryDescriptor,
    *mut usize,
    *mut usize,
    *mut u32,
) -> Status;
pub type CopyMemFn = unsafe extern "efiapi" fn(*mut c_void, *const c_void, usize) -> Status;
pub type SetMemFn = unsafe extern "efiapi" fn(*mut c_void, usize, usize) -> Status;

pub const EfiLoaderCode: u32 = 1;
pub const EfiLoaderData: u32 = 2;
pub const EfiBootServicesCode: u32 = 3;
pub const EfiBootServicesData: u32 = 4;
pub const EfiConventionalMemory: u32 = 7;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryDescriptor {
    pub type_: u32,
    pub _pad: u32,
    pub physical_start: u64,
    pub virtual_start: u64,
    pub number_of_pages: u64,
    pub attribute: u64,
}

// ---------------------------------------------------------------------------
// Console protocols
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct InputKey {
    pub scan_code: u16,
    pub unicode_char: u16,
}

#[repr(C)]
pub struct SimpleTextInput {
    pub reset: *const c_void,
    pub read_key_stroke: *const c_void,
    pub wait_for_key: *mut c_void,
}

pub type ReadKeyStrokeFn =
    unsafe extern "efiapi" fn(*mut SimpleTextInput, *mut InputKey) -> Status;

#[repr(C)]
pub struct PointerState {
    pub relative_movement_x: i32,
    pub relative_movement_y: i32,
    pub absolute_movement_x: i32,
    pub absolute_movement_y: i32,
    pub buttons: u32,
}

#[repr(C)]
pub struct SimplePointer {
    pub reset: *const c_void,
    pub get_state: *const c_void,
    pub wait_for_input: *mut c_void,
    pub mode: u32,
}

pub type GetStateFn =
    unsafe extern "efiapi" fn(*mut SimplePointer, *mut PointerState) -> Status;
pub const POINTER_MODE_ABSOLUTE: u32 = 1;
pub const PTR_LEFT: u32 = 0x01;

#[repr(C)]
pub struct SimpleTextOutput {
    pub reset: *const c_void,
    pub output_string: *const c_void,
    pub test_string: *const c_void,
    pub query_mode: *const c_void,
    pub set_mode: *const c_void,
    pub set_attribute: *const c_void,
    pub clear_screen: *const c_void,
    pub set_cursor_position: *const c_void,
    pub enable_cursor: *const c_void,
    pub mode: *mut c_void,
}

pub type OutputStringFn =
    unsafe extern "efiapi" fn(*mut SimpleTextOutput, *const u16) -> Status;
pub type ClearScreenFn = unsafe extern "efiapi" fn(*mut SimpleTextOutput) -> Status;
pub type SetAttributeFn =
    unsafe extern "efiapi" fn(*mut SimpleTextOutput, u64) -> Status;

// ---------------------------------------------------------------------------
// Graphics Output Protocol
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct GopModeInfo {
    pub version: u32,
    pub horizontal_resolution: u32,
    pub vertical_resolution: u32,
    pub pixel_format: u32,
    pub pixels_per_scan_line: u32,
}

#[repr(C)]
pub struct GopMode {
    pub info: *mut GopModeInfo,
    pub info_size: usize,
    pub frame_buffer_base: u64,
    pub frame_buffer_size: usize,
}

#[repr(C)]
pub struct GraphicsOutput {
    pub max_mode: u32,
    pub mode: u32,
    pub info: *mut GopMode,
    pub blt: *const c_void,
}

pub const PIXEL_RGBX: u32 = 0;
pub const PIXEL_BGRX: u32 = 1;

// ---------------------------------------------------------------------------
// File / Simple File System protocols
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct File {
    pub revision: u64,
    pub open: *const c_void,
    pub close: *const c_void,
    pub delete: *const c_void,
    pub read: *const c_void,
    pub write: *const c_void,
    pub get_position: *const c_void,
    pub set_position: *const c_void,
    pub get_info: *const c_void,
    pub set_info: *const c_void,
    pub flush: *const c_void,
    pub open_ex: *const c_void,
    pub read_ex: *const c_void,
    pub write_ex: *const c_void,
    pub flush_ex: *const c_void,
}

pub type FileOpenFn = unsafe extern "efiapi" fn(
    *mut File,
    *mut *mut File,
    *const u16,
    u64,
    u64,
) -> Status;
pub type FileReadFn = unsafe extern "efiapi" fn(*mut File, *mut usize, *mut c_void) -> Status;
pub type FileGetInfoFn = unsafe extern "efiapi" fn(
    *mut File,
    *const Guid,
    *mut usize,
    *mut c_void,
) -> Status;
pub type FileCloseFn = unsafe extern "efiapi" fn(*mut File) -> Status;

pub const FILE_MODE_READ: u64 = 0x0000_0001;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;

#[repr(C)]
pub struct SimpleFileSystem {
    pub revision: u64,
    pub open_volume: *const c_void,
}

pub type OpenVolumeFn =
    unsafe extern "efiapi" fn(*mut SimpleFileSystem, *mut *mut File) -> Status;

// EFI_TIME as embedded in EFI_FILE_INFO (16 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FileTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub pad1: u8,
    pub nanosecond: u32,
    pub time_zone: i16,
    pub daylight: u8,
    pub pad2: u8,
}

// EFI_FILE_INFO: fixed part then variable-length FileName (u16, NUL-term).
#[repr(C)]
pub struct FileInfo {
    pub size: u64,
    pub file_size: u64,
    pub physical_size: u64,
    pub create_time: FileTime,
    pub last_access_time: FileTime,
    pub modification_time: FileTime,
    pub attribute: u32,
    // FileName follows
}

// ---------------------------------------------------------------------------
// Loaded Image protocols
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct LoadedImage {
    pub revision: u32,
    pub parent_handle: Handle,
    pub system_table: *mut SystemTable,
    pub device_handle: Handle,
    pub file_path: *const u8,
    pub reserved: *mut c_void,
    pub load_options_size: usize,
    pub load_options: *const u8,
    pub image_base: u64,
    pub image_size: u64,
    pub image_code_type: u32,
    pub image_data_type: u32,
    pub unload: *const c_void,
}

#[repr(C)]
pub struct LoadedImageDevicePath {
    pub device_path: *const u8,
}

// ---------------------------------------------------------------------------
// UEFI context — owns the pointers handed to us by the firmware
// ---------------------------------------------------------------------------

pub struct Uefi {
    pub image_handle: Handle,
    pub st: *mut SystemTable,
}

impl Uefi {
    #[inline]
    pub unsafe fn bs(&self) -> &BootServices {
        &*(*self.st).boot_services
    }
    #[inline]
    pub unsafe fn rs(&self) -> &RuntimeServices {
        &*(*self.st).runtime_services
    }
    #[inline]
    pub unsafe fn con_in(&self) -> &mut SimpleTextInput {
        &mut *(*self.st).con_in
    }
    #[inline]
    pub unsafe fn con_out(&self) -> &mut SimpleTextOutput {
        &mut *(*self.st).con_out
    }
    /// Copy firmware vendor string (ASCII) into `out`; returns length.
    #[inline]
    pub unsafe fn firmware_vendor(&self, out: &mut [u8]) -> usize {
        let p = (*self.st).firmware_vendor;
        if p.is_null() || out.is_empty() {
            return 0;
        }
        let mut n = 0usize;
        while *p.add(n) != 0 && n < out.len() {
            let c = *p.add(n);
            out[n] = if c < 0x80 { c as u8 } else { b'?' };
            n += 1;
        }
        n
    }
}

// ---------------------------------------------------------------------------
// Boot services wrappers
// ---------------------------------------------------------------------------

impl Uefi {
    pub unsafe fn stall(&self, microseconds: usize) {
        let f: StallFn = core::mem::transmute((*self.bs()).stall);
        f(microseconds);
    }

    /// Locate a protocol interface. Returns null on failure.
    pub unsafe fn locate_protocol(&self, guid: &Guid) -> *mut c_void {
        let f: LocateProtocolFn = core::mem::transmute((*self.bs()).locate_protocol);
        let mut iface: *mut c_void = core::ptr::null_mut();
        let status = f(guid, core::ptr::null_mut(), &mut iface);
        if status == SUCCESS {
            iface
        } else {
            core::ptr::null_mut()
        }
    }

    /// Open a protocol on a specific handle.
    pub unsafe fn handle_protocol(&self, handle: Handle, guid: &Guid) -> *mut c_void {
        let f: HandleProtocolFn = core::mem::transmute((*self.bs()).handle_protocol);
        let mut iface: *mut c_void = core::ptr::null_mut();
        let status = f(handle, guid, &mut iface);
        if status == SUCCESS {
            iface
        } else {
            core::ptr::null_mut()
        }
    }

    pub unsafe fn allocate_pool(&self, pool_type: u32, size: usize) -> *mut c_void {
        let f: AllocatePoolFn = core::mem::transmute((*self.bs()).allocate_pool);
        let mut buf: *mut c_void = core::ptr::null_mut();
        let status = f(pool_type, size, &mut buf);
        if status == SUCCESS {
            buf
        } else {
            core::ptr::null_mut()
        }
    }

    pub unsafe fn free_pool(&self, buf: *mut c_void) {
        if buf.is_null() {
            return;
        }
        let f: FreePoolFn = core::mem::transmute((*self.bs()).free_pool);
        f(buf);
    }

    /// Load an image from a device path (null-terminated node list).
    /// `device_path` must point at a complete device path ending with an
    /// END_ENTIRE node.
    pub unsafe fn load_image_from_path(
        &self,
        device_path: *const u8,
        boot_policy: u8,
    ) -> Result<Handle, Status> {
        let f: LoadImageFn = core::mem::transmute((*self.bs()).load_image);
        let mut image: Handle = core::ptr::null_mut();
        let status = f(
            boot_policy,
            self.image_handle,
            device_path,
            core::ptr::null(),
            0,
            &mut image,
        );
        if status == SUCCESS && !image.is_null() {
            Ok(image)
        } else {
            Err(status)
        }
    }

    /// Load an image from raw bytes (e.g. buffer).
    #[allow(dead_code)]
    pub unsafe fn load_image_from_buffer(
        &self,
        buffer: &[u8],
        boot_policy: u8,
    ) -> Result<Handle, Status> {
        let f: LoadImageFn = core::mem::transmute((*self.bs()).load_image);
        let mut image: Handle = core::ptr::null_mut();
        let status = f(
            boot_policy,
            self.image_handle,
            core::ptr::null(),
            buffer.as_ptr() as *const c_void,
            buffer.len(),
            &mut image,
        );
        if status == SUCCESS && !image.is_null() {
            Ok(image)
        } else {
            Err(status)
        }
    }

    pub unsafe fn start_image(&self, image: Handle) -> Result<Status, Status> {
        let f: StartImageFn = core::mem::transmute((*self.bs()).start_image);
        let mut data_size: usize = 0;
        let mut data: *mut u16 = core::ptr::null_mut();
        let status = f(image, &mut data_size, &mut data);
        // Firmware allocates exit data; free it if present.
        if !data.is_null() && data_size > 0 {
            self.free_pool(data as *mut c_void);
        }
        if status == SUCCESS {
            Ok(status)
        } else {
            Err(status)
        }
    }

    pub unsafe fn exit_app(&self, status: Status) -> ! {
        let f: ExitFn = core::mem::transmute((*self.bs()).exit);
        f(self.image_handle, status, 0, core::ptr::null());
    }

    pub unsafe fn reset(&self, reset_type: u32) {
        let f: ResetSystemFn = core::mem::transmute((*self.rs()).reset_system);
        f(reset_type, SUCCESS, 0, core::ptr::null());
        loop {}
    }

    pub unsafe fn get_time(&self) -> Option<Time> {
        let f: GetTimeFn = core::mem::transmute((*self.rs()).get_time);
        let mut t = Time {
            year: 0,
            month: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            pad1: 0,
            nanosecond: 0,
            time_zone: 0,
            daylight: 0,
            pad2: 0,
        };
        let status = f(&mut t, core::ptr::null_mut());
        if status == SUCCESS {
            Some(t)
        } else {
            None
        }
    }

    /// Read a UEFI variable into `buf`. Returns bytes written.
    /// Returns None if variable does not exist or buffer too small logic fails.
    pub unsafe fn get_variable(
        &self,
        name: &[u16],
        vendor: &Guid,
        buf: &mut [u8],
    ) -> Option<usize> {
        let f: GetVariableFn = core::mem::transmute((*self.rs()).get_variable);
        let mut attrs: u32 = 0;
        let mut size: usize = buf.len();
        let status = f(
            name.as_ptr(),
            vendor,
            &mut attrs,
            &mut size,
            buf.as_mut_ptr() as *mut c_void,
        );
        if status == SUCCESS || status == 0x8000_0000_0000_0005u64 as isize {
            // EFI_BUFFER_TOO_SMALL still reports required size
            Some(size)
        } else {
            None
        }
    }

    /// Read a small UEFI variable (<= buf capacity) into caller buffer.
    /// Returns number of valid bytes, or None if missing/too small.
    pub unsafe fn read_variable(
        &self,
        name: &[u16],
        vendor: &Guid,
        buf: &mut [u8],
    ) -> Option<usize> {
        match self.get_variable(name, vendor, buf) {
            Some(n) if n <= buf.len() => Some(n),
            _ => None,
        }
    }

    /// Read a UEFI variable of arbitrary size into pool memory.
    /// Returns (ptr, len); caller must free_pool. Capped at `max` bytes.
    pub unsafe fn read_variable_pool(
        &self,
        name: &[u16],
        vendor: &Guid,
        max: usize,
    ) -> Option<(*mut u8, usize)> {
        let f: GetVariableFn = core::mem::transmute((*self.rs()).get_variable);
        // First query required size: pass a 1-byte buffer so firmware
        // reliably returns EFI_BUFFER_TOO_SMALL with the required size.
        let mut attrs: u32 = 0;
        let mut size: usize = 1;
        let mut dummy = [0u8; 1];
        let status = f(
            name.as_ptr(),
            vendor,
            &mut attrs,
            &mut size,
            dummy.as_mut_ptr() as *mut c_void,
        );
        if status == SUCCESS {
            return None; // fit in 1 byte — treat as empty
        }
        if size <= 1 || size > max {
            return None;
        }
        let buf = self.allocate_pool(EfiLoaderData, size) as *mut u8;
        if buf.is_null() {
            return None;
        }
        let mut size2 = size;
        let status2 = f(
            name.as_ptr(),
            vendor,
            &mut attrs,
            &mut size2,
            buf as *mut c_void,
        );
        if status2 == SUCCESS {
            Some((buf, size2))
        } else {
            self.free_pool(buf as *mut c_void);
            None
        }
    }

    pub unsafe fn set_variable(
        &self,
        name: &[u16],
        vendor: &Guid,
        attrs: u32,
        data: &[u8],
    ) -> Status {
        let f: SetVariableFn = core::mem::transmute((*self.rs()).set_variable);
        f(
            name.as_ptr(),
            vendor,
            attrs,
            data.len(),
            data.as_ptr() as *const c_void,
        )
    }
}

// ---------------------------------------------------------------------------
// UTF-16 helpers
// ---------------------------------------------------------------------------

/// Convert an ASCII byte string to a NUL-terminated UTF-16 buffer.
pub fn ascii_to_utf16(src: &[u8], out: &mut [u16]) -> usize {
    let mut n = 0usize;
    for &b in src {
        if n + 1 >= out.len() {
            break;
        }
        out[n] = b as u16;
        n += 1;
    }
    out[n] = 0;
    n + 1
}

/// Convert NUL-terminated UTF-16 (as raw bytes, alignment-safe) to ASCII.
/// Returns number of bytes written (excluding NUL).
pub unsafe fn utf16_to_ascii(src: *const u8, out: &mut [u8]) -> usize {
    let mut n = 0usize;
    let mut i = 0usize;
    loop {
        let c = u16::from_le_bytes([*src.add(i), *src.add(i + 1)]);
        if c == 0 || n >= out.len().saturating_sub(1) {
            break;
        }
        out[n] = if c < 0x80 { c as u8 } else { b'?' };
        n += 1;
        i += 2;
    }
    out[n] = 0;
    n
}

/// Compare a NUL-terminated UTF-16 string with ASCII bytes.
#[allow(dead_code)]
pub unsafe fn utf16_eq_ascii(src: *const u8, s: &[u8]) -> bool {
    for (i, &b) in s.iter().enumerate() {
        let c = u16::from_le_bytes([*src.add(i * 2), *src.add(i * 2 + 1)]);
        if c as u8 != b || c > 0x7f {
            return false;
        }
    }
    u16::from_le_bytes([*src.add(s.len() * 2), *src.add(s.len() * 2 + 1)]) == 0
}

/// Case-insensitive suffix check on a UTF-16 name (raw bytes).
pub unsafe fn utf16_ends_with_ci(src: *const u8, suffix: &[u8]) -> bool {
    let mut len = 0usize;
    while u16::from_le_bytes([*src.add(len * 2), *src.add(len * 2 + 1)]) != 0 && len < 512 {
        len += 1;
    }
    if len < suffix.len() {
        return false;
    }
    for i in 0..suffix.len() {
        let c = u16::from_le_bytes([
            *src.add((len - suffix.len() + i) * 2),
            *src.add((len - suffix.len() + i) * 2 + 1),
        ]) as u8;
        if c.to_ascii_lowercase() != suffix[i].to_ascii_lowercase() {
            return false;
        }
    }
    true
}
