//! E9Switch settings window (and tray icon).
//!
//! Edits the same profile files the background switcher reads. While the
//! window is visible, the mouse previews the profile being edited; saving
//! pushes the change right away. Closing the window hides it to the tray.
#![windows_subsystem = "windows"]

mod win;

use e9switch::profile::{Macro, MacroEvent, Profile, NUM_BUTTONS};
use e9switch::{app, keys, procs, store};
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Lighting effects by device mode number (index = mode).
const LIGHTING_MODES: [&str; 11] = [
    "None (lights off)",
    "Spectral Gradient",
    "Respiratory Chasing",
    "Colorful Streaming",
    "Breathing",
    "Wave",
    "Meteor Shower",
    "Colorful Overlay",
    "Stars Twinkling",
    "Explosion Flash",
    "Blue Full (experimental)",
];
const POLLING: [u16; 4] = [125, 250, 500, 1000];

/// The vendor app's mouse photos (numbers printed on them). Loaded from the
/// installed E9PRO app at runtime; not shipped with E9Switch.
const MOUSE_IMAGES: [&str; 2] = [
    r"C:\Program Files\E9PRO Mouse\skins\mouse\mouse_nr.png",
    r"C:\Program Files\E9PRO Mouse\skins\mouse\mouse_nr2.png",
];
/// Button dot centres in image pixels: (image index, x, y), by button number.
const DOTS: [(usize, f32, f32); NUM_BUTTONS] = [
    (0, 108.0, 230.0),
    (0, 160.0, 187.0),
    (0, 229.0, 162.0),
    (0, 313.0, 137.0),
    (0, 128.0, 143.0),
    (0, 202.0, 116.0),
    (0, 287.0, 97.0),
    (0, 117.0, 77.0),
    (0, 201.0, 52.0),
    (0, 261.0, 41.0),
    (1, 433.0, 110.0),
    (1, 376.0, 105.0),
    (1, 519.0, 96.0),
    (1, 543.0, 229.0),
    (1, 535.0, 145.0),
    (1, 565.0, 173.0),
    (1, 484.0, 129.0),
];

/// Human description of a binding, for tooltips.
fn binding_text(code: u32) -> String {
    match kind_of(code) {
        Kind::Mouse => MOUSE_BUTTONS.iter().find(|(c, _)| *c == code).map(|(_, n)| n.to_string()).unwrap_or_default(),
        Kind::Dpi => if code == 0x400200 { "DPI up".into() } else { "DPI down".into() },
        Kind::Macro => format!("Macro {}", (code >> 8) & 0xF),
        Kind::Key => e9switch::profile::binding_name(code).unwrap_or_default(),
        Kind::Other => format!("code {code:06X}"),
    }
}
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
        // Start this app hidden in the tray; it starts the switcher.
        let me = std::env::current_exe().unwrap_or_else(|_| sibling("e9switch-gui.exe"));
        cmd.args(["add", key, "/v", "E9Switch", "/t", "REG_SZ", "/d", &format!("\"{}\" --tray", me.display()), "/f"]);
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

/// A macro recording in progress: keys pressed while this window is in front.
struct Recording {
    /// (kind, code, released?, when)
    steps: Vec<(u8, u8, bool, Instant)>,
    mods: egui::Modifiers,
}

impl Recording {
    fn new() -> Self {
        Recording { steps: Vec::new(), mods: egui::Modifiers::default() }
    }

    /// Take this frame's keyboard input (so buttons don't react to it) and
    /// record it.
    fn capture(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        ctx.input_mut(|i| {
            let mods = i.modifiers;
            // Modifier presses go before this frame's keys, releases after.
            let pairs = [(mods.ctrl, self.mods.ctrl, 0x01u8), (mods.shift, self.mods.shift, 0x02), (mods.alt, self.mods.alt, 0x04)];
            for &(on, was, bit) in &pairs {
                if on && !was {
                    self.steps.push((2, bit, false, now));
                }
            }
            let mut keys = Vec::new();
            i.events.retain(|e| match e {
                egui::Event::Key { key, physical_key, pressed, repeat, .. } => {
                    if !repeat {
                        if let Some(code) = egui_key_hid(physical_key.unwrap_or(*key)) {
                            keys.push((3u8, code, !pressed, now));
                        }
                    }
                    false
                }
                egui::Event::Text(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) => false,
                _ => true,
            });
            self.steps.extend(keys);
            for &(on, was, bit) in &pairs {
                if !on && was {
                    self.steps.push((2, bit, true, now));
                }
            }
            self.mods = mods;
        });
    }

