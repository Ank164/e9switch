//! E9 Pro configuration protocol (decoded from the vendor app).
//!
//! Every command is a 32-byte feature report:
//!
//! ```text
//! [0] 0x06            report ID
//! [1] command
//! [2] sequence        increments per packet (filled in by hid::Device::send)
//! [3] part<<4 | total multi-part commands; 0x01 for single packets
//! [4] checksum        sum of all 32 bytes with this byte = 0
//! [5..] payload
//! ```
//!
//! Commands: 0A slot, 01 buttons, 02 DPI, 03 DPI colors, 04 polling,
//! 05 lift-off, 06 lighting, 07 power, 08 sensor, 09 debounce,
//! 11 macro prelude, 10 macro data.

use crate::hid::{REPORT_ID, REPORT_LEN};
use crate::profile::{Macro, Profile, NUM_BUTTONS};

pub type Packet = [u8; REPORT_LEN];

pub mod cmd {
    pub const BUTTONS: u8 = 0x01;
    pub const DPI: u8 = 0x02;
    pub const DPI_COLORS: u8 = 0x03;
    pub const POLLING: u8 = 0x04;
    pub const LIFT_OFF: u8 = 0x05;
    pub const LIGHTING: u8 = 0x06;
    pub const POWER: u8 = 0x07;
    pub const SENSOR: u8 = 0x08;
    pub const DEBOUNCE: u8 = 0x09;
    pub const SLOT: u8 = 0x0A;
    pub const MACRO_DATA: u8 = 0x10;
    pub const MACRO_PRELUDE: u8 = 0x11;
}

pub fn packet(command: u8, part: u8, total: u8, payload: &[u8]) -> Packet {
    assert!(payload.len() <= REPORT_LEN - 5, "payload too long");
    let mut p = [0u8; REPORT_LEN];
    p[0] = REPORT_ID;
    p[1] = command;
    p[3] = (part << 4) | (total & 0x0F);
    p[5..5 + payload.len()].copy_from_slice(payload);
    finalize(&mut p);
    p
}

/// Recompute the checksum (byte 4).
pub fn finalize(p: &mut Packet) {
    p[4] = 0;
    p[4] = p.iter().fold(0u8, |a, b| a.wrapping_add(*b));
}

/// Device code for a polling rate in Hz.
pub fn polling_code(hz: u16) -> u8 {
    match hz {
        0..=125 => 0x08,
        126..=250 => 0x04,
        251..=500 => 0x02,
        501..=1000 => 0x01,
        1001..=2000 => 0x11,
        2001..=4000 => 0x12,
        _ => 0x14,
    }
}

/// Encode one macro as device bytes (3 per event).
pub fn macro_bytes(m: &Macro) -> Vec<u8> {
    let mut out = Vec::with_capacity(m.events.len() * 3);
    for e in &m.events {
        let d = e.delay_ms.min(0x0FFF);
        let mut b0 = ((d >> 8) as u8 & 0x0F) | ((e.kind & 0x07) << 4);
        if e.release {
            b0 |= 0x80;
        }
        out.extend_from_slice(&[b0, d as u8, e.code]);
    }
    out
}

/// Packets for one macro slot. Long macros are split into 25-byte parts.
pub fn macro_packets(slot: u8, m: &Macro) -> Vec<Packet> {
    let data = macro_bytes(m);
    let total = data.len().div_ceil(25).max(1);
    let mut out = Vec::new();
    for part in 0..total {
        let chunk = &data[(part * 25).min(data.len())..((part + 1) * 25).min(data.len())];
        let mut payload = vec![chunk.len() as u8 + 1, slot];
        payload.extend_from_slice(chunk);
        out.push(packet(cmd::MACRO_DATA, part as u8, total as u8, &payload));
    }
    out
}

/// Macro slots referenced by the profile's buttons, in button order.
pub fn used_macro_slots(p: &Profile) -> Vec<u8> {
    let mut slots = Vec::new();
    for code in p.buttons {
        if code >> 16 == 0x90 {
            let s = ((code >> 8) & 0x0F) as u8;
            if !slots.contains(&s) {
                slots.push(s);
            }
        }
    }
    slots
}

