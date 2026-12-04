//! Which programs are running, and which one owns the foreground window.

use std::collections::HashSet;
use std::ffi::c_void;

type Handle = *mut c_void;

#[repr(C)]
struct ProcessEntry32W {
    size: u32,
    usage: u32,
    pid: u32,
    heap_id: usize,
    module_id: u32,
    threads: u32,
    parent_pid: u32,
    pri_class_base: i32,
    flags: u32,
    exe_file: [u16; 260],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(h: Handle, e: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(h: Handle, e: *mut ProcessEntry32W) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn QueryFullProcessImageNameW(h: Handle, flags: u32, buf: *mut u16, len: *mut u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> Handle;
    fn GetWindowThreadProcessId(h: Handle, pid: *mut u32) -> u32;
}

const TH32CS_SNAPPROCESS: u32 = 0x2;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

/// A running program: lower-case file name, and lower-case full path when
/// Windows lets us read it (it may not for some protected processes).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Proc {
    pub name: String,
    pub path: Option<String>,
}

impl Proc {
    pub fn from_path(path: &str) -> Proc {
        let lower = path.to_lowercase();
        Proc { name: file_name(&lower).to_string(), path: Some(lower) }
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Does a profile's program entry match this process?
/// Entries with a folder (`C:\Games\WoW\Wow.exe`) match that exact file;
/// bare names (`wow.exe`) match that program in any folder.
pub fn entry_matches(entry: &str, p: &Proc) -> bool {
    let e = entry.trim().to_lowercase();
    if e.contains(['\\', '/']) {
        p.path.as_deref() == Some(e.as_str())
    } else {
        p.name == e
    }
}

fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Every running process. Full paths are looked up only when `with_paths`
/// (it costs one OpenProcess per process).
pub fn running(with_paths: bool) -> Vec<Proc> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 {
            return out;
        }
        let mut e: ProcessEntry32W = std::mem::zeroed();
        e.size = std::mem::size_of::<ProcessEntry32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let end = e.exe_file.iter().position(|&c| c == 0).unwrap_or(260);
                let name = String::from_utf16_lossy(&e.exe_file[..end]).to_lowercase();
                let path = if with_paths { image_path(e.pid).map(|p| p.to_lowercase()) } else { None };
                out.push(Proc { name, path });
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

/// Lower-case exe file names of every running process.
pub fn running_exes() -> HashSet<String> {
    running(false).into_iter().map(|p| p.name).collect()
}

/// The process that owns the foreground window.
pub fn foreground() -> Option<Proc> {
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        image_path(pid).map(|p| Proc::from_path(&p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_entries_match_exact_location_only() {
        let a = Proc::from_path(r"D:\Games\WoW\Wow.exe");
        let b = Proc::from_path(r"C:\WoW-PTR\Wow.exe");
        assert!(entry_matches(r"d:\games\wow\WOW.exe", &a));
        assert!(!entry_matches(r"D:\Games\WoW\Wow.exe", &b));
        // Bare names match anywhere.
        assert!(entry_matches("wow.exe", &a) && entry_matches("Wow.exe", &b));
    }
}
