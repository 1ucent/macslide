<#
.SYNOPSIS
    Installs (or removes) MacSlide, the iPadOS-style slide-to-power-off menu for Windows.

.DESCRIPTION
    Downloads MacSlide.exe and the helper files from GitHub Releases and installs
    them per-user into %LOCALAPPDATA%\Programs\MacSlide (no admin rights needed).
    Adds Start Menu (and Desktop) shortcuts, registers MacSlide to start with
    Windows, and launches it into the notification area.

.EXAMPLE
    irm https://github.com/1ucent/macslide/releases/latest/download/install.ps1 | iex

.EXAMPLE
    .\install.ps1 -Version v1.0.0 -NoAutostart -NoLaunch

.EXAMPLE
    .\install.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [string]$Repo = $(if ($env:MACSLIDE_REPO) { $env:MACSLIDE_REPO } else { '1ucent/macslide' }),
    [string]$Version = 'latest',
    [switch]$NoAutostart,
    [switch]$NoLaunch,
    [switch]$NoDesktopShortcut,
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch { }

$AppName    = 'MacSlide'
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\$AppName"
$ExePath    = Join-Path $InstallDir "$AppName.exe"
$RunKey     = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$StartMenu  = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\$AppName.lnk"
$DesktopDir = [Environment]::GetFolderPath('Desktop')
$DesktopLnk = Join-Path $DesktopDir "$AppName Power Menu.lnk"
$ConfigDir  = Join-Path $env:APPDATA $AppName

function Write-Step([string]$Text) { Write-Host "  -> $Text" -ForegroundColor Cyan }

function Stop-RunningApp {
    Get-Process -Name $AppName -ErrorAction SilentlyContinue | ForEach-Object {
        try { $_.Kill() } catch { }
    }
    Start-Sleep -Milliseconds 400
}

function Remove-Shortcut([string]$Path) {
    if ($Path -and (Test-Path -LiteralPath $Path)) {
        Remove-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    }
}

function New-Shortcut([string]$Path, [string]$Target, [string]$Description) {
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($Path)
    $shortcut.TargetPath = $Target
    $shortcut.WorkingDirectory = (Split-Path -Parent $Target)
    $shortcut.Description = $Description
    $shortcut.IconLocation = "$Target,0"
    $shortcut.Save()
}

