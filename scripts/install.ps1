# Build Agent Island for Windows and install it for the current user, the Windows twin of install.sh.
# Usage (PowerShell, from the repository):  .\scripts\install.ps1            build, install and start
#                                           .\scripts\install.ps1 -Uninstall  stop and remove the app
# Installs to %LOCALAPPDATA%\Programs\AgentIsland with a Start menu shortcut. Unsigned: SmartScreen may
# ask the first time. Agent configs are changed only from the app's own Set Up, and put back by its
# Uninstall, so run that before -Uninstall to restore them.
param([switch]$Uninstall)
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Dest = Join-Path $env:LOCALAPPDATA 'Programs\AgentIsland'
$Shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Agent Island.lnk'

# Ask a running island to quit, so it stops its chat turns, and force it only if it doesn't.
function Stop-Island {
    $Running = Get-Process -Name 'agent-island' -ErrorAction SilentlyContinue
    if (-not $Running) { return }
    $Exe = $Running[0].Path
    if ($Exe) { Start-Process -FilePath $Exe -ArgumentList '--quit' -Wait }
    for ($i = 0; $i -lt 20 -and (Get-Process -Name 'agent-island' -ErrorAction SilentlyContinue); $i++) {
        Start-Sleep -Milliseconds 250
    }
    Get-Process -Name 'agent-island' -ErrorAction SilentlyContinue | Stop-Process -Force
}

if ($Uninstall) {
    Stop-Island
    Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Agent Island' -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $Dest -ErrorAction SilentlyContinue
    Remove-Item -Force $Shortcut -ErrorAction SilentlyContinue
    Write-Host "Removed $Dest. Settings stay in HKCU\Software\AgentIsland and data in $env:LOCALAPPDATA\AgentIsland."
    exit 0
}

Push-Location (Join-Path $Root 'core')
try {
    cargo build --release -p island-windows -p island-hook
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
} finally {
    Pop-Location
}
$Built = Join-Path $Root 'core\target\release'

Stop-Island
New-Item -ItemType Directory -Force -Path $Dest | Out-Null
Copy-Item -Force (Join-Path $Built 'agent-island.exe') $Dest
Copy-Item -Force (Join-Path $Built 'island-hook.exe') $Dest

$Shell = New-Object -ComObject WScript.Shell
$Link = $Shell.CreateShortcut($Shortcut)
$Link.TargetPath = Join-Path $Dest 'agent-island.exe'
$Link.WorkingDirectory = $Dest
$Link.Description = 'Agent Island'
$Link.Save()

Start-Process (Join-Path $Dest 'agent-island.exe')
Write-Host "Installed $Dest\agent-island.exe"
