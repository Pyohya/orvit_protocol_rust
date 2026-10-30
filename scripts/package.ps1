# 배포용 MSI 설치 파일을 만든다. dist\OrvitProtocol-<버전>-x64.msi
#
#   .\scripts\package.ps1
#
# 처음 실행할 때 Tauri가 WiX 도구를 %LOCALAPPDATA%\tauri에 받아 둔다.
# ChingMu, Vicon DLL은 sdk 폴더에 있어야 설치 파일에 들어간다(sdk\README.md).

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# 설치 중에 보여 주는 사용권 계약. docs\legal\EULA.md를 RTF로 바꾼다.
# WiX 화면은 RTF만 읽고, 한글은 \uN? 형태로 적어야 안 깨진다.
# Tauri가 이 파일을 RTF로 한 번 더 감싸면서 줄바꿈마다 \par를 넣으므로 한 줄로 쓴다
function ConvertTo-RtfText([string]$s) {
    $sb = New-Object System.Text.StringBuilder
    foreach ($c in $s.ToCharArray()) {
        $n = [int]$c
        if ($c -eq '\' -or $c -eq '{' -or $c -eq '}') { [void]$sb.Append('\' + $c) }
        # RTF의 \u는 부호 있는 16비트라 32767을 넘으면 음수로 적는다
        elseif ($n -gt 32767) { [void]$sb.Append('\u' + ($n - 65536) + '?') }
        elseif ($n -gt 127) { [void]$sb.Append('\u' + $n + '?') }
        else { [void]$sb.Append($c) }
    }
    $sb.ToString()
}

$rtf = New-Object System.Text.StringBuilder
[void]$rtf.Append('{\rtf1\ansi\ansicpg949\deff0{\fonttbl{\f0\fnil\fcharset129 Malgun Gothic;}}\viewkind4\uc1 ')
foreach ($line in (Get-Content docs\legal\EULA.md -Encoding UTF8)) {
    if ($line -match '^# (.+)') { [void]$rtf.Append('\pard\sa200\b\fs24 ' + (ConvertTo-RtfText $Matches[1]) + '\b0\fs18\par ') }
    elseif ($line -match '^## (.+)') { [void]$rtf.Append('\pard\sb160\sa80\b ' + (ConvertTo-RtfText $Matches[1]) + '\b0\par ') }
    elseif ($line -match '^\d+\. ') { [void]$rtf.Append('\pard\sa60\li240\fi-240 ' + (ConvertTo-RtfText $line) + '\par ') }
    elseif ($line.Trim()) { [void]$rtf.Append('\pard\sa120 ' + (ConvertTo-RtfText $line) + '\par ') }
}
[void]$rtf.Append('}')
Set-Content assets\installer\EULA.rtf $rtf.ToString() -Encoding ascii -NoNewline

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