# ---------------------------------------------------------------------------
# Uninstall
# ---------------------------------------------------------------------------
if ($Uninstall) {
    Write-Host "Uninstalling $AppName ..." -ForegroundColor White
    Stop-RunningApp
    Remove-ItemProperty -Path $RunKey -Name $AppName -ErrorAction SilentlyContinue
    Remove-Shortcut $StartMenu
    Remove-Shortcut $DesktopLnk
    if (Test-Path -LiteralPath $ConfigDir) { Remove-Item -LiteralPath $ConfigDir -Recurse -Force }
    if (Test-Path -LiteralPath $InstallDir) {
        # The install folder contains this script and Uninstall.cmd, which is
        # still being read by cmd.exe right now. Delete the folder ~1 s later
        # from a detached helper so cmd finishes cleanly (no "path not found").
        $cleanup = Join-Path $env:TEMP ("MacSlide-cleanup-" + [Guid]::NewGuid().ToString('N') + ".cmd")
        $lines = @(
            '@echo off',
            'ping -n 2 127.0.0.1 >nul',
            "rmdir /s /q `"$InstallDir`"",
            'del /f /q "%~f0" >nul 2>&1'
        )
        Set-Content -LiteralPath $cleanup -Value $lines -Encoding ASCII
        Start-Process -FilePath $cleanup -WindowStyle Hidden
    }
    Write-Host "  $AppName was removed (files, shortcuts, startup entry and settings)." -ForegroundColor Green
    return
}

# ---------------------------------------------------------------------------
# Install
# ---------------------------------------------------------------------------
Write-Host "Installing $AppName from GitHub ($Repo) ..." -ForegroundColor White

if ($Version -eq 'latest') {
    $base = "https://github.com/$Repo/releases/latest/download"
} else {
    $base = "https://github.com/$Repo/releases/download/$Version"
}

$tmp = Join-Path $env:TEMP ("MacSlide-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp -Force | Out-Null

try {
    $ProgressPreference = 'SilentlyContinue'

    # --- download the executable from the GitHub release -------------------
    Write-Step "Downloading $base/$AppName.exe"
    $exeTmp = Join-Path $tmp "$AppName.exe"
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$AppName.exe" -OutFile $exeTmp
    } catch {
        throw "Download failed: $($_.Exception.Message)`nMake sure $Repo has a published release with $AppName.exe, or pass -Version <tag>."
    }

    # sanity-check: we must have received a real Windows executable, not an HTML error page
    $bytes = [System.IO.File]::ReadAllBytes($exeTmp)
    if ($bytes.Length -lt 500KB -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        throw "The downloaded file does not look like $AppName.exe. Is a release published at $base ?"
    }
    Write-Step ("Downloaded {0:N1} MB" -f ($bytes.Length / 1MB))

    # --- optional helper files (best effort) --------------------------------
    foreach ($extra in 'install.ps1', 'install.cmd') {
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/$extra" -OutFile (Join-Path $tmp $extra)
        } catch { }
    }

    # --- stop a running copy, then install ----------------------------------
    Write-Step 'Stopping a running copy (if any)'
    Stop-RunningApp

    Write-Step "Installing to $InstallDir"
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    Copy-Item -LiteralPath $exeTmp -Destination $ExePath -Force

    # keep a copy of this installer next to the app so uninstalling works offline
    $self = $PSCommandPath
    if (-not $self -or -not (Test-Path -LiteralPath $self)) {
        $self = Join-Path $tmp 'install.ps1'
    }
    if ($self -and (Test-Path -LiteralPath $self)) {
        Copy-Item -LiteralPath $self -Destination (Join-Path $InstallDir 'install.ps1') -Force
    }
    $uninstallCmd = "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0install.ps1`" -Uninstall`r`n"
    Set-Content -LiteralPath (Join-Path $InstallDir 'Uninstall.cmd') -Value $uninstallCmd -Encoding ASCII

    # --- shortcuts -----------------------------------------------------------
    Write-Step 'Creating Start menu shortcut'
    New-Item -ItemType Directory -Path (Split-Path -Parent $StartMenu) -Force | Out-Null
    New-Shortcut -Path $StartMenu -Target $ExePath -Description 'MacSlide power menu'
    if (-not $NoDesktopShortcut -and $DesktopDir -and (Test-Path -LiteralPath $DesktopDir)) {
        Write-Step 'Creating desktop shortcut'
        New-Shortcut -Path $DesktopLnk -Target $ExePath -Description 'MacSlide power menu'
    }

    # --- start with Windows --------------------------------------------------
    if (-not $NoAutostart) {
        Write-Step 'Registering MacSlide to start with Windows'
        New-Item -Path $RunKey -Force | Out-Null
        Set-ItemProperty -Path $RunKey -Name $AppName -Value "`"$ExePath`" --autostart"
    }

    # --- launch --------------------------------------------------------------
    if (-not $NoLaunch) {
        Write-Step 'Starting MacSlide (it waits in the notification area)'
        Start-Process -FilePath $ExePath
    }

    Write-Host ''
    Write-Host "  $AppName is installed." -ForegroundColor Green
    Write-Host ''
    Write-Host "  Open the menu : Ctrl+Alt+P  (or click / double-click the tray icon)"
    Write-Host "  Shut down     : grab the round knob and slide it to the far right"
    Write-Host "  Restart       : slide the blue knob to the far right"
    Write-Host "  Close         : Esc or the round X button"
    Write-Host "  Change hotkey : edit $ConfigDir\config.json  (e.g. { `"hotkey`": `"Ctrl+Alt+Shift+Q`" })"
    Write-Host "  Uninstall     : run `"$InstallDir\Uninstall.cmd`"  (or re-run install.ps1 -Uninstall)"
    Write-Host ''
} finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
