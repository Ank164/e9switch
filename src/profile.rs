//! Profile model and its on-disk text format.
//!
//! One profile per file, `<name>.ini`, in plain UTF-8 so it can be edited by
//! hand. Every mouse setting lives in the profile, so each game can have its
//! own bindings, macros, DPI, lighting and sensor options.

use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const NUM_BUTTONS: usize = 17;
pub const NUM_DPI: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct MacroEvent {
    /// true = key/button released, false = pressed.
    pub release: bool,
    /// Device event type (high nibble of the first byte, without the release
    /// bit). 3 = keyboard key (code is a HID usage).
    pub kind: u8,
    pub code: u8,
    /// Delay after this event, in milliseconds (0..=4095).
    pub delay_ms: u16,
}

/// What a button does with its macro.
pub const REPEAT_WHILE_HELD: u8 = 1;
pub const REPEAT_TIMES: u8 = 2;
pub const REPEAT_TOGGLE: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Macro {
    pub events: Vec<MacroEvent>,
    /// REPEAT_WHILE_HELD, REPEAT_TIMES (play `count` times) or REPEAT_TOGGLE
    /// (repeat until the button is pressed again).
    pub mode: u8,
    pub count: u8,
}

impl Default for Macro {
    fn default() -> Self {
        Macro { events: vec![], mode: REPEAT_TIMES, count: 1 }
    }
}

impl Macro {
    /// Binding code for a button that plays this macro from `slot`:
    /// 90 [mode<<4 | slot] [count].
    pub fn binding(&self, slot: u8) -> u32 {
        let count = if self.mode == REPEAT_TIMES { self.count.max(1) } else { 0 };
        0x900000 | (self.mode as u32 & 0xF) << 12 | (slot as u32 & 0xF) << 8 | count as u32
    }

    pub fn repeat_text(&self) -> String {
        match self.mode {
            REPEAT_WHILE_HELD => "held".into(),
            REPEAT_TOGGLE => "toggle".into(),
            _ => self.count.max(1).to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    /// Programs that activate this profile: a full path (matches that exact
    /// file) or a bare exe name (matches it in any folder). Empty = not linked.
    pub exes: Vec<String>,
    /// Onboard slot to select before uploading (the vendor app uses 0..4).
    pub slot: u8,

    /// 3-byte binding codes, button 0..16 (same numbers as the vendor app).
    pub buttons: [u32; NUM_BUTTONS],

    pub dpi_level: u8,
    pub dpi_enabled_mask: u8,
    pub dpi_x: [u16; NUM_DPI],
    pub dpi_y: [u16; NUM_DPI],
    pub dpi_colors: [u32; NUM_DPI],

    pub polling_hz: u16,
    /// Lift-off distance setting (1 or 2, as in the vendor app).
    pub lift_off: u8,
    /// Button debounce in milliseconds.
    pub debounce_ms: u8,

    pub lighting_mode: u8,
    /// 0-based brightness step.
    pub lighting_brightness: u8,
    /// 0-based speed step.
    pub lighting_speed: u8,
    pub lighting_on: bool,

    pub angle_snap: bool,
    pub motion_sync: bool,
    pub ripple_control: bool,

    /// Minutes of inactivity before the mouse sleeps.
    pub power_down_min: u8,
    pub motion_wakeup: bool,
    pub lighting_off_while_moving: bool,

    /// Macros keyed by macro slot (1..15). A button plays one with the
    /// binding code 90 LS 00, where S is the slot and L the loop mode.
    pub macros: BTreeMap<u8, Macro>,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            name: "Default".into(),
            exes: vec![],
            slot: 0,
            buttons: [
                0x700027, 0x70001E, 0x70001F, 0x700020, 0x700021, 0x700022, 0x700023, 0x700024, 0x700025,
                0x700807, 0x101000, 0x100800, 0x100100, 0x100200, 0x100400, 0x102000, 0x104000,
            ],
            dpi_level: 1,
            dpi_enabled_mask: 0x3F,
            dpi_x: [0x07, 0x0B, 0x0F, 0x17, 0x1F, 0x3F, 0x7F, 0xE3],
            dpi_y: [0x07, 0x0B, 0x0F, 0x17, 0x1F, 0x3F, 0x7F, 0xE3],
            dpi_colors: [0xFF0000, 0x0000FF, 0x00FF00, 0xFFFF00, 0x00FFFF, 0xFF00FF, 0xE26B0A, 0xFFFFFF],
            polling_hz: 500,
            lift_off: 2,
            debounce_ms: 2,
            lighting_mode: 1,
            lighting_brightness: 3,
            lighting_speed: 1,
            lighting_on: true,
            angle_snap: false,
            motion_sync: true,
            ripple_control: false,
            power_down_min: 20,
            motion_wakeup: true,
            lighting_off_while_moving: true,
            macros: BTreeMap::new(),
        }
    }
}

