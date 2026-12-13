//! COM runtime for DPlayX Rust (Blueprint Phase 9 foundation, DOC-005 §2–3).
//!
//! Singleton DirectPlay object with QueryInterface/AddRef/Release,
//! class factory, size-probe contracts (slots 14/18/19), full local
//! session/player/group lifecycle, messaging, and a lobby object
//! with a real EnumAddress (slot 5). All 53 IDirectPlay4A slots are
//! implemented in DP_VTABLE (0 stub call sites; the generated
//! `vtable4a::stubs` module is dead code). Lobby slots 19+ remain
//! arity-correct E_NOTIMPL stubs pending oracle evidence (EV-051).

#![allow(unknown_lints, clippy::missing_safety_doc)] // FFI surface safety contracts are in DOC-005 §1; per-fn docs would duplicate the ICD

pub mod lobby;
pub mod session;
pub mod transport;
pub mod vtable4a;
pub mod vtable4w;

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{OnceLock, RwLock};

use dplay_types::{DpCaps, Guid, HResult, guids, hresults};
use win32_abi::{append_chunk, catch_ffi, read_u32, write_u32};

use vtable4a::DpVtbl4A;

pub const IID_IUNKNOWN: Guid = Guid::new(
    0x00000000,
    0x0000,
    0x0000,
    [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
);
pub const IID_ICLASSFACTORY: Guid = Guid::new(
    0x00000001,
    0x0000,
    0x0000,
    [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
);
pub const CLASS_E_NOAGGREGATION_RAW: u32 = 0x8004_0110;

/// The 8-IID QueryInterface whitelist observed in the oracle (EV-004).
pub fn qi_whitelisted(iid: &Guid) -> bool {
    [
        IID_IUNKNOWN,
        guids::IID_IDirectPlay,
        guids::IID_IDirectPlay2,
        guids::IID_IDirectPlay2A,
        guids::IID_IDirectPlay3,
        guids::IID_IDirectPlay3A,
        guids::IID_IDirectPlay4,
        guids::IID_IDirectPlay4A,
    ]
    .contains(iid)
}

/// Unicode IIDs served by the Unicode vtable (B-06): the
/// non-"A"-suffixed IDirectPlay2/3/4 interfaces.
pub fn qi_is_wide(iid: &Guid) -> bool {
    [
        guids::IID_IDirectPlay2,
        guids::IID_IDirectPlay3,
        guids::IID_IDirectPlay4,
    ]
    .contains(iid)
}

pub fn lobby_iid(iid: &Guid) -> bool {
    [
        guids::IID_IDirectPlayLobby,
        guids::IID_IDirectPlayLobbyA,
        guids::IID_IDirectPlayLobby2,
        guids::IID_IDirectPlayLobby2A,
        guids::IID_IDirectPlayLobby3,
        guids::IID_IDirectPlayLobby3A,
    ]
    .contains(iid)
}

// ---------------------------------------------------------------- object

pub struct DpObject {
    refcount: AtomicU32,
    provider: RwLock<Guid>,
    pub session: std::sync::Mutex<session::SessionInner>,
}

static OBJECT: OnceLock<DpObject> = OnceLock::new();

pub(crate) fn object() -> &'static DpObject {
    OBJECT.get_or_init(|| DpObject {
        refcount: AtomicU32::new(1),
        provider: RwLock::new(guids::DPSPGUID_MODEM),
        session: std::sync::Mutex::new(session::SessionInner::new()),
    })
}

pub(crate) fn increment_counter(counter: &AtomicU32) -> u32 {
    let mut current = counter.load(Ordering::SeqCst);
    loop {
        let next = current.saturating_add(1);
        match counter.compare_exchange_weak(current, next, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return next,
            Err(actual) => current = actual,
        }
    }
}

pub(crate) fn decrement_counter(counter: &AtomicU32, floor: u32) -> u32 {
    let mut current = counter.load(Ordering::SeqCst);
    loop {
        if current <= floor || current == u32::MAX {
            return current;
        }
        match counter.compare_exchange_weak(
            current,
            current - 1,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => return current - 1,
            Err(actual) => current = actual,
        }
    }
}

pub fn record_provider(guid: &Guid) {
    let mut w = object().provider.write().unwrap_or_else(|e| e.into_inner());
    *w = *guid;
}

pub fn recorded_provider() -> Guid {
    *object().provider.read().unwrap_or_else(|e| e.into_inner())
}

/// AddRef on the singleton DirectPlay object (B-12.1: every
/// creation path must hand out a counted reference).
pub fn addref_count() -> u32 {
    increment_counter(&object().refcount)
}

/// Release never frees and always returns 1 (MO-02): decrement toward
/// the clamp at 1, but the return value is constantly 1 (archive-observed
/// quirk the caps probe relies on).
fn release_count() -> u32 {
    decrement_counter(&object().refcount, 1);
    1
}

// ------------------------------------------------------------ address list

pub const ADDRESS_LIST_SIZE: usize = 105;
const MODEM_PAYLOAD: &[u8] = b"Direct Cable Connection\0\0";

/// Build the exact 105-byte DPADDRESS chunk list (EV-003, MO-01):
/// TotalSize(4) + ServiceProvider(16, echoed provider) + Modem(25, double-NUL).
pub fn build_address_list(provider: &Guid) -> Vec<u8> {
    let mut rest = Vec::new();
    append_chunk(
        &mut rest,
        &guids::DPAID_ServiceProvider,
        &provider_bytes(provider),
    );
    append_chunk(&mut rest, &guids::DPAID_Modem, MODEM_PAYLOAD);
    let total = (rest.len() + 24) as u32;
    let mut out = Vec::new();
    append_chunk(&mut out, &guids::DPAID_TotalSize, &total.to_le_bytes());
    out.extend_from_slice(&rest);
    debug_assert_eq!(out.len(), ADDRESS_LIST_SIZE);
    out
}

fn provider_bytes(g: &Guid) -> [u8; 16] {
    win32_abi::guid_bytes(g)
}

/// Fill DPCAPS with the oracle-observed initial values (EV-016):
/// dwSize=40, dwFlags=0, dwMaxBufferSize=-1, dwMaxQueueSize=0,
/// dwMaxPlayers=0x10000, dwHundredBaud=0, dwLatency=0,
/// dwMaxLocalPlayers=0x10000, dwHeaderLength=0, dwTimeout=0.
/// DPCAPS dwFlags bit: set while this endpoint hosts (EV-049,
/// shc-p2p-hd BUG-4 field report — a host that loses ISHOST after
/// StartSession is treated as a client by the game).
pub const DPCAPS_ISHOST: u32 = 0x0000_0002;

pub fn fill_caps(caps: &mut DpCaps, is_host: bool) {
    caps.dw_size = 40;
    caps.dw_flags = if is_host { DPCAPS_ISHOST } else { 0 };
    caps.dw_max_buffer_size = u32::MAX;
    caps.dw_max_queue_size = 0;
    caps.dw_max_players = 0x0001_0000;
    caps.dw_hundred_baud = 0;
    caps.dw_latency = 0;
    caps.dw_max_local_players = 0x0001_0000;
    caps.dw_header_length = 0;
    caps.dw_timeout = 0;
}

/// DllCanUnloadNow predicate (EV-047, BUG-06): the DLL may unload
/// only when no live references remain beyond the singleton floors
/// (refcount 1), no session is Hosting/Joined, and no transport
/// socket/listener exists. Previously hardcoded S_FALSE forever:
/// safe against premature unload, but CoFreeUnusedLibraries could
/// never release the DLL. Any doubt (poisoned lock) keeps S_FALSE.
pub fn can_unload_now() -> bool {
    if object().refcount.load(Ordering::SeqCst) > 1 {
        return false;
    }
    if lobby::lobby_refcount() > 1 {
        return false;
    }
    let factory = factory_obj();
    if factory.refcount.load(Ordering::SeqCst) > 1
        || factory.server_locks.load(Ordering::SeqCst) > 0
    {
        return false;
    }
    if transport::transport_active() {
        return false;
    }
    match object().session.lock() {
        Ok(g) => !matches!(
            g.state,
            session::SessionState::Hosting | session::SessionState::Joined
        ),
        Err(_) => false,
    }
}

// ------------------------------------------------------------ extern slots

pub unsafe extern "system" fn qi(
    _this: *mut c_void,
    iid: *const Guid,
    ppv: *mut *mut c_void,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { qi_impl(_this, iid, ppv) })
}