    /// Macro steps; each waits until the next key event (max 4095 ms).
    fn into_events(self) -> Vec<MacroEvent> {
        let s = &self.steps;
        (0..s.len())
            .map(|i| {
                let delay = s.get(i + 1).map(|n| n.3.duration_since(s[i].3).as_millis().min(4095)).unwrap_or(0) as u16;
                MacroEvent { kind: s[i].0, code: s[i].1, release: s[i].2, delay_ms: delay }
            })
            .collect()
    }
}

/// egui key -> HID keyboard usage.
fn egui_key_hid(k: egui::Key) -> Option<u8> {
    use egui::Key::*;
    let letters = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    if let Some(i) = letters.iter().position(|&l| l == k) {
        return Some(0x04 + i as u8);
    }
    let digits = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Num0];
    if let Some(i) = digits.iter().position(|&d| d == k) {
        return Some(0x1E + i as u8);
    }
    let fkeys = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
    if let Some(i) = fkeys.iter().position(|&f| f == k) {
        return Some(0x3A + i as u8);
    }
    Some(match k {
        Enter => 0x28,
        Escape => 0x29,
        Backspace => 0x2A,
        Tab => 0x2B,
        Space => 0x2C,
        Minus => 0x2D,
        Equals | Plus => 0x2E,
        OpenBracket => 0x2F,
        CloseBracket => 0x30,
        Backslash => 0x31,
        Semicolon => 0x33,
        Quote => 0x34,
        Backtick => 0x35,
        Comma => 0x36,
        Period => 0x37,
        Slash => 0x38,
        Insert => 0x49,
        Home => 0x4A,
        PageUp => 0x4B,
        Delete => 0x4C,
        End => 0x4D,
        PageDown => 0x4E,
        ArrowRight => 0x4F,
        ArrowLeft => 0x50,
        ArrowDown => 0x51,
        ArrowUp => 0x52,
        _ => return None,
    })
}

/// Tray icon with Open / Quit. Clicking the icon shows the window.
fn make_tray(hwnd: isize, ctx: egui::Context, quit: Arc<AtomicBool>) -> Option<tray_icon::TrayIcon> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{TrayIconBuilder, TrayIconEvent};
    let (rgba, w, h) = win::icon_rgba(32);
    let icon = tray_icon::Icon::from_rgba(rgba, w, h).ok()?;
    let menu = Menu::new();
    let open = MenuItem::new("Open E9Switch", true, None);
    let exit = MenuItem::new("Quit E9Switch", true, None);
    menu.append_items(&[&open, &exit]).ok()?;
    let open_id = open.id().clone();
    let exit_id = exit.id().clone();
    let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("E9Switch").with_icon(icon).build().ok()?;

    let c = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: tray_icon::MouseButton::Left, button_state: tray_icon::MouseButtonState::Up, .. } = e {
            win::show(hwnd);
            c.request_repaint();
        }
    }));
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == open_id {
            win::show(hwnd);
        } else if e.id == exit_id {
            quit.store(true, Ordering::SeqCst);
            // The window must be awake to save and close cleanly.
            win::show(hwnd);
        }
        ctx.request_repaint();
    }));
    Some(tray)
}

