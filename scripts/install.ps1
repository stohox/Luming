# Install and register 鹿鸣 Luming (64-bit + 32-bit Windows TSF) into C:\Program Files\Luming
param(
    [switch]$NoAutoStart,
    [switch]$ElevatedOnly
)
$ErrorActionPreference = "Stop"

$InstallDir = "C:\Program Files\Luming"

# Auto-elevate via UAC if not running as Administrator
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator
)
if (-not $isAdmin) {
    Write-Host "Requesting Administrator privileges to register Windows TSF IME..."
    $argList = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -ElevatedOnly"
    if ($NoAutoStart) { $argList += " -NoAutoStart" }
    $proc = Start-Process powershell.exe -Verb RunAs -ArgumentList $argList -Wait -PassThru
    if ($proc.ExitCode -ne 0) {
        throw "Elevated installation failed with exit code $($proc.ExitCode)"
    }
    # Start Luming.exe in the normal Medium-Integrity user session!
    Write-Host "Starting Luming.exe in user session..."
    Start-Process -FilePath (Join-Path $InstallDir "Luming.exe") -ArgumentList "--background"
    Write-Host ""
    Write-Host "鹿鸣 Luming installed successfully!"
    Write-Host "Press Win+Space to switch to '鹿鸣 Luming', then tap Shift to toggle Chinese/English."
    exit 0
}

$Root = Split-Path -Parent $PSScriptRoot
$Dist = Join-Path $Root "dist"

foreach ($f in @("luming_tsf.dll", "luming_tsf32.dll", "Luming.exe", "base.dict")) {
    if (-not (Test-Path (Join-Path $Dist $f))) {
        throw "Missing $Dist\$f. Please run scripts\build-dist.ps1 first."
    }
}

Write-Host "[1/5] Stopping any running Luming / ime_server and cleaning old ZenIme..."
Get-Process -Name "Luming","ime_server" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

$LegacyDir = "C:\Program Files\ZenIme"
$legacyDll = Join-Path $LegacyDir "ime_tsf.dll"
if (Test-Path $legacyDll) {
    Write-Host "Unregistering legacy ZenIME DLL ($legacyDll)..."
    Start-Process -FilePath "$env:SystemRoot\System32\regsvr32.exe" -ArgumentList "/u /s `"$legacyDll`"" -Wait
}
if (Test-Path $LegacyDir) {
    Remove-Item -Recurse -Force $LegacyDir -ErrorAction SilentlyContinue
}

Write-Host "[2/5] Copying files to $InstallDir ..."
New-Item -ItemType Directory -Force $InstallDir | Out-Null
Copy-Item -Force (Join-Path $Dist "Luming.exe") (Join-Path $InstallDir "Luming.exe")
Copy-Item -Force (Join-Path $Dist "base.dict") (Join-Path $InstallDir "base.dict")

# If an existing luming_tsf.dll is loaded by another process, rename it aside before replacing
$dstDll = Join-Path $InstallDir "luming_tsf.dll"
if (Test-Path $dstDll) {
    try {
        Copy-Item -Force (Join-Path $Dist "luming_tsf.dll") $dstDll
    } catch {
        $old = "$dstDll.old.$(Get-Date -Format 'yyyyMMddHHmmss')"
        Move-Item -Force $dstDll $old
        Copy-Item -Force (Join-Path $Dist "luming_tsf.dll") $dstDll
    }
} else {
    Copy-Item -Force (Join-Path $Dist "luming_tsf.dll") $dstDll
}

$dstDll32 = Join-Path $InstallDir "luming_tsf32.dll"
if (Test-Path $dstDll32) {
    try {
        Copy-Item -Force (Join-Path $Dist "luming_tsf32.dll") $dstDll32
    } catch {
        $old32 = "$dstDll32.old.$(Get-Date -Format 'yyyyMMddHHmmss')"
        Move-Item -Force $dstDll32 $old32
        Copy-Item -Force (Join-Path $Dist "luming_tsf32.dll") $dstDll32
    }
} else {
    Copy-Item -Force (Join-Path $Dist "luming_tsf32.dll") $dstDll32
}

Write-Host "[3/5] Granting UWP AppContainer read/execute permissions..."
icacls $InstallDir /grant "*S-1-15-2-1:(OI)(CI)(RX)" /Q | Out-Null

Write-Host "[4/5] Registering TSF COM DLLs via regsvr32 (32-bit then 64-bit)..."
# COM registration is bitness-specific; SysWOW64's 32-bit regsvr32 writes the WOW6432Node view.
$proc32 = Start-Process -FilePath "$env:SystemRoot\SysWOW64\regsvr32.exe" -ArgumentList "/s `"$dstDll32`"" -Wait -PassThru
if ($proc32.ExitCode -ne 0) {
    throw "32-bit regsvr32 failed with exit code $($proc32.ExitCode)"
}
$proc = Start-Process -FilePath "$env:SystemRoot\System32\regsvr32.exe" -ArgumentList "/s `"$dstDll`"" -Wait -PassThru
if ($proc.ExitCode -ne 0) {
    throw "regsvr32 failed with exit code $($proc.ExitCode)"
}

if (-not $NoAutoStart) {
    $runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    Remove-ItemProperty -Path $runKey -Name "ZenIME" -ErrorAction SilentlyContinue
    Set-ItemProperty -Path $runKey -Name "LumingIME" -Value "`"$InstallDir\Luming.exe`" --background"
}

if (-not $ElevatedOnly) {
    Write-Host "[5/5] Starting Luming.exe..."
    Start-Process -FilePath (Join-Path $InstallDir "Luming.exe") -ArgumentList "--background"
} else {
    Write-Host "[5/5] Elevated registration complete."
}

Write-Host ""
Write-Host "鹿鸣 Luming installed successfully!"
Write-Host "Press Win+Space to switch to '鹿鸣 Luming', then tap Shift to toggle Chinese/English."
