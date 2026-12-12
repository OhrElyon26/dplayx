//! Windows x86 ABI helpers for DPlayX Rust (Blueprint §8, DOC-005 §1).
//!
//! Every extern entry point in the DLL goes through [`catch_ffi`] so a Rust
//! panic can never unwind across the ABI boundary (REQ-ABI-005). Pointer
//! helpers validate before dereference; chunk building uses checked
//! arithmetic and rejects overruns instead of clamping (MO-07).

#![allow(unknown_lints, clippy::missing_safety_doc)] // FFI safety contracts documented in DOC-005 §1

use dplay_types::{Guid, HResult};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Run an FFI body, mapping any escaped panic to DPERR_EXCEPTION.
pub fn catch_ffi<F: FnOnce() -> u32>(f: F) -> u32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => dplay_types::hresults::DPERR_EXCEPTION.0,
    }
}

/// Read a u32 through a possibly-null ABI pointer.
/// # Safety: caller must guarantee `ptr` is null or points to valid readable u32 storage.
pub unsafe fn read_u32(ptr: *const u32) -> Option<u32> {
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { ptr.read_unaligned() })
    }
}

/// Write a u32 through a possibly-null ABI pointer; false if null.
/// # Safety: caller must guarantee `ptr` is null or points to valid writable u32 storage.
pub unsafe fn write_u32(ptr: *mut u32, val: u32) -> bool {
    if ptr.is_null() {
        false
    } else {
        unsafe { ptr.write_unaligned(val) };
        true
    }
}

/// Decode ANSI (Windows code page 1252) bytes to a Rust string.
/// Bug-hunt B-14: names/passwords/chat arrive in the system code
/// page, not UTF-8; `from_utf8_lossy` replaced bytes >= 0x80 with
/// U+FFFD irreversibly. CP1252 decode is byte-preserving: every
/// byte maps to exactly one char and [`ansi_encode`] inverts it
/// (undefined bytes 0x81/0x8D/0x8F/0x90/0x9D map to the C1 controls
/// of the same value, per the WHATWG encoding standard).
pub fn ansi_decode(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| ansi_decode_byte(b)).collect()
}

fn ansi_decode_byte(b: u8) -> char {
    match b {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        _ => b as char,
    }
}

/// Encode a string previously produced by [`ansi_decode`] back to
/// CP1252 bytes. Characters with no CP1252 mapping fall back to
/// their UTF-8 bytes (they cannot arise from ANSI input; this only
/// affects locally-created Unicode names, which the ANSI ABI
/// cannot represent anyway — B-06).
pub fn ansi_encode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{20AC}' => out.push(0x80),
            '\u{201A}' => out.push(0x82),
            '\u{0192}' => out.push(0x83),
            '\u{201E}' => out.push(0x84),
            '\u{2026}' => out.push(0x85),
            '\u{2020}' => out.push(0x86),
            '\u{2021}' => out.push(0x87),
            '\u{02C6}' => out.push(0x88),
            '\u{2030}' => out.push(0x89),
            '\u{0160}' => out.push(0x8A),
            '\u{2039}' => out.push(0x8B),
            '\u{0152}' => out.push(0x8C),
            '\u{017D}' => out.push(0x8E),
            '\u{2018}' => out.push(0x91),
            '\u{2019}' => out.push(0x92),
            '\u{201C}' => out.push(0x93),
            '\u{201D}' => out.push(0x94),
            '\u{2022}' => out.push(0x95),
            '\u{2013}' => out.push(0x96),
            '\u{2014}' => out.push(0x97),
            '\u{02DC}' => out.push(0x98),
            '\u{2122}' => out.push(0x99),
            '\u{0161}' => out.push(0x9A),
            '\u{203A}' => out.push(0x9B),
            '\u{0153}' => out.push(0x9C),
            '\u{017E}' => out.push(0x9E),
            '\u{0178}' => out.push(0x9F),
            c if (c as u32) <= 0xFF => out.push(c as u8),
            c => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    out
}