unsafe fn qi_impl(_this: *mut c_void, iid: *const Guid, ppv: *mut *mut c_void) -> u32 {
    if ppv.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if iid.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let iid_ref = unsafe { &*iid };
    // B-06: Unicode IIDs (and IUnknown, whose identity is the
    // create/base pointer) resolve to the Unicode object/header;
    // ANSI IIDs to the ANSI object. Microsoft's create pointer is
    // NOT the IID4A pointer (EV-053), so the headers differ.
    if qi_is_wide(iid_ref) || *iid_ref == IID_IUNKNOWN {
        addref_count();
        unsafe { *ppv = com_object_ptr_w() };
        HResult::S_OK.0
    } else if qi_whitelisted(iid_ref) {
        addref_count();
        unsafe { *ppv = com_object_ptr() };
        HResult::S_OK.0
    } else {
        hresults::DPERR_NOINTERFACE.0
    }
}

pub unsafe extern "system" fn addref(_this: *mut c_void) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { addref_impl(_this) })
}

unsafe fn addref_impl(_this: *mut c_void) -> u32 {
    addref_count()
}

pub unsafe extern "system" fn release(_this: *mut c_void) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { release_impl(_this) })
}

unsafe fn release_impl(_this: *mut c_void) -> u32 {
    release_count()
}

