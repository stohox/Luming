# Build release binaries and assemble self-contained dist/ folder
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    if (-not (Test-Path "data\base.dict")) {
        Write-Host "[1/3] Building base.dict from open-source rime-ice dictionaries..."
        cargo run --release -p dict-builder
        if ($LASTEXITCODE -ne 0) { throw "dict-builder failed" }
    } else {
        Write-Host "[1/3] Using existing data\base.dict"
    }

    Write-Host "[2/3] Building ime_server.exe and ime_tsf.dll (release)..."
    cargo build --release -p ime-server -p ime-tsf
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    Write-Host "[3/3] Assembling dist/..."
    $Dist = Join-Path $Root "dist"
    New-Item -ItemType Directory -Force $Dist | Out-Null
    Copy-Item -Force "target\release\ime_server.exe" (Join-Path $Dist "ime_server.exe")
    Copy-Item -Force "target\release\ime_tsf.dll" (Join-Path $Dist "ime_tsf.dll")
    Copy-Item -Force "data\base.dict" (Join-Path $Dist "base.dict")

    Write-Host ""
    Write-Host "Build complete! Artifacts in $Dist :"
    Get-ChildItem $Dist | Format-Table Name, @{Label="Size (MB)";Expression={[math]::Round($_.Length / 1MB, 2)}} -AutoSize
} finally {
    Pop-Location
}
