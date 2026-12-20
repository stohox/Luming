# Build release binaries, assemble dist/, and build single-file Luming-Setup-v<ver>-x64.exe
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    $verMatch = Select-String -Path "Cargo.toml" -Pattern 'version\s*=\s*"([^"]+)"' | Select-Object -First 1
    $Version = if ($verMatch) { $verMatch.Matches[0].Groups[1].Value } else { "1.1.0" }

    if (-not (Test-Path "data\base.dict")) {
        Write-Host "[1/5] Building base.dict from open-source rime-ice dictionaries..."
        cargo run --release -p dict-builder
        if ($LASTEXITCODE -ne 0) { throw "dict-builder failed" }
    } else {
        Write-Host "[1/5] Using existing data\base.dict"
    }

    Write-Host "[2/5] Building Luming.exe and luming_tsf.dll (release)..."
    cargo build --release -p ime-server -p ime-tsf
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    Write-Host "[3/5] Assembling dist/..."
    $Dist = Join-Path $Root "dist"
    New-Item -ItemType Directory -Force $Dist | Out-Null
    # A dev-reload instance running straight from dist\ would lock Luming.exe.
    $dev = Get-Process -Name "Luming" -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq (Join-Path $Dist "Luming.exe") }
    if ($dev) {
        $dev | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 400   # let the OS release the image handle
    }
    Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $Dist "ime_server.exe"), (Join-Path $Dist "ime_tsf.dll")
    Get-ChildItem -Path $Dist -Filter "luming_tsf32.dll.old.*" -File -ErrorAction SilentlyContinue |
        Remove-Item -Force -ErrorAction SilentlyContinue
    Copy-Item -Force "target\release\Luming.exe" (Join-Path $Dist "Luming.exe")
    Copy-Item -Force "target\release\luming_tsf.dll" (Join-Path $Dist "luming_tsf.dll")
    Copy-Item -Force "data\base.dict" (Join-Path $Dist "base.dict")

    # A 32-bit TSF DLL is required for 32-bit hosts (WPS Office, many legacy apps).
    # It needs the optional i686-pc-windows-gnu target plus a mingw-w64 i686 linker.
    Write-Host "[4/5] Building 32-bit TSF DLL (for WPS and other 32-bit applications)..."
    $Dll32 = Join-Path $Dist "luming_tsf32.dll"
    $linker = $env:CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER
    if (-not $linker -and $env:LUMING_MINGW32_DIR) {
        $candidate = Join-Path $env:LUMING_MINGW32_DIR "bin\i686-w64-mingw32-gcc.exe"
        if (Test-Path $candidate) { $linker = $candidate }
    }
    if (-not $linker) {
        $found = Get-Command "i686-w64-mingw32-gcc.exe" -ErrorAction SilentlyContinue
        if ($found) { $linker = $found.Source }
    }
    if (-not $linker) {
        foreach ($candidate in @("C:\msys64\mingw32\bin\i686-w64-mingw32-gcc.exe", "C:\mingw32\bin\i686-w64-mingw32-gcc.exe")) {
            if (Test-Path $candidate) { $linker = $candidate; break }
        }
    }

    $hasTarget = (rustup target list --installed 2>$null) -contains "i686-pc-windows-gnu"
    if ($linker -and $hasTarget) {
        $env:CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER = $linker
        Write-Host "  Linker: $linker"
        cargo build --release -p ime-tsf --target i686-pc-windows-gnu
        if ($LASTEXITCODE -ne 0) { throw "32-bit ime-tsf build failed" }
        # A 32-bit host (e.g. WPS) may hold this DLL loaded; Windows still allows
        # renaming a loaded image in place, then writing the replacement.
        $src32 = "target\i686-pc-windows-gnu\release\luming_tsf.dll"
        try {
            Copy-Item -Force $src32 $Dll32 -ErrorAction Stop
        } catch {
            $old32 = "$Dll32.old.$([DateTimeOffset]::UtcNow.ToUnixTimeSeconds())"
            Move-Item -Force $Dll32 $old32
            Copy-Item -Force $src32 $Dll32
        }
        Write-Host "  Built dist\luming_tsf32.dll"
    } elseif (Test-Path $Dll32) {
        Write-Host "  32-bit toolchain unavailable; reusing existing dist\luming_tsf32.dll"
    } else {
        Write-Host "  WARNING: 32-bit toolchain unavailable; 32-bit apps will NOT be supported in this build."
        Write-Host "  Install target: rustup target add i686-pc-windows-gnu"
        Write-Host "  Then set LUMING_MINGW32_DIR (or CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER) to a mingw-w64 i686 toolchain."
    }

    Write-Host "[5/5] Building single-file installer Luming-Setup-v$Version-x64.exe..."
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
