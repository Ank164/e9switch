//! E9Switch settings window.
//!
//! Edits the same profile files the background switcher reads. Saving a
//! profile is all it takes: the switcher notices the change and pushes it to
//! the mouse if that profile is active.
#![windows_subsystem = "windows"]

use e9switch::profile::{Macro, MacroEvent, Profile, NUM_BUTTONS};
use e9switch::{app, keys, procs, store};
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const LIGHTING_MODES: [&str; 10] = [
    "Spectral Gradient",
    "Respiratory Chasing",
    "Colorful Streaming",
    "Breathing",
    "Wave",
    "Meteor Shower",
    "Colorful Overlay",
    "Stars Twinkling",
    "Explosion Flash",
    "Blue Full",
];
const POLLING: [u16; 4] = [125, 250, 500, 1000];
const MOUSE_BUTTONS: [(u32, &str); 7] = [
    (0x100100, "Left click"),
    (0x100200, "Right click"),
    (0x100400, "Middle click"),
    (0x100800, "Back"),
    (0x101000, "Forward"),
    (0x102000, "Wheel up"),
    (0x104000, "Wheel down"),
];

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Games,
    Buttons,
    Macros,
    Dpi,
    Lighting,
    Sensor,
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Key,
    Mouse,
    Dpi,
    Macro,
    Other,
}

fn kind_of(code: u32) -> Kind {
    match code >> 16 {
        0x70 => Kind::Key,
        0x10 if MOUSE_BUTTONS.iter().any(|(c, _)| *c == code) => Kind::Mouse,
        0x40 if code == 0x400200 || code == 0x400300 => Kind::Dpi,
        0x90 => Kind::Macro,
        _ => Kind::Other,
    }
}

fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::Key => "Keyboard key",
        Kind::Mouse => "Mouse button",
        Kind::Dpi => "DPI",
        Kind::Macro => "Macro",
        Kind::Other => "Other (code)",
    }
}

/// Raw sensor value <-> DPI (the sensor uses 50-DPI steps).
fn to_dpi(v: u16) -> u32 {
    (v as u32 + 1) * 50
}
fn from_dpi(d: u32) -> u16 {
    (d / 50).clamp(1, 520) as u16 - 1
}

fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}
fn unrgb(c: [u8; 3]) -> u32 {
    (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32
}

/// Read the Windows "start with Windows" registry entry.
fn startup_enabled() -> bool {
    std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "E9Switch"])
        .creation_flags_no_window()
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn set_startup(on: bool) {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut cmd = std::process::Command::new("reg");
    if on {
        let bg = sibling("e9switch-bg.exe");
        cmd.args(["add", key, "/v", "E9Switch", "/t", "REG_SZ", "/d", &format!("\"{}\"", bg.display()), "/f"]);
    } else {
        cmd.args(["delete", key, "/v", "E9Switch", "/f"]);
    }
    let _ = cmd.creation_flags_no_window().status();
}

trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}
impl NoWindow for std::process::Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
    }
}

fn sibling(name: &str) -> PathBuf {
    std::env::current_exe().map(|p| p.with_file_name(name)).unwrap_or_else(|_| PathBuf::from(name))
}

fn start_switcher() {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(sibling("e9switch-bg.exe")).creation_flags(0x0000_0008 | 0x0000_0200).spawn();
}

/// Last "applied profile 'X'" in the log.
fn active_profile() -> Option<String> {
    let text = std::fs::read_to_string(store::log_path()).ok()?;
    for line in text.lines().rev() {
        if let Some(rest) = line.split("applied profile '").nth(1) {
            return rest.split('\'').next().map(|s| s.to_string());
        }
        if line.ends_with(" stopped") {
            return None;
        }
    }
    None
}

fn last_log_line() -> String {
    std::fs::read_to_string(store::log_path())
        .ok()
        .and_then(|t| t.lines().last().map(|s| s.to_string()))
        .unwrap_or_default()
}

struct Gui {
    profiles: Vec<Profile>,
    sel: usize,
    edit: Profile,
    settings: store::Settings,
    tab: Tab,
    running_exes: Vec<String>,
    new_exe: String,
    macro_sel: u8,
    status_checked: Instant,
    switcher_running: bool,
    active: Option<String>,
    last_log: String,
    startup: bool,
    message: String,
    link_xy: bool,
}

