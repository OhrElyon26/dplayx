use std::ffi::CString;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

unsafe extern "system" {
    fn LoadLibraryA(name: *const u8) -> *mut u8;
    fn GetProcAddress(module: *mut u8, name: *const u8) -> *mut u8;
    fn Sleep(ms: u32);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct G { d1: u32, d2: u16, d3: u16, d4: [u8; 8] }
const MODEM: G = G { d1: 0x44eaa760, d2: 0xcb68, d3: 0x11cf, d4: [0x9c, 0x4e, 0x00, 0xa0, 0xc9, 0x05, 0x42, 0x5e] };

type CreateFn = unsafe extern "system" fn(*const G, *mut *mut u8, *mut u8) -> u32;
type OpenFn = unsafe extern "system" fn(*mut u8, *mut u8, u32) -> u32;
type CreatePlayerFn = unsafe extern "system" fn(*mut u8, *mut u32, *mut u8, *mut u8, *mut u8, u32, u32) -> u32;
type SendFn = unsafe extern "system" fn(*mut u8, u32, u32, u32, *mut u8, u32) -> u32;
type ReceiveFn = unsafe extern "system" fn(*mut u8, *mut u32, *mut u32, u32, *mut u8, *mut u32) -> u32;
type EnumSessFn = unsafe extern "system" fn(*mut u8, *mut u8, u32, *mut u8, *mut u8, u32) -> u32;
type CloseFn = unsafe extern "system" fn(*mut u8) -> u32;

unsafe fn slot<T>(obj: *mut u8, idx: usize) -> T {
    let vt = unsafe { *(obj as *const *const usize) };
    let addr = unsafe { *vt.add(idx) };
    unsafe { std::mem::transmute_copy(&addr) }
}

static DISC_COUNT: AtomicU32 = AtomicU32::new(0);
fn disc_name_store() -> &'static Mutex<String> {
    static S: OnceLock<Mutex<String>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(String::new()))
}

unsafe extern "system" fn sess_cb(desc: *const u8, _to: *mut u32, _f: u32, _c: *mut u8) -> i32 {
    // B-11: final DPESC_TIMEDOUT callback has a NULL desc — it is
    // the terminator, not a discovered session; never dereference.
    if desc.is_null() {
        return 1;
    }
    DISC_COUNT.fetch_add(1, Ordering::SeqCst);
    unsafe {
        let name_ptr = *(desc.add(48) as *const usize) as *const u8;
        if !name_ptr.is_null() {
            let cs = std::ffi::CStr::from_ptr(name_ptr as *const i8);
            *disc_name_store().lock().unwrap() = cs.to_string_lossy().into_owned();
        }
    }
    1
}

fn mkname(n: &'static [u8]) -> [usize; 4] {
    let p = n.as_ptr() as usize;
    [16, 0, p, p]
}

fn load(dllpath: &str) -> (*mut u8, *mut u8) {
    let win = dllpath.replace('/', "\\");
    let c = CString::new(win).unwrap();
    unsafe {
        let dll = LoadLibraryA(c.as_ptr() as *const u8);
        assert!(!dll.is_null(), "LoadLibrary failed");
        let create: CreateFn = std::mem::transmute(GetProcAddress(dll, b"DirectPlayCreate\0".as_ptr()));
        let mut obj: *mut u8 = std::ptr::null_mut();
        let hr = create(&MODEM, &mut obj, std::ptr::null_mut());
        assert_eq!(hr, 0, "DirectPlayCreate hr={hr:#x}");
        // B-06/EV-053: DirectPlayCreate returns the Unicode
        // (IID_IDirectPlay4) object; this harness speaks ANSI
        // strings, so switch to the QI'd IID_IDirectPlay4A object
        // (same pattern as winetest/perf). Feeding ANSI DPNAMEs to
        // the Unicode slots reads them as UTF-16 garbage.
        const IID4A: G = G { d1: 0x0ab1c531, d2: 0x4745, d3: 0x11d1, d4: [0xa7, 0xa1, 0x00, 0x00, 0xf8, 0x03, 0xab, 0xfc] };
        let qi_fn: unsafe extern "system" fn(*mut u8, *const G, *mut *mut u8) -> u32 = slot(obj, 0);
        let mut o4a: *mut u8 = std::ptr::null_mut();
        if qi_fn(obj, &IID4A, &mut o4a) == 0 && !o4a.is_null() {
            obj = o4a;
        }
        (dll, obj)
    }
}

fn make_desc(name: &'static [u8]) -> [u32; 20] {
    let mut d = [0u32; 20];
    d[0] = 80;
    d[10] = 8;
    d[12] = name.as_ptr() as u32;
    d
}

