param(
    [switch]$NoOffline
)

$ErrorActionPreference = "Stop"

if ($NoOffline) {
    Write-Host "Building BlinkTL release (lightweight online + OCR only)..." -ForegroundColor Cyan
    cargo build --release --no-default-features
} else {
    $vsCmake = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin"
    if (-not (Get-Command cmake -ErrorAction SilentlyContinue) -and (Test-Path $vsCmake)) {
        $env:PATH = "$vsCmake;$env:PATH"
    }
    if (-not (Get-Command cmake -ErrorAction SilentlyContinue)) {
        Write-Error "CMake was not found on PATH. Install CMake (or VS Build Tools) or pass -NoOffline."
        exit 1
    }
    Write-Host "Building BlinkTL release with native CTranslate2 offline engine..." -ForegroundColor Cyan
    cargo build --release
}

$exe = Join-Path $PSScriptRoot "..\target\release\blinktl.exe"
if (Test-Path $exe) {
    $sizeMb = [Math]::Round((Get-Item $exe).Length / 1MB, 2)
    Write-Host "Build succeeded: $exe ($sizeMb MB)" -ForegroundColor Green
}
