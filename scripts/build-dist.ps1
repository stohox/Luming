# Build release binaries, assemble dist/, and build single-file Luming-Setup-v<ver>-x64.exe
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    $verMatch = Select-String -Path "Cargo.toml" -Pattern 'version\s*=\s*"([^"]+)"' | Select-Object -First 1
    $Version = if ($verMatch) { $verMatch.Matches[0].Groups[1].Value } else { "1.1.0" }

    if (-not (Test-Path "data\base.dict")) {
        Write-Host "[1/4] Building base.dict from open-source rime-ice dictionaries..."
        cargo run --release -p dict-builder
        if ($LASTEXITCODE -ne 0) { throw "dict-builder failed" }
    } else {
        Write-Host "[1/4] Using existing data\base.dict"
    }

    Write-Host "[2/4] Building Luming.exe and luming_tsf.dll (release)..."
    cargo build --release -p ime-server -p ime-tsf
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    Write-Host "[3/4] Assembling dist/..."
    $Dist = Join-Path $Root "dist"
    New-Item -ItemType Directory -Force $Dist | Out-Null
    Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $Dist "ime_server.exe"), (Join-Path $Dist "ime_tsf.dll")
    Copy-Item -Force "target\release\Luming.exe" (Join-Path $Dist "Luming.exe")
    Copy-Item -Force "target\release\luming_tsf.dll" (Join-Path $Dist "luming_tsf.dll")
    Copy-Item -Force "data\base.dict" (Join-Path $Dist "base.dict")

    Write-Host "[4/4] Building single-file installer Luming-Setup-v$Version-x64.exe..."
    cargo build --release -p luming-setup
    if ($LASTEXITCODE -ne 0) { throw "luming-setup build failed" }
    $SetupOut = Join-Path $Dist "Luming-Setup-v$Version-x64.exe"
    Copy-Item -Force "target\release\Luming-Setup.exe" $SetupOut

    Write-Host ""
    Write-Host "Build complete! Artifacts in $Dist :"
    Get-ChildItem $Dist -File | Format-Table Name, @{Label="Size (MB)";Expression={[math]::Round($_.Length / 1MB, 2)}} -AutoSize
} finally {
    Pop-Location
}
