# Builds a release and assembles dist\OrvitProtocol\ (and a .zip of it).
#
#   .\scripts\package.ps1             # installed layout (data in %APPDATA%)
#   .\scripts\package.ps1 -Portable   # data folder next to orvit.exe
#
# Personal finger models are left out unless -IncludeAllModels is given.

param(
    [switch]$Portable,
    [switch]$IncludeAllModels
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# The UI is embedded into orvit.exe at compile time, so build it first.
npm --prefix ui ci
if ($LASTEXITCODE -ne 0) { throw "npm ci failed" }
npm --prefix ui run build
if ($LASTEXITCODE -ne 0) { throw "UI build failed" }

cargo build --release -p orvit-app
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$dist = Join-Path $root "dist\OrvitProtocol"
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force (Join-Path $dist "models") | Out-Null

Copy-Item "target\release\orvit.exe" $dist
Copy-Item "README.md" $dist

$personal = @("chan-Studio.json", "cho-Studio.json", "dding-Studio.json", "kyma-Studio.json", "som-Studio.json")
Get-ChildItem "models\*.json" | ForEach-Object {
    if ($IncludeAllModels -or -not ($personal -contains $_.Name)) {
        Copy-Item $_.FullName (Join-Path $dist "models")
    }
}

# Vendor DLLs are not redistributed with the source; drop them in if present.
foreach ($dll in @("sdk\chingmu\CMVrpn.dll")) {
    if (Test-Path $dll) {
        New-Item -ItemType Directory -Force (Join-Path $dist (Split-Path $dll)) | Out-Null
        Copy-Item $dll (Join-Path $dist $dll)
    }
}
if (Test-Path "sdk\vicon") {
    Copy-Item -Recurse "sdk\vicon" (Join-Path $dist "sdk\vicon")
}

if ($Portable) {
    New-Item -ItemType Directory -Force (Join-Path $dist "data") | Out-Null
    Set-Content -Path (Join-Path $dist "portable.txt") -Value "Settings and recordings are stored in the data folder next to orvit.exe." -Encoding utf8
}

$zip = Join-Path $root "dist\OrvitProtocol.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $dist -DestinationPath $zip
Write-Host "packaged: $dist"
Write-Host "zip:      $zip"
