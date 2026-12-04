//! Import the vendor app's `.psf` profile files (UTF-16 INI).

use crate::keys::VK_TO_DEVICE;
use crate::profile::{Macro, MacroEvent, Profile, NUM_BUTTONS, NUM_DPI};
use std::collections::HashMap;
use std::path::Path;

const POLLING_HZ: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

pub fn read_utf16(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let body = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(&bytes);
    let units: Vec<u16> = body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Ok(String::from_utf16_lossy(&units))
}

fn hexv(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim(), 16).ok()
}

/// Convert the vendor's 4-byte macro records into device events.
/// Record: [vk][flags 0x80=release][b2][b3]; vk 0x03 = delay of (b1<<16|b2<<8|b3) ms
/// applied to the preceding event.
pub fn convert_actions(hex: &str, count: usize) -> Vec<MacroEvent> {
    let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
    let recs: Vec<[u8; 4]> = bytes.chunks_exact(4).take(count).map(|c| [c[0], c[1], c[2], c[3]]).collect();
    let mut out = Vec::new();
    for (i, r) in recs.iter().enumerate() {
        if r[0] == 0x03 {
            continue;
        }
        let delay = match recs.get(i + 1) {
            Some(n) if n[0] == 0x03 => ((n[1] as u32) << 16 | (n[2] as u32) << 8 | n[3] as u32).min(0xFFF) as u16,
            _ => 0,
        };
        let Some((kind, code)) = vk_to_event(r[0], r[3]) else { continue };
        out.push(MacroEvent { release: r[1] & 0x80 != 0, kind, code, delay_ms: delay });
    }
    out
}

/// Windows virtual-key code -> macro event (kind, code), the same way the
/// vendor app does it. `extra` is only used by wheel events.
pub fn vk_to_event(vk: u8, extra: u8) -> Option<(u8, u8)> {
    let dc = VK_TO_DEVICE[vk as usize];
    Some(match dc {
        0 => return None,
        0x01..=0x90 => (3, dc),
        0x91..=0xE7 => (2, 1u8 << (dc & 7)),
        0xF0..=0xF4 => (1, 1u8 << (dc & 7)),
        0xF5 => (4, extra),
        0xF6 => (5, extra),
        0xF7 => (6, extra),
        _ => return None,
    })
}

pub fn import(path: &Path) -> Result<Profile, String> {
    let text = read_utf16(path)?;
    let mut kv: HashMap<String, String> = HashMap::new();
    let mut p = Profile::default();
    p.macros.clear();

    // Per-key sections: keys inside a KeyN block refer to button N.
    let mut cur_key: Option<usize> = None;
    let mut key_action_num: HashMap<usize, usize> = HashMap::new();
    let mut key_actions: HashMap<usize, String> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if let Some(rest) = k.strip_prefix("Key").and_then(|r| r.strip_suffix("Name")) {
            if let Ok(n) = rest.parse::<usize>() {
                cur_key = Some(n);
            }
        }
        match (k, cur_key) {
            ("MacroActionNum", Some(n)) => {
                key_action_num.insert(n, v.parse().unwrap_or(0));
            }
            ("AllAction", Some(n)) => {
                key_actions.insert(n, v.to_string());
            }
            _ => {
                kv.entry(k.to_string()).or_insert_with(|| v.to_string());
            }
        }
    }
    let get = |k: &str| kv.get(k).map(|s| s.as_str());
    let dec = |k: &str| get(k).and_then(|v| v.parse::<u32>().ok());

    if let Some(n) = get("ProfileName") {
        p.name = n.to_string();
    }
    p.exes = (0..3)
        .filter_map(|i| get(&format!("GameFile{i}")))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();

    for i in 0..NUM_DPI {
        if let Some(v) = get(&format!("XYSetting{}ValueX", i + 1)).and_then(hexv) {
            p.dpi_x[i] = v as u16;
        }
        if let Some(v) = get(&format!("XYSetting{}ValueY", i + 1)).and_then(hexv) {
            p.dpi_y[i] = v as u16;
        }
        if let Some(v) = get(&format!("DPILevelIndication{i}Valuer")).and_then(hexv) {
            p.dpi_colors[i] = v;
        }
    }
    if let Some(v) = get("CurrentDPILevelValue").and_then(hexv) {
        p.dpi_level = v as u8;
    }
    if let Some(v) = get("DPIOffOnFlagValue").and_then(hexv) {
        p.dpi_enabled_mask = v as u8;
    }
    if let Some(v) = get("PollingRateValue") {
        let idx = v.get(0..2).and_then(hexv).unwrap_or(2) as usize;
        p.polling_hz = POLLING_HZ[idx.min(POLLING_HZ.len() - 1)];
    }
    if let Some(v) = dec("LiftDetectionHeight") {
        p.lift_off = v as u8;
    }
    if let Some(v) = dec("KeyDebounce") {
        p.debounce_ms = v as u8;
    }
    if let Some(v) = dec("PowerDownTime") {
        p.power_down_min = v as u8;
    }
    if let Some(v) = dec("MotionWakeup") {
        p.motion_wakeup = v != 0;
    }
    if let Some(v) = dec("MoveLightingOnOffMode") {
        p.lighting_off_while_moving = v != 0;
    }
    if let Some(v) = dec("AngleSnap") {
        p.angle_snap = v != 0;
    }
    if let Some(v) = dec("MotionSync") {
        p.motion_sync = v != 0;
    }
    if let Some(v) = dec("RippleControl") {
        p.ripple_control = v != 0;
    }

    // Lighting: per-mode speed/brightness lists indexed by the mode number.
    if let Some(mode) = get("Lighting1ModeValue").and_then(|v| v.get(0..2)).and_then(hexv) {
        p.lighting_mode = mode as u8;
        let pick = |k: &str| -> Option<u8> {
            get(k)?.split('|').nth(mode as usize).and_then(|s| hexv(s)).map(|v| v as u8)
        };
        if let Some(v) = pick("Lighting1Speed") {
            p.lighting_speed = v;
        }
        if let Some(v) = pick("Lighting1Brightness") {
            p.lighting_brightness = v;
        }
    }
    if let Some(v) = get("Lighting1OffOn").and_then(hexv) {
        p.lighting_on = v != 0;
    }

    for i in 0..NUM_BUTTONS {
        if let Some(v) = get(&format!("Key{i}Value")).and_then(hexv) {
            p.buttons[i] = v;
            if v >> 16 == 0x90 {
                let slot = ((v >> 8) & 0x0F) as u8;
                let events = convert_actions(key_actions.get(&i).map(|s| s.as_str()).unwrap_or(""), *key_action_num.get(&i).unwrap_or(&0));
                let (mode, count) = (((v >> 12) & 0xF) as u8, (v & 0xFF) as u8);
                p.macros.entry(slot).or_insert(Macro { events, mode, count });
            }
        }
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_vendor_macro() {
        let ev = convert_actions("31000000030003E831800000", 3);
        assert_eq!(
            ev,
            vec![
                MacroEvent { release: false, kind: 3, code: 0x1E, delay_ms: 1000 },
                MacroEvent { release: true, kind: 3, code: 0x1E, delay_ms: 0 },
            ]
        );
    }
}