/// Serialize a GUID in Windows memory layout (LE fields, then 8 raw bytes).
pub fn guid_bytes(g: &Guid) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&g.d1.to_le_bytes());
    out[4..6].copy_from_slice(&g.d2.to_le_bytes());
    out[6..8].copy_from_slice(&g.d3.to_le_bytes());
    out[8..16].copy_from_slice(&g.d4);
    out
}

/// Append one DPADDRESS chunk (GUID + DWORD payload size + payload).
/// Returns false without appending if the length arithmetic overflows.
pub fn append_chunk(out: &mut Vec<u8>, guid: &Guid, payload: &[u8]) -> bool {
    let header = 20usize;
    let Some(total) = header.checked_add(payload.len()) else {
        return false;
    };
    let Some(new_len) = out.len().checked_add(total) else {
        return false;
    };
    let _ = new_len;
    out.extend_from_slice(&guid_bytes(guid));
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    true
}

pub const S_OK_RAW: u32 = 0x0000_0000;
pub const E_INVALIDARG_RAW: u32 = HResult::E_INVALIDARG.0;

/// Per-user COM registration (REQ-COM-006, DOC-005 §2.3).
/// On non-Windows targets these are inert stubs (host tests never link them).
pub mod registry {
    #[cfg(windows)]
    use dplay_types::guids::{CLSID_DirectPlay, CLSID_DirectPlayLobby};

    #[cfg(windows)]
    fn clsid_string(g: &dplay_types::Guid) -> String {
        format!(
            "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
            g.d1,
            g.d2,
            g.d3,
            g.d4[0],
            g.d4[1],
            g.d4[2],
            g.d4[3],
            g.d4[4],
            g.d4[5],
            g.d4[6],
            g.d4[7]
        )
    }

    #[cfg(windows)]
    pub fn register_clsids() -> bool {
        register_impl(true)
    }
    #[cfg(windows)]
    pub fn unregister_clsids() -> bool {
        register_impl(false)
    }
    #[cfg(not(windows))]
    pub fn register_clsids() -> bool {
        false
    }
    #[cfg(not(windows))]
    pub fn unregister_clsids() -> bool {
        false
    }