/// Human-readable names for common binding codes (for comments only).
pub fn binding_name(code: u32) -> Option<String> {
    let fixed = match code {
        0x100100 => "Left Button",
        0x100200 => "Right Button",
        0x100400 => "Middle Button",
        0x100800 => "Backward",
        0x101000 => "Forward",
        0x102000 => "Wheel Up",
        0x104000 => "Wheel Down",
        0x400200 => "DPI+",
        0x400300 => "DPI-",
        _ => "",
    };
    if !fixed.is_empty() {
        return Some(fixed.into());
    }
    match code >> 16 {
        0x70 => {
            let mods = (code >> 8) & 0xFF;
            let key = crate::keys::hid_name((code & 0xFF) as u8);
            let mut s = String::new();
            for (bit, n) in [(0x01, "Ctrl+"), (0x02, "Shift+"), (0x04, "Alt+"), (0x08, "Win+")] {
                if mods & bit != 0 {
                    s.push_str(n);
                }
            }
            Some(s + &key)
        }
        0x90 => {
            let how = match (code >> 12) & 0xF {
                1 => "repeat while held".to_string(),
                2 => format!("play {} time(s)", code & 0xFF),
                4 => "repeat until pressed again".to_string(),
                m => format!("mode {m}"),
            };
            Some(format!("Macro {}, {how}", (code >> 8) & 0xF))
        }
        _ => None,
    }
}

fn hex_list(v: impl IntoIterator<Item = String>) -> String {
    v.into_iter().collect::<Vec<_>>().join(", ")
}

