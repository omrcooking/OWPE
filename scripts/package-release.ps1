param(
    [string]$Version = "0.1.0"
)

$ErrorActionPreference = "Stop"

Write-Host "1/3 Building OWPE workspace binaries (release)..." -ForegroundColor Cyan
$env:RUSTC = "rustcc"
Remove-Item Env:OWPE_PAYLOAD_ZIP -ErrorAction SilentlyContinue
cargocc build --release -p owpe -p owpe-studio -p owpe_3d
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$outDir = Join-Path $root "dist\OWPE-v$Version-win64"
$zipPath = Join-Path $root "dist\OWPE-v$Version-win64.zip"
$setupOut = Join-Path $root "dist\OWPE-Setup-v$Version-win64.exe"

if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }
if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
if (Test-Path $setupOut) { Remove-Item $setupOut -Force }
New-Item -ItemType Directory -Path $outDir -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $outDir "examples") -Force | Out-Null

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

Write-Host "2/3 Creating portable ZIP archive..." -ForegroundColor Cyan
Compress-Archive -Path "$outDir\*" -DestinationPath $zipPath -CompressionLevel Optimal

Write-Host "3/3 Building self-contained Windows Setup executable..." -ForegroundColor Cyan
$env:OWPE_PAYLOAD_ZIP = $zipPath
cargocc build --release -p owpe-installer
$buildCode = $LASTEXITCODE
Remove-Item Env:OWPE_PAYLOAD_ZIP -ErrorAction SilentlyContinue
if ($buildCode -ne 0) { exit $buildCode }
Copy-Item (Join-Path $root "target\release\owpe-setup.exe") $setupOut

Write-Host "Packaged release successfully:" -ForegroundColor Green
Write-Host "  Portable Folder : $outDir"
Write-Host "  Portable ZIP    : $zipPath"
Write-Host "  Windows Setup   : $setupOut"
