//! Unicode (IID_IDirectPlay4/3/2) vtable — B-06.
//!
//! Microsoft serves distinct ANSI and Unicode interfaces: the
//! Unicode object's string-bearing slots take UTF-16 DPNAME /
//! session-desc / chat strings, while the ANSI object's take
//! CP1252. Serving the ANSI vtable for QI(IID_IDirectPlay4) made
//! every Unicode caller name read as its first byte ("Alice" ->
//! "A"). This vtable mirrors `DP_VTABLE` slot-for-slot, replacing
//! the string-bearing slots with converters that translate
//! UTF-16 <-> ANSI around the shared ANSI implementations.
//!
//! Residual (documented): payloads delivered through Receive
//! (DPMSG_* system messages, DPMSG_CHAT text) are built once in
//! ANSI form; a Unicode caller parsing those payloads sees ANSI
//! name/chat bytes. Group connection settings (slots 37/41) also
//! alias the ANSI slots. Both are lobby-staging/rare paths; the
//! direct name/desc/chat APIs are fully converted.

use std::ffi::c_void;

use dplay_types::{DpName, DpSessionDesc2, Guid, HResult, hresults};
use win32_abi::{ansi_decode, ansi_encode, catch_ffi, read_u32, write_u32};

use crate::session;
use crate::vtable4a::DpVtbl4A;

// ------------------------------------------------------------ helpers

unsafe fn wide_cstr(ptr: *const u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut units = Vec::new();
    for i in 0..4096usize {
        let u = unsafe { *ptr.add(i) };
        if u == 0 {
            return Some(String::from_utf16_lossy(&units));
        }
        units.push(u);
    }
    None
}

fn ptr_size() -> usize {
    core::mem::size_of::<usize>()
}

unsafe fn read_ptr_field(buf: &[u8], off: usize) -> usize {
    if ptr_size() == 4 {
        if off + 4 > buf.len() {
            return 0;
        }
        u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize
    } else {
        let mut b = [0u8; 8];
        if off + 8 <= buf.len() {
            b.copy_from_slice(&buf[off..off + 8]);
        }
        u64::from_le_bytes(b) as usize
    }
}

fn put_ptr_field(buf: &mut [u8], off: usize, v: usize) {
    if ptr_size() == 4 {
        if off + 4 <= buf.len() {
            buf[off..off + 4].copy_from_slice(&(v as u32).to_le_bytes());
        }
    } else if off + 8 <= buf.len() {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }
}

unsafe fn read_ptr_at(ptr: *const u8, off: usize) -> usize {
    unsafe { std::ptr::read_unaligned(ptr.add(off) as *const usize) }
}

/// ANSI DPNAME converted from a caller's wide DPNAME (B-06 input).
struct AnsiDpName {
    short_b: Vec<u8>,
    long_b: Vec<u8>,
    name: DpName,
}

impl AnsiDpName {
    unsafe fn from_wide(p: *const DpName) -> Option<AnsiDpName> {
        if p.is_null() {
            return None;
        }
        let src = unsafe { &*p };
        let mut short_b = Vec::new();
        let mut long_b = Vec::new();
        if !src.short_name.is_null() {
            let s = unsafe { wide_cstr(src.short_name as *const u16) }?;
            short_b = ansi_encode(&s);
            short_b.push(0);
        }
        if !src.long_name.is_null() {
            let s = unsafe { wide_cstr(src.long_name as *const u16) }?;
            long_b = ansi_encode(&s);
            long_b.push(0);
        }
        // Pointers are fixed up after construction (self-referential
        // offsets are not known until the buffers exist).
        let mut out = AnsiDpName {
            short_b,
            long_b,
            name: DpName {
                dw_size: 16,
                dw_flags: src.dw_flags,
                short_name: std::ptr::null_mut(),
                long_name: std::ptr::null_mut(),
            },
        };
        out.name.short_name = if out.short_b.is_empty() {
            std::ptr::null_mut()
        } else {
            out.short_b.as_mut_ptr()
        };
        out.name.long_name = if out.long_b.is_empty() {
            std::ptr::null_mut()
        } else {
            out.long_b.as_mut_ptr()
        };
        Some(out)
    }
}

/// Wide DPNAME converted from an ANSI DPNAME (B-06 callback output).
struct WideDpName {
    short_b: Vec<u16>,
    long_b: Vec<u16>,
    name: DpName,
}

