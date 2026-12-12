// Registry lifecycle harness (EV-038): calls DllRegisterServer /
// DllUnregisterServer directly (regsvr32 hangs on windows-latest
// runners — see phase18 evidence), verifies both CLSID InprocServer32
// keys, and prints progress with flushing so a hang is locatable.
// Usage: regtest.exe <dllpath> register|unregister|hklm-install|hklm-restore
use std::ffi::CString;
use std::io::Write;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const u8) -> *mut u8;
    fn GetProcAddress(module: *mut u8, name: *const u8) -> *mut u8;
    fn RegOpenKeyExW(
        hkey: *mut u8,
        subkey: *const u16,
        options: u32,
        sam: u32,
        result: *mut *mut u8,
    ) -> i32;
    fn RegQueryValueExW(
        hkey: *mut u8,
        name: *const u16,
        reserved: *mut u32,
        ty: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn RegCreateKeyExW(
        hkey: *mut u8,
        subkey: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        sam: u32,
        security: *mut u8,
        result: *mut *mut u8,
        disposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hkey: *mut u8,
        name: *const u16,
        reserved: u32,
        ty: u32,
        data: *const u8,
        size: u32,
    ) -> i32;
    fn RegCloseKey(hkey: *mut u8) -> i32;
}

type RegFn = unsafe extern "system" fn() -> u32;

const HKCU: *mut u8 = 0x8000_0001usize as *mut u8;
const HKLM: *mut u8 = 0x8000_0002usize as *mut u8;
// Catalogue-exact textual forms (evidence/interfaces/clsid-iid-registry.md)
const DP_KEY: &str = r"Software\Classes\CLSID\{D1EB6D20-8923-11D0-9D97-00A0C90A43CB}\InprocServer32";
const LOBBY_KEY: &str = r"Software\Classes\CLSID\{2FE8F810-B2A5-11D0-A787-0000F803ABFC}\InprocServer32";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn say(msg: &str) {
    println!("{msg}");
    let _ = std::io::stdout().flush();
}

/// Returns (open_result, default_value_string)
fn query(path: &str) -> (i32, String) {
    let p = wide(path);
    let mut hk: *mut u8 = std::ptr::null_mut();
    let r = unsafe { RegOpenKeyExW(HKCU, p.as_ptr(), 0, 0x20019, &mut hk) };
    if r != 0 {
        return (r, String::new());
    }
    let mut buf = [0u16; 260];
    let mut size = (buf.len() * 2) as u32;
    let mut ty: u32 = 0;
    let r2 = unsafe {
        RegQueryValueExW(
            hk,
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr() as *mut u8,
            &mut size,
        )
    };
    unsafe { RegCloseKey(hk) };
    if r2 != 0 {
        return (r2, String::new());
    }
    (0, String::from_utf16_lossy(&buf).trim_end_matches('\0').to_string())
}

fn set_hklm_default(key: &str, value: &str, ty: u32) -> i32 {
    let p = wide(key);
    let mut hk: *mut u8 = std::ptr::null_mut();
    let r = unsafe {
        RegCreateKeyExW(
            HKLM,
            p.as_ptr(),
            0,
            std::ptr::null(),
            0,
            0x0006, // KEY_SET_VALUE | KEY_CREATE_SUB_KEY (ALL_ACCESS is denied by the key ACL)
            std::ptr::null_mut(),
            &mut hk,
            std::ptr::null_mut(),
        )
    };
    if r != 0 {
        return r;
    }
    let v = wide(value);
    let r2 = unsafe {
        RegSetValueExW(
            hk,
            std::ptr::null(),
            0,
            ty,
            v.as_ptr() as *const u8,
            (v.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(hk) };
    r2
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dllpath = args.get(1).cloned().unwrap_or_default();
    let mode = args.get(2).map(|s| s.as_str()).unwrap_or("");
    let c = CString::new(dllpath.replace('/', "\\")).expect("path");
    unsafe {
        say("STEP load");
        let dll = LoadLibraryA(c.as_ptr() as *const u8);
        say(&format!("STEP loaded {dll:p}"));
        assert!(!dll.is_null(), "LoadLibrary failed");
        if mode == "register" {
            let reg: RegFn =
                std::mem::transmute(GetProcAddress(dll, b"DllRegisterServer\0".as_ptr()));
            say("STEP calling DllRegisterServer");
            let hr = reg();
            say(&format!("DllRegisterServer hr=0x{hr:08x}"));
            assert_eq!(hr, 0, "DllRegisterServer failed");
            for key in [DP_KEY, LOBBY_KEY] {
                let (r, val) = query(key);
                say(&format!("query {key} -> r={r} val={val}"));
                assert_eq!(r, 0, "key missing after register: {key}");
                assert!(val.to_lowercase().ends_with("dplayx.dll"), "bad value: {val}");
            }
            say("REGISTER_OK");
        } else if mode == "unregister" {
            let unreg: RegFn =
                std::mem::transmute(GetProcAddress(dll, b"DllUnregisterServer\0".as_ptr()));
            say("STEP calling DllUnregisterServer");
            let hr = unreg();
            say(&format!("DllUnregisterServer hr=0x{hr:08x}"));
            assert_eq!(hr, 0, "DllUnregisterServer failed");
            for key in [DP_KEY, LOBBY_KEY] {
                let (r, _) = query(key);
                say(&format!("query {key} -> r={r}"));
                assert_eq!(r, 2, "key still present after unregister: {key}");
            }
            say("UNREGISTER_OK");
        } else if mode == "hklm-install" {
            // Point HKLM InprocServer32 (32-bit view via WOW64
            // redirection) at the built DLL. REG_SZ = 1.
            for key in [DP_KEY, LOBBY_KEY] {
                let r = set_hklm_default(key, &dllpath.replace('/', "\\"), 1);
                say(&format!("hklm-install {key} -> r={r}"));
                assert_eq!(r, 0, "hklm-install failed: {key}");
            }
            say("HKLM_INSTALL_OK");
        } else if mode == "hklm-restore" {
            // REG_EXPAND_SZ = 2, matching the image's original value.
            for key in [DP_KEY, LOBBY_KEY] {
                let r = set_hklm_default(key, r"%SystemRoot%\system32\dplayx.dll", 2);
                say(&format!("hklm-restore {key} -> r={r}"));
                assert_eq!(r, 0, "hklm-restore failed: {key}");
            }
            say("HKLM_RESTORE_OK");
        } else {
            eprintln!("usage: regtest <dllpath> register|unregister");
            std::process::exit(2);
        }
    }
}
