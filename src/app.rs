//! The switcher loop: watch running programs and keep the right profile on
//! the mouse. Used by `e9switch-bg.exe` (windowless) and `e9switch run`
//! (foreground, prints each switch).

use crate::profile::Profile;
use crate::{hid, procs, protocol, store};
use std::collections::HashSet;
use std::ffi::c_void;
use std::io::Write;

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(sa: *mut c_void, owner: i32, name: *const u16) -> *mut c_void;
    fn CreateEventW(sa: *mut c_void, manual: i32, initial: i32, name: *const u16) -> *mut c_void;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn SetEvent(h: *mut c_void) -> i32;
    fn ResetEvent(h: *mut c_void) -> i32;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn GetLastError() -> u32;
    fn GetLocalTime(st: *mut [u16; 8]);
}

const ERROR_ALREADY_EXISTS: u32 = 183;
const EVENT_MODIFY_STATE: u32 = 0x2;
const SYNCHRONIZE: u32 = 0x0010_0000;
const WAIT_OBJECT_0: u32 = 0;
const MUTEX_NAME: &str = "Local\\E9Switch.Running";
const STOP_NAME: &str = "Local\\E9Switch.Stop";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn timestamp() -> String {
    let mut st = [0u16; 8];
    unsafe { GetLocalTime(&mut st) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", st[0], st[1], st[3], st[4], st[5], st[6])
}

/// Append to the log file and print to the console (if there is one).
pub fn log(msg: &str) {
    let line = format!("{} {msg}", timestamp());
    println!("{line}");
    let _ = std::fs::create_dir_all(store::root());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(store::log_path()) {
        let _ = writeln!(f, "{line}");
    }
}

/// Pick the profile for the current moment: the foreground program's profile
/// if it has one; otherwise (unless `only_when_focused`) the first profile
/// whose program is running; otherwise the default profile.
pub fn choose<'a>(
    profiles: &'a [Profile],
    default_name: &str,
    foreground: Option<&str>,
    running: &HashSet<String>,
    only_when_focused: bool,
) -> Option<&'a Profile> {
    if let Some(fg) = foreground {
        if let Some(p) = profiles.iter().find(|p| p.exes.iter().any(|e| e == fg)) {
            return Some(p);
        }
    }
    if !only_when_focused {
        if let Some(p) = profiles.iter().find(|p| p.exes.iter().any(|e| running.contains(e))) {
            return Some(p);
        }
    }
    profiles
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(default_name))
        .or_else(|| profiles.iter().find(|p| p.exes.is_empty()))
}

pub fn apply(dev: &mut hid::Device, p: &Profile) -> Result<(), String> {
    dev.send_all(&protocol::profile_packets(p))
}

/// True if a switcher (background or foreground) is already running.
pub fn is_running() -> bool {
    let h = unsafe { OpenMutexW(SYNCHRONIZE, 0, wide(MUTEX_NAME).as_ptr()) };
    if h.is_null() {
        false
    } else {
        unsafe { CloseHandle(h) };
        true
    }
}

/// Ask a running switcher to exit. Returns false if none is running.
pub fn request_stop() -> bool {
    let h = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide(STOP_NAME).as_ptr()) };
    if h.is_null() {
        return false;
    }
    unsafe {
        SetEvent(h);
        CloseHandle(h);
    }
    true
}

/// Run the switcher until `request_stop` is called. Returns false if another
/// switcher was already running.
pub fn run() -> bool {
    let mutex = unsafe { CreateMutexW(std::ptr::null_mut(), 1, wide(MUTEX_NAME).as_ptr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(mutex) };
        return false;
    }
    let stop = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, wide(STOP_NAME).as_ptr()) };
    unsafe { ResetEvent(stop) };
    log("started");

    let mut device: Option<hid::Device> = None;
    let mut applied: Option<String> = None; // full text of the profile on the mouse
    let mut warned_missing = false;
    let mut warned_empty = false;
    let mut last_errors: Vec<String> = Vec::new();

    loop {
        let settings = store::load_settings();
        let (profiles, errors) = store::load_profiles();
        if errors != last_errors {
            for e in &errors {
                log(&format!("profile error: {e}"));
            }
            last_errors = errors;
        }

        let running = procs::running_exes();
        let fg = procs::foreground_exe();
        match choose(&profiles, &settings.default_profile, fg.as_deref(), &running, settings.only_when_focused) {
            Some(target) => {
                warned_empty = false;
                if device.is_none() {
                    device = hid::Device::open();
                    match &device {
                        Some(d) => {
                            log(&format!("mouse connected (PID {:04X})", d.product_id));
                            applied = None;
                            warned_missing = false;
                        }
                        None if !warned_missing => {
                            log("mouse not found; waiting");
                            warned_missing = true;
                        }
                        None => {}
                    }
                }
                let text = target.to_text();
                if let Some(dev) = device.as_mut() {
                    if applied.as_deref() != Some(text.as_str()) {
                        match apply(dev, target) {
                            Ok(()) => {
                                log(&format!("applied profile '{}'", target.name));
                                applied = Some(text);
                            }
                            Err(e) => {
                                log(&format!("failed to apply '{}': {e}", target.name));
                                device = None;
                            }
                        }
                    }
                }
            }
            None if !warned_empty => {
                log("no profiles found; run `e9switch import` first");
                warned_empty = true;
            }
            None => {}
        }

        if unsafe { WaitForSingleObject(stop, settings.poll_ms as u32) } == WAIT_OBJECT_0 {
            log("stopped");
            unsafe {
                CloseHandle(stop);
                CloseHandle(mutex);
            }
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prof(name: &str, exes: &[&str]) -> Profile {
        Profile { name: name.into(), exes: exes.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn chooses_foreground_then_running_then_default() {
        let ps = vec![prof("Default", &[]), prof("A", &["a.exe"]), prof("B", &["b.exe"])];
        let running: HashSet<String> = ["a.exe", "b.exe"].iter().map(|s| s.to_string()).collect();
        assert_eq!(choose(&ps, "Default", Some("b.exe"), &running, false).unwrap().name, "B");
        assert_eq!(choose(&ps, "Default", Some("explorer.exe"), &running, false).unwrap().name, "A");
        assert_eq!(choose(&ps, "Default", None, &HashSet::new(), false).unwrap().name, "Default");
        // Focus mode: a game that is running but not in front doesn't count.
        assert_eq!(choose(&ps, "Default", Some("b.exe"), &running, true).unwrap().name, "B");
        assert_eq!(choose(&ps, "Default", Some("explorer.exe"), &running, true).unwrap().name, "Default");
    }
}
