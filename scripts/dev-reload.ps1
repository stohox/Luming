# Fast dev hot-reload: rebuild and restart ONLY ime_server.exe without re-registering DLL
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    cargo build --release -p ime-server
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    Get-Process -Name "Luming","ime_server" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 200

    $InstallDir = "C:\Program Files\Luming"
    if (Test-Path $InstallDir) {
        Copy-Item -Force "target\release\Luming.exe" (Join-Path $InstallDir "Luming.exe")
        Start-Process -FilePath (Join-Path $InstallDir "Luming.exe")
        Write-Host "Hot-reloaded $InstallDir\Luming.exe"
    } else {
        Copy-Item -Force "target\release\Luming.exe" "dist\Luming.exe"
        Start-Process -FilePath (Join-Path $Root "dist\Luming.exe")
        Write-Host "Hot-reloaded dist\Luming.exe"
    }
} finally {
    Pop-Location
}
