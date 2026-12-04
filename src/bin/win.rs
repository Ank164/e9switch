//! Win32 helpers for the settings window: our own window handle, show/hide,
//! named mutexes, the E9 icon, and a keyboard recorder for macros.

use std::ffi::c_void;
use std::sync::Mutex;

type Handle = *mut c_void;

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(cb: extern "system" fn(Handle, isize) -> i32, l: isize) -> i32;
    fn GetWindowThreadProcessId(h: Handle, pid: *mut u32) -> u32;
    fn GetWindowTextW(h: Handle, buf: *mut u16, n: i32) -> i32;
    fn ShowWindow(h: Handle, cmd: i32) -> i32;
    fn SetForegroundWindow(h: Handle) -> i32;
    fn IsWindowVisible(h: Handle) -> i32;
    fn SetWindowsHookExW(id: i32, f: extern "system" fn(i32, usize, isize) -> isize, m: Handle, tid: u32) -> Handle;
    fn UnhookWindowsHookEx(h: Handle) -> i32;
    fn CallNextHookEx(h: Handle, code: i32, w: usize, l: isize) -> isize;
    fn GetMessageW(msg: *mut [u8; 48], h: Handle, a: u32, b: u32) -> i32;
    fn PostThreadMessageW(tid: u32, msg: u32, w: usize, l: isize) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn CreateMutexW(sa: *mut c_void, owner: i32, name: *const u16) -> Handle;
    fn CloseHandle(h: Handle) -> i32;
    fn GetLastError() -> u32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------- windows ----------

static FIND: Mutex<(u32, isize)> = Mutex::new((0, 0));

extern "system" fn find_cb(h: Handle, _l: isize) -> i32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    let mut st = FIND.lock().unwrap();
    if pid == st.0 {
        let mut buf = [0u16; 64];
        let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), 64) };
        if String::from_utf16_lossy(&buf[..n.max(0) as usize]) == "E9Switch" {
            st.1 = h as isize;
            return 0;
        }
    }
    1
}

/// Find a top-level window titled "E9Switch" owned by `pid` (0 = this process).
pub fn find_window(pid: u32) -> isize {
    let pid = if pid == 0 { unsafe { GetCurrentProcessId() } } else { pid };
    *FIND.lock().unwrap() = (pid, 0);
    unsafe { EnumWindows(find_cb, 0) };
    FIND.lock().unwrap().1
}

pub fn show(hwnd: isize) {
    if hwnd != 0 {
        unsafe {
            ShowWindow(hwnd as Handle, 9); // SW_RESTORE
            ShowWindow(hwnd as Handle, 5); // SW_SHOW
            SetForegroundWindow(hwnd as Handle);
        }
    }
}

pub fn hide(hwnd: isize) {
    if hwnd != 0 {
        unsafe { ShowWindow(hwnd as Handle, 0) }; // SW_HIDE
    }
}

pub fn is_visible(hwnd: isize) -> bool {
    hwnd != 0 && unsafe { IsWindowVisible(hwnd as Handle) } != 0
}

// ---------- mutexes ----------

/// A held named mutex; released on drop.
pub struct NamedMutex(Handle);
unsafe impl Send for NamedMutex {}

impl NamedMutex {
    /// Create (and own) the mutex. `None` if another process already has it.
    pub fn acquire(name: &str) -> Option<NamedMutex> {
        let h = unsafe { CreateMutexW(std::ptr::null_mut(), 1, wide(name).as_ptr()) };
        if h.is_null() {
            return None;
        }
        if unsafe { GetLastError() } == 183 {
            unsafe { CloseHandle(h) };
            return None;
        }
        Some(NamedMutex(h))
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

// ---------- icon ----------

static ICO: &[u8] = include_bytes!("../../assets/e9.ico");

/// The E9 icon as RGBA, using the entry closest to `want` pixels.
pub fn icon_rgba(want: u32) -> (Vec<u8>, u32, u32) {
    let count = u16::from_le_bytes([ICO[4], ICO[5]]) as usize;
    let mut best: Option<(u32, usize)> = None;
    for i in 0..count {
        let e = 6 + i * 16;
        let size = if ICO[e] == 0 { 256 } else { ICO[e] as u32 };
        let off = u32::from_le_bytes([ICO[e + 12], ICO[e + 13], ICO[e + 14], ICO[e + 15]]) as usize;
        let better = match best {
            None => true,
            Some((s, _)) => (size as i64 - want as i64).abs() < (s as i64 - want as i64).abs(),
        };
        if better {
            best = Some((size, off));
        }
    }
    let (size, off) = best.unwrap();
    // 40-byte BITMAPINFOHEADER, then BGRA rows bottom-up.
    let px = &ICO[off + 40..off + 40 + (size * size * 4) as usize];
    let mut out = vec![0u8; px.len()];
    for y in 0..size as usize {
        let src = &px[(size as usize - 1 - y) * size as usize * 4..][..size as usize * 4];
        let dst = &mut out[y * size as usize * 4..][..size as usize * 4];
        for x in 0..size as usize {
            dst[x * 4] = src[x * 4 + 2];
            dst[x * 4 + 1] = src[x * 4 + 1];
            dst[x * 4 + 2] = src[x * 4];
            dst[x * 4 + 3] = src[x * 4 + 3];
        }
    }
    (out, size, size)
}

// ---------- macro recorder ----------

/// (virtual key, released?, time in ms)
pub type KeyEvent = (u8, bool, u32);

static RECORDED: Mutex<Vec<KeyEvent>> = Mutex::new(Vec::new());
static HELD: Mutex<[bool; 256]> = Mutex::new([false; 256]);

#[repr(C)]
struct KbdLlHook {
    vk: u32,
    scan: u32,
    flags: u32,
    time: u32,
    extra: usize,
}

extern "system" fn kb_hook(code: i32, w: usize, l: isize) -> isize {
    if code >= 0 {
        let k = unsafe { &*(l as *const KbdLlHook) };
        let up = matches!(w, 0x101 | 0x105); // WM_KEYUP, WM_SYSKEYUP
        let vk = (k.vk & 0xFF) as u8;
        let mut held = HELD.lock().unwrap();
        // Ignore auto-repeat: only record a press if the key wasn't down.
        if up || !held[vk as usize] {
            held[vk as usize] = !up;
            RECORDED.lock().unwrap().push((vk, up, k.time));
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
}

/// Records every key press/release system-wide until stopped.
pub struct Recorder {
    thread_id: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Recorder {
    pub fn start() -> Recorder {
        RECORDED.lock().unwrap().clear();
        *HELD.lock().unwrap() = [false; 256];
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::spawn(move || unsafe {
            let hook = SetWindowsHookExW(13, kb_hook, GetModuleHandleW(std::ptr::null()), 0); // WH_KEYBOARD_LL
            let _ = tx.send(GetCurrentThreadId());
            let mut msg = [0u8; 48];
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
            UnhookWindowsHookEx(hook);
        });
        let thread_id = rx.recv().unwrap_or(0);
        Recorder { thread_id, join: Some(join) }
    }

    pub fn count(&self) -> usize {
        RECORDED.lock().unwrap().len()
    }

    pub fn stop(mut self) -> Vec<KeyEvent> {
        unsafe { PostThreadMessageW(self.thread_id, 0x0012, 0, 0) }; // WM_QUIT
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        std::mem::take(&mut *RECORDED.lock().unwrap())
    }
}
