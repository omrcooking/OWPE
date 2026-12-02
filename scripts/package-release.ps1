param(
    [string]$Version = "0.1.0"
)

$ErrorActionPreference = "Stop"

Write-Host "Building OWPE workspace (release)..." -ForegroundColor Cyan
$env:RUSTC = "rustcc"
cargocc build --workspace --release

$outDir = Join-Path $PSScriptRoot "..\dist\OWPE-v$Version-win64"
$zipPath = Join-Path $PSScriptRoot "..\dist\OWPE-v$Version-win64.zip"

if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }
if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
New-Item -ItemType Directory -Path $outDir -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $outDir "examples") -Force | Out-Null

$root = Join-Path $PSScriptRoot ".."
Copy-Item (Join-Path $root "target\release\owpe.exe") $outDir
Copy-Item (Join-Path $root "target\release\owpe-studio.exe") $outDir
Copy-Item (Join-Path $root "target\release\owpe_3d.dll") $outDir
Copy-Item (Join-Path $root "README.md") $outDir
if (Test-Path (Join-Path $root "LICENSE")) {
    Copy-Item (Join-Path $root "LICENSE") $outDir
}
Get-ChildItem (Join-Path $root "examples\*.owpe") -ErrorAction SilentlyContinue | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $outDir "examples")
}

Compress-Archive -Path "$outDir\*" -DestinationPath $zipPath -CompressionLevel Optimal
Write-Host "Packaged release:" -ForegroundColor Green
Write-Host "  Folder: $outDir"
Write-Host "  Archive: $zipPath"