impl WideDpName {
    unsafe fn from_ansi(p: *const DpName) -> WideDpName {
        let mut short_b: Vec<u16> = Vec::new();
        let mut long_b: Vec<u16> = Vec::new();
        if !p.is_null() {
            let src = unsafe { &*p };
            if !src.short_name.is_null() {
                let s = unsafe { ansi_cstr_bounded(src.short_name) };
                short_b = s.encode_utf16().chain(std::iter::once(0)).collect();
            }
            if !src.long_name.is_null() {
                let s = unsafe { ansi_cstr_bounded(src.long_name) };
                long_b = s.encode_utf16().chain(std::iter::once(0)).collect();
            }
        }
        let mut out = WideDpName {
            short_b,
            long_b,
            name: DpName {
                dw_size: 16,
                dw_flags: 0,
                short_name: std::ptr::null_mut(),
                long_name: std::ptr::null_mut(),
            },
        };
        out.name.short_name = if out.short_b.is_empty() {
            std::ptr::null_mut()
        } else {
            out.short_b.as_mut_ptr() as *mut u8
        };
        out.name.long_name = if out.long_b.is_empty() {
            std::ptr::null_mut()
        } else {
            out.long_b.as_mut_ptr() as *mut u8
        };
        out
    }
}

unsafe fn ansi_cstr_bounded(ptr: *const u8) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut bytes = Vec::new();
    for i in 0..4096usize {
        let b = unsafe { *ptr.add(i) };
        if b == 0 {
            break;
        }
        bytes.push(b);
    }
    ansi_decode(&bytes)
}

fn ansi_cstr_in(buf: &[u8], off: usize) -> String {
    if off >= buf.len() {
        return String::new();
    }
    let s = &buf[off..];
    let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    ansi_decode(&s[..end])
}

/// Wide desc converted from a caller's wide DPSESSIONDESC2.
struct AnsiDesc {
    // Held only to keep the ANSI buffers alive for desc pointers.
    _name_b: Vec<u8>,
    _pass_b: Vec<u8>,
    desc: DpSessionDesc2,
}

impl AnsiDesc {
    unsafe fn from_wide(desc: *mut c_void) -> Option<AnsiDesc> {
        if desc.is_null() {
            return None;
        }
        let dw_size = unsafe { std::ptr::read_unaligned(desc as *const u32) };
        if dw_size < 80 {
            return None;
        }
        let src = unsafe { &*(desc as *const DpSessionDesc2) };
        let mut name_b = Vec::new();
        let mut pass_b = Vec::new();
        if !src.session_name.is_null() {
            let s = unsafe { wide_cstr(src.session_name as *const u16) }?;
            name_b = ansi_encode(&s);
            name_b.push(0);
        }
        if !src.password.is_null() {
            let s = unsafe { wide_cstr(src.password as *const u16) }?;
            pass_b = ansi_encode(&s);
            pass_b.push(0);
        }
        let mut copy = unsafe { std::ptr::read_unaligned(desc as *const DpSessionDesc2) };
        copy.session_name = if name_b.is_empty() {
            std::ptr::null_mut()
        } else {
            name_b.as_mut_ptr()
        };
        copy.password = if pass_b.is_empty() {
            std::ptr::null_mut()
        } else {
            pass_b.as_mut_ptr()
        };
        Some(AnsiDesc {
            _name_b: name_b,
            _pass_b: pass_b,
            desc: copy,
        })
    }
}

/// Write a wide DPNAME (short + long, oracle EV-054 size rule).
unsafe fn write_dpname_w(data: *mut c_void, size: *mut u32, pname: &str) -> u32 {
    let units: Vec<u16> = pname.encode_utf16().collect();
    let ptr_w = ptr_size();
    let short_ptr_off = 8usize;
    let long_ptr_off = 8 + ptr_w;
    let data_off = long_ptr_off + ptr_w;
    let required = data_off + 2 * ((units.len() + 1) * 2);
    let have = unsafe { read_u32(size) }.unwrap_or(0);
    if data.is_null() || (have as usize) < required {
        unsafe { write_u32(size, required as u32) };
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    let base = data as *mut u8;
    unsafe {
        std::ptr::write_unaligned(base as *mut u32, data_off as u32);
        std::ptr::write_unaligned(base.add(4) as *mut u32, 0);
        std::ptr::write_unaligned(
            base.add(short_ptr_off) as *mut usize,
            base as usize + data_off,
        );
        std::ptr::write_unaligned(
            base.add(long_ptr_off) as *mut usize,
            base as usize + data_off + (units.len() + 1) * 2,
        );
        let dst = base.add(data_off) as *mut u16;
        std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
        *dst.add(units.len()) = 0;
        let dst2 = dst.add(units.len() + 1);
        std::ptr::copy_nonoverlapping(units.as_ptr(), dst2, units.len());
        *dst2.add(units.len()) = 0;
        write_u32(size, required as u32);
    }
    HResult::S_OK.0
}

/// Fetch an ANSI name through the ANSI slot into a String (probe +
/// sized fetch), or an error code from the slot itself.
unsafe fn fetch_ansi_name(
    slot: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut u32) -> u32,
    this: *mut c_void,
    id: u32,
) -> Result<String, u32> {
    let mut sz: u32 = 0;
    let hr = unsafe { slot(this, id, std::ptr::null_mut(), &mut sz) };
    if hr != hresults::DPERR_BUFFERTOOSMALL.0 {
        return Err(hr);
    }
    if sz == 0 || sz > 16 * 1024 * 1024 {
        return Err(hresults::DPERR_BUFFERTOOSMALL.0);
    }
    let mut buf = vec![0u8; sz as usize];
    let hr = unsafe { slot(this, id, buf.as_mut_ptr() as *mut c_void, &mut sz) };
    if hr != HResult::S_OK.0 {
        return Err(hr);
    }
    let short_off = unsafe { read_ptr_field(&buf, 8) }
        .wrapping_sub(buf.as_ptr() as usize)
        .min(buf.len());
    Ok(ansi_cstr_in(&buf, short_off))
}