fn poll_for(recv_fn: ReceiveFn, obj: *mut u8, want: &str, secs: u32) -> bool {
    let mut iters = secs * 20;
    while iters > 0 {
        iters -= 1;
        let mut from: u32 = 0;
        let mut to: u32 = 0;
        let mut buf = vec![0u8; 256];
        let mut sz: u32 = 256;
        let hr = unsafe { recv_fn(obj, &mut from, &mut to, 0, buf.as_mut_ptr(), &mut sz) };
        if hr == 0 {
            let s = String::from_utf8_lossy(&buf[..sz as usize]).into_owned();
            println!("GOT from={from} to={to} data={s}");
            if s == want {
                return true;
            }
        }
        unsafe { Sleep(50) };
    }
    false
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let dllpath = args.get(2).map(|s| s.as_str()).unwrap_or("");
    let (_dll, obj) = load(dllpath);
    let open_fn: OpenFn = unsafe { slot(obj, 24) };
    let cp: CreatePlayerFn = unsafe { slot(obj, 6) };
    let send_fn: SendFn = unsafe { slot(obj, 26) };
    let recv_fn: ReceiveFn = unsafe { slot(obj, 25) };
    let close_fn: CloseFn = unsafe { slot(obj, 4) };

    if mode == "host" {
        let room = b"BetaRoom\0";
        let mut desc = make_desc(room);
        let hr = unsafe { open_fn(obj, desc.as_mut_ptr() as *mut u8, 2) };
        println!("HOST_OPEN hr={hr:#x}");
        let mut nm = mkname(b"Host\0");
        let mut pid: u32 = 0;
        let hr = unsafe { cp(obj, &mut pid, nm.as_mut_ptr() as *mut u8, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0) };
        println!("HOST_PLAYER hr={hr:#x} id={pid}");
        println!("HOST_READY");
        // EV-053: stay alive for a window and answer EVERY ping —
        // a single lost UDP pong on a loaded CI VM previously
        // failed the whole run (48982222598). Client retries too.
        let mut ok = false;
        let mut idle = 0u32;
        for _ in 0..1800 {
            if ok && idle > 40 {
                break;
            }
            idle += 1;
            let mut from: u32 = 0;
            let mut to: u32 = 0;
            let mut buf = vec![0u8; 256];
            let mut sz: u32 = 256;
            let hr = unsafe { recv_fn(obj, &mut from, &mut to, 0, buf.as_mut_ptr(), &mut sz) };
            if hr == 0 {
                let s = String::from_utf8_lossy(&buf[..sz as usize]).into_owned();
                println!("GOT from={from} to={to} data={s}");
                if s == "ping-from-client" {
                    ok = true;
                    idle = 0;
                    let hr = unsafe { send_fn(obj, pid, from, 0, b"pong-from-host".as_ptr() as *mut u8, 14) };
                    println!("HOST_SENT hr={hr:#x}");
                }
            }
            unsafe { Sleep(50) };
        }
        unsafe { close_fn(obj) };
        println!("HOST_DONE ok={ok}");
        std::process::exit(if ok { 0 } else { 2 });
    } else if mode == "client" {
        let es: EnumSessFn = unsafe { slot(obj, 13) };
        let mut tries = 0;
        while DISC_COUNT.load(Ordering::SeqCst) == 0 && tries < 6 {
            tries += 1;
            let hr = unsafe { es(obj, std::ptr::null_mut(), 2000, sess_cb as *mut u8, std::ptr::null_mut(), 0) };
            println!("CLIENT_ENUM try={tries} hr={hr:#x} count={}", DISC_COUNT.load(Ordering::SeqCst));
        }
        let found = DISC_COUNT.load(Ordering::SeqCst) > 0;
        println!("CLIENT_DISCOVERED found={found} name={}", disc_name_store().lock().unwrap().clone());
        let room = b"BetaRoom\0";
        let mut desc = make_desc(room);
        let hr = unsafe { open_fn(obj, desc.as_mut_ptr() as *mut u8, 1) };
        println!("CLIENT_JOIN hr={hr:#x}");
        let mut nm = mkname(b"Guest\0");
        let mut pid: u32 = 0;
        let hr = unsafe { cp(obj, &mut pid, nm.as_mut_ptr() as *mut u8, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0) };
        println!("CLIENT_PLAYER hr={hr:#x} id={pid}");
        // EV-053: retry the ping up to 3x (15s window each) so one
        // lost packet cannot fail the run; host answers every ping.
        let mut ok = false;
        for attempt in 1..=3 {
            let hr = unsafe { send_fn(obj, pid, 1, 0, b"ping-from-client".as_ptr() as *mut u8, 16) };
            println!("CLIENT_SENT attempt={attempt} hr={hr:#x}");
            if poll_for(recv_fn, obj, "pong-from-host", 15) {
                ok = true;
                break;
            }
        }
        unsafe { close_fn(obj) };
        println!("CLIENT_DONE ok={ok}");
        std::process::exit(if ok && found { 0 } else { 3 });
    } else {
        println!("usage: nettest host|client <dllpath>");
        std::process::exit(9);
    }
}
