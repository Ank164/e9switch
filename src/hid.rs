//! Minimal HID access for the E9 Pro's configuration interface, using the
//! Windows HID/SetupAPI directly (no external crates).
//!
//! The mouse enumerates as VID 0x04F3 with PID 0x026D/0x026E/0x026F. Its config
//! channel is the top-level collection on vendor usage page 0x000A that has
//! feature reports. Every command is a 32-byte feature report with ID 0x06, and
//! the mouse acknowledges each one with a GET_FEATURE that returns `06 01`.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;

pub const VID: u16 = 0x04F3;
pub const PIDS: [u16; 3] = [0x026D, 0x026E, 0x026F];
pub const REPORT_ID: u8 = 0x06;
pub const REPORT_LEN: usize = 32;

type Handle = *mut c_void;
const INVALID_HANDLE: Handle = -1isize as Handle;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

#[repr(C)]
struct DeviceInterfaceData {
    cb_size: u32,
    class_guid: Guid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
#[derive(Default)]
struct HiddAttributes {
    size: u32,
    vendor_id: u16,
    product_id: u16,
    version: u16,
}

#[repr(C)]
#[derive(Default)]
struct HidpCaps {
    usage: u16,
    usage_page: u16,
    input_len: u16,
    output_len: u16,
    feature_len: u16,
    reserved: [u16; 17],
    rest: [u16; 10],
}

#[link(name = "hid")]
extern "system" {
    fn HidD_GetHidGuid(g: *mut Guid);
    fn HidD_GetAttributes(h: Handle, a: *mut HiddAttributes) -> u8;
    fn HidD_GetPreparsedData(h: Handle, p: *mut *mut c_void) -> u8;
    fn HidD_FreePreparsedData(p: *mut c_void) -> u8;
    fn HidP_GetCaps(p: *mut c_void, c: *mut HidpCaps) -> i32;
    fn HidD_SetFeature(h: Handle, b: *mut c_void, l: u32) -> u8;
    fn HidD_GetFeature(h: Handle, b: *mut c_void, l: u32) -> u8;
}

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(g: *const Guid, e: *const u16, w: Handle, f: u32) -> Handle;
    fn SetupDiEnumDeviceInterfaces(
        s: Handle,
        d: *mut c_void,
        g: *const Guid,
        i: u32,
        did: *mut DeviceInterfaceData,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        s: Handle,
        did: *mut DeviceInterfaceData,
        buf: *mut c_void,
        sz: u32,
        req: *mut u32,
        di: *mut c_void,
    ) -> i32;
    fn SetupDiDestroyDeviceInfoList(s: Handle) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(n: *const u16, a: u32, s: u32, sa: *mut c_void, c: u32, f: u32, t: Handle) -> Handle;
    fn CloseHandle(h: Handle) -> i32;
}

const DIGCF_PRESENT: u32 = 0x2;
const DIGCF_DEVICEINTERFACE: u32 = 0x10;
const GENERIC_RW: u32 = 0x8000_0000 | 0x4000_0000;
const SHARE_RW: u32 = 0x1 | 0x2;
const OPEN_EXISTING: u32 = 3;

/// An open handle to the mouse's configuration collection.
pub struct Device {
    handle: Handle,
    pub product_id: u16,
    seq: u8,
}

unsafe impl Send for Device {}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Enumerate HID interface paths.
fn hid_paths() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut g = std::mem::zeroed::<Guid>();
        HidD_GetHidGuid(&mut g);
        let set = SetupDiGetClassDevsW(&g, std::ptr::null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID_HANDLE {
            return out;
        }
        let mut i = 0;
        loop {
            let mut did: DeviceInterfaceData = std::mem::zeroed();
            did.cb_size = std::mem::size_of::<DeviceInterfaceData>() as u32;
            if SetupDiEnumDeviceInterfaces(set, null_mut(), &g, i, &mut did) == 0 {
                break;
            }
            i += 1;
            let mut req = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &mut did, null_mut(), 0, &mut req, null_mut());
            if req == 0 {
                continue;
            }
            // SP_DEVICE_INTERFACE_DETAIL_DATA_W: DWORD cbSize + WCHAR path[]
            let mut buf = vec![0u8; req as usize + 2];
            *(buf.as_mut_ptr() as *mut u32) = if cfg!(target_pointer_width = "64") { 8 } else { 6 };
            if SetupDiGetDeviceInterfaceDetailW(set, &mut did, buf.as_mut_ptr() as _, req, &mut req, null_mut()) == 0 {
                continue;
            }
            let wide = std::slice::from_raw_parts(buf.as_ptr().add(4) as *const u16, (req as usize - 4) / 2);
            let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
            out.push(String::from_utf16_lossy(&wide[..end]));
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

impl Device {
    /// Find and open the E9 Pro's config collection. Returns None if the mouse
    /// isn't connected.
    pub fn open() -> Option<Device> {
        for path in hid_paths() {
            let lower = path.to_ascii_lowercase();
            if !lower.contains("vid_04f3") {
                continue;
            }
            let w = to_wide(&path);
            let h = unsafe { CreateFileW(w.as_ptr(), GENERIC_RW, SHARE_RW, null_mut(), OPEN_EXISTING, 0, null_mut()) };
            if h == INVALID_HANDLE {
                continue;
            }
            let mut attrs = HiddAttributes { size: std::mem::size_of::<HiddAttributes>() as u32, ..Default::default() };
            let mut caps = HidpCaps::default();
            let ok = unsafe {
                let mut pp = null_mut();
                let a = HidD_GetAttributes(h, &mut attrs) != 0;
                let c = HidD_GetPreparsedData(h, &mut pp) != 0 && {
                    let r = HidP_GetCaps(pp, &mut caps);
                    HidD_FreePreparsedData(pp);
                    r >= 0
                };
                a && c
            };
            if ok && attrs.vendor_id == VID && PIDS.contains(&attrs.product_id) && caps.usage_page == 0x000A && caps.feature_len > 0 {
                return Some(Device { handle: h, product_id: attrs.product_id, seq: 0 });
            }
            unsafe { CloseHandle(h) };
        }
        None
    }

    /// Send one already-built packet (byte 2 = sequence and byte 4 = checksum
    /// are filled in here) and wait for the mouse's acknowledgement.
    ///
    /// Mirrors the vendor app: write, wait 60 ms, read back; a nonzero byte 1
    /// is an ack. Up to 4 attempts.
    pub fn send(&mut self, packet: &[u8; REPORT_LEN]) -> Result<(), String> {
        let mut p = *packet;
        self.seq = self.seq.wrapping_add(1);
        p[2] = self.seq;
        crate::protocol::finalize(&mut p);
        for _ in 0..4 {
            let mut w = p;
            let ok = unsafe { HidD_SetFeature(self.handle, w.as_mut_ptr() as _, REPORT_LEN as u32) } != 0;
            if !ok {
                return Err(format!("write failed for command {:02X} (mouse unplugged?)", p[1]));
            }
            sleep(Duration::from_millis(60));
            let mut r = [0u8; REPORT_LEN];
            r[0] = REPORT_ID;
            let got = unsafe { HidD_GetFeature(self.handle, r.as_mut_ptr() as _, REPORT_LEN as u32) } != 0;
            if got && r[1] != 0 {
                return Ok(());
            }
        }
        Err(format!("no acknowledgement for command {:02X}", p[1]))
    }

    pub fn send_all(&mut self, packets: &[[u8; REPORT_LEN]]) -> Result<(), String> {
        for p in packets {
            self.send(p)?;
        }
        Ok(())
    }
}
