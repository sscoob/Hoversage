<#
.SYNOPSIS
    Builds and installs Hoversage as a native Windows desktop + tray app searchable in Windows Search.
#>
param(
    [switch]$SkipBuild,
    [switch]$NoLaunch
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Hoversage"
$InstallExe = Join-Path $InstallDir "hoversage.exe"
$ReleaseExe = Join-Path $RepoRoot "target\release\hoversage.exe"

if (-not $SkipBuild) {
    Write-Host "Building Hoversage (release)..."
    Push-Location $RepoRoot
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path $ReleaseExe)) {
    throw "Release binary not found at $ReleaseExe"
}

# Stop any running Hoversage instances so the installed executable can be replaced cleanly.
$running = Get-Process -Name "hoversage" -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "Stopping running Hoversage instance(s)..."
    $running | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 400
}

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
Copy-Item -Path $ReleaseExe -Destination $InstallExe -Force

# Register the Start Menu shortcut so Windows Search finds Hoversage immediately.
Start-Process -FilePath $InstallExe -ArgumentList "--install-shortcut" -Wait -NoNewWindow

$Lnk = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Hoversage.lnk"
Write-Host "Installed: $InstallExe"
if (Test-Path $Lnk) {
    Write-Host "Windows Search shortcut: $Lnk"
} else {
    Write-Warning "Shortcut was not created at $Lnk"
}

if (-not $NoLaunch) {
    Write-Host "Launching Hoversage..."
    Start-Process -FilePath $InstallExe
}