/// Standard Windows "Open" dialog filtered to .exe files.
fn browse_for_exe() -> Option<String> {
    use std::ffi::c_void;
    #[repr(C)]
    struct OpenFileNameW {
        struct_size: u32,
        owner: *mut c_void,
        instance: *mut c_void,
        filter: *const u16,
        custom_filter: *mut u16,
        max_cust_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_dir: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        file_extension: u16,
        def_ext: *const u16,
        cust_data: isize,
        hook: *mut c_void,
        template_name: *const u16,
        reserved_ptr: *mut c_void,
        reserved: u32,
        flags_ex: u32,
    }
    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> *mut c_void;
    }
    let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let mut filter = wide("Programs (*.exe)");
    filter.push(0);
    filter.extend(wide("*.exe"));
    filter.extend([0, 0]);
    let mut title = wide("Choose the game's .exe");
    title.push(0);
    let mut buf = vec![0u16; 4096];
    let mut ofn: OpenFileNameW = unsafe { std::mem::zeroed() };
    ofn.struct_size = std::mem::size_of::<OpenFileNameW>() as u32;
    ofn.owner = unsafe { GetForegroundWindow() };
    ofn.filter = filter.as_ptr();
    ofn.filter_index = 1;
    ofn.file = buf.as_mut_ptr();
    ofn.max_file = buf.len() as u32;
    ofn.title = title.as_ptr();
    // OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT
    ofn.flags = 0x0008_0000 | 0x1000 | 0x800 | 0x8 | 0x0200_0000;
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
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
    macro_sel: u8,
    status_checked: Instant,
    switcher_running: bool,
    active: Option<String>,
    last_log: String,
    startup: bool,
    message: String,
    link_xy: bool,

    /// Our native window (for tray show/hide).
    hwnd: isize,
    /// Visible on the previous frame.
    was_visible: bool,
    /// Held while the window is visible: tells the switcher to preview.
    visible_mutex: Option<win::NamedMutex>,
    /// Preview the selected profile on the mouse while the window is open.
    preview: bool,
    recorder: Option<Recording>,
    quit: Arc<AtomicBool>,
    _tray: Option<tray_icon::TrayIcon>,

    /// Game icons by exe path (None = no icon in that exe).
    icons: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    /// The two mouse photos, once loaded (None if the E9PRO app isn't installed).
    mouse_pics: Option<Vec<Option<egui::TextureHandle>>>,
    show_big_mouse: bool,
    highlight_button: Option<usize>,
    /// Macro recorder: keep real timing, or use `fixed_delay` for every step.
    record_delays: bool,
    fixed_delay: u16,
}

impl Gui {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let quit = Arc::new(AtomicBool::new(false));
        let hwnd = win::find_window(0);
        let tray = make_tray(hwnd, cc.egui_ctx.clone(), quit.clone());
        let mut g = Gui {
            hwnd,
            was_visible: false,
            visible_mutex: None,
            preview: true,
            recorder: None,
            quit,
            _tray: tray,
            icons: Default::default(),
            mouse_pics: None,
            show_big_mouse: false,
            highlight_button: None,
            record_delays: true,
            fixed_delay: 20,
            profiles: vec![],
            sel: 0,
            edit: Profile::default(),
            settings: store::load_settings(),
            tab: Tab::Games,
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
        self.update_preview();
    }

    /// Tell the switcher which profile to show on the mouse while we're open.
    fn update_preview(&self) {
        let name = self.profiles.get(self.sel).map(|p| p.name.as_str());
        store::write_preview(if self.preview && self.visible_mutex.is_some() { name } else { None });
    }

    /// Called when the window becomes visible or hidden.
    fn set_visible(&mut self, visible: bool) {
        if visible {
            if self.visible_mutex.is_none() {
                self.visible_mutex = win::NamedMutex::acquire(app::GUI_MUTEX_NAME);
            }
        } else {
            self.visible_mutex = None;
        }
        self.update_preview();
    }

    fn hide_to_tray(&mut self) {
        if self.dirty() {
            self.save();
        }
        win::hide(self.hwnd);
        self.set_visible(false);
        self.was_visible = false;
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

    /// Texture for a game's exe icon (cached; None for bare names or no icon).
    fn exe_icon(&mut self, ctx: &egui::Context, exe: &str) -> Option<egui::TextureHandle> {
        if !exe.contains(['\\', '/']) {
            return None;
        }
        self.icons
            .entry(exe.to_string())
            .or_insert_with(|| {
                win::exe_icon_rgba(exe).map(|(px, w, h)| {
                    ctx.load_texture(format!("icon:{exe}"), egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px), Default::default())
                })
            })
            .clone()
    }

