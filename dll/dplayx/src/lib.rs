//! dplayx.dll — legacy DirectPlay 2/3/4 + Lobby binary (Blueprint Phase 9 foundation).
//!
//! Implemented exports: DirectPlayCreate, DllGetClassObject (+ factory),
//! DllCanUnloadNow, DllRegisterServer/DllUnregisterServer (per-user HKCU),
//! DirectPlayEnumerateA/W and DirectPlayEnumerate (single TCP/IP provider,
//! archive-observed behavior). DirectPlayLobbyCreateA/W instantiate the
//! same singleton lobby object as the class factory (EV-035; previously
//! DPERR_UNSUPPORTED stubs).
//! All 53 IDirectPlay4A vtable slots are implemented by com-runtime
//! (DP_VTABLE, 0 stub call sites), including QI/AddRef/Release and
//! the slot 14/18/19 size-probe contracts. Lobby slots 19+ remain
//! arity-correct E_NOTIMPL stubs pending oracle evidence (EV-051).

#![allow(unknown_lints, clippy::missing_safety_doc)] // FFI safety contracts are in DOC-005 §1

use std::ffi::c_void;

use com_runtime::{com_object_ptr_w, get_class_object, record_provider};
use dplay_types::{Guid, HResult, guids, hresults};
use win32_abi::{catch_ffi, registry};

type EnumCallbackA =
    unsafe extern "system" fn(*const Guid, *const u8, u32, u32, *mut c_void) -> i32;
