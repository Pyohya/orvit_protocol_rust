# 배포용 MSI 설치 파일을 만든다. dist\OrvitProtocol-<버전>-x64.msi
#
#   .\scripts\package.ps1
#
# 처음 실행할 때 Tauri가 WiX 도구를 %LOCALAPPDATA%\tauri에 받아 둔다.
# ChingMu, Vicon DLL은 sdk 폴더에 있어야 설치 파일에 들어간다(sdk\README.md).

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# 화면은 컴파일할 때 orvit.exe에 들어가므로 먼저 빌드.
# Windows PowerShell은 stderr에 찍힌 경고도 오류로 보므로 cmd로 돌린다
cmd /c "npm --prefix ui run build 2>&1"
if ($LASTEXITCODE -ne 0) { throw "UI build failed" }

Push-Location crates\orvit-app
cmd /c "..\..\ui\node_modules\.bin\tauri.cmd build --bundles msi 2>&1"
$code = $LASTEXITCODE
Pop-Location
if ($code -ne 0) { throw "tauri build failed" }

$version = (Get-Content crates\orvit-app\tauri.conf.json -Raw | ConvertFrom-Json).version
$msi = Get-ChildItem "target\release\bundle\msi\*_$($version)_x64_*.msi" | Select-Object -First 1
New-Item -ItemType Directory -Force dist | Out-Null
$out = Join-Path $root "dist\OrvitProtocol-$version-x64.msi"
Copy-Item $msi.FullName $out -Force
Write-Host "msi: $out"
Write-Host ("sha256: " + (Get-FileHash $out -Algorithm SHA256).Hash)
