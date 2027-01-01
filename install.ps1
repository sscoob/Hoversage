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
$TargetDir = if ($env:CARGO_TARGET_DIR) {
    if ([System.IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR)) {
        $env:CARGO_TARGET_DIR
    } else {
        Join-Path $RepoRoot $env:CARGO_TARGET_DIR
    }
} else {
    Join-Path $RepoRoot "target"
}
$ReleaseExe = Join-Path $TargetDir "release\hoversage.exe"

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

# Ask any running Hoversage instance to quit cleanly (removes tray icon without leaving a ghost).
$running = Get-Process -Name "hoversage" -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "Stopping running Hoversage instance(s)..."
    Start-Process -FilePath $ReleaseExe -ArgumentList "--quit" -Wait -NoNewWindow -ErrorAction SilentlyContinue
    $stillRunning = Get-Process -Name "hoversage" -ErrorAction SilentlyContinue
    if ($stillRunning) {
        $stillRunning | Stop-Process -Force -ErrorAction SilentlyContinue
        $stillRunning | Wait-Process -Timeout 5 -ErrorAction SilentlyContinue
    }
    Start-Sleep -Milliseconds 250
}

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
$TempExe = "$InstallExe.tmp"
$copied = $false
for ($attempt = 1; $attempt -le 5; $attempt++) {
    try {
        Copy-Item -Path $ReleaseExe -Destination $TempExe -Force
        Move-Item -Path $TempExe -Destination $InstallExe -Force
        $copied = $true
        break
    } catch {
        Remove-Item -Path $TempExe -Force -ErrorAction SilentlyContinue
        if ($attempt -eq 5) { throw }
        Start-Sleep -Milliseconds (200 * $attempt)
    }
}
if (-not $copied) {
    throw "Failed to copy $ReleaseExe to $InstallExe"
}

# Register the Start Menu shortcut so Windows Search finds Hoversage immediately.
$shortcutProc = Start-Process -FilePath $InstallExe -ArgumentList "--install-shortcut" -Wait -NoNewWindow -PassThru
if ($shortcutProc.ExitCode -ne 0) {
    Write-Warning "Failed to update Windows Search shortcut (exit code $($shortcutProc.ExitCode))."
}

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