impl Gui {
    fn new() -> Self {
        let mut g = Gui {
            profiles: vec![],
            sel: 0,
            edit: Profile::default(),
            settings: store::load_settings(),
            tab: Tab::Games,
            running_exes: vec![],
            new_exe: String::new(),
            macro_sel: 1,
            status_checked: Instant::now() - Duration::from_secs(10),
            switcher_running: false,
            active: None,
            last_log: String::new(),
            startup: startup_enabled(),
            message: String::new(),
            link_xy: true,
        };
        g.reload();
        if g.profiles.is_empty() {
            // First run: bring in the E9PRO app's profiles, or make a default.
            let _ = e9switch::import::import(None);
            g.reload();
            if g.profiles.is_empty() {
                let _ = store::save_profile(&Profile::default());
                g.reload();
            }
        }
        if !app::is_running() {
            start_switcher();
        }
        g.select(g.profiles.iter().position(|p| p.name.eq_ignore_ascii_case(&g.settings.default_profile)).unwrap_or(0));
        g.refresh_running();
        g
    }

    fn reload(&mut self) {
        self.profiles = store::load_profiles().0;
        self.settings = store::load_settings();
    }

    fn select(&mut self, i: usize) {
        if let Some(p) = self.profiles.get(i) {
            self.sel = i;
            self.edit = p.clone();
            self.link_xy = p.dpi_x == p.dpi_y;
            self.macro_sel = *p.macros.keys().next().unwrap_or(&1);
        }
    }

    fn dirty(&self) -> bool {
        self.profiles.get(self.sel).is_some_and(|p| *p != self.edit)
    }

    fn save(&mut self) {
        let old = self.profiles.get(self.sel).map(|p| p.name.clone());
        self.edit.name = self.edit.name.trim().to_string();
        if self.edit.name.is_empty() {
            self.message = "The profile needs a name.".into();
            return;
        }
        if let Some(old) = &old {
            if !old.eq_ignore_ascii_case(&self.edit.name) {
                if self.profiles.iter().any(|p| p.name.eq_ignore_ascii_case(&self.edit.name)) {
                    self.message = format!("There's already a profile called '{}'.", self.edit.name);
                    return;
                }
                let _ = std::fs::remove_file(store::profiles_dir().join(store::file_name_for(old)));
                if self.settings.default_profile.eq_ignore_ascii_case(old) {
                    self.settings.default_profile = self.edit.name.clone();
                    let _ = store::save_settings(&self.settings);
                }
            }
        }
        match store::save_profile(&self.edit) {
            Ok(_) => self.message = format!("Saved '{}'.", self.edit.name),
            Err(e) => self.message = format!("Couldn't save: {e}"),
        }
        let name = self.edit.name.clone();
        self.reload();
        let i = self.profiles.iter().position(|p| p.name == name).unwrap_or(0);
        self.select(i);
    }

    fn refresh_running(&mut self) {
        let mut v: Vec<String> = procs::running_exes().into_iter().filter(|e| e.ends_with(".exe")).collect();
        v.sort();
        self.running_exes = v;
    }

    fn unique_name(&self, base: &str) -> String {
        let mut n = base.to_string();
        let mut i = 2;
        while self.profiles.iter().any(|p| p.name.eq_ignore_ascii_case(&n)) {
            n = format!("{base} {i}");
            i += 1;
        }
        n
    }

    fn add_profile(&mut self, from: Option<Profile>) {
        if self.dirty() {
            self.save();
        }
        let mut p = from.unwrap_or_default();
        p.name = self.unique_name(if p.name.is_empty() || p.name == "Default" { "New profile" } else { &p.name });
        p.exes.clear();
        let _ = store::save_profile(&p);
        let name = p.name.clone();
        self.reload();
        let i = self.profiles.iter().position(|q| q.name == name).unwrap_or(0);
        self.select(i);
        self.tab = Tab::Games;
    }

    fn delete_selected(&mut self) {
        if self.profiles.len() <= 1 {
            self.message = "You need at least one profile.".into();
            return;
        }
        let name = self.profiles[self.sel].name.clone();
        let _ = std::fs::remove_file(store::profiles_dir().join(store::file_name_for(&name)));
        self.reload();
        if self.settings.default_profile.eq_ignore_ascii_case(&name) {
            self.settings.default_profile = self.profiles[0].name.clone();
            let _ = store::save_settings(&self.settings);
        }
        self.select(0);
        self.message = format!("Deleted '{name}'.");
    }