// ------------------------------------------------------------ slots

pub unsafe extern "system" fn create_player_w(
    this: *mut c_void,
    out_id: *mut u32,
    name: *mut DpName,
    event: *mut c_void,
    data: *mut c_void,
    data_size: u32,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { create_player_w_impl(this, out_id, name, event, data, data_size, flags) })
}

unsafe fn create_player_w_impl(
    this: *mut c_void,
    out_id: *mut u32,
    name: *mut DpName,
    event: *mut c_void,
    data: *mut c_void,
    data_size: u32,
    flags: u32,
) -> u32 {
    if name.is_null() {
        return unsafe {
            session::create_player(this, out_id, name, event, data, data_size, flags)
        };
    }
    match unsafe { AnsiDpName::from_wide(name) } {
        Some(mut a) => unsafe {
            session::create_player(this, out_id, &mut a.name, event, data, data_size, flags)
        },
        None => HResult::E_INVALIDARG.0,
    }
}

pub unsafe extern "system" fn create_group_w(
    this: *mut c_void,
    out_id: *mut u32,
    name: *mut DpName,
    data: *mut c_void,
    data_size: u32,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { create_group_w_impl(this, out_id, name, data, data_size, flags) })
}

unsafe fn create_group_w_impl(
    this: *mut c_void,
    out_id: *mut u32,
    name: *mut DpName,
    data: *mut c_void,
    data_size: u32,
    flags: u32,
) -> u32 {
    if name.is_null() {
        return unsafe { session::create_group(this, out_id, name, data, data_size, flags) };
    }
    match unsafe { AnsiDpName::from_wide(name) } {
        Some(mut a) => unsafe {
            session::create_group(this, out_id, &mut a.name, data, data_size, flags)
        },
        None => HResult::E_INVALIDARG.0,
    }
}

pub unsafe extern "system" fn create_group_in_group_w(
    this: *mut c_void,
    parent: u32,
    out_id: *mut u32,
    name: *mut DpName,
    data: *mut c_void,
    data_size: u32,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe {
        create_group_in_group_w_impl(this, parent, out_id, name, data, data_size, flags)
    })
}

unsafe fn create_group_in_group_w_impl(
    this: *mut c_void,
    parent: u32,
    out_id: *mut u32,
    name: *mut DpName,
    data: *mut c_void,
    data_size: u32,
    flags: u32,
) -> u32 {
    if name.is_null() {
        return unsafe {
            session::create_group_in_group(this, parent, out_id, name, data, data_size, flags)
        };
    }
    match unsafe { AnsiDpName::from_wide(name) } {
        Some(mut a) => unsafe {
            session::create_group_in_group(
                this,
                parent,
                out_id,
                &mut a.name,
                data,
                data_size,
                flags,
            )
        },
        None => HResult::E_INVALIDARG.0,
    }
}

pub unsafe extern "system" fn set_player_name_w(
    this: *mut c_void,
    id: u32,
    name: *mut DpName,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { set_player_name_w_impl(this, id, name, flags) })
}

unsafe fn set_player_name_w_impl(this: *mut c_void, id: u32, name: *mut DpName, flags: u32) -> u32 {
    if name.is_null() {
        return unsafe { session::set_player_name(this, id, name, flags) };
    }
    match unsafe { AnsiDpName::from_wide(name) } {
        Some(mut a) => unsafe { session::set_player_name(this, id, &mut a.name, flags) },
        None => HResult::E_INVALIDARG.0,
    }
}

pub unsafe extern "system" fn set_group_name_w(
    this: *mut c_void,
    id: u32,
    name: *mut DpName,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { set_group_name_w_impl(this, id, name, flags) })
}

