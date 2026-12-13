use std::ffi::CString;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

unsafe extern "system" {
    fn LoadLibraryA(name: *const u8) -> *mut u8;
    fn GetProcAddress(module: *mut u8, name: *const u8) -> *mut u8;
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct G {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}
const fn g(d1: u32, d2: u16, d3: u16, b: [u8; 8]) -> G {
    G { d1, d2, d3, d4: b }
}
const MODEM: G = g(0x44eaa760, 0xcb68, 0x11cf, [0x9c, 0x4e, 0x00, 0xa0, 0xc9, 0x05, 0x42, 0x5e]);
const TCPIP: G = g(0x36e95ee0, 0x8577, 0x11cf, [0x96, 0x0c, 0x00, 0x80, 0xc7, 0x53, 0x4e, 0x82]);
const IID4: G = g(0x0ab1c530, 0x4745, 0x11d1, [0xa7, 0xa1, 0x00, 0x00, 0xf8, 0x03, 0xab, 0xfc]);
const IID4A: G = g(0x0ab1c531, 0x4745, 0x11d1, [0xa7, 0xa1, 0x00, 0x00, 0xf8, 0x03, 0xab, 0xfc]);
const CLSID_DP: G = g(0xd1eb6d20, 0x8923, 0x11d0, [0x9d, 0x97, 0x00, 0xa0, 0xc9, 0x0a, 0x43, 0xcb]);
const IID_FACTORY: G = g(0x00000001, 0x0000, 0x0000, [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const BOGUS: G = g(0xeeeeeeee, 0xeeee, 0xeeee, [0xee; 8]);

type CreateFn = unsafe extern "system" fn(*const G, *mut *mut u8, *mut u8) -> u32;
type GetClassFn = unsafe extern "system" fn(*const G, *const G, *mut *mut u8) -> u32;
type QiFn = unsafe extern "system" fn(*mut u8, *const G, *mut *mut u8) -> u32;
type Slot18Fn = unsafe extern "system" fn(*mut u8, u32, *mut u8, *mut u32) -> u32;
type Slot19Fn = unsafe extern "system" fn(*mut u8, u32, *mut u32, u32) -> u32;
type Slot14Fn = unsafe extern "system" fn(*mut u8, *mut u32, u32) -> u32;
type SimpleFn = unsafe extern "system" fn(*mut u8) -> u32;
type CreateInstFn =
    unsafe extern "system" fn(*mut u8, *mut u8, *const G, *mut *mut u8) -> u32;

static FAILS: AtomicU32 = AtomicU32::new(0);
fn check(name: &str, ok: bool) {
    println!("CHECK {name} {}", if ok { "PASS" } else { "FAIL" });
    if !ok {
        FAILS.fetch_add(1, Ordering::SeqCst);
    }
}
unsafe fn slot<T>(obj: *mut u8, idx: usize) -> T {
    let vt = unsafe { *(obj as *const *const usize) };
    let addr = unsafe { *vt.add(idx) };
    unsafe { std::mem::transmute_copy(&addr) }
}

static ENUM_COUNT: AtomicU32 = AtomicU32::new(0);
static ENUM_LAST_ID: AtomicU32 = AtomicU32::new(0);
static ENUM_LAST_TYPE: AtomicU32 = AtomicU32::new(999);
static ENUM_LAST_FLAGS: AtomicU32 = AtomicU32::new(999);
static CONN_COUNT: AtomicU32 = AtomicU32::new(0);
static CONN_FIRST_D1: AtomicU32 = AtomicU32::new(0);
static CONN_LAST_SIZE: AtomicU32 = AtomicU32::new(0);
static ADDR_COUNT: AtomicU32 = AtomicU32::new(0);
// B-29: last EnumConnections blob, kept verbatim for the
// InitializeConnection round-trip below (previously a synthetic
// dwSize-prefixed buffer hid the DPADDRESS chunk-list rejection).
static CONN_BLOB: Mutex<Vec<u8>> = Mutex::new(Vec::new());

unsafe extern "system" fn enum_players_cb(id: u32, t: u32, _n: *const u8, f: u32, _c: *mut u8) -> i32 {
    ENUM_COUNT.fetch_add(1, Ordering::SeqCst);
    ENUM_LAST_ID.store(id, Ordering::SeqCst);
    // B-29: record dwPlayerType/dwFlags (players must report
    // DPPLAYERTYPE_PLAYER=1, local players DPENUMPLAYERS_LOCAL=8).
    ENUM_LAST_TYPE.store(t, Ordering::SeqCst);
    ENUM_LAST_FLAGS.store(f, Ordering::SeqCst);
    1
}
unsafe extern "system" fn enum_conn_cb(g: *const G, blob: *const u8, size: u32, _n: *const u8, _f: u32, _c: *mut u8) -> i32 {
    let n = CONN_COUNT.fetch_add(1, Ordering::SeqCst);
    if n == 0 {
        CONN_FIRST_D1.store(unsafe { (*g).d1 }, Ordering::SeqCst);
    }
    CONN_LAST_SIZE.store(size, Ordering::SeqCst);
    if !blob.is_null() && size > 0 {
        if let Ok(mut slot) = CONN_BLOB.lock() {
            *slot = unsafe { std::slice::from_raw_parts(blob, size as usize) }.to_vec();
        }
    }
    1
}
unsafe extern "system" fn enum_addr_cb(_g: *const G, _s: u32, _d: *const u8, _c: *mut u8) -> i32 {
    ADDR_COUNT.fetch_add(1, Ordering::SeqCst);
    1
}

static SESSION_COUNT: AtomicU32 = AtomicU32::new(0);
static SESSION_FIRST_SIZE: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn enum_sessions_cb(desc: *const u8, _to: *mut u32, _f: u32, _c: *mut u8) -> i32 {
    // B-11: the final DPESC_TIMEDOUT callback passes a NULL desc;
    // that is the enumeration terminator, not another session
    // (and must never be dereferenced).
    if desc.is_null() {
        return 1;
    }
    let n = SESSION_COUNT.fetch_add(1, Ordering::SeqCst);
    if n == 0 {
        SESSION_FIRST_SIZE.store(unsafe { *(desc as *const u32) }, Ordering::SeqCst);
    }
    1
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let winpath = arg.replace('/', "\\");
    let c = CString::new(winpath).unwrap();
    unsafe {
        let dll = LoadLibraryA(c.as_ptr() as *const u8);
        check("LoadLibrary", !dll.is_null());
        if dll.is_null() {
            std::process::exit(1);
        }
        let create: CreateFn = std::mem::transmute(GetProcAddress(dll, b"DirectPlayCreate\0".as_ptr()));
        let getclass: GetClassFn =
            std::mem::transmute(GetProcAddress(dll, b"DllGetClassObject\0".as_ptr()));

        // EV-053: real applications CoInitialize before COM use;
        // the Microsoft factory path fails without it
        // (0x800401f0 on the oracle runner) and Open can crash.
        unsafe {
            let ole = LoadLibraryA(b"ole32.dll\0".as_ptr());
            if !ole.is_null() {
                let coinit: unsafe extern "system" fn(*mut u8) -> u32 = std::mem::transmute(
                    GetProcAddress(ole, b"CoInitialize\0".as_ptr()),
                );
                let _ = coinit(std::ptr::null_mut());
            }
        }
        let mut obj: *mut u8 = std::ptr::null_mut();
        // Provider select (EV-052): argv[2]=="tcpip" uses the TCP/IP
        // SP GUID (oracle machines may lack a MODEM SP:
        // DPERR_UNAVAILABLE at DirectPlayCreate, observed on the
        // self-hosted oracle runner). Default MODEM (historical).
        let provider = if std::env::args().nth(2).as_deref() == Some("tcpip") {
            TCPIP
        } else {
            MODEM
        };
        let hr = create(&provider, &mut obj, std::ptr::null_mut());
        // Provider GUID in the label (EV-035, F8): MODEM and TCPIP
        // variant logs must be distinguishable.
        let create_ok = hr == 0 && !obj.is_null();
        check(
            &format!(
                "DirectPlayCreate provider={:#010x} hr={hr:#010x}",
                provider.d1
            ),
            create_ok,
        );
        // EV-035 (NEW-03/F7): never dereference a null object through
        // the vtable slot helper — report and exit cleanly instead
        // (oracle/Wine-builtin differential runs faulted here).
        if !create_ok {
            println!("FAILS={}", FAILS.load(Ordering::SeqCst));
            std::process::exit(1);
        }

        let qi: QiFn = slot(obj, 0);
        let mut out: *mut u8 = std::ptr::null_mut();
        let hr = qi(obj, &IID4, &mut out);
        check(&format!("QI(IID_IDirectPlay4) hr={hr:#x} identity"), hr == 0 && out == obj);
        let hr = qi(obj, &IID4A, &mut out);
        // B-06/EV-053: the IID4A pointer is a DIFFERENT header
        // object from the create/IID4 pointer (oracle-observed);
        // identity is only required for IID4 above.
        check(&format!("QI(IID_IDirectPlay4A) hr={hr:#x} distinct"), hr == 0 && !out.is_null() && out != obj);
        out = obj;
        let hr = qi(obj, &BOGUS, &mut out);
        check(&format!("QI(bogus) hr={hr:#010x} null"), hr == 0x80004002 && out.is_null());
        // EV-053: the Microsoft runtime's DirectPlayCreate object is
        // NOT the IID4A pointer (QI returns a different pointer,
        // observed on the oracle runner) and calling Open through
        // the create pointer crashes there. Switch to the QI'd
        // IID4A pointer for all remaining slots.
        let create_ptr = obj;
        let mut obj4a: *mut u8 = std::ptr::null_mut();
        let hr = qi(obj, &IID4A, &mut obj4a);
        if hr == 0 && !obj4a.is_null() {
            obj = obj4a;
        }

        let s18: Slot18Fn = slot(obj, 18);
        let mut size: u32 = 0;
        // EV-053 (oracle differential): GetPlayerAddress for a
        // nonexistent player (id 0, pre-Open) is DPERR_INVALIDPLAYER
        // on the Microsoft runtime, not a buffer probe. The
        // success-path checks run after CreatePlayer below.
        let hr = s18(obj, 0, std::ptr::null_mut(), &mut size);
        check(&format!("slot18 preopen badid hr={hr:#010x}"), hr == 0x88770096);

        let s19: Slot19Fn = slot(obj, 19);
        let mut caps = [0u32; 10];
        caps[0] = 40;
        // EV-054 (oracle differential): GetPlayerCaps for a
        // nonexistent player through the IID4A pointer returns
        // DPERR_INVALIDPLAYER on the Microsoft runtime (existence
        // precedes dwSize validation).
        let hr = s19(obj, 1, caps.as_mut_ptr(), 0);
        check(&format!("slot19 preopen hr={hr:#010x}"), hr == 0x88770096);

        let s14: Slot14Fn = slot(obj, 14);
        let mut sz: u32 = 0;
        let hr = s14(obj, std::ptr::null_mut(), &mut sz as *mut u32 as u32);
        check(&format!("slot14 probe hr={hr:#010x} size={sz}"), hr == 0x8877001e && sz == 40);

        let addref: SimpleFn = slot(obj, 1);
        let release: SimpleFn = slot(obj, 2);
        let ar = addref(obj);
        let rel = release(obj);
        check(&format!("AddRef={ar} Release={rel}"), ar >= 2 && rel == 1);

        let mut fac: *mut u8 = std::ptr::null_mut();
        let hr = getclass(&BOGUS, &IID_FACTORY, &mut fac);
        check(&format!("GetClassObject(bogus) hr={hr:#010x}"), hr == 0x80040111 && fac.is_null());
        let hr = getclass(&CLSID_DP, &IID_FACTORY, &mut fac);
        check(&format!("GetClassObject(CLSID_DP) hr={hr:#x}"), hr == 0 && !fac.is_null());
        let ci: CreateInstFn = slot(fac, 4);
        let mut created: *mut u8 = std::ptr::null_mut();
        let hr = ci(fac, std::ptr::null_mut(), &IID4, &mut created);
        check(&format!("Factory.CreateInstance(IID4) hr={hr:#x} identity"), hr == 0 && created == create_ptr);

        // ---- Phase 10 slice 1: session/player lifecycle + lobby ----
        type OpenFn = unsafe extern "system" fn(*mut u8, *mut u8, u32) -> u32;
        type CreatePlayerFn =
            unsafe extern "system" fn(*mut u8, *mut u32, *mut u8, *mut u8, *mut u8, u32, u32) -> u32;
        type DestroyPlayerFn = unsafe extern "system" fn(*mut u8, u32) -> u32;
        type EnumPlayersFn =
            unsafe extern "system" fn(*mut u8, *const G, *mut u8, *mut u8, u32) -> u32;
        type GetPlayerNameFn = unsafe extern "system" fn(*mut u8, u32, *mut u8, *mut u32) -> u32;
        type EnumConnFn =
            unsafe extern "system" fn(*mut u8, *const G, *mut u8, *mut u8, u32) -> u32;
        type CloseFn = unsafe extern "system" fn(*mut u8) -> u32;
        let sess_name = b"TestSession\0";
        let mut desc = [0u32; 20];
        desc[0] = 80;
        // EV-053: nonzero instance/application GUIDs (zero GUIDs
        // crash Microsoft's Open on the oracle runner; games always
        // set an application GUID).
        desc[2] = 0x1111_1111;
        desc[3] = 0x2222_3333;
        desc[4] = 0x4444_5555;
        desc[5] = 0x6666_7777;
        desc[6] = 0x8888_8888;
        desc[7] = 0x9999_aaaa;
        desc[8] = 0xbbbb_cccc;
        desc[9] = 0xdddd_eeee;
        desc[10] = 8;
        desc[12] = sess_name.as_ptr() as u32;
        let open_fn: OpenFn = slot(obj, 24);
        let hr = open_fn(obj, desc.as_mut_ptr() as *mut u8, 2);
        check(&format!("slot24 Open(CREATE) hr={hr:#x}"), hr == 0);
        let cp: CreatePlayerFn = slot(obj, 6);
        let mkname = |n: &'static [u8]| -> [usize; 4] {
            let p = n.as_ptr() as usize;
            [16, 0, p, p]
        };
        let mut pid1: u32 = 0;
        let mut nm1 = mkname(b"Tester\0");
        let hr = cp(obj, &mut pid1, nm1.as_mut_ptr() as *mut u8, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0);
        check(&format!("slot6 CreatePlayer hr={hr:#x} id={pid1}"), hr == 0 && pid1 == 1);
        let mut pid2: u32 = 0;
        let mut nm2 = mkname(b"Second\0");
        let hr = cp(obj, &mut pid2, nm2.as_mut_ptr() as *mut u8, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0);
        check(&format!("slot6 CreatePlayer2 hr={hr:#x} id={pid2}"), hr == 0 && pid2 == 2);
        // EV-053: success-path slot18/19 probes with a real player id
        // (oracle differential, TEST-002 — oracle values recorded raw
        // in the CHECK lines; ours must match its own expectations).
        let mut buf = vec![0u8; 128];
        size = 0;
        let hr = s18(obj, pid1, std::ptr::null_mut(), &mut size);
        check(&format!("slot18 probe hr={hr:#010x} size={size}"), hr == 0x8877001e && size == 105);
        size = 128;
        let hr = s18(obj, pid1, buf.as_mut_ptr(), &mut size);
        check(&format!("slot18 fetch hr={hr:#x} size={size}"), hr == 0 && size == 105);
        let total = u32::from_le_bytes(buf[20..24].try_into().unwrap());
        let sp_d1 = u32::from_le_bytes(buf[24..28].try_into().unwrap());
        let modem_d1 = u32::from_le_bytes(buf[60..64].try_into().unwrap());
        let modem_len = u32::from_le_bytes(buf[76..80].try_into().unwrap());
        check(&format!("chunks total={total} sp={sp_d1:#x} modem={modem_d1:#x} mlen={modem_len}"),
            total == 105 && sp_d1 == 0x07d916c0 && modem_d1 == 0xf6dcc200 && modem_len == 25);
        check("modem payload double-NUL", &buf[80..103] == b"Direct Cable Connection" && buf[103] == 0 && buf[104] == 0);
        let hr = s19(obj, pid1, caps.as_mut_ptr(), 0);
        check(&format!("slot19 caps hr={hr:#x} size={} maxbuf={:#x} maxplayers={:#x}",
            caps[0], caps[2], caps[4]), hr == 0 && caps[0] == 40 && caps[2] == u32::MAX && caps[4] == 0x10000);
        let mut caps2 = [0u32; 10];
        caps2[0] = 39;
        let hr = s19(obj, pid1, caps2.as_mut_ptr(), 0);
        check(&format!("slot19 badsize hr={hr:#010x}"), hr == 0x80070057);
        let hr = s19(obj, 999, caps.as_mut_ptr(), 0);
        check(&format!("slot19 badid hr={hr:#010x}"), hr == 0x88770096);
        let gpn: GetPlayerNameFn = slot(obj, 21);
        let mut nsize: u32 = 0;
        let hr = gpn(obj, pid1, std::ptr::null_mut(), &mut nsize);
        check(&format!("slot21 probe hr={hr:#010x} size={nsize}"), hr == 0x8877001e && nsize == 30);
        let mut nbuf = vec![0u8; 64];
        nsize = 64;
        let hr = gpn(obj, pid1, nbuf.as_mut_ptr(), &mut nsize);
        check(&format!("slot21 fetch hr={hr:#x} size={nsize}"), hr == 0 && nsize == 30 && &nbuf[16..22] == b"Tester");
        ENUM_COUNT.store(0, Ordering::SeqCst);
        ENUM_LAST_TYPE.store(999, Ordering::SeqCst);
        ENUM_LAST_FLAGS.store(999, Ordering::SeqCst);
        let ep: EnumPlayersFn = slot(obj, 12);
        let hr = ep(obj, std::ptr::null(), enum_players_cb as *mut u8, std::ptr::null_mut(), 0);
        check(
            &format!("slot12 EnumPlayers hr={hr:#x} count={} last={}", ENUM_COUNT.load(Ordering::SeqCst), ENUM_LAST_ID.load(Ordering::SeqCst)),
            hr == 0 && ENUM_COUNT.load(Ordering::SeqCst) == 2 && ENUM_LAST_ID.load(Ordering::SeqCst) == 2,
        );
        // B-29: callback dwPlayerType must be DPPLAYERTYPE_PLAYER
        // (1) and local players must carry DPENUMPLAYERS_LOCAL (8).
        check(
            &format!("slot12 EnumPlayers type={} flags={:#x}", ENUM_LAST_TYPE.load(Ordering::SeqCst), ENUM_LAST_FLAGS.load(Ordering::SeqCst)),
            ENUM_LAST_TYPE.load(Ordering::SeqCst) == 1 && ENUM_LAST_FLAGS.load(Ordering::SeqCst) & 0x8 != 0,
        );
        let dp: DestroyPlayerFn = slot(obj, 9);
        let hr = dp(obj, pid2);
        let hr2 = dp(obj, pid2);
        check(&format!("slot9 Destroy hr={hr:#x} again={hr2:#010x}"), hr == 0 && hr2 == 0x88770096);
        CONN_COUNT.store(0, Ordering::SeqCst);
        let ec: EnumConnFn = slot(obj, 35);
        let hr = ec(obj, std::ptr::null(), enum_conn_cb as *mut u8, std::ptr::null_mut(), 0);
        check(
            &format!("slot35 EnumConnections hr={hr:#x} count={} first={:#x} size={}", CONN_COUNT.load(Ordering::SeqCst), CONN_FIRST_D1.load(Ordering::SeqCst), CONN_LAST_SIZE.load(Ordering::SeqCst)),
            hr == 0 && CONN_COUNT.load(Ordering::SeqCst) == 3 && CONN_FIRST_D1.load(Ordering::SeqCst) == 0x0f1d6860 && CONN_LAST_SIZE.load(Ordering::SeqCst) == 80,
        );
        type GetDescFn = unsafe extern "system" fn(*mut u8, *mut u8, *mut u32) -> u32;
        let gsd: GetDescFn = slot(obj, 22);
        let mut dsize: u32 = 0;
        let hr = gsd(obj, std::ptr::null_mut(), &mut dsize);
        let mut dbuf = vec![0u8; 128];
        let hr2 = if hr == 0x8877001e { gsd(obj, dbuf.as_mut_ptr(), &mut dsize) } else { hr };
        check(
            &format!("slot22 GetSessionDesc probe={hr:#x} fetch={hr2:#x} size={dsize}"),
            hr == 0x8877001e && hr2 == 0 && dsize == 92 && &dbuf[80..91] == b"TestSession",
        );
        // Lobby object via factory (Path B second create) + EnumAddress on slot18 blob
        const IID_LOBBY3: G = g(0x2db72490, 0x652c, 0x11d1, [0xa7, 0xa8, 0x00, 0x00, 0xf8, 0x03, 0xab, 0xfc]);
        let mut lobby: *mut u8 = std::ptr::null_mut();
        let hr = ci(fac, std::ptr::null_mut(), &IID_LOBBY3, &mut lobby);
        check(&format!("Factory.CreateInstance(Lobby3) hr={hr:#x}"), hr == 0 && !lobby.is_null() && lobby != obj);
        // EV-053: guard the lobby derefs — on the Microsoft runtime
        // without CoInitialize the factory path fails (0x800401f0)
        // and lobby stays null; the harness must not crash there so
        // the differential still covers every later check.
        if !lobby.is_null() {
        let lqi: QiFn = slot(lobby, 0);
        let mut lout: *mut u8 = std::ptr::null_mut();
        let hr = lqi(lobby, &IID_LOBBY3, &mut lout);
        check(&format!("Lobby QI(Lobby3) hr={hr:#x} identity"), hr == 0 && lout == lobby);
        type EnumAddrFn =
            unsafe extern "system" fn(*mut u8, *mut u8, *const u8, u32, *mut u8) -> u32;
        let ea: EnumAddrFn = slot(lobby, 5);
        ADDR_COUNT.store(0, Ordering::SeqCst);
        let hr = ea(lobby, enum_addr_cb as *mut u8, buf.as_ptr(), 105, std::ptr::null_mut());
        check(
            &format!("Lobby slot5 EnumAddress hr={hr:#x} chunks={}", ADDR_COUNT.load(Ordering::SeqCst)),
            hr == 0 && ADDR_COUNT.load(Ordering::SeqCst) == 3,
        );
        }
        let close_fn: CloseFn = slot(obj, 4);
        let hr = close_fn(obj);
        ENUM_COUNT.store(0, Ordering::SeqCst);
        let _ = ep(obj, std::ptr::null(), enum_players_cb as *mut u8, std::ptr::null_mut(), 0);
        check(
            &format!("slot4 Close hr={hr:#x} players_after={}", ENUM_COUNT.load(Ordering::SeqCst)),
            hr == 0 && ENUM_COUNT.load(Ordering::SeqCst) == 0,
        );

        // ---- Phase 10 slice 2: messaging, data, groups, EnumSessions ----
        type SendFn = unsafe extern "system" fn(*mut u8, u32, u32, u32, *mut u8, u32) -> u32;
        type SendExFn = unsafe extern "system" fn(*mut u8, u32, u32, u32, *mut u8, u32, u32, u32, *mut u8, *mut u32) -> u32;
        type ReceiveFn = unsafe extern "system" fn(*mut u8, *mut u32, *mut u32, u32, *mut u8, *mut u32) -> u32;
        type MsgCountFn = unsafe extern "system" fn(*mut u8, u32, *mut u32) -> u32;
        type SetDataFn = unsafe extern "system" fn(*mut u8, u32, *mut u8, u32, u32) -> u32;
        type GetDataFn = unsafe extern "system" fn(*mut u8, u32, *mut u8, *mut u32, u32) -> u32;
        type SetNameFn = unsafe extern "system" fn(*mut u8, u32, *mut u8, u32) -> u32;
        type CreateGroupFn = unsafe extern "system" fn(*mut u8, *mut u32, *mut u8, *mut u8, u32, u32) -> u32;
        type AddDelFn = unsafe extern "system" fn(*mut u8, u32, u32) -> u32;
        type EnumGroupsFn = unsafe extern "system" fn(*mut u8, *const G, *mut u8, *mut u8, u32) -> u32;
        type EnumGroupPlayersFn = unsafe extern "system" fn(*mut u8, u32, *const G, *mut u8, *mut u8, u32) -> u32;
        type EnumSessionsFn = unsafe extern "system" fn(*mut u8, *mut u8, u32, *mut u8, *mut u8, u32) -> u32;
        let hr = open_fn(obj, desc.as_mut_ptr() as *mut u8, 2);
        check(&format!("s2 Open(CREATE) hr={hr:#x}"), hr == 0);
        let mut qid1: u32 = 0;
        let _ = cp(obj, &mut qid1, nm1.as_mut_ptr() as *mut u8, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0);
        let mut qid2: u32 = 0;
        let _ = cp(obj, &mut qid2, nm2.as_mut_ptr() as *mut u8, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0);
        check(&format!("s2 players id={qid1},{qid2}"), qid1 == 1 && qid2 == 2);
        let spd: SetDataFn = slot(obj, 29);
        let gpd: GetDataFn = slot(obj, 20);
        let mut pdata = [1u8, 2, 3];
        let hr = spd(obj, qid1, pdata.as_mut_ptr(), 3, 0);
        let mut dsz: u32 = 0;
        let hrp = gpd(obj, qid1, std::ptr::null_mut(), &mut dsz, 0);
        let mut dout = [0u8; 8];
        dsz = 8;
        let hrf = gpd(obj, qid1, dout.as_mut_ptr(), &mut dsz, 0);
        check(&format!("slot29/20 PlayerData set={hr:#x} probe={hrp:#x} fetch={hrf:#x} bytes={:?}", &dout[..3]),
            hr == 0 && hrp == 0x8877001e && hrf == 0 && &dout[..3] == &[1, 2, 3]);
        let hrbad = gpd(obj, 999, dout.as_mut_ptr(), &mut dsz, 0);
        check(&format!("slot20 bad id hr={hrbad:#010x}"), hrbad == 0x88770096);
        let spn: SetNameFn = slot(obj, 30);
        let mut nmr = mkname(b"Renamed\0");
        let hr = spn(obj, qid2, nmr.as_mut_ptr() as *mut u8, 0);
        let mut rsize: u32 = 64;
        let mut rbuf = vec![0u8; 64];
        let hr2 = gpn(obj, qid2, rbuf.as_mut_ptr(), &mut rsize);
        check(&format!("slot30 SetPlayerName hr={hr:#x} fetch={hr2:#x} name_ok={}", &rbuf[16..23] == b"Renamed"),
            hr == 0 && hr2 == 0 && &rbuf[16..23] == b"Renamed");
        let send_fn: SendFn = slot(obj, 26);
        let hello = b"hello";
        let hr = send_fn(obj, qid1, qid1, 0, hello.as_ptr() as *mut u8, 5);
        let gmc: MsgCountFn = slot(obj, 17);
        let mut mc: u32 = 99;
        let hrc = gmc(obj, qid1, &mut mc);
        check(&format!("slot26 Send hr={hr:#x} slot17 count hr={hrc:#x} n={mc}"), hr == 0 && hrc == 0 && mc == 1);
        let recv_fn: ReceiveFn = slot(obj, 25);
        let mut from_id: u32 = 0;
        let mut to_id: u32 = 0;
        let mut msz: u32 = 0;
        let hrp = recv_fn(obj, &mut from_id, &mut to_id, 0, std::ptr::null_mut(), &mut msz);
        let mut mbuf = vec![0u8; 32];
        msz = 32;
        let hrf = recv_fn(obj, &mut from_id, &mut to_id, 0, mbuf.as_mut_ptr(), &mut msz);
        check(&format!("slot25 Receive probe={hrp:#x} fetch={hrf:#x} from={from_id} data_ok={}", &mbuf[..5] == b"hello"),
            hrp == 0x8877001e && hrf == 0 && from_id == qid1 && &mbuf[..5] == b"hello");
        let hre = recv_fn(obj, &mut from_id, &mut to_id, 0, mbuf.as_mut_ptr(), &mut msz);
        check(&format!("slot25 empty hr={hre:#010x}"), hre == 0x887700be);
        let sex: SendExFn = slot(obj, 49);
        let exmsg = b"ex!";
        let hr = sex(obj, qid2, qid1, 0, exmsg.as_ptr() as *mut u8, 3, 0, 0, std::ptr::null_mut(), std::ptr::null_mut());
        msz = 32;
        let hr2 = recv_fn(obj, &mut from_id, &mut to_id, 0, mbuf.as_mut_ptr(), &mut msz);
        check(&format!("slot49 SendEx hr={hr:#x} recv={hr2:#x} data_ok={}", &mbuf[..3] == b"ex!"),
            hr == 0 && hr2 == 0 && &mbuf[..3] == b"ex!");
        let cg: CreateGroupFn = slot(obj, 5);
        let mut gid: u32 = 0;
        let mut gnm = mkname(b"Alpha\0");
        let hr = cg(obj, &mut gid, gnm.as_mut_ptr() as *mut u8, std::ptr::null_mut(), 0, 0);
        check(&format!("slot5 CreateGroup hr={hr:#x} gid={gid}"), hr == 0 && gid == 3);
        let apg: AddDelFn = slot(obj, 3);
        let hr = apg(obj, gid, qid1);
        ENUM_COUNT.store(0, Ordering::SeqCst);
        let egp: EnumGroupPlayersFn = slot(obj, 10);
        let hr2 = egp(obj, gid, std::ptr::null(), enum_players_cb as *mut u8, std::ptr::null_mut(), 0);
        check(&format!("slot3 AddToGroup hr={hr:#x} slot10 enum hr={hr2:#x} count={}", ENUM_COUNT.load(Ordering::SeqCst)),
            hr == 0 && hr2 == 0 && ENUM_COUNT.load(Ordering::SeqCst) == 1);
        ENUM_COUNT.store(0, Ordering::SeqCst);
        let eg: EnumGroupsFn = slot(obj, 11);
        let hr = eg(obj, std::ptr::null(), enum_players_cb as *mut u8, std::ptr::null_mut(), 0);
        check(&format!("slot11 EnumGroups hr={hr:#x} count={}", ENUM_COUNT.load(Ordering::SeqCst)),
            hr == 0 && ENUM_COUNT.load(Ordering::SeqCst) == 1);
        let sgd: SetDataFn = slot(obj, 27);
        let ggd: GetDataFn = slot(obj, 15);
        let mut gdata = [9u8, 9];
        let hr = sgd(obj, gid, gdata.as_mut_ptr(), 2, 0);
        let mut gsz: u32 = 8;
        let mut gout = [0u8; 8];
        let hr2 = ggd(obj, gid, gout.as_mut_ptr(), &mut gsz, 0);
        check(&format!("slot27/15 GroupData set={hr:#x} get={hr2:#x} ok={}", &gout[..2] == &[9u8, 9]),
            hr == 0 && hr2 == 0 && &gout[..2] == &[9u8, 9]);
        let ggn: GetPlayerNameFn = slot(obj, 16);
        let mut gnsz: u32 = 0;
        let hrp = ggn(obj, gid, std::ptr::null_mut(), &mut gnsz);
        let mut gnbuf = vec![0u8; 64];
        gnsz = 64;
        let hrf = ggn(obj, gid, gnbuf.as_mut_ptr(), &mut gnsz);
        check(&format!("slot16 GetGroupName probe={hrp:#x} fetch={hrf:#x} size={gnsz}"),
            hrp == 0x8877001e && hrf == 0 && gnsz == 28 && &gnbuf[16..21] == b"Alpha");
        SESSION_COUNT.store(0, Ordering::SeqCst);
        let es: EnumSessionsFn = slot(obj, 13);
        let hr = es(obj, std::ptr::null_mut(), 0, enum_sessions_cb as *mut u8, std::ptr::null_mut(), 0);
        check(&format!("slot13 EnumSessions hr={hr:#x} count={} first_size={}", SESSION_COUNT.load(Ordering::SeqCst), SESSION_FIRST_SIZE.load(Ordering::SeqCst)),
            hr == 0 && SESSION_COUNT.load(Ordering::SeqCst) == 1 && SESSION_FIRST_SIZE.load(Ordering::SeqCst) == 80);
        type DestroyGroupFn = unsafe extern "system" fn(*mut u8, u32) -> u32;
        let dg: DestroyGroupFn = slot(obj, 8);
        let hr = dg(obj, gid);
        let hr2 = dg(obj, gid);
        ENUM_COUNT.store(0, Ordering::SeqCst);
        let _ = eg(obj, std::ptr::null(), enum_players_cb as *mut u8, std::ptr::null_mut(), 0);
        check(&format!("slot8 DestroyGroup hr={hr:#x} again={hr2:#010x} groups_after={}", ENUM_COUNT.load(Ordering::SeqCst)),
            hr == 0 && hr2 == 0x8877009b && ENUM_COUNT.load(Ordering::SeqCst) == 0);
        let hr = close_fn(obj);
        check(&format!("s2 Close hr={hr:#x}"), hr == 0);

        // ---- Phase 10 slice 3: completion slots ----
        type IdOutFn = unsafe extern "system" fn(*mut u8, u32, *mut u32) -> u32;
        type SetOwnerFn = unsafe extern "system" fn(*mut u8, u32, u32) -> u32;
        type GetConnFn = unsafe extern "system" fn(*mut u8, u32, u32, *mut u8, *mut u32) -> u32;
        type SetConnFn = unsafe extern "system" fn(*mut u8, u32, u32, *mut u8) -> u32;
        type InitConnFn = unsafe extern "system" fn(*mut u8, *mut u8, u32) -> u32;
        type StartSessFn = unsafe extern "system" fn(*mut u8, u32, u32) -> u32;
        type ChatFn = unsafe extern "system" fn(*mut u8, u32, u32, u32, *mut u8) -> u32;
        type GetQueueFn = unsafe extern "system" fn(*mut u8, u32, u32, u32, *mut u32, *mut u32) -> u32;
        type CancelFn = unsafe extern "system" fn(*mut u8, u32, u32) -> u32;
        type SecureOpenFn = unsafe extern "system" fn(*mut u8, *mut u8, u32, *mut u8, *mut u8) -> u32;
        type EnumGIGFn = unsafe extern "system" fn(*mut u8, u32, *const G, *mut u8, *mut u8, u32) -> u32;
        type AccountFn = unsafe extern "system" fn(*mut u8, u32, u32, *mut u8, *mut u32) -> u32;
        let hr = open_fn(obj, desc.as_mut_ptr() as *mut u8, 2);
        let mut sid1: u32 = 0;
        let _ = cp(obj, &mut sid1, nm1.as_mut_ptr() as *mut u8, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0x10);
        let mut sid2: u32 = 0;
        let _ = cp(obj, &mut sid2, nm2.as_mut_ptr() as *mut u8, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0);
        check(&format!("s3 Open+players hr={hr:#x} ids={sid1},{sid2}"), hr == 0 && sid1 == 1 && sid2 == 2);
        let gpf: IdOutFn = slot(obj, 46);
        let mut flg: u32 = 0;
        let hr = gpf(obj, sid1, &mut flg);
        check(&format!("slot46 GetPlayerFlags hr={hr:#x} flags={flg:#x}"), hr == 0 && flg == 0x10);
        let gpa: AccountFn = slot(obj, 45);
        let mut asz: u32 = 0;
        let hrp = gpa(obj, sid1, 0, std::ptr::null_mut(), &mut asz);
        let mut abuf = vec![0u8; 32];
        asz = 32;
        let hrf = gpa(obj, sid1, 0, abuf.as_mut_ptr(), &mut asz);
        check(&format!("slot45 Account probe={hrp:#x} fetch={hrf:#x} size={asz} data_ok={}", &abuf[..6] == b"Tester"),
            hrp == 0x8877001e && hrf == 0 && asz == 6 && &abuf[..6] == b"Tester");
        let mut ga: u32 = 0;
        let mut gb: u32 = 0;
        let mut na = mkname(b"Alpha\0");
        let _ = cg(obj, &mut ga, na.as_mut_ptr() as *mut u8, std::ptr::null_mut(), 0, 0);
        let mut nb = mkname(b"Dev\0");
        let _ = cg(obj, &mut gb, nb.as_mut_ptr() as *mut u8, std::ptr::null_mut(), 0, 0);
        check(&format!("s3 groups ga={ga} gb={gb}"), ga == 3 && gb == 4);
        let agt: AddDelFn = slot(obj, 32);
        let dgt: AddDelFn = slot(obj, 34);
        let gpar: IdOutFn = slot(obj, 44);
        let hr = agt(obj, ga, gb);
        let mut par: u32 = 99;
        let hr2 = gpar(obj, gb, &mut par);
        check(&format!("slot32 AddGroupToGroup hr={hr:#x} slot44 parent hr={hr2:#x} par={par}"), hr == 0 && hr2 == 0 && par == ga);
        ENUM_COUNT.store(0, Ordering::SeqCst);
        let eig: EnumGIGFn = slot(obj, 36);
        let hr = eig(obj, ga, std::ptr::null(), enum_players_cb as *mut u8, std::ptr::null_mut(), 0);
        check(&format!("slot36 EnumGroupsInGroup hr={hr:#x} count={}", ENUM_COUNT.load(Ordering::SeqCst)),
            hr == 0 && ENUM_COUNT.load(Ordering::SeqCst) == 1);
        let hr = dgt(obj, ga, gb);
        let mut par2: u32 = 99;
        let _ = gpar(obj, gb, &mut par2);
        check(&format!("slot34 DeleteGroupFromGroup hr={hr:#x} par_after={par2}"), hr == 0 && par2 == 0);
        let gown: IdOutFn = slot(obj, 47);
        let sown: SetOwnerFn = slot(obj, 48);
        let mut own: u32 = 0;
        let hr = gown(obj, ga, &mut own);
        let hr2 = sown(obj, ga, sid2);
        let mut own2: u32 = 0;
        let _ = gown(obj, ga, &mut own2);
        check(&format!("slot47/48 owner hr={hr:#x} before={own} set={hr2:#x} after={own2}"), hr == 0 && own == 1 && hr2 == 0 && own2 == sid2);
        let gfl: IdOutFn = slot(obj, 43);
        let mut gf: u32 = 99;
        let hr = gfl(obj, ga, &mut gf);
        check(&format!("slot43 GetGroupFlags hr={hr:#x} flags={gf}"), hr == 0 && gf == 0);
        let gconn: GetConnFn = slot(obj, 37);
        let mut csz: u32 = 0;
        let hrp = gconn(obj, 0, ga, std::ptr::null_mut(), &mut csz);
        let mut cbuf = vec![0u8; 160];
        csz = 160;
        let hrf = gconn(obj, 0, ga, cbuf.as_mut_ptr(), &mut csz);
        check(&format!("slot37 GetConnSettings probe={hrp:#x} fetch={hrf:#x} size={csz}"), hrp == 0x8877001e && hrf == 0 && csz == 80);
        let sconn: SetConnFn = slot(obj, 41);
        let mut blob = vec![0u8; 128];
        blob[0..4].copy_from_slice(&128u32.to_le_bytes());
        let hr = sconn(obj, 0, ga, blob.as_mut_ptr());
        csz = 160;
        let hr2 = gconn(obj, 0, ga, cbuf.as_mut_ptr(), &mut csz);
        check(&format!("slot41 SetConnSettings hr={hr:#x} get={hr2:#x} size={csz}"), hr == 0 && hr2 == 0 && csz == 128);
        let iconn: InitConnFn = slot(obj, 38);
        // B-29: feed back the exact EnumConnections blob (a
        // DPADDRESS chunk list), not a synthetic dwSize buffer.
        let mut conn_blob = CONN_BLOB.lock().map(|g| g.clone()).unwrap_or_default();
        let hr = if conn_blob.is_empty() {
            0x8007_0057
        } else {
            iconn(obj, conn_blob.as_mut_ptr(), 0)
        };
        check(&format!("slot38 InitializeConnection hr={hr:#x} blob={}", conn_blob.len()), hr == 0 && !conn_blob.is_empty());
        let sstart: StartSessFn = slot(obj, 42);
        let hr = sstart(obj, 0, ga);
        let hrbad = sstart(obj, 0, 999);
        check(&format!("slot42 StartSession hr={hr:#x} bad={hrbad:#010x}"), hr == 0 && hrbad == 0x8877009b);
        let chat_fn: ChatFn = slot(obj, 40);
        let chat_text = b"hi chat\0";
        let mut chat_struct = [0usize; 3];
        chat_struct[0] = 12;
        chat_struct[2] = chat_text.as_ptr() as usize;
        let hr = chat_fn(obj, sid1, sid1, 0, chat_struct.as_mut_ptr() as *mut u8);
        // B-05/B-21: chat is delivered as a DPMSG_CHAT payload
        // (36-byte header + text), so the old 32-byte buffer is
        // too small and correctly gets DPERR_BUFFERTOOSMALL
        // without consuming the message.
        let mut chat_buf = vec![0u8; 128];
        let mut csz2: u32 = 128;
        let hr2 = recv_fn(obj, &mut from_id, &mut to_id, 0, chat_buf.as_mut_ptr(), &mut csz2);
        let ctype = u32::from_le_bytes(chat_buf[0..4].try_into().unwrap());
        check(&format!("slot40 SendChatMessage hr={hr:#x} recv={hr2:#x} type={ctype:#x} data_ok={}", &chat_buf[36..43] == b"hi chat"),
            hr == 0 && hr2 == 0 && ctype == 0x0109 && &chat_buf[36..43] == b"hi chat");
        let mut mid: u32 = 0;
        let byemsg = b"bye";
        let hr = sex(obj, sid1, sid1, 0, byemsg.as_ptr() as *mut u8, 3, 0, 0, std::ptr::null_mut(), &mut mid);
        let gq: GetQueueFn = slot(obj, 50);
        // B-29/B-15: header order is (lpdwNumMsgs, lpdwNumBytes) —
        // counts, not the old swapped (65535, count) encoding.
        let mut qmsgs: u32 = 0;
        let mut qbytes: u32 = 0;
        let hr2 = gq(obj, 0, 0, 0, &mut qmsgs, &mut qbytes);
        check(&format!("slot50 GetMessageQueue hr={hr2:#x} msgs={qmsgs} bytes={qbytes} mid={mid}"), hr == 0 && hr2 == 0 && mid >= 1 && qmsgs == 1 && qbytes == 3);
        let cancel_fn: CancelFn = slot(obj, 51);
        let hr = cancel_fn(obj, mid, 0);
        let hr2 = cancel_fn(obj, mid, 0);
        check(&format!("slot51 CancelMessage hr={hr:#x} again={hr2:#010x}"), hr == 0 && hr2 == 0x88770172);
        let mut mid2: u32 = 0;
        let _ = sex(obj, sid1, sid1, 0, byemsg.as_ptr() as *mut u8, 3, 0, 0, std::ptr::null_mut(), &mut mid2);
        let cprio: unsafe extern "system" fn(*mut u8, u32, u32, u32) -> u32 = slot(obj, 52);
        // B-29/B-08: CancelPriority(dwMinPriority, dwMaxPriority,
        // dwFlags) — there are no pending sends to cancel, and it
        // must NOT delete the queued received message. Only
        // CancelMessage(mid2) removes it.
        let hr = cprio(obj, mid2, 0, 0);
        // First out-param is the message COUNT (second is bytes).
        let (mut msgs_after, mut bytes_after) = (99u32, 99u32);
        let _ = gq(obj, 0, 0, 0, &mut msgs_after, &mut bytes_after);
        let hr_cancel = cancel_fn(obj, mid2, 0);
        let (mut msgs_final, mut _bytes_final) = (99u32, 99u32);
        let _ = gq(obj, 0, 0, 0, &mut msgs_final, &mut _bytes_final);
        check(&format!("slot52 CancelPriority hr={hr:#x} msgs_after={msgs_after} bytes_after={bytes_after} cancel={hr_cancel:#x} msgs_final={msgs_final}"), hr == 0 && msgs_after == 1 && hr_cancel == 0 && msgs_final == 0);
        let hr = close_fn(obj);
        let sopen: SecureOpenFn = slot(obj, 39);
        let hr2 = sopen(obj, desc.as_mut_ptr() as *mut u8, 2, std::ptr::null_mut(), std::ptr::null_mut());
        check(&format!("s3 Close hr={hr:#x} slot39 SecureOpen hr={hr2:#x}"), hr == 0 && hr2 == 0);
        let hr = close_fn(obj);
        check(&format!("s3 final Close hr={hr:#x}"), hr == 0);

        // Lobby flow (round-5 completion): DirectPlayLobbyCreateA ->
        // QI(IID_IUnknown) -> EnumAddress over the captured
        // EnumConnections blob. Exercises dll export + lobby object
        // on genuine Windows CI.
        {
            type LobbyCreateFn =
                unsafe extern "system" fn(*const G, *mut *mut u8, *mut u8, *mut u8, u32) -> u32;
            type EnumAddrFn =
                unsafe extern "system" fn(*mut u8, *mut u8, *const u8, u32, *mut u8) -> u32;
            const IID_UNKNOWN: G = g(0x0000_0000, 0x0000, 0x0000, [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
            let lcreate: LobbyCreateFn = std::mem::transmute(GetProcAddress(
                dll,
                b"DirectPlayLobbyCreateA\0".as_ptr(),
            ));
            let mut lobby: *mut u8 = std::ptr::null_mut();
            let hr = lcreate(std::ptr::null(), &mut lobby, std::ptr::null_mut(), std::ptr::null_mut(), 0);
            check(
                &format!("lobby DirectPlayLobbyCreateA hr={hr:#x} ptr={lobby:p}"),
                hr == 0 && !lobby.is_null(),
            );
            if !lobby.is_null() {
                let qi: QiFn = slot(lobby, 0);
                let mut unk: *mut u8 = std::ptr::null_mut();
                let hr = qi(lobby, &IID_UNKNOWN, &mut unk);
                check(
                    &format!("lobby QI(IUnknown) hr={hr:#x} ptr={unk:p}"),
                    hr == 0 && !unk.is_null(),
                );
                let ea: EnumAddrFn = slot(lobby, 5);
                ADDR_COUNT.store(0, Ordering::SeqCst);
                let mut blob = CONN_BLOB.lock().map(|g| g.clone()).unwrap_or_default();
                let hr = if blob.is_empty() {
                    0x8007_0057
                } else {
                    ea(lobby, enum_addr_cb as *mut u8, blob.as_mut_ptr(), blob.len() as u32, std::ptr::null_mut())
                };
                check(
                    &format!(
                        "lobby EnumAddress hr={hr:#x} count={} blob={}",
                        ADDR_COUNT.load(Ordering::SeqCst),
                        blob.len()
                    ),
                    hr == 0 && ADDR_COUNT.load(Ordering::SeqCst) >= 1,
                );
                let rel: SimpleFn = slot(lobby, 2);
                let _ = rel(lobby);
            }
        }

        println!("FAILS={}", FAILS.load(Ordering::SeqCst));
        std::process::exit(if FAILS.load(Ordering::SeqCst) == 0 { 0 } else { 1 });
    }
}