/// Every packet needed to put a profile on the mouse, in the vendor app's
/// order.
pub fn profile_packets(p: &Profile) -> Vec<Packet> {
    // Buttons that play a macro use that macro's repeat setting.
    let mut synced = p.clone();
    synced.sync_macro_bindings();
    let p = &synced;
    let mut out = vec![packet(cmd::SLOT, 0, 1, &[p.slot])];

    // Buttons: 17 x 3 bytes, split 9 + 8.
    let mut keys = Vec::with_capacity(NUM_BUTTONS * 3);
    for code in p.buttons {
        keys.extend_from_slice(&[(code >> 16) as u8, (code >> 8) as u8, code as u8]);
    }
    out.push(packet(cmd::BUTTONS, 0, 2, &keys[..27]));
    out.push(packet(cmd::BUTTONS, 1, 2, &keys[27..]));

    // DPI: [level][mask][6 x u16 LE], X then Y.
    for (part, axis) in [&p.dpi_x, &p.dpi_y].into_iter().enumerate() {
        let mut d = vec![p.dpi_level, p.dpi_enabled_mask];
        for v in &axis[..6] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        out.push(packet(cmd::DPI, part as u8, 2, &d));
    }

    let mut colors = Vec::with_capacity(24);
    for c in p.dpi_colors {
        colors.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    out.push(packet(cmd::DPI_COLORS, 0, 1, &colors));

    out.push(packet(cmd::POLLING, 0, 1, &[polling_code(p.polling_hz)]));
    out.push(packet(cmd::LIFT_OFF, 0, 1, &[if p.lift_off == 1 { 1 } else { 2 }]));
    let bs = ((p.lighting_brightness.wrapping_add(1)) << 4) | (p.lighting_speed.wrapping_add(1) & 0x0F);
    out.push(packet(cmd::LIGHTING, 0, 1, &[0, p.lighting_mode, bs, p.lighting_on as u8]));
    out.push(packet(cmd::POWER, 0, 1, &[p.power_down_min, p.motion_wakeup as u8, p.lighting_off_while_moving as u8]));
    out.push(packet(cmd::SENSOR, 0, 1, &[p.angle_snap as u8, p.motion_sync as u8, p.ripple_control as u8]));
    out.push(packet(cmd::DEBOUNCE, 0, 1, &[p.debounce_ms]));

    let slots = used_macro_slots(p);
    if !slots.is_empty() {
        out.push(packet(cmd::MACRO_PRELUDE, 0, 1, &[0xFF]));
        for s in slots {
            let empty = Macro::default();
            out.extend(macro_packets(s, p.macros.get(&s).unwrap_or(&empty)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::MacroEvent;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    /// Compare a built packet with one captured from the vendor app, ignoring
    /// the sequence byte (and therefore the checksum, which covers it).
    fn same(p: &Packet, captured: &str) {
        let mut c = [0u8; REPORT_LEN];
        let h = hex(captured);
        c[..h.len()].copy_from_slice(&h);
        let mut a = *p;
        a[2] = c[2];
        finalize(&mut a);
        assert_eq!(a, c, "\nbuilt    {:02X?}\ncaptured {:02X?}", a, c);
    }

    #[test]
    fn checksum_matches_capture() {
        let mut p = packet(cmd::SLOT, 0, 1, &[1]);
        p[2] = 0x0B;
        finalize(&mut p);
        assert_eq!(&p[..6], &hex("06 0A 0B 01 1D 01")[..]);
    }

    #[test]
    fn macro_matches_capture() {
        let m = Macro {
            events: vec![
                MacroEvent { release: false, kind: 3, code: 0x1E, delay_ms: 1000 },
                MacroEvent { release: true, kind: 3, code: 0x1E, delay_ms: 0 },
            ],
            ..Default::default()
        };
        let ps = macro_packets(1, &m);
        assert_eq!(ps.len(), 1);
        same(&ps[0], "06 10 25 01 4B 07 01 33 E8 1E B0 00 1E");
    }

    #[test]
    fn long_macro_splits() {
        let ev = MacroEvent { release: false, kind: 3, code: 4, delay_ms: 10 };
        let m = Macro { events: vec![ev; 10], ..Default::default() }; // 30 bytes -> 2 parts
        let ps = macro_packets(2, &m);
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0][3], 0x02);
        assert_eq!(ps[1][3], 0x12);
        assert_eq!(ps[0][5], 26);
        assert_eq!(ps[1][5], 6);
    }
}