/// Slot 14 GetCaps (DOC-005 §3.1): size-probe through dwFlags-as-pointer
/// when caps is null (archive-observed quirk, INFERRED vs oracle).
pub unsafe extern "system" fn get_caps(_this: *mut c_void, caps: *mut DpCaps, flags: u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_caps_impl(_this, caps, flags) })
}

unsafe fn get_caps_impl(_this: *mut c_void, caps: *mut DpCaps, flags: u32) -> u32 {
    if caps.is_null() {
        // Oracle ABI (EV-016 probe + winetest slot14): the second
        // argument is a size-out pointer — probe callers pass its
        // address and expect 40 written there with
        // DPERR_BUFFERTOOSMALL. (shc-p2p-hd v1.0.7 field report:
        // the retail game's caps probe passes a stack address here
        // and crashes if the size is NOT written.)
        // B-13: only treat dwFlags as that pointer when it looks
        // like one (aligned, beyond the first page): legal flag
        // values (0, DPGETCAPS_GUARANTEED=1) must never be written
        // through — address 1 would fault (catch_ffi cannot
        // contain an SEH/access violation).
        if flags > 0xFFFF && flags.is_multiple_of(4) {
            unsafe { write_u32(flags as *mut u32, 40) };
            return hresults::DPERR_BUFFERTOOSMALL.0;
        }
        return hresults::DPERR_INVALIDPARAMS.0;
    }
    let target = unsafe { &mut *caps };
    fill_caps(target, session::is_hosting());
    HResult::S_OK.0
}

/// Slot 18 GetPlayerAddress: DPADDRESS chunk list, never DPCAPS (EV-003).
pub unsafe extern "system" fn get_player_address(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_player_address_impl(_this, id, data, size) })
}

unsafe fn get_player_address_impl(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    let Some(have) = (unsafe { read_u32(size) }) else {
        return HResult::E_INVALIDARG.0;
    };
    // EV-053 (oracle differential, TEST-002): the Microsoft runtime
    // returns DPERR_INVALIDPLAYER for a nonexistent player id
    // (observed id=0 pre-Open, hr=0x88770096) instead of the
    // catalogue address blob. Existence precedes the size probe.
    if !session::player_exists(id) {
        return hresults::DPERR_INVALIDPLAYER.0;
    }
    if data.is_null() || (have as usize) < ADDRESS_LIST_SIZE {
        unsafe { write_u32(size, ADDRESS_LIST_SIZE as u32) };
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    let bytes = build_address_list(&recorded_provider());
    let dst = data as *mut u8;
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len()) };
    unsafe { write_u32(size, bytes.len() as u32) };
    HResult::S_OK.0
}

