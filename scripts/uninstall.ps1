# Uninstall and unregister 鹿鸣 Luming cleanly
param(
    [switch]$PurgeUserData
)
$ErrorActionPreference = "Stop"

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator
)
if (-not $isAdmin) {
    $argList = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    if ($PurgeUserData) { $argList += " -PurgeUserData" }
    Start-Process powershell.exe -Verb RunAs -ArgumentList $argList -Wait
    exit 0
}

$InstallDir = "C:\Program Files\Luming"
$dstDll = Join-Path $InstallDir "luming_tsf.dll"

Write-Host "[1/4] Stopping Luming.exe..."
Get-Process -Name "Luming","ime_server" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

if (Test-Path $dstDll) {
    Write-Host "[2/4] Unregistering TSF COM DLL..."
    Start-Process -FilePath "$env:SystemRoot\System32\regsvr32.exe" -ArgumentList "/u /s `"$dstDll`"" -Wait
}

Write-Host "[3/4] Removing startup entry..."
Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "LumingIME" -ErrorAction SilentlyContinue
Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "ZenIME" -ErrorAction SilentlyContinue

Write-Host "[4/4] Cleaning install directory..."
if (Test-Path $InstallDir) {
    Remove-Item -Recurse -Force $InstallDir -ErrorAction SilentlyContinue
}

if ($PurgeUserData) {
    $userDir = Join-Path $env:APPDATA "Luming"
    if (Test-Path $userDir) {
        Remove-Item -Recurse -Force $userDir
    }
}

Write-Host "鹿鸣 Luming uninstalled. (Any loaded DLL handles will release after closing active apps or signing out.)"