unsafe fn set_group_name_w_impl(this: *mut c_void, id: u32, name: *mut DpName, flags: u32) -> u32 {
    if name.is_null() {
        return unsafe { session::set_group_name(this, id, name, flags) };
    }
    match unsafe { AnsiDpName::from_wide(name) } {
        Some(mut a) => unsafe { session::set_group_name(this, id, &mut a.name, flags) },
        None => HResult::E_INVALIDARG.0,
    }
}

pub unsafe extern "system" fn get_player_name_w(
    this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    catch_ffi(|| unsafe { get_player_name_w_impl(this, id, data, size) })
}

unsafe fn get_player_name_w_impl(
    this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    match unsafe { fetch_ansi_name(session::get_player_name, this, id) } {
        Ok(name) => unsafe { write_dpname_w(data, size, &name) },
        Err(hr) => hr,
    }
}

pub unsafe extern "system" fn get_group_name_w(
    this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    catch_ffi(|| unsafe { get_group_name_w_impl(this, id, data, size) })
}

unsafe fn get_group_name_w_impl(
    this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    match unsafe { fetch_ansi_name(session::get_group_name, this, id) } {
        Ok(name) => unsafe { write_dpname_w(data, size, &name) },
        Err(hr) => hr,
    }
}

pub unsafe extern "system" fn get_player_account_w(
    this: *mut c_void,
    id: u32,
    flags: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    catch_ffi(|| unsafe { get_player_account_w_impl(this, id, flags, data, size) })
}

unsafe fn get_player_account_w_impl(
    this: *mut c_void,
    id: u32,
    flags: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    // Fetch the ANSI account bytes, then re-encode as UTF-16LE.
    let mut sz: u32 = 0;
    let hr = unsafe { session::get_player_account(this, id, flags, std::ptr::null_mut(), &mut sz) };
    if hr != hresults::DPERR_BUFFERTOOSMALL.0 {
        return hr;
    }
    let mut buf = vec![0u8; sz as usize];
    let hr = unsafe {
        session::get_player_account(this, id, flags, buf.as_mut_ptr() as *mut c_void, &mut sz)
    };
    if hr != HResult::S_OK.0 {
        return hr;
    }
    let text = ansi_decode(&buf);
    let mut wide: Vec<u8> = Vec::new();
    for u in text.encode_utf16() {
        wide.extend_from_slice(&u.to_le_bytes());
    }
    let have = unsafe { read_u32(size) }.unwrap_or(0);
    if data.is_null() || (have as usize) < wide.len() {
        unsafe { write_u32(size, wide.len() as u32) };
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), data as *mut u8, wide.len());
        write_u32(size, wide.len() as u32);
    }
    HResult::S_OK.0
}

pub unsafe extern "system" fn open_w(this: *mut c_void, desc: *mut c_void, flags: u32) -> u32 {
    catch_ffi(|| unsafe { open_w_impl(this, desc, flags) })
}

unsafe fn open_w_impl(this: *mut c_void, desc: *mut c_void, flags: u32) -> u32 {
    match unsafe { AnsiDesc::from_wide(desc) } {
        Some(mut a) => unsafe {
            session::open(
                this,
                &mut a.desc as *mut DpSessionDesc2 as *mut c_void,
                flags,
            )
        },
        None => hresults::DPERR_INVALIDPARAMS.0,
    }
}

pub unsafe extern "system" fn secure_open_w(
    this: *mut c_void,
    desc: *mut c_void,
    flags: u32,
    security: *mut c_void,
    credentials: *mut c_void,
) -> u32 {
    catch_ffi(|| unsafe { secure_open_w_impl(this, desc, flags, security, credentials) })
}

unsafe fn secure_open_w_impl(
    this: *mut c_void,
    desc: *mut c_void,
    flags: u32,
    security: *mut c_void,
    credentials: *mut c_void,
) -> u32 {
    match unsafe { AnsiDesc::from_wide(desc) } {
        Some(mut a) => unsafe {
            session::secure_open(
                this,
                &mut a.desc as *mut DpSessionDesc2 as *mut c_void,
                flags,
                security,
                credentials,
            )
        },
        None => hresults::DPERR_INVALIDPARAMS.0,
    }
}

pub unsafe extern "system" fn set_session_desc_w(
    this: *mut c_void,
    desc: *mut c_void,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { set_session_desc_w_impl(this, desc, flags) })
}

unsafe fn set_session_desc_w_impl(this: *mut c_void, desc: *mut c_void, flags: u32) -> u32 {
    match unsafe { AnsiDesc::from_wide(desc) } {
        Some(mut a) => unsafe {
            session::set_session_desc(
                this,
                &mut a.desc as *mut DpSessionDesc2 as *mut c_void,
                flags,
            )
        },
        None => hresults::DPERR_INVALIDPARAMS.0,
    }
}

