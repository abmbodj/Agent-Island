# Windows half of a release: build -> zip -> upload to a draft GitHub release, which the Mac's
# scripts/release.sh then completes with the DMG and appcast and publishes.
# Usage (PowerShell, from the repository):  .\scripts\release-windows.ps1 1.0.0           build and upload
#                                           .\scripts\release-windows.ps1 1.0.0 -DryRun   build the zip only
# Unsigned: code signing is left to the maintainer. Needs Rust, and gh signed in for the upload.
param([Parameter(Mandatory = $true)][string]$Version, [switch]$DryRun)
$ErrorActionPreference = 'Stop'
$Repo = 'abmbodj/AgentIsland'
$Root = Split-Path -Parent $PSScriptRoot

$Toml = Get-Content -Raw (Join-Path $Root 'core\island-windows\Cargo.toml')
if ($Toml -notmatch "(?m)^version = `"$([regex]::Escape($Version))`"") {
    throw "core\island-windows\Cargo.toml isn't at version $Version; bump the versions first."
}

# The zip must be built from the commit the tag will name: a clean tree at origin/main.
$ErrorActionPreference = 'Continue'
git -C $Root fetch -q origin main
$Head = (git -C $Root rev-parse HEAD).Trim()
$Main = (git -C $Root rev-parse origin/main).Trim()
$Dirty = git -C $Root status --porcelain --untracked-files=no
$ErrorActionPreference = 'Stop'
if (-not $DryRun) {
    if ($Head -ne $Main) { throw "HEAD ($Head) isn't origin/main ($Main): check out the merged main first." }
    if ($Dirty) { throw 'The working tree has changes: release from a clean main.' }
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

$Out = Join-Path $Root "build\release\$Version"
$Stage = Join-Path $Out 'AgentIsland'
Remove-Item -Recurse -Force $Out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item (Join-Path $Built 'agent-island.exe'), (Join-Path $Built 'island-hook.exe') $Stage
Copy-Item (Join-Path $Root 'LICENSE') (Join-Path $Stage 'LICENSE.txt')
Set-Content -LiteralPath (Join-Path $Stage 'README.txt') -Encoding UTF8 -Value @"
Agent Island $Version for Windows

1. Keep this folder somewhere permanent, for example %LOCALAPPDATA%\Programs\AgentIsland.
   agent-island.exe and island-hook.exe must stay together.
2. Start agent-island.exe. It isn't code-signed yet, so SmartScreen may ask first:
   choose More info, then Run anyway.
3. Press Set Up. You see the exact config changes before anything is written.
   Turn on Launch at login from the tray menu.

To update, quit Agent Island from the tray menu and replace both files with the new ones.
To uninstall, choose Remove Integrations... in the tray menu first, then delete this folder.

https://github.com/$Repo
"@

$Zip = Join-Path $Out "AgentIsland-windows-$Version.zip"
Compress-Archive -Path $Stage -DestinationPath $Zip
# Versionless copy so .../releases/latest/download/AgentIsland-windows.zip is a stable download link.
$Latest = Join-Path $Out 'AgentIsland-windows.zip'
Copy-Item $Zip $Latest
Write-Host "Built: $Zip"

if ($DryRun) { Write-Host 'Dry run: not uploading.'; exit 0 }

$Tag = "v$Version"
$ErrorActionPreference = 'Continue'
gh release view $Tag --repo $Repo *> $null
$Exists = $LASTEXITCODE -eq 0
if ($Exists) {
    $Target = (gh release view $Tag --repo $Repo --json targetCommitish --jq .targetCommitish).Trim()
    if ($Target -ne $Head) { $ErrorActionPreference = 'Stop'; throw "$Tag targets $Target, but this build is ${Head}: check out that commit and run again." }
    gh release upload $Tag $Zip $Latest --repo $Repo --clobber
} else {
    gh release create $Tag $Zip $Latest --repo $Repo --draft --target $Head --title "Agent Island $Version" --generate-notes
}
$Code = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
if ($Code -ne 0) { throw 'gh failed' }
if ($Exists) { Write-Host "Uploaded to $Tag." } else { Write-Host "Uploaded to a draft $Tag. Run scripts/release.sh $Version on the Mac to add the DMG and publish it." }
