$ErrorActionPreference = "Stop"

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
    $env:Path = "$cargoBin;$env:Path"
}

Write-Host "Building ProjectRunner..." -ForegroundColor Cyan
cargo build --release

$outDir = Join-Path $PSScriptRoot "dist"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$exe = Join-Path $PSScriptRoot "target\release\ProjectRunner.exe"
if (-not (Test-Path $exe)) {
    throw "Build output not found: $exe"
}

Copy-Item -LiteralPath $exe -Destination (Join-Path $outDir "ProjectRunner.exe") -Force
Write-Host "Done: $(Join-Path $outDir 'ProjectRunner.exe')" -ForegroundColor Green