pub unsafe extern "system" fn get_session_desc_w(
    this: *mut c_void,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    catch_ffi(|| unsafe { get_session_desc_w_impl(this, data, size) })
}

unsafe fn get_session_desc_w_impl(this: *mut c_void, data: *mut c_void, size: *mut u32) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let mut sz: u32 = 0;
    let hr = unsafe { session::get_session_desc(this, std::ptr::null_mut(), &mut sz) };
    if hr != hresults::DPERR_BUFFERTOOSMALL.0 {
        return hr;
    }
    if sz == 0 || sz > 16 * 1024 * 1024 {
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    let mut buf = vec![0u8; sz as usize];
    let hr = unsafe { session::get_session_desc(this, buf.as_mut_ptr() as *mut c_void, &mut sz) };
    if hr != HResult::S_OK.0 {
        return hr;
    }
    let base = buf.as_ptr() as usize;
    let name_off = unsafe { read_ptr_field(&buf, 48) }.wrapping_sub(base);
    if name_off >= buf.len() {
        return HResult::E_INVALIDARG.0;
    }
    let name = ansi_cstr_in(&buf, name_off);
    let fixed = name_off; // 80 on the 32-bit ABI
    let units: Vec<u16> = name.encode_utf16().collect();
    let required = fixed + (units.len() + 1) * 2;
    let have = unsafe { read_u32(size) }.unwrap_or(0);
    if data.is_null() || (have as usize) < required {
        unsafe { write_u32(size, required as u32) };
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    let dst = data as *mut u8;
    unsafe {
        std::ptr::copy_nonoverlapping(buf.as_ptr(), dst, fixed);
        let name_dst = dst.add(fixed) as *mut u16;
        std::ptr::copy_nonoverlapping(units.as_ptr(), name_dst, units.len());
        *name_dst.add(units.len()) = 0;
        let out = std::slice::from_raw_parts_mut(dst, required);
        put_ptr_field(out, 48, dst as usize + fixed);
        put_ptr_field(out, 48 + ptr_size(), 0);
        write_u32(size, required as u32);
    }
    HResult::S_OK.0
}

pub unsafe extern "system" fn send_chat_message_w(
    this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    chat: *mut c_void,
) -> u32 {
    catch_ffi(|| unsafe { send_chat_message_w_impl(this, from, to, flags, chat) })
}

unsafe fn send_chat_message_w_impl(
    this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    chat: *mut c_void,
) -> u32 {
    if chat.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let ps = ptr_size();
    let dw_size = unsafe { std::ptr::read_unaligned(chat as *const u32) };
    if dw_size < (8 + ps) as u32 {
        return HResult::E_INVALIDARG.0;
    }
    let chat_flags = unsafe { std::ptr::read_unaligned((chat as *const u8).add(4) as *const u32) };
    let msg_ptr = unsafe { read_ptr_at(chat as *const u8, 8) } as *const u16;
    if msg_ptr.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let Some(text) = (unsafe { wide_cstr(msg_ptr) }) else {
        return HResult::E_INVALIDARG.0;
    };
    let mut text_b = ansi_encode(&text);
    text_b.push(0);
    let mut tmp = vec![0u8; 8 + ps];
    put_ptr_field(&mut tmp, 8, text_b.as_ptr() as usize);
    tmp[0..4].copy_from_slice(&((8 + ps) as u32).to_le_bytes());
    tmp[4..8].copy_from_slice(&chat_flags.to_le_bytes());
    unsafe { session::send_chat_message(this, from, to, flags, tmp.as_mut_ptr() as *mut c_void) }
}

// ------------------------------------------------------------ enum trampolines

struct CbCtx {
    cb: usize,
    ctx: usize,
}

type EnumNameCb = unsafe extern "system" fn(u32, u32, *const DpName, u32, *mut c_void) -> i32;

unsafe extern "system" fn enum_name_cb_w(
    id: u32,
    ty: u32,
    name: *const DpName,
    flags: u32,
    ctx: *mut c_void,
) -> i32 {
    let box_ctx = unsafe { &*(ctx as *const CbCtx) };
    let real: EnumNameCb = unsafe { std::mem::transmute_copy(&box_ctx.cb) };
    let wide = unsafe { WideDpName::from_ansi(name) };
    let name_ptr = if wide.short_b.is_empty() && wide.long_b.is_empty() {
        std::ptr::null()
    } else {
        &wide.name as *const DpName
    };
    unsafe { real(id, ty, name_ptr, flags, box_ctx.ctx as *mut c_void) }
}

fn trampoline_ctx(callback: *mut c_void, ctx: *mut c_void) -> (*mut c_void, Box<CbCtx>) {
    let boxed = Box::new(CbCtx {
        cb: callback as usize,
        ctx: ctx as usize,
    });
    let p = &*boxed as *const CbCtx as *mut c_void;
    (p, boxed)
}

pub unsafe extern "system" fn enum_players_w(
    this: *mut c_void,
    guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { enum_players_w_impl(this, guid, callback, ctx, flags) })
}