type EnumCallbackW =
    unsafe extern "system" fn(*const Guid, *const u16, u32, u32, *mut c_void) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectPlayCreate(
    guid: *const Guid,
    out: *mut *mut c_void,
    unk: *mut c_void,
) -> u32 {
    catch_ffi(|| unsafe {
        if out.is_null() {
            return HResult::E_INVALIDARG.0;
        }
        *out = std::ptr::null_mut();
        // EV-042 (BUG-05): aggregation unsupported (matches the
        // class-factory CreateInstance contract).
        if !unk.is_null() {
            return 0x8004_0110; // CLASS_E_NOAGGREGATION
        }
        if !guid.is_null() {
            record_provider(&*guid);
        }
        // B-12.1: hand out a counted reference (was: uncounted, so
        // DllCanUnloadNow reported S_OK under a live pointer).
        // B-06: the create pointer is the Unicode/base identity
        // (EV-053: QI(IID4) returns it; QI(IID4A) differs).
        com_runtime::addref_count();
        *out = com_object_ptr_w();
        HResult::S_OK.0
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const Guid,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> u32 {
    catch_ffi(|| unsafe {
        if out.is_null() {
            return HResult::E_INVALIDARG.0;
        }
        *out = std::ptr::null_mut();
        if clsid.is_null() || iid.is_null() {
            return HResult::E_INVALIDARG.0;
        }
        match get_class_object(&*clsid, &*iid) {
            Ok(ptr) => {
                *out = ptr;
                HResult::S_OK.0
            }
            Err(code) => code,
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllCanUnloadNow() -> u32 {
    // EV-047 (BUG-06): refcount/session/transport-aware instead of
    // the previous hardcoded S_FALSE singleton pin.
    if com_runtime::can_unload_now() {
        HResult::S_OK.0
    } else {
        1 // S_FALSE
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllRegisterServer() -> u32 {
    catch_ffi(|| {
        if registry::register_clsids() {
            HResult::S_OK.0
        } else {
            0x8004_0201 // SELFREG_E_CLASS (conventional self-register failure)
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllUnregisterServer() -> u32 {
    catch_ffi(|| {
        if registry::unregister_clsids() {
            HResult::S_OK.0
        } else {
            hresults::DPERR_GENERIC.0
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectPlayEnumerateA(
    callback: Option<EnumCallbackA>,
    context: *mut c_void,
) -> u32 {
    catch_ffi(|| unsafe {
        // EV-043 (BUG-02): the parameter must be Option<fn>: a plain
        // fn-pointer type is non-nullable, so the old `cb_ptr == 0`
        // check was optimized away (visible in disassembly as an
        // unchecked indirect call) and a NULL callback crashed.
        let Some(callback) = callback else {
            return hresults::DPERR_INVALIDPARAM.0;
        };
        let name = b"Internet TCP/IP Connection For DirectPlay\0";
        let _ = callback(&guids::DPSPGUID_TCPIP, name.as_ptr(), 0, 0, context);
        HResult::S_OK.0
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectPlayEnumerateW(
    callback: Option<EnumCallbackW>,
    context: *mut c_void,
) -> u32 {
    catch_ffi(|| unsafe {
        let Some(callback) = callback else {
            return hresults::DPERR_INVALIDPARAM.0;
        };
        let name: Vec<u16> = "Internet TCP/IP Connection For DirectPlay"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let _ = callback(&guids::DPSPGUID_TCPIP, name.as_ptr(), 0, 0, context);
        HResult::S_OK.0
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectPlayEnumerate(
    callback: Option<EnumCallbackA>,
    context: *mut c_void,
) -> u32 {
    unsafe { DirectPlayEnumerateA(callback, context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectPlayLobbyCreateA(
    _guid: *const Guid,
    out: *mut c_void,
    unk: *mut c_void,
    _ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    catch_ffi(|| lobby_create_impl(_guid, out, unk))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectPlayLobbyCreateW(
    _guid: *const Guid,
    out: *mut c_void,
    unk: *mut c_void,
    _ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    catch_ffi(|| lobby_create_impl(_guid, out, unk))
}

/// Shared DirectPlayLobbyCreateA/W body (EV-035). Any provider GUID
/// (or NULL) is accepted, mirroring DirectPlayCreate; the returned
/// object is the same singleton lobby the class factory hands out for
/// the lobby CLSIDs. `out` is zeroed before anything can fail past
/// the null check (the old stub left caller memory untouched).
fn lobby_create_impl(_guid: *const Guid, out: *mut c_void, unk: *mut c_void) -> u32 {
    if out.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let out = out as *mut *mut c_void;
    unsafe { *out = std::ptr::null_mut() };
    // EV-042 (BUG-05): aggregation unsupported.
    if !unk.is_null() {
        return 0x8004_0110; // CLASS_E_NOAGGREGATION
    }
    com_runtime::lobby::lobby_addref_count();
    unsafe { *out = com_runtime::lobby::lobby_ptr() };
    HResult::S_OK.0
}

/// Oracle data export at ordinal 11 (EV-015).
#[unsafe(export_name = "gdwDPlaySPRefCount")]
pub static mut GDW_DPLAY_SP_REF_COUNT: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lobby_create_returns_singleton_lobby() {
        // EV-035 (NEW-01): was a DPERR_UNSUPPORTED stub that also left
        // *out untouched. Now returns the factory's lobby object.
        let mut out: *mut c_void = std::ptr::dangling_mut::<c_void>();
        let hr = unsafe {
            DirectPlayLobbyCreateA(
                std::ptr::null(),
                &mut out as *mut *mut c_void as *mut c_void,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(out, com_runtime::lobby::lobby_ptr());
        // W variant with a provider GUID is accepted too.
        let mut out2: *mut c_void = std::ptr::null_mut();
        let hr = unsafe {
            DirectPlayLobbyCreateW(
                &guids::DPSPGUID_TCPIP,
                &mut out2 as *mut *mut c_void as *mut c_void,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(out2, out);
    }

    #[test]
    fn create_rejects_aggregation_outer() {
        // EV-042 (BUG-05): DirectPlayCreate/LobbyCreate ignored
        // pUnkOuter; COM contract is CLASS_E_NOAGGREGATION.
        let outer = std::ptr::dangling_mut::<c_void>();
        let mut out: *mut c_void = std::ptr::null_mut();
        let hr = unsafe { DirectPlayCreate(std::ptr::null(), &mut out as *mut *mut c_void, outer) };
        assert_eq!(hr, 0x8004_0110);
        assert!(out.is_null());
        let hr = unsafe {
            DirectPlayLobbyCreateA(
                std::ptr::null(),
                &mut out as *mut *mut c_void as *mut c_void,
                outer,
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(hr, 0x8004_0110);
        assert!(out.is_null());
    }

    #[test]
    fn enumerate_null_callback_is_invalidparam() {
        // EV-043 (BUG-02): must return DPERR_INVALIDPARAM, not call
        // through NULL (the pre-fix fn-pointer type let rustc elide
        // the null check entirely).
        let hr = unsafe { DirectPlayEnumerateA(None, std::ptr::null_mut()) };
        assert_eq!(hr, hresults::DPERR_INVALIDPARAM.0);
        let hr = unsafe { DirectPlayEnumerateW(None, std::ptr::null_mut()) };
        assert_eq!(hr, hresults::DPERR_INVALIDPARAM.0);
        let hr = unsafe { DirectPlayEnumerate(None, std::ptr::null_mut()) };
        assert_eq!(hr, hresults::DPERR_INVALIDPARAM.0);
    }

    #[test]
    fn enumerate_with_callback_still_invokes() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static CALLS: AtomicU32 = AtomicU32::new(0);
        unsafe extern "system" fn cb(
            _g: *const Guid,
            _n: *const u8,
            _a: u32,
            _b: u32,
            _c: *mut c_void,
        ) -> i32 {
            CALLS.fetch_add(1, Ordering::SeqCst);
            1
        }
        let hr = unsafe { DirectPlayEnumerateA(Some(cb), std::ptr::null_mut()) };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn lobby_create_null_out_is_invalidarg() {
        let hr = unsafe {
            DirectPlayLobbyCreateA(
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(hr, HResult::E_INVALIDARG.0);
    }
}