impl Profile {
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        let b = |v: bool| if v { "1" } else { "0" };
        writeln!(s, "# E9 Pro profile. Lines starting with # are comments.").unwrap();
        writeln!(s, "[profile]").unwrap();
        writeln!(s, "name = {}", self.name).unwrap();
        writeln!(s, "# One `exe =` line per program: a full path (that exact file) or just a name (any folder).").unwrap();
        for e in &self.exes {
            writeln!(s, "exe = {e}").unwrap();
        }
        writeln!(s, "slot = {}", self.slot).unwrap();
        writeln!(s).unwrap();
        writeln!(s, "[dpi]").unwrap();
        writeln!(s, "level = {}", self.dpi_level).unwrap();
        writeln!(s, "enabled_mask = 0x{:02X}", self.dpi_enabled_mask).unwrap();
        writeln!(s, "x = {}", hex_list(self.dpi_x.iter().map(|v| format!("0x{v:04X}")))).unwrap();
        writeln!(s, "y = {}", hex_list(self.dpi_y.iter().map(|v| format!("0x{v:04X}")))).unwrap();
        writeln!(s, "colors = {}", hex_list(self.dpi_colors.iter().map(|v| format!("{v:06X}")))).unwrap();
        writeln!(s).unwrap();
        writeln!(s, "[sensor]").unwrap();
        writeln!(s, "polling_hz = {}", self.polling_hz).unwrap();
        writeln!(s, "lift_off = {}", self.lift_off).unwrap();
        writeln!(s, "debounce_ms = {}", self.debounce_ms).unwrap();
        writeln!(s, "angle_snap = {}", b(self.angle_snap)).unwrap();
        writeln!(s, "motion_sync = {}", b(self.motion_sync)).unwrap();
        writeln!(s, "ripple_control = {}", b(self.ripple_control)).unwrap();
        writeln!(s).unwrap();
        writeln!(s, "[power]").unwrap();
        writeln!(s, "power_down_min = {}", self.power_down_min).unwrap();
        writeln!(s, "motion_wakeup = {}", b(self.motion_wakeup)).unwrap();
        writeln!(s, "lighting_off_while_moving = {}", b(self.lighting_off_while_moving)).unwrap();
        writeln!(s).unwrap();
        writeln!(s, "[lighting]").unwrap();
        writeln!(s, "on = {}", b(self.lighting_on)).unwrap();
        writeln!(s, "mode = {}", self.lighting_mode).unwrap();
        writeln!(s, "brightness = {}", self.lighting_brightness).unwrap();
        writeln!(s, "speed = {}", self.lighting_speed).unwrap();
        writeln!(s).unwrap();
        writeln!(s, "[buttons]").unwrap();
        for (i, code) in self.buttons.iter().enumerate() {
            match binding_name(*code) {
                Some(n) => writeln!(s, "{i} = {code:06X}    # {n}").unwrap(),
                None => writeln!(s, "{i} = {code:06X}").unwrap(),
            }
        }
        for (slot, m) in &self.macros {
            writeln!(s).unwrap();
            writeln!(s, "[macro {slot}]").unwrap();
            writeln!(s, "# repeat: held (while the button is held), toggle (until pressed again), or a number of plays").unwrap();
            writeln!(s, "repeat = {}", m.repeat_text()).unwrap();
            writeln!(s, "# One event per line: down|up <key> [delay ms after it]. Keys: A, 1, F5, LCtrl, MouseLeft, 0xNN ...").unwrap();
            for e in &m.events {
                let dir = if e.release { "up" } else { "down" };
                let key = crate::keys::event_name(e.kind, e.code);
                writeln!(s, "{dir} {key} {}", e.delay_ms).unwrap();
            }
        }
        s
    }

    pub fn from_text(text: &str) -> Result<Profile, String> {
        let mut p = Profile::default();
        p.macros.clear();
        let mut section = String::new();
        let mut repeat_set = std::collections::HashSet::new();
        for (ln, raw) in text.lines().enumerate() {
            // `exe =` values are paths, which may contain '#': no comment stripping.
            let is_exe = section == "profile"
                && raw.trim_start().strip_prefix("exe").is_some_and(|r| r.trim_start().starts_with('='));
            let line = if is_exe { raw.trim() } else { raw.split('#').next().unwrap().trim() };
            if line.is_empty() {
                continue;
            }
            let err = |m: &str| format!("line {}: {m}: {raw}", ln + 1);
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_lowercase();
                if let Some(n) = section.strip_prefix("macro ") {
                    let slot: u8 = n.trim().parse().map_err(|_| err("bad macro slot"))?;
                    if slot == 0 || slot > 15 {
                        return Err(err("macro slot must be 1..15"));
                    }
                    p.macros.insert(slot, Macro::default());
                }
                continue;
            }
            if let Some(slot) = section.strip_prefix("macro ").and_then(|n| n.trim().parse::<u8>().ok()) {
                let m = p.macros.get_mut(&slot).unwrap();
                if let Some(v) = line.strip_prefix("repeat").and_then(|r| r.trim_start().strip_prefix('=')) {
                    let v = v.trim().to_lowercase();
                    (m.mode, m.count) = match v.as_str() {
                        "held" => (REPEAT_WHILE_HELD, 0),
                        "toggle" => (REPEAT_TOGGLE, 0),
                        "once" => (REPEAT_TIMES, 1),
                        n => (REPEAT_TIMES, n.parse::<u8>().ok().filter(|&c| c > 0).ok_or_else(|| err("repeat must be held, toggle or a number 1-255"))?),
                    };
                    repeat_set.insert(slot);
                    continue;
                }
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() < 2 {
                    return Err(err("expected: down|up <key> [delay]"));
                }
                let release = match parts[0] {
                    "down" => false,
                    "up" => true,
                    _ => return Err(err("expected down or up")),
                };
                let (kind, code) = crate::keys::event_from_name(parts[1]).ok_or_else(|| err("unknown key"))?;
                let delay_ms = parts.get(2).map(|d| parse_num(d)).unwrap_or(Some(0)).ok_or_else(|| err("bad delay"))?;
                if delay_ms > 0x0FFF {
                    return Err(err("delay must be 4095 ms or less"));
                }
                m.events.push(MacroEvent { release, kind, code, delay_ms: delay_ms as u16 });
                continue;
            }
            let (k, v) = line.split_once('=').ok_or_else(|| err("expected key = value"))?;
            let (k, v) = (k.trim().to_lowercase(), v.trim());
            let num = |v: &str| parse_num(v).ok_or_else(|| err("bad number"));
            let list = |v: &str, hex: bool| -> Result<Vec<u32>, String> {
                v.split(',').map(|x| {
                    let x = x.trim();
                    if hex { u32::from_str_radix(x.trim_start_matches("0x"), 16).ok() } else { parse_num(x) }
                }.ok_or_else(|| err("bad list value"))).collect()
            };
            match (section.as_str(), k.as_str()) {
                ("profile", "name") => p.name = v.to_string(),
                ("profile", "exe") => {
                    if v.contains(['\\', '/']) {
                        // A full path (may contain commas).
                        p.exes.push(v.to_string());
                    } else {
                        // Bare names; older files list several separated by commas.
                        p.exes.extend(v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
                    }
                }
                ("profile", "slot") => p.slot = num(v)? as u8,
                ("dpi", "level") => p.dpi_level = num(v)? as u8,
                ("dpi", "enabled_mask") => p.dpi_enabled_mask = num(v)? as u8,
                ("dpi", "x") | ("dpi", "y") => {
                    let l = list(v, false)?;
                    if l.len() != NUM_DPI {
                        return Err(err("need 8 DPI values"));
                    }
                    let dst = if k == "x" { &mut p.dpi_x } else { &mut p.dpi_y };
                    for (d, s) in dst.iter_mut().zip(l) {
                        *d = s as u16;
                    }
                }
                ("dpi", "colors") => {
                    let l = list(v, true)?;
                    if l.len() != NUM_DPI {
                        return Err(err("need 8 colors"));
                    }
                    p.dpi_colors.copy_from_slice(&l);
                }
                ("sensor", "polling_hz") => p.polling_hz = num(v)? as u16,
                ("sensor", "lift_off") => p.lift_off = num(v)? as u8,
                ("sensor", "debounce_ms") => p.debounce_ms = num(v)? as u8,
                ("sensor", "angle_snap") => p.angle_snap = num(v)? != 0,
                ("sensor", "motion_sync") => p.motion_sync = num(v)? != 0,
                ("sensor", "ripple_control") => p.ripple_control = num(v)? != 0,
                ("power", "power_down_min") => p.power_down_min = num(v)? as u8,
                ("power", "motion_wakeup") => p.motion_wakeup = num(v)? != 0,
                ("power", "lighting_off_while_moving") => p.lighting_off_while_moving = num(v)? != 0,
                ("lighting", "on") => p.lighting_on = num(v)? != 0,
                ("lighting", "mode") => p.lighting_mode = num(v)? as u8,
                ("lighting", "brightness") => p.lighting_brightness = num(v)? as u8,
                ("lighting", "speed") => p.lighting_speed = num(v)? as u8,
                ("buttons", idx) => {
                    let i: usize = idx.parse().map_err(|_| err("bad button number"))?;
                    if i >= NUM_BUTTONS {
                        return Err(err("button number out of range"));
                    }
                    p.buttons[i] = u32::from_str_radix(v.trim_start_matches("0x"), 16).map_err(|_| err("bad binding code"))?;
                }
                _ => return Err(err("unknown setting")),
            }
        }
        // Older files keep the repeat mode only in the button codes.
        for (slot, m) in p.macros.iter_mut() {
            if !repeat_set.contains(slot) {
                if let Some(code) = p.buttons.iter().find(|&&c| c >> 16 == 0x90 && ((c >> 8) & 0xF) as u8 == *slot) {
                    m.mode = ((code >> 12) & 0xF) as u8;
                    m.count = (code & 0xFF) as u8;
                }
            }
        }
        p.sync_macro_bindings();
        Ok(p)
    }

    /// Rewrite every macro button's code from its macro's repeat setting, so
    /// all buttons playing a macro behave the same.
    pub fn sync_macro_bindings(&mut self) {
        for code in self.buttons.iter_mut() {
            if *code >> 16 == 0x90 {
                let slot = ((*code >> 8) & 0xF) as u8;
                if let Some(m) = self.macros.get(&slot) {
                    *code = m.binding(slot);
                }
            }
        }
    }
}

pub fn parse_num(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trip() {
        let mut p = Profile::default();
        p.name = "Test".into();
        p.exes = vec!["game.exe".into(), r"D:\Games\My Game, Deluxe #2\Game.exe".into()];
        p.macros.insert(1, Macro {
            events: vec![
                MacroEvent { release: false, kind: 3, code: 0x1E, delay_ms: 1000 },
                MacroEvent { release: true, kind: 3, code: 0x1E, delay_ms: 0 },
            ],
            mode: REPEAT_WHILE_HELD,
            count: 0,
        });
        p.buttons[1] = 0x901100;
        let back = Profile::from_text(&p.to_text()).unwrap();
        assert_eq!(p, back);
    }

    #[test]
    fn reads_old_comma_separated_exe_line() {
        let p = Profile::from_text("[profile]\nname = X\nexe = a.exe, b.exe\n").unwrap();
        assert_eq!(p.exes, vec!["a.exe", "b.exe"]);
    }
}
