# E9Switch

Automatic per-game profiles for the Solakaka E9 Pro mouse, written in Rust.
It replaces the vendor app (`GamingMS.exe`). The settings window uses egui;
the switcher and the command-line tool use only Windows itself.

- Each profile can be linked to one or more `.exe` names. While one of those
  programs' windows is in front (or, optionally, while it is running), its
  profile is on the mouse.
- A **default** profile is used when no linked program is running.
- Everything is per profile: all 17 button bindings, macros, DPI levels and
  colors, polling rate, lift-off, debounce, lighting, angle snap / motion sync
  / ripple control, and power settings.
- If several linked programs are running, the one in the foreground wins.
- Profile files are plain text. Edits are picked up automatically, with no restart.

> Close the vendor app before running E9Switch: it pushes its own profile to
> the mouse when it starts.

## Using it

Open **E9Switch** from the Start menu or the desktop. The window has:

- **Profiles** (left): new, copy, delete, make default, import from the E9PRO app.
- **Games**: **Browse for a game…** links an exact `.exe` file, so the same
  game installed in two folders can have different profiles. (Links by name
  only, from older versions, still match in any folder.)
- **Buttons**: what each of the 17 buttons does (key with modifiers, mouse
  button, DPI up/down, macro, or a raw vendor code).
- **Macros**: **Record keystrokes** (with real timing or a fixed delay), or
  edit the steps by hand (press/release, key, delay). Choose what the button
  does: play N times, repeat while held, or repeat until pressed again.
- **Buttons** also shows the E9 Pro photos from the installed E9PRO app with
  the numbered buttons (hover for the binding, click to find it in the list).
- **DPI**, **Lighting** (the mouse's built-in effects; it has no custom
  colors), **Sensor & power**.
- Top bar: auto-switching on/off, **Start with Windows**, **Only while the
  game window is active**, and **Show the profile I'm editing on the mouse**.

While the window is open, the mouse shows the profile you're editing, and
**Save changes** applies right away. The X button hides the window to the
tray; game switching takes over again. The tray icon (it may be in the ^
overflow) has Open and Quit. Start with Windows launches it straight to the
tray.

Programs: `e9switch-gui.exe` (the window), `e9switch-bg.exe` (the background
switcher that starts with Windows), `e9switch.exe` (command line).
Rebuild and reinstall with `cargo build --release` then `install.ps1`.

## Quick start (command line)

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File .\install.ps1   # installs + shortcuts

e9switch import                    # copies your E9PRO app profiles
e9switch list
e9switch link Profile2 valorant.exe
e9switch default Profile1
e9switch start                     # background switcher (e9switch-bg.exe)
e9switch startup on                # start with Windows
```

Commands: `start`, `stop`, `run` (switcher in the console, shows each
switch), `log`, `import [dir]`, `list`, `new <name> [--from P]`,
`link <profile> <exe>`, `default <profile>`, `apply <profile>`,
`packets <profile>`, `startup on|off`, `where`.

If the checkout path is very deep, linking can hit Windows' 260-character
path limit. In that case add a `.cargo/config.toml` with a short
`target-dir` (install.ps1 also looks in `%TEMP%\e9t`).

Files live in `%APPDATA%\E9Switch\`: `settings.ini`, `profiles\*.ini`, and
`e9switch.log`.

## Profile format

```ini
[profile]
name = Valorant
exe = valorant.exe, valorant-win64-shipping.exe
slot = 0

[buttons]
0 = 700027    # 0 key
1 = 901100    # Macro slot 1 (loop mode 1)
12 = 100100   # Left Button
...

[macro 1]
down 1 1000   # press "1", wait 1000 ms
up 1 0
```

Button codes are 3 bytes: `70 MM KK` = keyboard key `KK` (HID usage) with
modifier bits `MM` (1 Ctrl, 2 Shift, 4 Alt, 8 Win); `10 xx 00` = mouse button
(`01` left, `02` right, `04` middle, `08` back, `10` forward, `20`/`40` wheel);
`40 02 00` / `40 03 00` = DPI+/DPI-; `90 MS NN` = macro slot `S` with
repeat mode `M`: 1 = while held, 2 = `NN` times, 4 = until pressed again.

Macro keys: letter/number/F-key names, `Space`, `Enter`, `LCtrl`, `LShift`,
`LAlt`, `LWin`, `MouseLeft`, `MouseRight`, ..., or `0xNN` (HID usage).
Delays go up to 4095 ms per event.

## Protocol (decoded from the vendor app)

Config interface: VID `04F3`, PID `026D`/`026E`/`026F`, the collection on
usage page `0x000A` with feature reports. Every command is a 32-byte feature
report:

```
[0] 06  [1] cmd  [2] seq  [3] part<<4|total  [4] checksum  [5..] payload
checksum = sum of all 32 bytes (with byte 4 = 0), mod 256
```

After each write, wait about 60 ms and read feature report 06. A nonzero
byte 1 is the acknowledgement.

| cmd | payload |
|-----|---------|
| 0A | onboard slot (0-4) |
| 01 | 17 x 3-byte button codes, 2 parts (9 + 8) |
| 02 | `[level][enabled mask][6 x u16 LE]`; part 0 = X, part 1 = Y |
| 03 | 8 DPI colors, RGB |
| 04 | polling: 08=125, 04=250, 02=500, 01=1000, 11=2000, 12=4000, 14=8000 Hz |
| 05 | lift-off: 1 or 2 |
| 06 | lighting `[00][mode][(brightness+1)<<4 \| (speed+1)][on]` |
| 07 | power `[sleep minutes][motion wake-up][lighting off while moving]` |
| 08 | sensor `[angle snap][motion sync][ripple control]` |
| 09 | debounce ms |
| 11 | `FF`, sent before macro data |
| 10 | macro: `[len = bytes+1][slot][up to 25 bytes]`, multi-part if longer |

Macro event (3 bytes): `[release 0x80 | type<<4 | delay>>8][delay & FF][code]`.
Types: 3 = key (HID usage), 2 = modifier bitmask, 1 = mouse-button bitmask,
4/5/6 = wheel events. The delay is the pause after that event.

Not decoded yet: per-mode custom lighting colors (the `ColorSelected` /
`FixedColor` lists) and pairing. The vendor app's `0x71` and `0x5581` buffers
are only seen in its code, not on the wire during normal use.

## Tests

`cargo test` checks packet building against packets captured from the vendor
app, macro encoding and splitting, `.psf` macro conversion, profile text round
trips, and profile selection.
