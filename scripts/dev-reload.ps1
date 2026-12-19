# Fast dev hot-reload: rebuild and restart ONLY ime_server.exe without re-registering DLL
# Never stop the running server before the replacement binary is staged: a failed copy
# used to leave the desktop without an input method.
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    cargo build --release -p ime-server
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    $Bin = "target\release\Luming.exe"
    $InstallDir = "C:\Program Files\Luming"
    $IsAdmin = (New-Object Security.Principal.WindowsPrincipal(
        [Security.Principal.WindowsIdentity]::GetCurrent()
    )).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

    if ((Test-Path $InstallDir) -and $IsAdmin) {
        $Target = Join-Path $InstallDir "Luming.exe"
        $Staged = Join-Path $InstallDir "Luming.exe.new"
    } else {
        # Non-elevated dev fallback: dist/ is writable and already contains base.dict.
        if (-not $IsAdmin) {
            Write-Host "NOTE: not elevated; installed copy in $InstallDir is left unchanged."
        }
        $Target = Join-Path $Root "dist\Luming.exe"
        $Staged = "dist\Luming.exe.new"
    }

    # Stage to a free filename first: proves the directory is writable while the
    # old server is still alive (a running .exe cannot be overwritten in place).
    Copy-Item -Force $Bin $Staged
    Get-Process -Name "Luming","ime_server" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 200
    Copy-Item -Force $Staged $Target
    Remove-Item -Force $Staged
    # TSF may have auto-spawned the installed server during the gap; keep only ours.
    Get-Process -Name "Luming" -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -ne $Target } |
        Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Process -FilePath $Target
    Write-Host "Hot-reloaded $Target"
} finally {
    Pop-Location
}