unsafe fn enum_players_w_impl(
    this: *mut c_void,
    guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let (tctx, _keep) = trampoline_ctx(callback, ctx);
    unsafe {
        session::enum_players(
            this,
            guid,
            enum_name_cb_w as *const () as usize as *mut c_void,
            tctx,
            flags,
        )
    }
}

pub unsafe extern "system" fn enum_groups_w(
    this: *mut c_void,
    guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { enum_groups_w_impl(this, guid, callback, ctx, flags) })
}

unsafe fn enum_groups_w_impl(
    this: *mut c_void,
    guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let (tctx, _keep) = trampoline_ctx(callback, ctx);
    unsafe {
        session::enum_groups(
            this,
            guid,
            enum_name_cb_w as *const () as usize as *mut c_void,
            tctx,
            flags,
        )
    }
}

pub unsafe extern "system" fn enum_group_players_w(
    this: *mut c_void,
    group: u32,
    guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { enum_group_players_w_impl(this, group, guid, callback, ctx, flags) })
}

unsafe fn enum_group_players_w_impl(
    this: *mut c_void,
    group: u32,
    guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let (tctx, _keep) = trampoline_ctx(callback, ctx);
    unsafe {
        session::enum_group_players(
            this,
            group,
            guid,
            enum_name_cb_w as *const () as usize as *mut c_void,
            tctx,
            flags,
        )
    }
}

pub unsafe extern "system" fn enum_groups_in_group_w(
    this: *mut c_void,
    group: u32,
    guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { enum_groups_in_group_w_impl(this, group, guid, callback, ctx, flags) })
}

unsafe fn enum_groups_in_group_w_impl(
    this: *mut c_void,
    group: u32,
    guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let (tctx, _keep) = trampoline_ctx(callback, ctx);
    unsafe {
        session::enum_groups_in_group(
            this,
            group,
            guid,
            enum_name_cb_w as *const () as usize as *mut c_void,
            tctx,
            flags,
        )
    }
}

type EnumSessionsCb =
    unsafe extern "system" fn(*const DpSessionDesc2, *mut u32, u32, *mut c_void) -> i32;

unsafe extern "system" fn enum_sessions_cb_w(
    desc: *const DpSessionDesc2,
    to: *mut u32,
    flags: u32,
    ctx: *mut c_void,
) -> i32 {
    let box_ctx = unsafe { &*(ctx as *const CbCtx) };
    let real: EnumSessionsCb = unsafe { std::mem::transmute_copy(&box_ctx.cb) };
    if desc.is_null() {
        return unsafe { real(desc, to, flags, box_ctx.ctx as *mut c_void) };
    }
    // ANSI desc -> wide desc copy (fixed part + wide name).
    let fixed = if ptr_size() == 4 {
        80usize
    } else {
        core::mem::size_of::<DpSessionDesc2>()
    };
    let src = unsafe { std::slice::from_raw_parts(desc as *const u8, fixed) };
    // BUGFIX (bug hunt): the ANSI impl's desc.session_name points
    // into a SEPARATE allocation (name_buf), not at desc+80 — reading
    // the name by offset from the desc base therefore always yielded
    // an empty name for W callers. Read through the pointer instead
    // (bounded), and convert the password the same way.
    let name_ptr = unsafe { read_ptr_field(src, 48) };
    let name = if name_ptr != 0 {
        unsafe { ansi_cstr_bounded(name_ptr as *const u8) }
    } else {
        String::new()
    };
    let pass_ptr = unsafe { read_ptr_field(src, 48 + ptr_size()) };
    let pass = if pass_ptr != 0 {
        unsafe { ansi_cstr_bounded(pass_ptr as *const u8) }
    } else {
        String::new()
    };
    let units: Vec<u16> = name.encode_utf16().collect();
    let punits: Vec<u16> = pass.encode_utf16().collect();
    let pass_bytes = if pass_ptr != 0 { (punits.len() + 1) * 2 } else { 0 };
    let total = fixed + (units.len() + 1) * 2 + pass_bytes;
    let mut buf = vec![0u8; total];
    buf[..fixed].copy_from_slice(src);
    let dst = unsafe {
        std::slice::from_raw_parts_mut(buf.as_mut_ptr().add(fixed) as *mut u16, units.len() + 1)
    };
    dst[..units.len()].copy_from_slice(&units);
    dst[units.len()] = 0;
    let buf_base = buf.as_ptr() as usize;
    put_ptr_field(&mut buf, 48, buf_base + fixed);
    if pass_ptr != 0 {
        let poff = fixed + (units.len() + 1) * 2;
        let pdst = unsafe {
            std::slice::from_raw_parts_mut(buf.as_mut_ptr().add(poff) as *mut u16, punits.len() + 1)
        };
        pdst[..punits.len()].copy_from_slice(&punits);
        pdst[punits.len()] = 0;
        put_ptr_field(&mut buf, 48 + ptr_size(), buf_base + poff);
    } else {
        put_ptr_field(&mut buf, 48 + ptr_size(), 0);
    }
    unsafe {
        real(
            buf.as_ptr() as *const DpSessionDesc2,
            to,
            flags,
            box_ctx.ctx as *mut c_void,
        )
    }
}

