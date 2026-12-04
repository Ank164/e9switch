//! Key naming for HID keyboard usages, and the vendor app's VK -> device map.

include!("vkmap.inc");

pub const NAMES: &[(u8, &str)] = &[
    (0x04, "A"), (0x05, "B"), (0x06, "C"), (0x07, "D"), (0x08, "E"), (0x09, "F"), (0x0A, "G"),
    (0x0B, "H"), (0x0C, "I"), (0x0D, "J"), (0x0E, "K"), (0x0F, "L"), (0x10, "M"), (0x11, "N"),
    (0x12, "O"), (0x13, "P"), (0x14, "Q"), (0x15, "R"), (0x16, "S"), (0x17, "T"), (0x18, "U"),
    (0x19, "V"), (0x1A, "W"), (0x1B, "X"), (0x1C, "Y"), (0x1D, "Z"),
    (0x1E, "1"), (0x1F, "2"), (0x20, "3"), (0x21, "4"), (0x22, "5"), (0x23, "6"), (0x24, "7"),
    (0x25, "8"), (0x26, "9"), (0x27, "0"),
    (0x28, "Enter"), (0x29, "Esc"), (0x2A, "Backspace"), (0x2B, "Tab"), (0x2C, "Space"),
    (0x2D, "Minus"), (0x2E, "Equal"), (0x2F, "LeftBracket"), (0x30, "RightBracket"),
    (0x31, "Backslash"), (0x33, "Semicolon"), (0x34, "Quote"), (0x35, "Grave"), (0x36, "Comma"),
    (0x37, "Period"), (0x38, "Slash"), (0x39, "CapsLock"),
    (0x3A, "F1"), (0x3B, "F2"), (0x3C, "F3"), (0x3D, "F4"), (0x3E, "F5"), (0x3F, "F6"),
    (0x40, "F7"), (0x41, "F8"), (0x42, "F9"), (0x43, "F10"), (0x44, "F11"), (0x45, "F12"),
    (0x46, "PrintScreen"), (0x47, "ScrollLock"), (0x48, "Pause"), (0x49, "Insert"), (0x4A, "Home"),
    (0x4B, "PageUp"), (0x4C, "Delete"), (0x4D, "End"), (0x4E, "PageDown"), (0x4F, "Right"),
    (0x50, "Left"), (0x51, "Down"), (0x52, "Up"), (0x53, "NumLock"),
    (0x54, "KpSlash"), (0x55, "KpStar"), (0x56, "KpMinus"), (0x57, "KpPlus"), (0x58, "KpEnter"),
    (0x59, "Kp1"), (0x5A, "Kp2"), (0x5B, "Kp3"), (0x5C, "Kp4"), (0x5D, "Kp5"), (0x5E, "Kp6"),
    (0x5F, "Kp7"), (0x60, "Kp8"), (0x61, "Kp9"), (0x62, "Kp0"), (0x63, "KpPeriod"), (0x65, "Menu"),
];

/// Modifier names; in macros these are event type 2 with a bitmask code.
pub const MODIFIERS: &[(u8, &str)] = &[
    (0x01, "LCtrl"), (0x02, "LShift"), (0x04, "LAlt"), (0x08, "LWin"),
    (0x10, "RCtrl"), (0x20, "RShift"), (0x40, "RAlt"), (0x80, "RWin"),
];

/// Mouse button names; in macros these are event type 1 with a bitmask code.
pub const MOUSE: &[(u8, &str)] = &[
    (0x01, "MouseLeft"), (0x02, "MouseRight"), (0x04, "MouseMiddle"), (0x08, "MouseBack"), (0x10, "MouseForward"),
];

pub fn hid_name(code: u8) -> String {
    NAMES.iter().find(|(c, _)| *c == code).map(|(_, n)| n.to_string()).unwrap_or_else(|| format!("0x{code:02X}"))
}

pub fn hid_from_name(name: &str) -> Option<u8> {
    if let Some(h) = name.strip_prefix("0x") {
        return u8::from_str_radix(h, 16).ok();
    }
    NAMES.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(c, _)| *c)
}

/// Name for a macro event (kind, code), as written in profile files.
pub fn event_name(kind: u8, code: u8) -> String {
    let table = match kind {
        3 => return hid_name(code),
        2 => MODIFIERS,
        1 => MOUSE,
        _ => &[][..],
    };
    table.iter().find(|(c, _)| *c == code).map(|(_, n)| n.to_string()).unwrap_or_else(|| format!("t{kind}:0x{code:02X}"))
}

/// Parse a macro event key name back into (kind, code).
pub fn event_from_name(name: &str) -> Option<(u8, u8)> {
    if let Some(rest) = name.strip_prefix('t') {
        if let Some((k, c)) = rest.split_once(':') {
            let k = crate::profile::parse_num(k)? as u8;
            let c = crate::profile::parse_num(c)? as u8;
            return Some((k, c));
        }
    }
    for (kind, table) in [(2u8, MODIFIERS), (1u8, MOUSE)] {
        if let Some((c, _)) = table.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)) {
            return Some((kind, *c));
        }
    }
    hid_from_name(name).map(|c| (3, c))
}
