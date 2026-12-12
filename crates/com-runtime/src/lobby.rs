//! Minimal IDirectPlayLobby object (Phase 10 slice 1).
//!
//! Slot count/arity from lobby-catalogue (slots 0–18 measured incl. this;
//! slots ≥19 UNKNOWN — this vtable has 19 entries covering the measured
//! range). Only QI/AddRef/Release and slot 5 EnumAddress are real; other
//! slots are arity-correct E_NOTIMPL stubs (EV-051). This is enough for the
//! game's Path B (create lobby, then EnumAddress on the returned object
//! from Path A) — see EV-007.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use dplay_types::{Guid, HResult, guids, hresults};
use win32_abi::catch_ffi;

pub type LobbyQiFn = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> u32;
pub type LobbySimpleFn = unsafe extern "system" fn(*mut c_void) -> u32;
pub type LobbyEnumAddressFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *const u8, u32, *mut c_void) -> u32;
pub type L1 = unsafe extern "system" fn(*mut c_void, *mut c_void) -> u32;
pub type L2 = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> u32;
pub type L3 = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> u32;
pub type L4 = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
) -> u32;
pub type L5 = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
) -> u32;
pub type L6 = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
    *mut c_void,
) -> u32;

#[repr(C)]
pub struct LobbyVtbl {
    pub slot_0_query_interface: LobbyQiFn,
    pub slot_1_add_ref: LobbySimpleFn,
    pub slot_2_release: LobbySimpleFn,
    pub slot_3: L3,
    pub slot_4: L6,
    pub slot_5_enum_address: LobbyEnumAddressFn,
    pub slot_6: L4,
    pub slot_7: L3,
    pub slot_8: L3,
    pub slot_9: L5,
    pub slot_10: L4,
    pub slot_11: L4,
    pub slot_12: L3,
    pub slot_13: L3,
    pub slot_14: L4,
    pub slot_15: L4,
    pub slot_16: L2,
    pub slot_17: L2,
    pub slot_18: L1,
}

macro_rules! lobby_stub {
    ($name:ident, $($a:ident),*) => {
        pub unsafe extern "system" fn $name(_this: *mut c_void, $($a: *mut c_void),*) -> u32 {
            // EV-051: oracle lobby stubs return E_NOTIMPL (observed
            // against the reference vtable; shc-dplayx lobby.cpp
            // field notes). Previously DPERR_UNSUPPORTED.
            0x8000_4001 // E_NOTIMPL
        }
    };
}
lobby_stub!(stub_3, _a0, _a1, _a2);
lobby_stub!(stub_4, _a0, _a1, _a2, _a3, _a4, _a5);
lobby_stub!(stub_6, _a0, _a1, _a2, _a3);
lobby_stub!(stub_7, _a0, _a1, _a2);
lobby_stub!(stub_8, _a0, _a1, _a2);
lobby_stub!(stub_9, _a0, _a1, _a2, _a3, _a4);
lobby_stub!(stub_10, _a0, _a1, _a2, _a3);
lobby_stub!(stub_11, _a0, _a1, _a2, _a3);
lobby_stub!(stub_12, _a0, _a1, _a2);
lobby_stub!(stub_13, _a0, _a1, _a2);
lobby_stub!(stub_14, _a0, _a1, _a2, _a3);
lobby_stub!(stub_15, _a0, _a1, _a2, _a3);
lobby_stub!(stub_16, _a0, _a1);
lobby_stub!(stub_17, _a0, _a1);
lobby_stub!(stub_18, _a0);

pub struct LobbyObject {
    refcount: AtomicU32,
}

static LOBBY: OnceLock<LobbyObject> = OnceLock::new();

fn lobby_obj() -> &'static LobbyObject {
    LOBBY.get_or_init(|| LobbyObject {
        refcount: AtomicU32::new(1),
    })
}

pub fn lobby_addref_count() -> u32 {
    lobby_obj().refcount.fetch_add(1, Ordering::SeqCst) + 1
}

pub fn lobby_refcount() -> u32 {
    lobby_obj().refcount.load(Ordering::SeqCst)
}

fn lobby_release_count() -> u32 {
    let o = lobby_obj();
    loop {
        let cur = o.refcount.load(Ordering::SeqCst);
        if cur <= 1 {
            return 1;
        }
        if o.refcount
            .compare_exchange(cur, cur - 1, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            // COM contract: Release returns the new count (clamped >= 1
            // here because the singleton floor is 1). Bug hunt EV-030:
            // previously always returned 1.
            return cur - 1;
        }
    }
}

pub unsafe extern "system" fn lobby_qi(
    _this: *mut c_void,
    iid: *const Guid,
    ppv: *mut *mut c_void,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { lobby_qi_impl(_this, iid, ppv) })
}

unsafe fn lobby_qi_impl(_this: *mut c_void, iid: *const Guid, ppv: *mut *mut c_void) -> u32 {
    if ppv.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if iid.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let iid_ref = unsafe { &*iid };
    if *iid_ref == super::IID_IUNKNOWN || super::lobby_iid(iid_ref) {
        lobby_addref_count();
        unsafe { *ppv = lobby_ptr() };
        HResult::S_OK.0
    } else {
        hresults::DPERR_NOINTERFACE.0
    }
}

