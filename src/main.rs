//! E9Switch command-line tool. The background switcher itself is
//! `e9switch-bg.exe`; `e9switch run` runs the same loop in this window.

use e9switch::{app, hid, procs, protocol, store};
use e9switch::profile::Profile;
use std::path::PathBuf;

fn find_profile(name: &str) -> Result<Profile, String> {
    let (profiles, _) = store::load_profiles();
    profiles
        .into_iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("no profile named '{name}' in {}", store::profiles_dir().display()))
}

fn import(dir: Option<String>) -> Result<(), String> {
    for line in e9switch::import::import(dir)? {
        println!("{line}");
    }
    Ok(())
}

fn list() {
    let settings = store::load_settings();
    let (profiles, errors) = store::load_profiles();
    println!("Profiles in {}:", store::profiles_dir().display());
    for p in &profiles {
        let def = if p.name.eq_ignore_ascii_case(&settings.default_profile) { "  [default]" } else { "" };
        let exes = if p.exes.is_empty() { "-".to_string() } else { p.exes.join(", ") };
        println!("  {:<20} exe: {exes}{def}", p.name);
    }
    for e in errors {
        println!("  ! {e}");
    }
    let running = procs::running(!settings.only_when_focused);
    let fg = procs::foreground();
    if let Some(p) = app::choose(&profiles, &settings.default_profile, fg.as_ref(), &running, settings.only_when_focused) {
        println!("Right now this would use: {}", p.name);
    }
    println!("Switcher: {}", if app::is_running() { "running" } else { "NOT running (start it with: e9switch start)" });
}

fn link(name: &str, exe: &str) -> Result<(), String> {
    let mut p = find_profile(name)?;
    // A full path links that exact file; a bare name links it in any folder.
    let exe = exe.trim().trim_matches('"').to_string();
    if !p.exes.iter().any(|e| e.eq_ignore_ascii_case(&exe)) {
        p.exes.push(exe.clone());
    }
    store::save_profile(&p).map_err(|e| e.to_string())?;
    println!("'{}' now activates for {}", p.name, p.exes.join(", "));
    Ok(())
}

fn new_profile(name: &str, from: Option<&str>) -> Result<(), String> {
    if find_profile(name).is_ok() {
        return Err(format!("profile '{name}' already exists"));
    }
    let settings = store::load_settings();
    let mut p = match from {
        Some(f) => find_profile(f)?,
        None => find_profile(&settings.default_profile).unwrap_or_default(),
    };
    p.name = name.to_string();
    p.exes.clear();
    let path = store::save_profile(&p).map_err(|e| e.to_string())?;
    println!("created {}", path.display());
    Ok(())
}

fn startup(on: bool) -> Result<(), String> {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let status = if on {
        // Prefer the tray app (it starts the switcher); fall back to the bare switcher.
        let gui = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("e9switch-gui.exe");
        let cmdline = if gui.exists() { format!("\"{}\" --tray", gui.display()) } else { format!("\"{}\"", bg_exe()?.display()) };
        std::process::Command::new("reg")
            .args(["add", key, "/v", "E9Switch", "/t", "REG_SZ", "/d", &cmdline, "/f"])
            .status()
    } else {
        std::process::Command::new("reg").args(["delete", key, "/v", "E9Switch", "/f"]).status()
    }
    .map_err(|e| e.to_string())?;
    if status.success() {
        println!("start with Windows: {}", if on { "on" } else { "off" });
        Ok(())
    } else {
        Err("reg.exe failed".into())
    }
}

fn bg_exe() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let bg = me.with_file_name("e9switch-bg.exe");
    if bg.exists() {
        Ok(bg)
    } else {
        Err(format!("{} not found next to e9switch.exe", bg.display()))
    }
}

fn start() -> Result<(), String> {
    if app::is_running() {
        println!("already running");
        return Ok(());
    }
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    std::process::Command::new(bg_exe()?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::sleep(std::time::Duration::from_millis(500));
    println!("{}", if app::is_running() { "started in the background" } else { "failed to start; see the log" });
    Ok(())
}

fn stop() {
    if app::request_stop() {
        println!("stopped");
    } else {
        println!("not running");
    }
}

const HELP: &str = "\
E9Switch - automatic per-game profiles for the Solakaka E9 Pro

usage: e9switch [command]

  start                   start the background switcher
  stop                    stop the background switcher
  run                     run the switcher in this window (shows each switch; Ctrl+C to quit)
  log                     show the last lines of the switch log
  import [dir]            import vendor .psf profiles (default: the E9PRO app's data folder)
  list                    show profiles and which one would be active now
  new <name> [--from P]   create a profile (copy of the default, or of P)
  link <profile> <exe>    activate <profile> while <exe> is running (e.g. valorant.exe)
  default <profile>       profile used when no linked game is running
  apply <profile>         push a profile to the mouse once
  packets <profile>       print the raw packets a profile would send
  startup on|off          start with Windows
  where                   show the config folder

Profiles are plain text files you can edit; changes are picked up automatically.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");
    let arg = |i: usize| args.get(i).map(|s| s.as_str());
    let result: Result<(), String> = match cmd {
        "run" => {
            if app::is_running() {
                Err("the background switcher is running; stop it first with: e9switch stop".into())
            } else {
                println!("watching programs; press Ctrl+C to quit");
                app::run();
                Ok(())
            }
        }
        "start" => start(),
        "log" => {
            let text = std::fs::read_to_string(store::log_path()).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            for l in &lines[lines.len().saturating_sub(20)..] {
                println!("{l}");
            }
            Ok(())
        }
        "stop" => {
            stop();
            Ok(())
        }
        "import" => import(args.get(1).cloned()),
        "list" => {
            list();
            Ok(())
        }
        "new" => match arg(1) {
            Some(n) => new_profile(n, if arg(2) == Some("--from") { arg(3) } else { None }),
            None => Err("usage: e9switch new <name> [--from <profile>]".into()),
        },
        "link" => match (arg(1), arg(2)) {
            (Some(p), Some(e)) => link(p, e),
            _ => Err("usage: e9switch link <profile> <exe>".into()),
        },
        "default" => match arg(1) {
            Some(n) => find_profile(n).and_then(|p| {
                let mut s = store::load_settings();
                s.default_profile = p.name.clone();
                store::save_settings(&s).map_err(|e| e.to_string())?;
                println!("default profile: {}", p.name);
                Ok(())
            }),
            None => Err("usage: e9switch default <profile>".into()),
        },
        "apply" => match arg(1) {
            Some(n) => find_profile(n).and_then(|p| {
                let mut dev = hid::Device::open().ok_or("E9 Pro not found")?;
                app::apply(&mut dev, &p)?;
                println!("applied '{}'", p.name);
                Ok(())
            }),
            None => Err("usage: e9switch apply <profile>".into()),
        },
        "packets" => match arg(1) {
            Some(n) => find_profile(n).map(|p| {
                for pk in protocol::profile_packets(&p) {
                    println!("{}", pk.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" "));
                }
            }),
            None => Err("usage: e9switch packets <profile>".into()),
        },
        "startup" => match arg(1) {
            Some("on") => startup(true),
            Some("off") => startup(false),
            _ => Err("usage: e9switch startup on|off".into()),
        },
        "where" => {
            println!("{}", store::root().display());
            Ok(())
        }
        _ => {
            println!("{HELP}");
            Ok(())
        }
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