/// Slot 19 GetPlayerCaps: oracle requires preset dwSize==40 and flags
/// with only bit0 permitted, else E_INVALIDARG (EV-016).
pub unsafe extern "system" fn get_player_caps(
    _this: *mut c_void,
    id: u32,
    caps: *mut DpCaps,
    flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_player_caps_impl(_this, id, caps, flags) })
}

unsafe fn get_player_caps_impl(_this: *mut c_void, id: u32, caps: *mut DpCaps, flags: u32) -> u32 {
    // EV-054 (oracle differential, run 48984512217): through the
    // IID4A pointer games actually use, Microsoft returns
    // DPERR_INVALIDPLAYER (0x88770096) for nonexistent ids, both
    // pre-Open and with a bad dwSize — existence precedes size
    // validation. (The base create pointer returned 0x88770005
    // pre-Open; EV-053 matched that. The 4A-pointer value wins.)
    if !session::player_exists(id) {
        return hresults::DPERR_INVALIDPLAYER.0;
    }
    if caps.is_null() || (flags & !1) != 0 {
        return HResult::E_INVALIDARG.0;
    }
    let preset = unsafe { std::ptr::read_unaligned(caps as *const u32) };
    if preset != 40 {
        return HResult::E_INVALIDARG.0;
    }
    let target = unsafe { &mut *caps };
    fill_caps(target, session::is_hosting());
    HResult::S_OK.0
}

// ----------------------------------------------------------------- vtable

pub static DP_VTABLE: DpVtbl4A = DpVtbl4A {
    slot_0_query_interface: qi,
    slot_1_add_ref: addref,
    slot_2_release: release,
    slot_3_add_player_to_group: session::add_player_to_group,
    slot_4_close: session::close,
    slot_5_create_group: session::create_group,
    slot_6_create_player: session::create_player,
    slot_7_delete_player_from_group: session::delete_player_from_group,
    slot_8_destroy_group: session::destroy_group,
    slot_9_destroy_player: session::destroy_player,
    slot_10_enum_group_players: session::enum_group_players,
    slot_11_enum_groups: session::enum_groups,
    slot_12_enum_players: session::enum_players,
    slot_13_enum_sessions: session::enum_sessions,
    slot_14_get_caps: get_caps,
    slot_15_get_group_data: session::get_group_data,
    slot_16_get_group_name: session::get_group_name,
    slot_17_get_message_count: session::get_message_count,
    slot_18_get_player_address: get_player_address,
    slot_19_get_player_caps: get_player_caps,
    slot_20_get_player_data: session::get_player_data,
    slot_21_get_player_name: session::get_player_name,
    slot_22_get_session_desc: session::get_session_desc,
    slot_23_initialize: session::initialize,
    slot_24_open: session::open,
    slot_25_receive: session::receive,
    slot_26_send: session::send,
    slot_27_set_group_data: session::set_group_data,
    slot_28_set_group_name: session::set_group_name,
    slot_29_set_player_data: session::set_player_data,
    slot_30_set_player_name: session::set_player_name,
    slot_31_set_session_desc: session::set_session_desc,
    slot_32_add_group_to_group: session::add_group_to_group,
    slot_33_create_group_in_group: session::create_group_in_group,
    slot_34_delete_group_from_group: session::delete_group_from_group,
    slot_35_enum_connections: session::enum_connections,
    slot_36_enum_groups_in_group: session::enum_groups_in_group,
    slot_37_get_group_connection_settings: session::get_group_connection_settings,
    slot_38_initialize_connection: session::initialize_connection,
    slot_39_secure_open: session::secure_open,
    slot_40_send_chat_message: session::send_chat_message,
    slot_41_set_group_connection_settings: session::set_group_connection_settings,
    slot_42_start_session: session::start_session,
    slot_43_get_group_flags: session::get_group_flags,
    slot_44_get_group_parent: session::get_group_parent,
    slot_45_get_player_account: session::get_player_account,
    slot_46_get_player_flags: session::get_player_flags,
    slot_47_get_group_owner: session::get_group_owner,
    slot_48_set_group_owner: session::set_group_owner,
    slot_49_send_ex: session::send_ex,
    slot_50_get_message_queue: session::get_message_queue,
    slot_51_cancel_message: session::cancel_message,
    slot_52_cancel_priority: session::cancel_priority,
};