pub unsafe extern "system" fn lobby_addref(_this: *mut c_void) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { lobby_addref_impl(_this) })
}

unsafe fn lobby_addref_impl(_this: *mut c_void) -> u32 {
    lobby_addref_count()
}

pub unsafe extern "system" fn lobby_release(_this: *mut c_void) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { lobby_release_impl(_this) })
}

unsafe fn lobby_release_impl(_this: *mut c_void) -> u32 {
    lobby_release_count()
}

type EnumAddressCb = unsafe extern "system" fn(*const Guid, u32, *const u8, *mut c_void) -> i32;

/// Slot 5 EnumAddress: walk a DPADDRESS chunk list, invoking the callback
/// once per chunk; FALSE from the callback stops enumeration; a chunk
/// that would overrun the buffer rejects the whole call (MO-07).
pub unsafe extern "system" fn enum_address(
    _this: *mut c_void,
    callback: *mut c_void,
    addr: *const u8,
    size: u32,
    ctx: *mut c_void,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { enum_address_impl(_this, callback, addr, size, ctx) })
}

unsafe fn enum_address_impl(
    _this: *mut c_void,
    callback: *mut c_void,
    addr: *const u8,
    size: u32,
    ctx: *mut c_void,
) -> u32 {
    if callback.is_null() || addr.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let cb: EnumAddressCb = unsafe { std::mem::transmute_copy(&callback) };
    let total = size as usize;
    let mut off = 0usize;
    while off.checked_add(20).is_some_and(|end| end <= total) {
        let chunk = unsafe { addr.add(off) };
        let data_size = unsafe { std::ptr::read_unaligned(chunk.add(16) as *const u32) } as usize;
        let Some(next) = off.checked_add(20).and_then(|v| v.checked_add(data_size)) else {
            // B-27: a chunk list that overruns its buffer is an
            // invalid parameter, not a generic failure.
            return hresults::DPERR_INVALIDPARAMS.0;
        };
        if next > total {
            return hresults::DPERR_INVALIDPARAMS.0;
        }
        let cont = unsafe { cb(chunk as *const Guid, data_size as u32, chunk.add(20), ctx) };
        if cont == 0 {
            break;
        }
        off = next;
    }
    HResult::S_OK.0
}

pub static LOBBY_VTABLE: LobbyVtbl = LobbyVtbl {
    slot_0_query_interface: lobby_qi,
    slot_1_add_ref: lobby_addref,
    slot_2_release: lobby_release,
    slot_3: stub_3,
    slot_4: stub_4,
    slot_5_enum_address: enum_address,
    slot_6: stub_6,
    slot_7: stub_7,
    slot_8: stub_8,
    slot_9: stub_9,
    slot_10: stub_10,
    slot_11: stub_11,
    slot_12: stub_12,
    slot_13: stub_13,
    slot_14: stub_14,
    slot_15: stub_15,
    slot_16: stub_16,
    slot_17: stub_17,
    slot_18: stub_18,
};

#[repr(C)]
struct LobbyHeader {
    vtable: *const LobbyVtbl,
    inner: *const LobbyObject,
}

// SAFETY: immutable after OnceLock publication, points to statics (same
// pattern as DpObjectHeader in lib.rs).
unsafe impl Send for LobbyHeader {}
unsafe impl Sync for LobbyHeader {}

static LOBBY_HEADER: OnceLock<LobbyHeader> = OnceLock::new();

pub fn lobby_ptr() -> *mut c_void {
    let h = LOBBY_HEADER.get_or_init(|| LobbyHeader {
        vtable: &LOBBY_VTABLE,
        inner: lobby_obj(),
    });
    h as *const LobbyHeader as *mut c_void
}

/// GUID constants the lobby object answers QI for beyond IUnknown
/// (kept here so the compiler warns if the registry names change).
#[allow(dead_code)]
fn _lobby_guid_refs() -> [Guid; 6] {
    [
        guids::IID_IDirectPlayLobby,
        guids::IID_IDirectPlayLobbyA,
        guids::IID_IDirectPlayLobby2,
        guids::IID_IDirectPlayLobby2A,
        guids::IID_IDirectPlayLobby3,
        guids::IID_IDirectPlayLobby3A,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_slots_return_e_notimpl() {
        // EV-051: oracle lobby stub slots return E_NOTIMPL.
        let hr = unsafe {
            stub_3(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(hr, 0x8000_4001);
        let hr = unsafe {
            stub_14(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(hr, 0x8000_4001);
    }

    #[test]
    fn release_returns_new_count_clamped_at_floor() {
        // Drain to the singleton floor first (static shared by tests).
        while lobby_release_count() > 1 {}
        assert_eq!(lobby_addref_count(), 2);
        assert_eq!(lobby_addref_count(), 3);
        // COM contract: Release returns the new count (was always 1).
        assert_eq!(lobby_release_count(), 2);
        assert_eq!(lobby_release_count(), 1);
        assert_eq!(lobby_release_count(), 1); // clamped at floor
    }
}
