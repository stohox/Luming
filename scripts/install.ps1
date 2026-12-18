# Install and register ZenIME (64-bit Windows TSF) into C:\Program Files\ZenIme
param(
    [switch]$NoAutoStart,
    [switch]$ElevatedOnly
)
$ErrorActionPreference = "Stop"

$InstallDir = "C:\Program Files\ZenIme"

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
    # Start ime_server.exe in the normal Medium-Integrity user session!
    Write-Host "Starting ime_server.exe in user session..."
    Start-Process -FilePath (Join-Path $InstallDir "ime_server.exe")
    Write-Host ""
    Write-Host "ZenIME installed successfully!"
    Write-Host "Press Win+Space to switch to 'ZenIME 轻音输入法', then tap Shift to toggle Chinese/English."
    exit 0
}

$Root = Split-Path -Parent $PSScriptRoot
$Dist = Join-Path $Root "dist"

foreach ($f in @("ime_tsf.dll", "ime_server.exe", "base.dict")) {
    if (-not (Test-Path (Join-Path $Dist $f))) {
        throw "Missing $Dist\$f. Please run scripts\build-dist.ps1 first."
    }
}

Write-Host "[1/5] Stopping any running ime_server.exe..."
Get-Process -Name "ime_server" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

Write-Host "[2/5] Copying files to $InstallDir ..."
New-Item -ItemType Directory -Force $InstallDir | Out-Null
Copy-Item -Force (Join-Path $Dist "ime_server.exe") (Join-Path $InstallDir "ime_server.exe")
Copy-Item -Force (Join-Path $Dist "base.dict") (Join-Path $InstallDir "base.dict")

# If an existing ime_tsf.dll is loaded by another process, rename it aside before replacing
$dstDll = Join-Path $InstallDir "ime_tsf.dll"
if (Test-Path $dstDll) {
    try {
        Copy-Item -Force (Join-Path $Dist "ime_tsf.dll") $dstDll
    } catch {
        $old = "$dstDll.old.$(Get-Date -Format 'yyyyMMddHHmmss')"
        Move-Item -Force $dstDll $old
        Copy-Item -Force (Join-Path $Dist "ime_tsf.dll") $dstDll
    }
} else {
    Copy-Item -Force (Join-Path $Dist "ime_tsf.dll") $dstDll
}

Write-Host "[3/5] Granting UWP AppContainer read/execute permissions..."
icacls $InstallDir /grant "*S-1-15-2-1:(OI)(CI)(RX)" /Q | Out-Null

Write-Host "[4/5] Registering TSF COM DLL via regsvr32..."
$proc = Start-Process -FilePath "$env:SystemRoot\System32\regsvr32.exe" -ArgumentList "/s `"$dstDll`"" -Wait -PassThru
if ($proc.ExitCode -ne 0) {
    throw "regsvr32 failed with exit code $($proc.ExitCode)"
}

if (-not $NoAutoStart) {
    $runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    Set-ItemProperty -Path $runKey -Name "ZenIME" -Value "`"$InstallDir\ime_server.exe`""
}

if (-not $ElevatedOnly) {
    Write-Host "[5/5] Starting ime_server.exe..."
    Start-Process -FilePath (Join-Path $InstallDir "ime_server.exe")
} else {
    Write-Host "[5/5] Elevated registration complete."
}

Write-Host ""
Write-Host "ZenIME installed successfully!"
Write-Host "Press Win+Space to switch to 'ZenIME 轻音输入法', then tap Shift to toggle Chinese/English."
