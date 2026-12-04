# Installs E9Switch for the current user and opens the settings window.
$ErrorActionPreference = 'Stop'
# Build output: ./target/release, or the short target dir used when the
# checkout path is too deep for Windows MAX_PATH (see .cargo/config.toml).
$src = Join-Path $PSScriptRoot 'target\release'
if (-not (Test-Path "$src\e9switch-gui.exe")) { $src = Join-Path $env:TEMP 'e9t\release' }
if (-not (Test-Path "$src\e9switch-gui.exe")) { throw "Build first: cargo build --release" }
$dst = Join-Path $env:LOCALAPPDATA 'Programs\E9Switch'
New-Item -ItemType Directory -Force $dst | Out-Null

# Stop the running switcher so its exe can be replaced.
if (Test-Path "$dst\e9switch.exe") { & "$dst\e9switch.exe" stop | Out-Null }
for ($i = 0; $i -lt 20 -and (Get-Process e9switch-bg -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
Get-Process e9switch-bg, e9switch-gui -ErrorAction SilentlyContinue | Stop-Process -Force
Get-Process e9switch-bg, e9switch-gui -ErrorAction SilentlyContinue | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue

foreach ($f in 'e9switch.exe', 'e9switch-bg.exe', 'e9switch-gui.exe') {
    for ($try = 1; ; $try++) {
        try { Copy-Item "$src\$f" $dst -Force; break }
        catch { if ($try -ge 20) { throw }; Start-Sleep -Milliseconds 500 }
    }
}
Copy-Item (Join-Path $PSScriptRoot 'README.md') $dst -Force

# Start menu + desktop shortcuts.
$shell = New-Object -ComObject WScript.Shell
$targets = @(
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'E9Switch.lnk'),
    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'E9Switch.lnk')
)
foreach ($lnk in $targets) {
    $s = $shell.CreateShortcut($lnk)
    $s.TargetPath = "$dst\e9switch-gui.exe"
    $s.WorkingDirectory = $dst
    $s.Description = 'E9 Pro mouse profiles'
    $s.Save()
}

& "$dst\e9switch.exe" startup on
Start-Process "$dst\e9switch-gui.exe"
Write-Host 'E9Switch installed. Shortcuts added to the Start menu and desktop.'