    fn poll_status(&mut self) {
        if self.status_checked.elapsed() > Duration::from_millis(700) {
            self.switcher_running = app::is_running();
            self.active = if self.switcher_running { active_profile() } else { None };
            self.last_log = last_log_line();
            self.status_checked = Instant::now();
        }
    }

    // ---------- panels ----------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("E9 Pro profiles");
            ui.separator();
            if self.switcher_running {
                ui.label(RichText::new("● Auto-switching ON").color(Color32::from_rgb(80, 200, 120)));
                if let Some(a) = &self.active {
                    ui.label(format!("Mouse is using: {a}"));
                }
                if ui.button("Turn off").clicked() {
                    app::request_stop();
                }
            } else {
                ui.label(RichText::new("● Auto-switching OFF").color(Color32::from_rgb(230, 90, 90)));
                if ui.button("Turn on").clicked() {
                    start_switcher();
                }
            }
            ui.separator();
            if ui.checkbox(&mut self.startup, "Start with Windows").changed() {
                set_startup(self.startup);
            }
            ui.separator();
            let mut focus = self.settings.only_when_focused;
            if ui
                .checkbox(&mut focus, "Only while the game window is active")
                .on_hover_text("On: switch back to the default profile when you alt-tab out of the game.\nOff: keep the game's profile as long as the game is running.")
                .changed()
            {
                self.settings.only_when_focused = focus;
                let _ = store::save_settings(&self.settings);
            }
        });
    }

    fn profile_list(&mut self, ui: &mut egui::Ui) {
        ui.heading("Profiles");
        ui.add_space(4.0);
        let mut clicked = None;
        egui::ScrollArea::vertical().max_height(ui.available_height() - 120.0).show(ui, |ui| {
            for (i, p) in self.profiles.iter().enumerate() {
                let mut label = p.name.clone();
                if p.name.eq_ignore_ascii_case(&self.settings.default_profile) {
                    label.push_str("   (default)");
                }
                if self.active.as_deref() == Some(p.name.as_str()) {
                    label = format!("▶ {label}");
                }
                let sub = if p.exes.is_empty() { String::new() } else { format!("\n    {}", p.exes.join(", ")) };
                if ui.selectable_label(i == self.sel, format!("{label}{sub}")).clicked() {
                    clicked = Some(i);
                }
            }
        });
        if let Some(i) = clicked {
            if i != self.sel {
                if self.dirty() {
                    self.save();
                }
                self.select(i);
            }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("➕ New").clicked() {
                self.add_profile(None);
            }
            if ui.button("Copy").clicked() {
                let src = self.edit.clone();
                self.add_profile(Some(src));
            }
            if ui.button("🗑 Delete").clicked() {
                self.delete_selected();
            }
        });
        let is_default = self.edit.name.eq_ignore_ascii_case(&self.settings.default_profile);
        if ui.add_enabled(!is_default, egui::Button::new("Make this the default")).clicked() {
            if self.dirty() {
                self.save();
            }
            self.settings.default_profile = self.edit.name.clone();
            let _ = store::save_settings(&self.settings);
        }
        if ui.button("Import from E9PRO app").clicked() {
            match e9switch::import::import(None) {
                Ok(m) => self.message = m.last().cloned().unwrap_or_default(),
                Err(e) => self.message = e,
            }
            self.reload();
            self.select(self.sel.min(self.profiles.len().saturating_sub(1)));
        }
    }

    fn games_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Profile name:");
            ui.text_edit_singleline(&mut self.edit.name);
        });
        ui.add_space(10.0);
        ui.label(RichText::new("Use this profile when these programs are running").strong());
        if self.settings.only_when_focused {
            ui.label("(only while their window is the active one)");
        }
        ui.add_space(4.0);
        let mut remove = None;
        for (i, e) in self.edit.exes.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("  • {e}"));
                if ui.small_button("remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.edit.exes.remove(i);
        }
        if self.edit.exes.is_empty() {
            ui.label(RichText::new("  No programs linked. This profile is only used if it's the default.").italics());
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Add a running program:");
            let mut pick: Option<String> = None;
            egui::ComboBox::from_id_salt("running")
                .width(260.0)
                .selected_text("choose…")
                .show_ui(ui, |ui| {
                    for e in &self.running_exes {
                        if ui.selectable_label(false, e).clicked() {
                            pick = Some(e.clone());
                        }
                    }
                });
            if ui.button("⟳").on_hover_text("Refresh the list").clicked() {
                self.refresh_running();
            }
            if let Some(e) = pick {
                if !self.edit.exes.contains(&e) {
                    self.edit.exes.push(e);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("…or type its exe name:");
            ui.add(egui::TextEdit::singleline(&mut self.new_exe).hint_text("game.exe").desired_width(200.0));
            if ui.button("Add").clicked() {
                let e = self.new_exe.trim().rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
                if !e.is_empty() && !self.edit.exes.contains(&e) {
                    let e = if e.ends_with(".exe") { e } else { format!("{e}.exe") };
                    self.edit.exes.push(e);
                }
                self.new_exe.clear();
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Tip: start the game first, then pick it from the list.").weak());
    }

    fn key_combo(ui: &mut egui::Ui, id: impl std::hash::Hash, code: &mut u8) {
        egui::ComboBox::from_id_salt(id).width(130.0).selected_text(keys::hid_name(*code)).show_ui(ui, |ui| {
            for (c, n) in keys::NAMES {
                ui.selectable_value(code, *c, *n);
            }
        });
    }

    fn buttons_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Button numbers match the numbered dots on the mouse picture in the E9PRO app.");
        ui.add_space(6.0);
        let macro_slots: Vec<u8> = self.edit.macros.keys().copied().collect();
        let mut new_macro_slot: Option<u8> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("buttons").striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                for i in 0..NUM_BUTTONS {
                    let code = &mut self.edit.buttons[i];
                    ui.label(RichText::new(format!("Button {i}")).strong());
                    let mut kind = kind_of(*code);
                    let before = kind;
                    egui::ComboBox::from_id_salt(("kind", i)).width(120.0).selected_text(kind_label(kind)).show_ui(ui, |ui| {
                        for k in [Kind::Key, Kind::Mouse, Kind::Dpi, Kind::Macro, Kind::Other] {
                            ui.selectable_value(&mut kind, k, kind_label(k));
                        }
                    });
                    if kind != before {
                        *code = match kind {
                            Kind::Key => 0x700004,
                            Kind::Mouse => 0x100100,
                            Kind::Dpi => 0x400200,
                            Kind::Macro => {
                                let slot = macro_slots.first().copied().unwrap_or(1);
                                if macro_slots.is_empty() {
                                    new_macro_slot = Some(slot);
                                }
                                0x901000 | (slot as u32) << 8
                            }
                            Kind::Other => *code,
                        };
                    }
                    ui.horizontal(|ui| match kind {
                        Kind::Key => {
                            let mut mods = ((*code >> 8) & 0xFF) as u8;
                            let mut key = (*code & 0xFF) as u8;
                            for (bit, n) in [(1u8, "Ctrl"), (2, "Shift"), (4, "Alt"), (8, "Win")] {
                                let mut on = mods & bit != 0;
                                if ui.checkbox(&mut on, n).changed() {
                                    mods = if on { mods | bit } else { mods & !bit };
                                }
                            }
                            ui.label("+");
                            Self::key_combo(ui, ("key", i), &mut key);
                            *code = 0x700000 | (mods as u32) << 8 | key as u32;
                        }
                        Kind::Mouse => {
                            let name = MOUSE_BUTTONS.iter().find(|(c, _)| c == code).map(|(_, n)| *n).unwrap_or("?");
                            egui::ComboBox::from_id_salt(("mouse", i)).width(140.0).selected_text(name).show_ui(ui, |ui| {
                                for (c, n) in MOUSE_BUTTONS {
                                    ui.selectable_value(code, c, n);
                                }
                            });
                        }
                        Kind::Dpi => {
                            ui.radio_value(code, 0x400200, "DPI up");
                            ui.radio_value(code, 0x400300, "DPI down");
                        }
                        Kind::Macro => {
                            let mut slot = ((*code >> 8) & 0x0F) as u8;
                            let loop_bits = *code & 0xF000;
                            egui::ComboBox::from_id_salt(("mslot", i)).width(140.0).selected_text(format!("Macro {slot}")).show_ui(ui, |ui| {
                                for s in &macro_slots {
                                    ui.selectable_value(&mut slot, *s, format!("Macro {s}"));
                                }
                            });
                            *code = 0x900000 | loop_bits | (slot as u32) << 8;
                            ui.label(RichText::new("(edit it on the Macros tab)").weak());
                        }
                        Kind::Other => {
                            let mut s = format!("{:06X}", *code);
                            if ui.add(egui::TextEdit::singleline(&mut s).desired_width(80.0)).changed() {
                                if let Ok(v) = u32::from_str_radix(s.trim(), 16) {
                                    *code = v & 0xFFFFFF;
                                }
                            }
                            ui.label(RichText::new("vendor code (multimedia, fire key, …)").weak());
                        }
                    });
                    ui.end_row();
                }
            });
        });
        if let Some(s) = new_macro_slot {
            self.edit.macros.entry(s).or_insert(Macro { events: vec![] });
            self.macro_sel = s;
        }
    }

    fn event_combo(ui: &mut egui::Ui, id: impl std::hash::Hash, e: &mut MacroEvent) {
        egui::ComboBox::from_id_salt(id).width(130.0).selected_text(keys::event_name(e.kind, e.code)).show_ui(ui, |ui| {
            ui.label(RichText::new("Mouse").weak());
            for (c, n) in keys::MOUSE {
                if ui.selectable_label(e.kind == 1 && e.code == *c, *n).clicked() {
                    e.kind = 1;
                    e.code = *c;
                }
            }
            ui.label(RichText::new("Modifiers").weak());
            for (c, n) in keys::MODIFIERS {
                if ui.selectable_label(e.kind == 2 && e.code == *c, *n).clicked() {
                    e.kind = 2;
                    e.code = *c;
                }
            }
            ui.label(RichText::new("Keys").weak());
            for (c, n) in keys::NAMES {
                if ui.selectable_label(e.kind == 3 && e.code == *c, *n).clicked() {
                    e.kind = 3;
                    e.code = *c;
                }
            }
        });
    }

    fn macros_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Macro:");
            let slots: Vec<u8> = self.edit.macros.keys().copied().collect();
            for s in &slots {
                ui.selectable_value(&mut self.macro_sel, *s, format!("Macro {s}"));
            }
            if ui.button("➕ New macro").clicked() {
                if let Some(s) = (1..=15u8).find(|s| !self.edit.macros.contains_key(s)) {
                    self.edit.macros.insert(s, Macro { events: vec![] });
                    self.macro_sel = s;
                }
            }
        });
        ui.separator();
        let used_by: Vec<usize> = (0..NUM_BUTTONS)
            .filter(|&i| self.edit.buttons[i] >> 16 == 0x90 && ((self.edit.buttons[i] >> 8) & 0xF) as u8 == self.macro_sel)
            .collect();
        let Some(m) = self.edit.macros.get_mut(&self.macro_sel) else {
            ui.label("No macros yet. Click “New macro”, then set a button to Macro on the Buttons tab.");
            return;
        };
        if used_by.is_empty() {
            ui.label(RichText::new("No button plays this macro yet: set one to “Macro” on the Buttons tab.").color(Color32::from_rgb(230, 180, 80)));
        } else {
            ui.label(format!("Played by button {}", used_by.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", ")));
        }
        ui.add_space(6.0);
        let mut action: Option<(usize, i32)> = None; // (index, -1 up / +1 down / 0 delete)
        egui::ScrollArea::vertical().max_height(ui.available_height() - 80.0).show(ui, |ui| {
            egui::Grid::new("events").striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
                ui.label(RichText::new("#").weak());
                ui.label(RichText::new("Action").weak());
                ui.label(RichText::new("Key").weak());
                ui.label(RichText::new("Then wait (ms)").weak());
                ui.end_row();
                for (i, e) in m.events.iter_mut().enumerate() {
                    ui.label(format!("{}", i + 1));
                    egui::ComboBox::from_id_salt(("dir", i)).width(80.0).selected_text(if e.release { "Release" } else { "Press" }).show_ui(ui, |ui| {
                        ui.selectable_value(&mut e.release, false, "Press");
                        ui.selectable_value(&mut e.release, true, "Release");
                    });
                    Self::event_combo(ui, ("ev", i), e);
                    ui.add(egui::DragValue::new(&mut e.delay_ms).range(0..=4095).speed(5));
                    ui.horizontal(|ui| {
                        if ui.small_button("Up").clicked() {
                            action = Some((i, -1));
                        }
                        if ui.small_button("Down").clicked() {
                            action = Some((i, 1));
                        }
                        if ui.small_button("Remove").clicked() {
                            action = Some((i, 0));
                        }
                    });
                    ui.end_row();
                }
            });
        });
        if let Some((i, d)) = action {
            match d {
                0 => {
                    m.events.remove(i);
                }
                -1 if i > 0 => m.events.swap(i, i - 1),
                1 if i + 1 < m.events.len() => m.events.swap(i, i + 1),
                _ => {}
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("➕ Add key tap (press + release)").clicked() {
                m.events.push(MacroEvent { release: false, kind: 3, code: 0x04, delay_ms: 30 });
                m.events.push(MacroEvent { release: true, kind: 3, code: 0x04, delay_ms: 30 });
            }
            if ui.button("➕ Add single step").clicked() {
                m.events.push(MacroEvent { release: false, kind: 3, code: 0x04, delay_ms: 30 });
            }
            let bytes = m.events.len() * 3;
            ui.label(RichText::new(format!("{} steps", m.events.len())).weak());
            if bytes > 25 * 15 {
                ui.label(RichText::new("very long macro; it may not fit on the mouse").color(Color32::YELLOW));
            }
        });
        if ui.button("🗑 Delete this macro").clicked() {
            let s = self.macro_sel;
            self.edit.macros.remove(&s);
            self.macro_sel = *self.edit.macros.keys().next().unwrap_or(&1);
        }
    }

    fn dpi_tab(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.link_xy, "Same DPI for X and Y");
        ui.add_space(6.0);
        let p = &mut self.edit;
        egui::Grid::new("dpi").striped(true).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label(RichText::new("Level").weak());
            ui.label(RichText::new("On").weak());
            ui.label(RichText::new(if self.link_xy { "DPI" } else { "DPI X" }).weak());
            if !self.link_xy {
                ui.label(RichText::new("DPI Y").weak());
            }
            ui.label(RichText::new("Color").weak());
            ui.label(RichText::new("Start on").weak());
            ui.end_row();
            for i in 0..6 {
                ui.label(format!("{}", i + 1));
                let mut on = p.dpi_enabled_mask & (1 << i) != 0;
                if ui.checkbox(&mut on, "").changed() {
                    p.dpi_enabled_mask = if on { p.dpi_enabled_mask | (1 << i) } else { p.dpi_enabled_mask & !(1 << i) };
                }
                let mut x = to_dpi(p.dpi_x[i]);
                if ui.add(egui::DragValue::new(&mut x).range(50..=26000).speed(50)).changed() {
                    p.dpi_x[i] = from_dpi(x);
                    if self.link_xy {
                        p.dpi_y[i] = p.dpi_x[i];
                    }
                }
                if !self.link_xy {
                    let mut y = to_dpi(p.dpi_y[i]);
                    if ui.add(egui::DragValue::new(&mut y).range(50..=26000).speed(50)).changed() {
                        p.dpi_y[i] = from_dpi(y);
                    }
                }
                let mut c = rgb(p.dpi_colors[i]);
                if ui.color_edit_button_srgb(&mut c).changed() {
                    p.dpi_colors[i] = unrgb(c);
                }
                ui.radio_value(&mut p.dpi_level, i as u8, "");
                ui.end_row();
            }
        });
        if self.link_xy {
            self.edit.dpi_y = self.edit.dpi_x;
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Drag a number left/right to change it, or double-click to type. DPI moves in steps of 50.").weak());
    }

    fn lighting_tab(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.edit;
        ui.checkbox(&mut p.lighting_on, "Lighting on");
        ui.add_space(6.0);
        ui.add_enabled_ui(p.lighting_on, |ui| {
            egui::Grid::new("light").spacing([14.0, 10.0]).show(ui, |ui| {
                ui.label("Effect");
                let cur = LIGHTING_MODES.get((p.lighting_mode as usize).wrapping_sub(1)).copied().unwrap_or("Custom");
                egui::ComboBox::from_id_salt("mode").width(200.0).selected_text(cur).show_ui(ui, |ui| {
                    for (i, n) in LIGHTING_MODES.iter().enumerate() {
                        ui.selectable_value(&mut p.lighting_mode, i as u8 + 1, *n);
                    }
                });
                ui.end_row();
                ui.label("Brightness");
                ui.add(egui::Slider::new(&mut p.lighting_brightness, 0..=3).show_value(false));
                ui.end_row();
                ui.label("Speed");
                ui.add(egui::Slider::new(&mut p.lighting_speed, 0..=3).show_value(false));
                ui.end_row();
            });
        });
        ui.add_space(6.0);
        ui.checkbox(&mut p.lighting_off_while_moving, "Turn lighting off while the mouse is moving");
    }

    fn sensor_tab(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.edit;
        egui::Grid::new("sensor").spacing([14.0, 10.0]).show(ui, |ui| {
            ui.label("Polling rate");
            ui.horizontal(|ui| {
                for hz in POLLING {
                    ui.radio_value(&mut p.polling_hz, hz, format!("{hz} Hz"));
                }
            });
            ui.end_row();
            ui.label("Lift-off distance");
            ui.horizontal(|ui| {
                ui.radio_value(&mut p.lift_off, 1, "Low (1 mm)");
                ui.radio_value(&mut p.lift_off, 2, "High (2 mm)");
            });
            ui.end_row();
            ui.label("Button debounce");
            ui.add(egui::DragValue::new(&mut p.debounce_ms).range(0..=30).suffix(" ms"));
            ui.end_row();
            ui.label("Sensor");
            ui.horizontal(|ui| {
                ui.checkbox(&mut p.angle_snap, "Angle snap");
                ui.checkbox(&mut p.motion_sync, "Motion sync");
                ui.checkbox(&mut p.ripple_control, "Ripple control");
            });
            ui.end_row();
            ui.label("Sleep after");
            ui.add(egui::DragValue::new(&mut p.power_down_min).range(1..=60).suffix(" min"));
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut p.motion_wakeup, "Wake up when the mouse moves");
            ui.end_row();
        });
    }
}