    #[cfg(windows)]
    fn register_impl(register: bool) -> bool {
        use std::ffi::c_void;
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn RegCreateKeyExW(
                hkey: *mut c_void,
                subkey: *const u16,
                reserved: u32,
                class: *const u16,
                options: u32,
                sam_desired: u32,
                security_attributes: *const c_void,
                result: *mut *mut c_void,
                disposition: *mut u32,
            ) -> i32;
            fn RegSetValueExW(
                hkey: *mut c_void,
                name: *const u16,
                reserved: u32,
                type_: u32,
                data: *const u8,
                cb_data: u32,
            ) -> i32;
            fn RegCloseKey(hkey: *mut c_void) -> i32;
            fn RegDeleteTreeW(hkey: *mut c_void, subkey: *const u16) -> i32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleExW(
                flags: u32,
                module_name: *const c_void,
                module: *mut *mut c_void,
            ) -> i32;
            fn GetModuleFileNameW(module: *mut c_void, filename: *mut u16, size: u32) -> u32;
        }
        const ERROR_SUCCESS: i32 = 0;
        const KEY_WRITE: u32 = 0x0002_0006;
        const REG_SZ: u32 = 1;
        const HKCU: *mut c_void = 0x8000_0001usize as *mut c_void;
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        unsafe {
            // Module containing this function = our DLL (FROM_ADDRESS|UNCHANGED_REFCOUNT).
            let mut hmod: *mut c_void = std::ptr::null_mut();
            if GetModuleHandleExW(0x4 | 0x2, register_impl as *const c_void, &mut hmod) == 0 {
                return false;
            }
            let mut buf = vec![0u16; 1024];
            let len = GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as u32) as usize;
            if len == 0 || len >= buf.len() {
                return false;
            }
            buf.truncate(len);
            let mut ok = true;
            for clsid in [&CLSID_DirectPlay, &CLSID_DirectPlayLobby] {
                let clsid_s = clsid_string(clsid);
                if register {
                    let key_path = format!(r"Software\Classes\CLSID\{clsid_s}\InprocServer32");
                    let key_w = wide(&key_path);
                    let mut hk: *mut c_void = std::ptr::null_mut();
                    if RegCreateKeyExW(
                        HKCU,
                        key_w.as_ptr(),
                        0,
                        std::ptr::null(),
                        0,
                        KEY_WRITE,
                        std::ptr::null(),
                        &mut hk,
                        std::ptr::null_mut(),
                    ) != ERROR_SUCCESS
                    {
                        ok = false;
                        continue;
                    }
                    let path_bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_le_bytes()).collect();
                    let mut with_nul = path_bytes.clone();
                    with_nul.extend_from_slice(&0u16.to_le_bytes());
                    if RegSetValueExW(
                        hk,
                        std::ptr::null(),
                        0,
                        REG_SZ,
                        with_nul.as_ptr(),
                        with_nul.len() as u32,
                    ) != ERROR_SUCCESS
                    {
                        ok = false;
                    }
                    let tm_w = wide("ThreadingModel");
                    let ap_w = wide("Apartment");
                    let ap_bytes: Vec<u8> = ap_w.iter().flat_map(|w| w.to_le_bytes()).collect();
                    if RegSetValueExW(
                        hk,
                        tm_w.as_ptr(),
                        0,
                        REG_SZ,
                        ap_bytes.as_ptr(),
                        ap_bytes.len() as u32,
                    ) != ERROR_SUCCESS
                    {
                        ok = false;
                    }
                    RegCloseKey(hk);
                } else {
                    let key_path = format!(r"Software\Classes\CLSID\{clsid_s}");
                    let key_w = wide(&key_path);
                    // B-26: unregistering a key that does not exist
                    // (RegDeleteTreeW -> ERROR_FILE_NOT_FOUND) is
                    // success by COM convention, not failure.
                    const ERROR_FILE_NOT_FOUND: i32 = 2;
                    let rc = RegDeleteTreeW(HKCU, key_w.as_ptr());
                    if rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND {
                        ok = false;
                    }
                }
            }
            if register && !ok {
                // B-26: roll back a half-registered state (first
                // CLSID written, second failed) instead of leaving
                // one CLSID registered and reporting failure.
                for clsid in [&CLSID_DirectPlay, &CLSID_DirectPlayLobby] {
                    let clsid_s = clsid_string(clsid);
                    let key_path = format!(r"Software\Classes\CLSID\{clsid_s}");
                    let key_w = wide(&key_path);
                    let _ = RegDeleteTreeW(HKCU, key_w.as_ptr());
                }
            }
            ok
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dplay_types::guids::DPSPGUID_MODEM;

    #[test]
    fn panic_is_contained_as_exception() {
        let v = catch_ffi(|| -> u32 { panic!("boom") });
        assert_eq!(v, dplay_types::hresults::DPERR_EXCEPTION.0);
    }

    #[test]
    fn chunk_layout_and_guid_bytes() {
        let mut out = Vec::new();
        assert!(append_chunk(&mut out, &DPSPGUID_MODEM, &[1, 2, 3, 4]));
        assert_eq!(out.len(), 24);
        // DPSPGUID_MODEM d1 = 0x44eaa760 stored little-endian.
        assert_eq!(&out[0..4], &[0x60, 0xa7, 0xea, 0x44]);
        assert_eq!(&out[16..20], &4u32.to_le_bytes());
        assert_eq!(&out[20..24], &[1, 2, 3, 4]);
    }

    #[test]
    fn ansi_cp1252_roundtrips_all_bytes() {
        // B-14: every byte 0x01..=0xFF survives decode->encode
        // (0x00 excluded: C-string terminator, never carried).
        let bytes: Vec<u8> = (1u8..=255).collect();
        let s = ansi_decode(&bytes);
        assert_eq!(ansi_encode(&s), bytes);
        assert_eq!(ansi_decode(b"Jos\xE9"), "Jos\u{00E9}");
    }
}
