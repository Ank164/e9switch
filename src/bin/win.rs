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

// ---------- program icons ----------

#[repr(C)]
struct IconInfo {
    is_icon: i32,
    x: u32,
    y: u32,
    mask: Handle,
    color: Handle,
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    xppm: i32,
    yppm: i32,
    clr_used: u32,
    clr_important: u32,
}

#[link(name = "shell32")]
extern "system" {
    fn ExtractIconExW(file: *const u16, index: i32, large: *mut Handle, small: *mut Handle, n: u32) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn GetIconInfo(icon: Handle, info: *mut IconInfo) -> i32;
    fn DestroyIcon(icon: Handle) -> i32;
    fn GetDC(h: Handle) -> Handle;
    fn ReleaseDC(h: Handle, dc: Handle) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn GetDIBits(dc: Handle, bmp: Handle, start: u32, lines: u32, bits: *mut c_void, info: *mut BitmapInfoHeader, usage: u32) -> i32;
    fn DeleteObject(h: Handle) -> i32;
}

fn bitmap_bgra(dc: Handle, bmp: Handle, w: u32, h: u32) -> Option<Vec<u8>> {
    let mut bi = BitmapInfoHeader {
        size: 40,
        width: w as i32,
        height: -(h as i32), // top-down
        planes: 1,
        bit_count: 32,
        compression: 0,
        size_image: 0,
        xppm: 0,
        yppm: 0,
        clr_used: 0,
        clr_important: 0,
    };
    // Room for the header's trailing color table, just in case.
    let mut px = vec![0u8; (w * h * 4) as usize];
    let lines = unsafe { GetDIBits(dc, bmp, 0, h, px.as_mut_ptr() as _, &mut bi, 0) };
    (lines > 0).then_some(px)
}

/// The icon embedded in an .exe, as RGBA (32x32). None if it has none.
pub fn exe_icon_rgba(path: &str) -> Option<(Vec<u8>, u32, u32)> {
    let w = wide(path);
    let mut large: Handle = std::ptr::null_mut();
    let n = unsafe { ExtractIconExW(w.as_ptr(), 0, &mut large, std::ptr::null_mut(), 1) };
    if n == 0 || large.is_null() {
        return None;
    }
    let mut info: IconInfo = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetIconInfo(large, &mut info) } != 0;
    let mut result = None;
    if ok && !info.color.is_null() {
        let dc = unsafe { GetDC(std::ptr::null_mut()) };
        let (iw, ih) = (32u32, 32u32);
        if let Some(mut px) = bitmap_bgra(dc, info.color, iw, ih) {
            let has_alpha = px.chunks(4).any(|p| p[3] != 0);
            let mask = if has_alpha { None } else { bitmap_bgra(dc, info.mask, iw, ih) };
            for (i, p) in px.chunks_mut(4).enumerate() {
                p.swap(0, 2); // BGRA -> RGBA
                if let Some(m) = &mask {
                    // Old-style icon: opaque wherever the AND mask is black.
                    p[3] = if m[i * 4] == 0 { 255 } else { 0 };
                }
            }
            result = Some((px, iw, ih));
        }
        unsafe { ReleaseDC(std::ptr::null_mut(), dc) };
    }
    unsafe {
        if !info.color.is_null() {
            DeleteObject(info.color);
        }
        if !info.mask.is_null() {
            DeleteObject(info.mask);
        }
        DestroyIcon(large);
    }
    result
}

/// Decode a PNG file to RGBA.
pub fn load_png(path: &str) -> Option<(Vec<u8>, u32, u32)> {
    let file = std::fs::File::open(path).ok()?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::GrayscaleAlpha => buf.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Rgb => buf.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return None,
    };
    Some((rgba, info.width, info.height))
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
