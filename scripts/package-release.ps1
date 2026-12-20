# Package a self-contained Windows x64 release ZIP in dist/
param(
    [string]$Version = "1.0.0"
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $Dist = Join-Path $Root "dist"
    foreach ($f in @("Luming.exe", "luming_tsf.dll", "luming_tsf32.dll", "base.dict")) {
        if (-not (Test-Path (Join-Path $Dist $f))) {
            throw "Missing dist\$f. Run scripts\build-dist.ps1 first."
        }
    }

    $Stage = Join-Path $Dist "stage-v$Version"
    $ZipPath = Join-Path $Dist "Luming-v$Version-win64.zip"
    if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
    if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }

    New-Item -ItemType Directory -Force (Join-Path $Stage "dist") | Out-Null
    New-Item -ItemType Directory -Force (Join-Path $Stage "scripts") | Out-Null

    Copy-Item -Force (Join-Path $Dist "Luming.exe") (Join-Path $Stage "dist\Luming.exe")
    Copy-Item -Force (Join-Path $Dist "luming_tsf.dll") (Join-Path $Stage "dist\luming_tsf.dll")
    Copy-Item -Force (Join-Path $Dist "luming_tsf32.dll") (Join-Path $Stage "dist\luming_tsf32.dll")
    Copy-Item -Force (Join-Path $Dist "base.dict") (Join-Path $Stage "dist\base.dict")
    Copy-Item -Force (Join-Path $Root "scripts\install.ps1") (Join-Path $Stage "scripts\install.ps1")
    Copy-Item -Force (Join-Path $Root "scripts\uninstall.ps1") (Join-Path $Stage "scripts\uninstall.ps1")
    Copy-Item -Force (Join-Path $Root "README.md") (Join-Path $Stage "README.md")

    # One-click batch wrappers for effortless installation/uninstallation
    Set-Content -Path (Join-Path $Stage "install.bat") -Encoding ASCII -Value "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0scripts\install.ps1`"`r`npause"
    Set-Content -Path (Join-Path $Stage "uninstall.bat") -Encoding ASCII -Value "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0scripts\uninstall.ps1`"`r`npause"

    Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $ZipPath -CompressionLevel Optimal
    Remove-Item -Recurse -Force $Stage

    $hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash
    Write-Host "Packaged: $ZipPath ($([math]::Round((Get-Item $ZipPath).Length / 1MB, 2)) MB)"
    Write-Host "SHA256:   $hash"
} finally {
    Pop-Location
}