/// Object layout: first word is the vtable pointer (COM ABI).
/// DpObject's first field is `refcount`, so `object_ptr` points at the
/// object itself; callers must go through `object_vtable()` — the DLL
/// layer returns `object_ptr()` and the first slot word is arranged by
/// `DpObject` being represented with its vtable via `object_table()`:
/// we instead expose the object as its own first word by storing the
/// vtable pointer in a dedicated wrapper below.
#[repr(C)]
pub struct DpObjectHeader {
    vtable: *const DpVtbl4A,
    inner: *const DpObject,
}

// SAFETY: fields are immutable after OnceLock initialization and point to
// statics; the header is only published once via OnceLock.
unsafe impl Send for DpObjectHeader {}
unsafe impl Sync for DpObjectHeader {}

static OBJECT_HEADER: OnceLock<DpObjectHeader> = OnceLock::new();

pub fn com_object_ptr() -> *mut c_void {
    let h = OBJECT_HEADER.get_or_init(|| DpObjectHeader {
        vtable: &DP_VTABLE,
        inner: object(),
    });
    h as *const DpObjectHeader as *mut c_void
}

static OBJECT_HEADER_W: OnceLock<DpObjectHeader> = OnceLock::new();

/// Unicode object pointer (B-06): separate header with the
/// Unicode vtable. This is the DirectPlayCreate/base identity —
/// QI(IID_IDirectPlay4) returns it (EV-053 oracle identity),
/// QI(IID_IDirectPlay4A) returns the ANSI header instead.
pub fn com_object_ptr_w() -> *mut c_void {
    let h = OBJECT_HEADER_W.get_or_init(|| DpObjectHeader {
        vtable: &vtable4w::DP_VTABLE_W,
        inner: object(),
    });
    h as *const DpObjectHeader as *mut c_void
}

// ---------------------------------------------------------------- factory

#[repr(C)]
pub struct FactoryVtbl {
    pub query_interface:
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> u32,
    pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub lock_server: unsafe extern "system" fn(*mut c_void, i32) -> u32,
    pub create_instance:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *const Guid, *mut *mut c_void) -> u32,
}

pub struct FactoryObject {
    refcount: AtomicU32,
    server_locks: AtomicU32,
}

static FACTORY: OnceLock<FactoryObject> = OnceLock::new();

fn factory_obj() -> &'static FactoryObject {
    FACTORY.get_or_init(|| FactoryObject {
        refcount: AtomicU32::new(1),
        server_locks: AtomicU32::new(0),
    })
}

pub unsafe extern "system" fn factory_qi(
    _this: *mut c_void,
    iid: *const Guid,
    ppv: *mut *mut c_void,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { factory_qi_impl(_this, iid, ppv) })
}

unsafe fn factory_qi_impl(_this: *mut c_void, iid: *const Guid, ppv: *mut *mut c_void) -> u32 {
    if ppv.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if iid.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let iid_ref = unsafe { &*iid };
    if *iid_ref == IID_IUNKNOWN || *iid_ref == IID_ICLASSFACTORY {
        increment_counter(&factory_obj().refcount);
        unsafe { *ppv = factory_ptr() };
        HResult::S_OK.0
    } else {
        hresults::DPERR_NOINTERFACE.0
    }
}

pub unsafe extern "system" fn factory_addref(_this: *mut c_void) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { factory_addref_impl(_this) })
}

unsafe fn factory_addref_impl(_this: *mut c_void) -> u32 {
    increment_counter(&factory_obj().refcount)
}

pub unsafe extern "system" fn factory_release(_this: *mut c_void) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { factory_release_impl(_this) })
}

unsafe fn factory_release_impl(_this: *mut c_void) -> u32 {
    decrement_counter(&factory_obj().refcount, 1)
}

