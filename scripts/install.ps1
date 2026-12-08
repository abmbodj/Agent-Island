# Build Agent Island for Windows and install it for the current user, the Windows twin of install.sh.
# Usage (PowerShell, from the repository):  .\scripts\install.ps1            build, install and start
#                                           .\scripts\install.ps1 -Uninstall  stop and remove the app
#                                           .\scripts\install.ps1 -EditorExtension  also install the VS Code /
#                                               Cursor companion that lets a jump show the exact integrated terminal
# Installs to %LOCALAPPDATA%\Programs\AgentIsland with a Start menu shortcut. Unsigned: SmartScreen may
# ask the first time. Agent configs are changed only from the app's own Set Up, and put back by its
# Uninstall, so run that before -Uninstall to restore them.
param([switch]$Uninstall, [switch]$EditorExtension)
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
    # Cargo prints progress on stderr, which PowerShell 5.1 turns into terminating errors under
    # ErrorActionPreference Stop when the output is redirected, so only the exit code decides.
    $ErrorActionPreference = 'Continue'
    cargo build --release -p island-windows -p island-hook
    $Code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($Code -ne 0) { throw 'cargo build failed' }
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

# The companion extension, packaged the way build-vsix.sh does, for each editor CLI on PATH.
if ($EditorExtension) {
    $Editors = @('code', 'cursor') | Where-Object { Get-Command $_ -ErrorAction SilentlyContinue }
    if (-not $Editors) { Write-Host 'No code or cursor command on PATH; skipped the editor extension.' }
    else {
        $Version = (Get-Content -Raw (Join-Path $Root 'vscode-ext\package.json') | ConvertFrom-Json).version
        $Stage = Join-Path ([IO.Path]::GetTempPath()) ('agent-island-vsix-' + [Guid]::NewGuid())
        New-Item -ItemType Directory -Force -Path (Join-Path $Stage 'extension') | Out-Null
        Copy-Item (Join-Path $Root 'vscode-ext\package.json'), (Join-Path $Root 'vscode-ext\extension.js') (Join-Path $Stage 'extension')
        Set-Content -LiteralPath (Join-Path $Stage '[Content_Types].xml') -Encoding UTF8 -Value '<?xml version="1.0" encoding="utf-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension=".json" ContentType="application/json"/><Default Extension=".js" ContentType="application/javascript"/><Default Extension=".vsixmanifest" ContentType="text/xml"/></Types>'
        Set-Content -LiteralPath (Join-Path $Stage 'extension.vsixmanifest') -Encoding UTF8 -Value @"
<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="en-US" Id="agent-island-jump" Version="$Version" Publisher="abmbodj"/>
    <DisplayName>Agent Island Jump</DisplayName>
    <Description xml:space="preserve">Lets Agent Island focus the exact integrated terminal running an agent session.</Description>
    <Properties><Property Id="Microsoft.VisualStudio.Code.Engine" Value="^1.80.0"/></Properties>
  </Metadata>
  <Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation>
  <Dependencies/>
  <Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/></Assets>
</PackageManifest>
"@
        $Vsix = Join-Path $Dest 'agent-island-jump.vsix'
        Remove-Item -Force $Vsix -ErrorAction SilentlyContinue
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::CreateFromDirectory($Stage, $Vsix)
        Remove-Item -Recurse -Force $Stage
        foreach ($Editor in $Editors) { & $Editor --install-extension $Vsix --force }
    }
}

Start-Process (Join-Path $Dest 'agent-island.exe')
Write-Host "Installed $Dest\agent-island.exe"