pub unsafe extern "system" fn enum_sessions_w(
    this: *mut c_void,
    template: *mut c_void,
    timeout: u32,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { enum_sessions_w_impl(this, template, timeout, callback, ctx, flags) })
}

unsafe fn enum_sessions_w_impl(
    this: *mut c_void,
    template: *mut c_void,
    timeout: u32,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    // Template (if any) converts wide -> ANSI for the filter fields.
    let (template_a, _ansi_keep) = if template.is_null() {
        (std::ptr::null_mut(), None)
    } else {
        match unsafe { AnsiDesc::from_wide(template) } {
            Some(a) => {
                let boxed = Box::new(a);
                let p = &boxed.desc as *const DpSessionDesc2 as *mut c_void;
                (p, Some(boxed))
            }
            None => return hresults::DPERR_INVALIDPARAMS.0,
        }
    };
    let (tctx, _keep) = trampoline_ctx(callback, ctx);
    unsafe {
        session::enum_sessions(
            this,
            template_a,
            timeout,
            enum_sessions_cb_w as *const () as usize as *mut c_void,
            tctx,
            flags,
        )
    }
}

type EnumConnCb = unsafe extern "system" fn(
    *const Guid,
    *const c_void,
    u32,
    *const DpName,
    u32,
    *mut c_void,
) -> i32;

unsafe extern "system" fn enum_conn_cb_w(
    guid: *const Guid,
    blob: *const c_void,
    size: u32,
    name: *const DpName,
    flags: u32,
    ctx: *mut c_void,
) -> i32 {
    let box_ctx = unsafe { &*(ctx as *const CbCtx) };
    let real: EnumConnCb = unsafe { std::mem::transmute_copy(&box_ctx.cb) };
    let wide = unsafe { WideDpName::from_ansi(name) };
    let name_ptr = if wide.short_b.is_empty() && wide.long_b.is_empty() {
        std::ptr::null()
    } else {
        &wide.name as *const DpName
    };
    unsafe {
        real(
            guid,
            blob,
            size,
            name_ptr,
            flags,
            box_ctx.ctx as *mut c_void,
        )
    }
}

pub unsafe extern "system" fn enum_connections_w(
    this: *mut c_void,
    app: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    catch_ffi(|| unsafe { enum_connections_w_impl(this, app, callback, ctx, flags) })
}

unsafe fn enum_connections_w_impl(
    this: *mut c_void,
    app: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let (tctx, _keep) = trampoline_ctx(callback, ctx);
    unsafe {
        session::enum_connections(
            this,
            app,
            enum_conn_cb_w as *const () as usize as *mut c_void,
            tctx,
            flags,
        )
    }
}

// ------------------------------------------------------------ vtable

