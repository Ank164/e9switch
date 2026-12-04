//! Import profiles from the vendor E9PRO app.

use crate::{psf, store};
use std::path::PathBuf;

pub fn vendor_dir() -> PathBuf {
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    if let Ok(rd) = std::fs::read_dir(&appdata) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("GamingMouseData") {
                return e.path().join("config");
            }
        }
    }
    appdata.join("GamingMouseData20251020B").join("config")
}

pub fn import(dir: Option<String>) -> Result<Vec<String>, String> {
    let mut msgs = Vec::new();
    let dir = dir.map(PathBuf::from).unwrap_or_else(vendor_dir);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("psf")))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("no .psf files in {}", dir.display()));
    }
    let (existing, _) = store::load_profiles();
    let mut settings = store::load_settings();
    let mut first = None;
    for f in files {
        let mut p = psf::import(&f)?;
        let slot = f.file_stem().and_then(|s| s.to_str()).and_then(|s| s.trim_start_matches("default").parse::<u8>().ok());
        p.slot = slot.unwrap_or(0).min(4);
        if existing.iter().any(|e| e.name.eq_ignore_ascii_case(&p.name)) {
            msgs.push(format!("skipped {} (profile '{}' already exists)", f.display(), p.name));
            continue;
        }
        let path = store::save_profile(&p).map_err(|e| e.to_string())?;
        msgs.push(format!("imported {} -> {}", f.display(), path.display()));
        first.get_or_insert(p.name.clone());
    }
    let has_default = existing.iter().any(|e| e.name.eq_ignore_ascii_case(&settings.default_profile));
    if !has_default {
        if let Some(name) = first {
            settings.default_profile = name;
        }
    }
    store::save_settings(&settings).map_err(|e| e.to_string())?;
    msgs.push(format!("default profile: {}", settings.default_profile));
    Ok(msgs)
}

