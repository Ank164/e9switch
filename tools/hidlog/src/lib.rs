//! Logging proxy for hid.dll. Drop next to a copy of GamingMS.exe.
//! Forwards every call to the real system hid.dll and appends feature
//! report traffic to %TEMP%\e9_hid_log.txt.
#![allow(non_snake_case)]
use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

type H = *mut c_void;
#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> H;
    fn GetProcAddress(m: H, name: *const u8) -> *const c_void;
}

struct Real(usize);
static REAL: OnceLock<Real> = OnceLock::new();
static LOG: Mutex<()> = Mutex::new(());

fn real() -> H {
    REAL.get_or_init(|| {
        let p: Vec<u16> = r"C:\Windows\System32\hid.dll".encode_utf16().chain([0]).collect();
        Real(unsafe { LoadLibraryW(p.as_ptr()) } as usize)
    }).0 as H
}
fn sym(name: &[u8]) -> *const c_void {
    unsafe { GetProcAddress(real(), name.as_ptr()) }
}
fn log(op: &str, h: H, buf: *const u8, len: u32, ok: u8) {
    let _g = LOG.lock();
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
    let bytes = unsafe { std::slice::from_raw_parts(buf, len as usize) };
    // trim trailing zeros for readability, keep length
    let mut end = bytes.len();
    while end > 1 && bytes[end - 1] == 0 { end -= 1; }
    let hex: String = bytes[..end].iter().map(|b| format!("{b:02X} ")).collect();
    let path = std::env::var("TEMP").unwrap_or(".".into()) + r"\e9_hid_log.txt";
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{t} {op} h={:p} len={len} ok={ok} | {hex}", h);
    }
}

macro_rules! fwd {
    ($name:ident ( $($a:ident : $t:ty),* ) -> $r:ty) => {
        #[no_mangle]
        pub unsafe extern "system" fn $name($($a: $t),*) -> $r {
            let f: unsafe extern "system" fn($($t),*) -> $r =
                std::mem::transmute(sym(concat!(stringify!($name), "\0").as_bytes()));
            f($($a),*)
        }
    };
}

fwd!(HidD_GetHidGuid(g: *mut c_void) -> ());
fwd!(HidD_GetAttributes(h: H, a: *mut c_void) -> u8);
fwd!(HidD_GetPreparsedData(h: H, p: *mut H) -> u8);
fwd!(HidD_FreePreparsedData(p: H) -> u8);
fwd!(HidP_GetCaps(p: H, c: *mut c_void) -> i32);
fwd!(HidD_GetProductString(h: H, b: *mut c_void, l: u32) -> u8);
fwd!(HidD_GetManufacturerString(h: H, b: *mut c_void, l: u32) -> u8);
fwd!(HidD_GetSerialNumberString(h: H, b: *mut c_void, l: u32) -> u8);
fwd!(HidD_SetOutputReport(h: H, b: *mut c_void, l: u32) -> u8);
fwd!(HidD_GetInputReport(h: H, b: *mut c_void, l: u32) -> u8);
fwd!(HidD_SetNumInputBuffers(h: H, n: u32) -> u8);
fwd!(HidD_GetNumInputBuffers(h: H, n: *mut u32) -> u8);
fwd!(HidD_FlushQueue(h: H) -> u8);

type FeatFn = unsafe extern "system" fn(H, *mut u8, u32) -> u8;

#[no_mangle]
pub unsafe extern "system" fn HidD_SetFeature(h: H, b: *mut u8, l: u32) -> u8 {
    let f: FeatFn = std::mem::transmute(sym(b"HidD_SetFeature\0"));
    log("SET", h, b, l, 0xFF);
    let r = f(h, b, l);
    log("SET-done", h, b, 0, r);
    r
}
#[no_mangle]
pub unsafe extern "system" fn HidD_GetFeature(h: H, b: *mut u8, l: u32) -> u8 {
    let f: FeatFn = std::mem::transmute(sym(b"HidD_GetFeature\0"));
    log("GET-req", h, b, l, 0xFF);
    let r = f(h, b, l);
    log("GET", h, b, l, r);
    r
}