pub unsafe extern "system" fn factory_lock_server(_this: *mut c_void, _lock: i32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { factory_lock_server_impl(_this, _lock) })
}

unsafe fn factory_lock_server_impl(_this: *mut c_void, lock: i32) -> u32 {
    let locks = &factory_obj().server_locks;
    if lock != 0 {
        increment_counter(locks);
    } else {
        decrement_counter(locks, 0);
    }
    HResult::S_OK.0
}

pub unsafe extern "system" fn factory_create_instance(
    _this: *mut c_void,
    outer: *mut c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { factory_create_instance_impl(_this, outer, iid, out) })
}

unsafe fn factory_create_instance_impl(
    _this: *mut c_void,
    outer: *mut c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> u32 {
    if out.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    unsafe { *out = std::ptr::null_mut() };
    if !outer.is_null() {
        return CLASS_E_NOAGGREGATION_RAW;
    }
    if iid.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let iid_ref = unsafe { &*iid };
    // B-06: Unicode IIDs instantiate the Unicode object.
    if qi_is_wide(iid_ref) {
        addref_count();
        unsafe { *out = com_object_ptr_w() };
        HResult::S_OK.0
    } else if qi_whitelisted(iid_ref) {
        addref_count();
        unsafe { *out = com_object_ptr() };
        HResult::S_OK.0
    } else if lobby_iid(iid_ref) {
        lobby::lobby_addref_count();
        unsafe { *out = lobby::lobby_ptr() };
        HResult::S_OK.0
    } else {
        hresults::DPERR_NOINTERFACE.0
    }
}

pub static FACTORY_VTABLE: FactoryVtbl = FactoryVtbl {
    query_interface: factory_qi,
    add_ref: factory_addref,
    release: factory_release,
    lock_server: factory_lock_server,
    create_instance: factory_create_instance,
};

#[repr(C)]
struct FactoryHeader {
    vtable: *const FactoryVtbl,
    inner: *const FactoryObject,
}

// SAFETY: same OnceLock-published immutable pattern as DpObjectHeader.
unsafe impl Send for FactoryHeader {}
unsafe impl Sync for FactoryHeader {}

static FACTORY_HEADER: OnceLock<FactoryHeader> = OnceLock::new();

pub fn factory_ptr() -> *mut c_void {
    let h = FACTORY_HEADER.get_or_init(|| FactoryHeader {
        vtable: &FACTORY_VTABLE,
        inner: factory_obj(),
    });
    h as *const FactoryHeader as *mut c_void
}

/// DllGetClassObject logic (DOC-005 §2.3): validate CLSID, then IID.
/// B-27: IID_IUnknown is a legal class-object query (COM convention).
pub fn get_class_object(clsid: &Guid, iid: &Guid) -> Result<*mut c_void, u32> {
    let valid = *clsid == guids::CLSID_DirectPlay || *clsid == guids::CLSID_DirectPlayLobby;
    if !valid {
        return Err(0x8004_0111); // CLASS_E_CLASSNOTAVAILABLE
    }
    if *iid == IID_ICLASSFACTORY || *iid == IID_IUNKNOWN {
        increment_counter(&factory_obj().refcount);
        Ok(factory_ptr())
    } else {
        Err(hresults::DPERR_NOINTERFACE.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_shape() {
        assert!(qi_whitelisted(&guids::IID_IDirectPlay4));
        assert!(qi_whitelisted(&guids::IID_IDirectPlay4A));
        assert!(!qi_whitelisted(&guids::IID_IDirectPlayLobby3));
        assert!(lobby_iid(&guids::IID_IDirectPlayLobby3));
    }

    #[test]
    fn qi_routes_unicode_and_ansi_to_distinct_headers() {
        // B-06: IID4 -> Unicode header (the create identity),
        // IID4A -> ANSI header, IUnknown -> Unicode header.
        let mut out: *mut c_void = std::ptr::null_mut();
        let hr = unsafe {
            qi_impl(
                std::ptr::null_mut(),
                &guids::IID_IDirectPlay4 as *const Guid,
                &mut out,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(out, com_object_ptr_w());
        let hr = unsafe {
            qi_impl(
                std::ptr::null_mut(),
                &guids::IID_IDirectPlay4A as *const Guid,
                &mut out,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(out, com_object_ptr());
        assert_ne!(com_object_ptr(), com_object_ptr_w());
        let hr = unsafe { qi_impl(std::ptr::null_mut(), &IID_IUNKNOWN as *const Guid, &mut out) };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(out, com_object_ptr_w());
    }

    #[test]
    fn address_list_is_exactly_105_with_expected_chunks() {
        let bytes = build_address_list(&guids::DPSPGUID_MODEM);
        assert_eq!(bytes.len(), 105);
        // chunk 0 at 0: DPAID_TotalSize, payload = 105
        assert_eq!(&bytes[16..20], &4u32.to_le_bytes());
        assert_eq!(&bytes[20..24], &105u32.to_le_bytes());
        // chunk 1 at 24: DPAID_ServiceProvider (guid d1 0x07d916c0 LE first byte c0)
        assert_eq!(bytes[24], 0xc0);
        assert_eq!(&bytes[40..44], &16u32.to_le_bytes());
        // chunk 2 at 60: DPAID_Modem, 25-byte double-NUL payload ends the buffer
        assert_eq!(&bytes[76..80], &25u32.to_le_bytes());
        assert_eq!(&bytes[80..103], b"Direct Cable Connection");
        assert_eq!(&bytes[103..105], &[0, 0]);
    }

    #[test]
    fn caps_fill_matches_oracle_values() {
        let mut caps = DpCaps {
            dw_size: 0,
            dw_flags: 9,
            dw_max_buffer_size: 9,
            dw_max_queue_size: 9,
            dw_max_players: 9,
            dw_hundred_baud: 9,
            dw_latency: 9,
            dw_max_local_players: 9,
            dw_header_length: 9,
            dw_timeout: 9,
        };
        fill_caps(&mut caps, false);
        assert_eq!(caps.dw_size, 40);
        assert_eq!(caps.dw_max_buffer_size, u32::MAX);
        assert_eq!(caps.dw_max_players, 0x0001_0000);
        assert_eq!(caps.dw_max_local_players, 0x0001_0000);
        assert_eq!(caps.dw_flags, 0);
    }

    #[test]
    fn com_reference_increments_do_not_wrap() {
        let counter = AtomicU32::new(u32::MAX - 1);
        assert_eq!(increment_counter(&counter), u32::MAX);
        assert_eq!(increment_counter(&counter), u32::MAX);
        assert_eq!(counter.load(Ordering::SeqCst), u32::MAX);
        assert_eq!(decrement_counter(&counter, 1), u32::MAX);
    }

    #[test]
    fn factory_references_and_server_locks_are_tracked() {
        let factory = factory_obj();
        let initial_refs = factory.refcount.load(Ordering::SeqCst);
        let initial_locks = factory.server_locks.load(Ordering::SeqCst);

        assert_eq!(
            unsafe { factory_addref_impl(std::ptr::null_mut()) },
            initial_refs.saturating_add(1)
        );
        assert_eq!(
            factory.refcount.load(Ordering::SeqCst),
            initial_refs.saturating_add(1)
        );
        assert!(!can_unload_now());
        assert_eq!(
            unsafe { factory_release_impl(std::ptr::null_mut()) },
            initial_refs
        );
        assert_eq!(factory.refcount.load(Ordering::SeqCst), initial_refs);

        assert_eq!(
            unsafe { factory_lock_server_impl(std::ptr::null_mut(), 1) },
            HResult::S_OK.0
        );
        assert_eq!(
            factory.server_locks.load(Ordering::SeqCst),
            initial_locks + 1
        );
        assert!(!can_unload_now());
        assert_eq!(
            unsafe { factory_lock_server_impl(std::ptr::null_mut(), 0) },
            HResult::S_OK.0
        );
        assert_eq!(factory.server_locks.load(Ordering::SeqCst), initial_locks);
        assert_eq!(
            unsafe { factory_lock_server_impl(std::ptr::null_mut(), 0) },
            HResult::S_OK.0
        );
        assert_eq!(factory.server_locks.load(Ordering::SeqCst), initial_locks);
    }
}
