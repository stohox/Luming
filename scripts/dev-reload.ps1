# Fast dev hot-reload: rebuild and restart ONLY ime_server.exe without re-registering DLL
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    cargo build --release -p ime-server
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    Get-Process -Name "ime_server" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 200

    $InstallDir = "C:\Program Files\ZenIme"
    if (Test-Path $InstallDir) {
        Copy-Item -Force "target\release\ime_server.exe" (Join-Path $InstallDir "ime_server.exe")
        Start-Process -FilePath (Join-Path $InstallDir "ime_server.exe")
        Write-Host "Hot-reloaded $InstallDir\ime_server.exe"
    } else {
        Copy-Item -Force "target\release\ime_server.exe" "dist\ime_server.exe"
        Start-Process -FilePath (Join-Path $Root "dist\ime_server.exe")
        Write-Host "Hot-reloaded dist\ime_server.exe"
    }
} finally {
    Pop-Location
}
