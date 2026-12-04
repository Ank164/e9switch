//! Where profiles and settings live: %APPDATA%\E9Switch\
//!
//!   settings.ini      default profile, poll interval
//!   profiles\*.ini    one file per profile
//!   e9switch.log      background log

use crate::profile::Profile;
use std::path::PathBuf;

pub struct Settings {
    pub default_profile: String,
    pub poll_ms: u64,
    /// true: a game's profile is active only while its window is in front.
    /// false: active as long as the game is running.
    pub only_when_focused: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { default_profile: "Default".into(), poll_ms: 500, only_when_focused: true }
    }
}

pub fn root() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("E9Switch")
}

pub fn profiles_dir() -> PathBuf {
    root().join("profiles")
}

pub fn log_path() -> PathBuf {
    root().join("e9switch.log")
}

/// Profile the settings window wants previewed on the mouse ("" = none).
/// Only honoured while the settings window is open (see `app`).
pub fn preview_path() -> PathBuf {
    root().join("preview.txt")
}

pub fn write_preview(name: Option<&str>) {
    let _ = std::fs::create_dir_all(root());
    let _ = std::fs::write(preview_path(), name.unwrap_or(""));
}

pub fn read_preview() -> Option<String> {
    let s = std::fs::read_to_string(preview_path()).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

pub fn load_settings() -> Settings {
    let mut s = Settings::default();
    if let Ok(text) = std::fs::read_to_string(root().join("settings.ini")) {
        for line in text.lines() {
            let line = line.split('#').next().unwrap().trim();
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "default_profile" => s.default_profile = v.trim().to_string(),
                    "poll_ms" => s.poll_ms = v.trim().parse().unwrap_or(500).max(200),
                    "only_when_focused" => s.only_when_focused = v.trim() != "0",
                    _ => {}
                }
            }
        }
    }
    s
}

pub fn save_settings(s: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(root())?;
    std::fs::write(
        root().join("settings.ini"),
        format!(
            "# E9Switch settings\n\
             # Profile used when no linked game is running.\n\
             default_profile = {}\n\
             # How often to check running programs, in milliseconds.\n\
             poll_ms = {}\n\
             # 1 = a game's profile only while its window is in front, 0 = while it is running.\n\
             only_when_focused = {}\n",
            s.default_profile, s.poll_ms, s.only_when_focused as u8
        ),
    )
}

/// Load every profile, sorted by name. Bad files are reported, not fatal.
pub fn load_profiles() -> (Vec<Profile>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    if let Ok(rd) = std::fs::read_dir(profiles_dir()) {
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("ini") {
                continue;
            }
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Profile::from_text(&t)) {
                Ok(p) => out.push(p),
                Err(err) => errors.push(format!("{}: {err}", path.display())),
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    (out, errors)
}

pub fn file_name_for(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("{}.ini", safe.trim())
}

pub fn save_profile(p: &Profile) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(profiles_dir())?;
    let path = profiles_dir().join(file_name_for(&p.name));
    std::fs::write(&path, p.to_text())?;
    Ok(path)
}