    /// The vendor's mouse photos, loaded on first use.
    fn mouse_pics(&mut self, ctx: &egui::Context) -> Vec<Option<egui::TextureHandle>> {
        self.mouse_pics
            .get_or_insert_with(|| {
                MOUSE_IMAGES
                    .iter()
                    .map(|p| {
                        win::load_png(p).map(|(px, w, h)| {
                            ctx.load_texture(p.to_string(), egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px), Default::default())
                        })
                    })
                    .collect()
            })
            .clone()
    }

    /// Draw one mouse photo at `width`; hovering a number shows its binding,
    /// clicking one returns that button.
    fn mouse_picture(&self, ui: &mut egui::Ui, tex: &egui::TextureHandle, img: usize, width: f32) -> (egui::Response, Option<usize>) {
        let size = tex.size_vec2();
        let scale = width / size.x;
        let resp = ui.add(egui::Image::new(tex).fit_to_exact_size(size * scale).sense(egui::Sense::click()));
        let rect = resp.rect;
        let mut clicked = None;
        let pointer = resp.hover_pos();
        let painter = ui.painter_at(rect);
        for (b, &(im, x, y)) in DOTS.iter().enumerate() {
            if im != img {
                continue;
            }
            let c = rect.min + egui::vec2(x, y) * scale;
            let r = 14.0 * scale.max(0.5);
            let hovered = pointer.is_some_and(|p| p.distance(c) <= r * 1.3);
            if hovered || self.highlight_button == Some(b) {
                painter.circle_stroke(c, r * 1.25, egui::Stroke::new(2.5_f32, Color32::from_rgb(80, 200, 255)));
            }
            if hovered {
                egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), egui::Id::new(("dot", img, b)), |ui| {
                    ui.label(RichText::new(format!("Button {b}")).strong());
                    ui.label(binding_text(self.edit.buttons[b]));
                });
                if resp.clicked() {
                    clicked = Some(b);
                }
            }
        }
        (resp, clicked)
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
                ui.label(RichText::new("Auto-switching ON").color(Color32::from_rgb(80, 200, 120)));
                if let Some(a) = &self.active {
                    ui.label(format!("Mouse is using: {a}"));
                }
                if ui.button("Turn off").clicked() {
                    app::request_stop();
                }
            } else {
                ui.label(RichText::new("Auto-switching OFF").color(Color32::from_rgb(230, 90, 90)));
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
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut self.preview, "Show the profile I'm editing on the mouse while this window is open")
                .on_hover_text("Saved changes appear on the mouse right away.\nGame switching resumes when you close (hide) this window.")
                .changed()
            {
                self.update_preview();
            }
            if self.preview && self.switcher_running {
                ui.label(RichText::new(format!("(previewing {})", self.edit.name)).weak());
            }
        });
    }

    fn profile_list(&mut self, ui: &mut egui::Ui) {
        ui.heading("Profiles");
        ui.add_space(4.0);
        let mut clicked = None;
        // Icons of each profile's first linked game (loaded once per path).
        let icons: Vec<Option<egui::TextureHandle>> =
            self.profiles.iter().map(|p| p.exes.first().cloned()).collect::<Vec<_>>().into_iter().map(|e| e.and_then(|e| self.exe_icon(ui.ctx(), &e))).collect();
        egui::ScrollArea::vertical().max_height(ui.available_height() - 120.0).show(ui, |ui| {
            for (i, p) in self.profiles.iter().enumerate() {
                let mut label = p.name.clone();
                if p.name.eq_ignore_ascii_case(&self.settings.default_profile) {
                    label.push_str("  (default)");
                }
                ui.horizontal(|ui| {
                    ui.add_space(2.0);
                    match &icons[i] {
                        Some(t) => {
                            ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(20.0, 20.0)));
                        }
                        None => {
                            ui.add_space(24.0);
                        }
                    }
                    let active = self.active.as_deref() == Some(p.name.as_str());
                    let text = if active {
                        RichText::new(format!("{label}   ▶")).strong().color(Color32::from_rgb(80, 200, 120))
                    } else {
                        RichText::new(label)
                    };
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                        let r = ui.selectable_label(i == self.sel, text);
                        let r = if active { r.on_hover_text("On the mouse right now") } else { r };
                        if r.clicked() {
                            clicked = Some(i);
                        }
                    });
                });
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
        ui.add_space(12.0);
        ui.label(RichText::new("Games that use this profile").strong().size(15.0));
        ui.label(if self.settings.only_when_focused {
            "The profile switches on while one of these games is the active window."
        } else {
            "The profile switches on while one of these games is running."
        });
        ui.add_space(6.0);
        let mut remove = None;
        egui::Grid::new("games").striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
            for (i, e) in self.edit.exes.iter().enumerate() {
                if e.contains(['\\', '/']) {
                    ui.label(RichText::new(procs::file_name(e)).strong());
                    ui.label(RichText::new(e).weak());
                } else {
                    ui.label(RichText::new(e).strong());
                    ui.label(RichText::new("any folder (linked by name)").weak());
                }
                if ui.button("Remove").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.edit.exes.remove(i);
        }
        if self.edit.exes.is_empty() {
            ui.label(RichText::new("No games linked. This profile is only used when it's the default.").italics());
        }
        ui.add_space(10.0);
        if ui.add(egui::Button::new(RichText::new("📂  Browse for a game…").size(16.0)).min_size(egui::vec2(220.0, 34.0))).clicked() {
            if let Some(path) = browse_for_exe() {
                if !self.edit.exes.iter().any(|e| e.eq_ignore_ascii_case(&path)) {
                    self.edit.exes.push(path);
                }
            }
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new("Games are linked by their exact location, so the same game installed in two folders can have different profiles.")
                .weak(),
        );
    }

    fn key_combo(ui: &mut egui::Ui, id: impl std::hash::Hash, code: &mut u8) {
        egui::ComboBox::from_id_salt(id).width(130.0).selected_text(keys::hid_name(*code)).show_ui(ui, |ui| {
            for (c, n) in keys::NAMES {
                ui.selectable_value(code, *c, *n);
            }
        });
    }

    fn buttons_tab(&mut self, ui: &mut egui::Ui) {
        let pics = self.mouse_pics(ui.ctx());
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - if pics.iter().any(|p| p.is_some()) { 300.0 } else { 0.0 });
                self.button_grid(ui);
            });
            if pics.iter().any(|p| p.is_some()) {
                ui.separator();
                ui.vertical(|ui| {
                    ui.label(RichText::new("Hover a number to see the button, click to find it in the list.").weak().small());
                    for (img, tex) in pics.iter().enumerate() {
                        if let Some(t) = tex {
                            let (resp, clicked) = self.mouse_picture(ui, t, img, 280.0);
                            if let Some(b) = clicked {
                                self.highlight_button = Some(b);
                            } else if resp.clicked() {
                                self.show_big_mouse = true;
                            }
                        }
                    }
                    if ui.button("Show larger").clicked() {
                        self.show_big_mouse = true;
                    }
                });
            }
        });
        if self.show_big_mouse {
            let mut open = true;
            egui::Window::new("E9 Pro buttons").open(&mut open).resizable(false).collapsible(false).show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    for (img, tex) in pics.iter().enumerate() {
                        if let Some(t) = tex {
                            if let (_, Some(b)) = self.mouse_picture(ui, t, img, 560.0) {
                                self.highlight_button = Some(b);
                            }
                        }
                    }
                });
            });
            self.show_big_mouse = open;
        }
    }

    fn button_grid(&mut self, ui: &mut egui::Ui) {
        let macro_slots: Vec<u8> = self.edit.macros.keys().copied().collect();
        let mut new_macro_slot: Option<u8> = None;
        let highlight = self.highlight_button;
        egui::ScrollArea::vertical().id_salt("button_scroll").show(ui, |ui| {
            egui::Grid::new("buttons").striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                for i in 0..NUM_BUTTONS {
                    let code = &mut self.edit.buttons[i];
                    let label = RichText::new(format!("Button {i}")).strong();
                    let r = if highlight == Some(i) {
                        ui.label(label.color(Color32::from_rgb(80, 200, 255)).background_color(Color32::from_rgb(20, 60, 90)))
                    } else {
                        ui.label(label)
                    };
                    if highlight == Some(i) {
                        r.scroll_to_me(Some(egui::Align::Center));
                    }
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
                                // Default: play once (mode 2, count 1).
                                0x902001 | (slot as u32) << 8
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
                            *code = 0x900000 | loop_bits | (slot as u32) << 8 | (*code & 0xFF);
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
            self.edit.macros.entry(s).or_insert(Macro::default());
            self.macro_sel = s;
        }
        // Macro buttons take their repeat setting from the macro.
        self.edit.sync_macro_bindings();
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
            let free = (1..=15u8).find(|s| !self.edit.macros.contains_key(s));
            if ui.add_enabled(free.is_some(), egui::Button::new("➕ New macro")).clicked() {
                let s = free.unwrap();
                self.edit.macros.insert(s, Macro::default());
                self.macro_sel = s;
            }
            let current = self.edit.macros.get(&self.macro_sel).cloned();
            if ui
                .add_enabled(free.is_some() && current.is_some(), egui::Button::new("Duplicate"))
                .on_hover_text("Copy this macro to a new slot, e.g. to use the same keys with a different repeat setting.")
                .clicked()
            {
                let s = free.unwrap();
                self.edit.macros.insert(s, current.unwrap());
                self.macro_sel = s;
            }
        });
        ui.separator();
        let used_by: Vec<usize> = (0..NUM_BUTTONS)
            .filter(|&i| self.edit.buttons[i] >> 16 == 0x90 && ((self.edit.buttons[i] >> 8) & 0xF) as u8 == self.macro_sel)
            .collect();
        if !self.edit.macros.contains_key(&self.macro_sel) {
            ui.label("No macros yet. Click “New macro”, then set a button to Macro on the Buttons tab.");
            return;
        }
        if used_by.is_empty() {
            ui.label(RichText::new("No button plays this macro yet: set one to “Macro” on the Buttons tab.").color(Color32::from_rgb(230, 180, 80)));
        } else {
            ui.label(format!("Played by button {}", used_by.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", ")));
        }
        // Repeat setting belongs to the macro; every button playing it follows.
        {
            use e9switch::profile::{REPEAT_TIMES, REPEAT_TOGGLE, REPEAT_WHILE_HELD};
            let m = self.edit.macros.get_mut(&self.macro_sel).unwrap();
            let before = (m.mode, m.count);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("When the button is pressed:").strong());
                if ui.radio(m.mode == REPEAT_TIMES, "Play").clicked() && m.mode != REPEAT_TIMES {
                    m.mode = REPEAT_TIMES;
                    m.count = m.count.max(1);
                }
                let mut c = m.count.max(1);
                if ui.add_enabled(m.mode == REPEAT_TIMES, egui::DragValue::new(&mut c).range(1..=255).suffix(" time(s)")).changed() {
                    m.count = c;
                }
                ui.radio_value(&mut m.mode, REPEAT_WHILE_HELD, "Repeat while held");
                ui.radio_value(&mut m.mode, REPEAT_TOGGLE, "Repeat until pressed again");
            });
            if (m.mode, m.count) != before {
                self.edit.sync_macro_bindings();
            }
        }
        ui.add_space(6.0);
        let m = self.edit.macros.get_mut(&self.macro_sel).unwrap();
        ui.horizontal(|ui| match &self.recorder {
            None => {
                if ui
                    .add(egui::Button::new(RichText::new("Record keystrokes").size(15.0)).min_size(egui::vec2(190.0, 30.0)))
                    .on_hover_text("Replaces this macro with the keys you type while this window is in front.")
                    .clicked()
                {
                    self.recorder = Some(Recording::new());
                    // Make sure no text field or button grabs the keys.
                    ui.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                }
                ui.checkbox(&mut self.record_delays, "Record the delays between keys");
                ui.add_enabled_ui(!self.record_delays, |ui| {
                    ui.label("otherwise wait");
                    ui.add(egui::DragValue::new(&mut self.fixed_delay).range(0..=4095).suffix(" ms"));
                });
            }
            Some(rec) => {
                ui.label(RichText::new(format!("RECORDING… type your keys now ({} so far)", rec.steps.len())).color(Color32::from_rgb(235, 80, 80)).size(15.0));
                ui.ctx().request_repaint_after(Duration::from_millis(100));
                if ui.add(egui::Button::new(RichText::new("Stop recording").size(15.0)).min_size(egui::vec2(90.0, 30.0))).clicked() {
                    let mut events = self.recorder.take().unwrap().into_events();
                    app::log(&format!("recorder: {} steps captured", events.len()));
                    if events.is_empty() {
                        self.message = "No keys were captured; the macro was left unchanged.".into();
                    } else {
                        if !self.record_delays {
                            for e in &mut events {
                                e.delay_ms = self.fixed_delay;
                            }
                        }
                        self.message = format!("Recorded {} steps. Click Save to keep them.", events.len());
                        m.events = events;
                    }
                }
            }
        });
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
                let cur = LIGHTING_MODES.get(p.lighting_mode as usize).map(|s| s.to_string()).unwrap_or(format!("Mode {}", p.lighting_mode));
                egui::ComboBox::from_id_salt("mode").width(220.0).selected_text(cur).show_ui(ui, |ui| {
                    for (i, n) in LIGHTING_MODES.iter().enumerate() {
                        ui.selectable_value(&mut p.lighting_mode, i as u8, *n);
                    }
                });
                ui.end_row();
                if p.lighting_mode == 10 {
                    ui.label("");
                    ui.label(
                        RichText::new("Not offered by the E9PRO app for this mouse. It may show solid blue, or do nothing.")
                            .color(Color32::from_rgb(230, 180, 80)),
                    );
                    ui.end_row();
                }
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
        ui.add_space(10.0);
        ui.label(
            RichText::new("The mouse only has these built-in effects; the E9PRO app sends no color settings for it, so there's no custom solid color.")
                .weak(),
        );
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
        if self.hwnd == 0 {
            self.hwnd = win::find_window(0);
            let _ = std::fs::write(store::root().join("gui.hwnd"), self.hwnd.to_string());
        }
        // Tray "Quit": save, stop switching, and really close.
        if self.quit.load(Ordering::SeqCst) {
            if self.dirty() {
                self.save();
            }
            app::request_stop();
            store::write_preview(None);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // The X button hides to the tray instead of quitting.
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray();
            return;
        }
        let visible = win::is_visible(self.hwnd);
        if visible != self.was_visible {
            self.set_visible(visible);
            self.was_visible = visible;
            if visible && !app::is_running() {
                start_switcher();
            }
        }
        if let Some(rec) = &mut self.recorder {
            rec.capture(ctx);
        }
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
        self.recorder = None;
        if self.dirty() {
            self.save();
        }
        self.visible_mutex = None;
        store::write_preview(None);
    }
}

fn main() -> eframe::Result<()> {
    let start_hidden = std::env::args().any(|a| a == "--tray");

    // One copy at a time: a second launch just shows the first one's window.
    let Some(_instance) = win::NamedMutex::acquire("Local\\E9Switch.GuiInstance") else {
        if !start_hidden {
            let hwnd = std::fs::read_to_string(store::root().join("gui.hwnd")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
            win::show(hwnd);
        }
        return Ok(());
    };

    let (rgba, w, h) = win::icon_rgba(64);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("E9Switch")
            .with_icon(egui::IconData { rgba, width: w, height: h })
            .with_visible(!start_hidden)
            .with_inner_size([1060.0, 740.0])
            .with_min_inner_size([860.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "E9Switch",
        options,
        Box::new(|cc| {
            let g = Gui::new(cc);
            let _ = std::fs::create_dir_all(store::root());
            let _ = std::fs::write(store::root().join("gui.hwnd"), g.hwnd.to_string());
            Ok(Box::new(g))
        }),
    )
}