impl eframe::App for Gui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_status();
        ctx.request_repaint_after(Duration::from_millis(800));

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(4.0);
        });

        egui::TopBottomPanel::bottom("bottom").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let dirty = self.dirty();
                let save = egui::Button::new(RichText::new(if dirty { "💾 Save changes" } else { "Saved" }).size(16.0));
                if ui.add_enabled(dirty, save).clicked() {
                    self.save();
                }
                if ui.add_enabled(dirty, egui::Button::new("Undo changes")).clicked() {
                    self.select(self.sel);
                }
                if dirty {
                    ui.label(RichText::new("Unsaved changes").color(Color32::from_rgb(230, 180, 80)));
                } else if !self.message.is_empty() {
                    ui.label(&self.message);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&self.last_log).weak().small());
                });
            });
            ui.add_space(4.0);
        });

        egui::SidePanel::left("profiles").resizable(false).exact_width(230.0).show(ctx, |ui| {
            ui.add_space(6.0);
            self.profile_list(ui);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (t, n) in [
                    (Tab::Games, "🎮 Games"),
                    (Tab::Buttons, "🖱 Buttons"),
                    (Tab::Macros, "⌨ Macros"),
                    (Tab::Dpi, "🎯 DPI"),
                    (Tab::Lighting, "💡 Lighting"),
                    (Tab::Sensor, "⚙ Sensor & power"),
                ] {
                    ui.selectable_value(&mut self.tab, t, RichText::new(n).size(15.0));
                }
            });
            ui.separator();
            ui.add_space(4.0);
            match self.tab {
                Tab::Games => self.games_tab(ui),
                Tab::Buttons => self.buttons_tab(ui),
                Tab::Macros => self.macros_tab(ui),
                Tab::Dpi => self.dpi_tab(ui),
                Tab::Lighting => self.lighting_tab(ui),
                Tab::Sensor => self.sensor_tab(ui),
            }
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.dirty() {
            self.save();
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("E9Switch").with_inner_size([1060.0, 720.0]).with_min_inner_size([860.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native("E9Switch", options, Box::new(|_cc| Ok(Box::new(Gui::new()))))
}