pub static DP_VTABLE_W: DpVtbl4A = DpVtbl4A {
    slot_0_query_interface: crate::qi,
    slot_1_add_ref: crate::addref,
    slot_2_release: crate::release,
    slot_3_add_player_to_group: session::add_player_to_group,
    slot_4_close: session::close,
    slot_5_create_group: create_group_w,
    slot_6_create_player: create_player_w,
    slot_7_delete_player_from_group: session::delete_player_from_group,
    slot_8_destroy_group: session::destroy_group,
    slot_9_destroy_player: session::destroy_player,
    slot_10_enum_group_players: enum_group_players_w,
    slot_11_enum_groups: enum_groups_w,
    slot_12_enum_players: enum_players_w,
    slot_13_enum_sessions: enum_sessions_w,
    slot_14_get_caps: crate::get_caps,
    slot_15_get_group_data: session::get_group_data,
    slot_16_get_group_name: get_group_name_w,
    slot_17_get_message_count: session::get_message_count,
    slot_18_get_player_address: crate::get_player_address,
    slot_19_get_player_caps: crate::get_player_caps,
    slot_20_get_player_data: session::get_player_data,
    slot_21_get_player_name: get_player_name_w,
    slot_22_get_session_desc: get_session_desc_w,
    slot_23_initialize: session::initialize,
    slot_24_open: open_w,
    slot_25_receive: session::receive,
    slot_26_send: session::send,
    slot_27_set_group_data: session::set_group_data,
    slot_28_set_group_name: set_group_name_w,
    slot_29_set_player_data: session::set_player_data,
    slot_30_set_player_name: set_player_name_w,
    slot_31_set_session_desc: set_session_desc_w,
    slot_32_add_group_to_group: session::add_group_to_group,
    slot_33_create_group_in_group: create_group_in_group_w,
    slot_34_delete_group_from_group: session::delete_group_from_group,
    slot_35_enum_connections: enum_connections_w,
    slot_36_enum_groups_in_group: enum_groups_in_group_w,
    slot_37_get_group_connection_settings: session::get_group_connection_settings,
    slot_38_initialize_connection: session::initialize_connection,
    slot_39_secure_open: secure_open_w,
    slot_40_send_chat_message: send_chat_message_w,
    slot_41_set_group_connection_settings: session::set_group_connection_settings,
    slot_42_start_session: session::start_session,
    slot_43_get_group_flags: session::get_group_flags,
    slot_44_get_group_parent: session::get_group_parent,
    slot_45_get_player_account: get_player_account_w,
    slot_46_get_player_flags: session::get_player_flags,
    slot_47_get_group_owner: session::get_group_owner,
    slot_48_set_group_owner: session::set_group_owner,
    slot_49_send_ex: session::send_ex,
    slot_50_get_message_queue: session::get_message_queue,
    slot_51_cancel_message: session::cancel_message,
    slot_52_cancel_priority: session::cancel_priority,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, OnceLock};

    fn recorded() -> &'static Mutex<Vec<(String, String)>> {
        static R: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();
        R.get_or_init(|| Mutex::new(Vec::new()))
    }

    unsafe fn read_wide(ptr: usize) -> String {
        if ptr == 0 {
            return String::new();
        }
        let mut units = Vec::new();
        for i in 0..256usize {
            let u = unsafe { *(ptr as *const u16).add(i) };
            if u == 0 {
                break;
            }
            units.push(u);
        }
        String::from_utf16_lossy(&units)
    }

    unsafe extern "system" fn record_cb(
        desc: *const DpSessionDesc2,
        _to: *mut u32,
        _flags: u32,
        _ctx: *mut c_void,
    ) -> i32 {
        let ps = ptr_size();
        let name_ptr = unsafe { read_ptr_at(desc as *const u8, 48) };
        let pass_ptr = unsafe { read_ptr_at(desc as *const u8, 48 + ps) };
        recorded()
            .lock()
            .unwrap()
            .push((unsafe { read_wide(name_ptr) }, unsafe { read_wide(pass_ptr) }));
        1
    }

    #[test]
    fn enum_sessions_cb_w_converts_name_and_password_pointers() {
        // Regression: the ANSI impl stores session_name/password in
        // SEPARATE allocations; the W trampoline must read through
        // those pointers, not by offset from the desc base.
        recorded().lock().unwrap().clear();
        let cname = std::ffi::CString::new("RoomW").unwrap();
        let cpass = std::ffi::CString::new("secret").unwrap();
        let desc = DpSessionDesc2 {
            dw_size: 80,
            dw_flags: 0,
            guid_instance: Guid::ZERO,
            guid_application: Guid::ZERO,
            dw_max_players: 4,
            dw_current_players: 1,
            session_name: cname.as_ptr() as *mut u8,
            password: cpass.as_ptr() as *mut u8,
            dw_reserved1: 0,
            dw_reserved2: 0,
            dw_user1: 0,
            dw_user2: 0,
            dw_user3: 0,
            dw_user4: 0,
        };
        let ctx = CbCtx {
            cb: record_cb as *const () as usize,
            ctx: 0,
        };
        let mut timeout: u32 = 0;
        let cont = unsafe {
            enum_sessions_cb_w(
                &desc,
                &mut timeout,
                0,
                &ctx as *const CbCtx as *mut c_void,
            )
        };
        assert_eq!(cont, 1);
        let rec = recorded().lock().unwrap();
        assert_eq!(rec.len(), 1);
        assert_eq!(rec[0].0, "RoomW");
        assert_eq!(rec[0].1, "secret");
    }
}
