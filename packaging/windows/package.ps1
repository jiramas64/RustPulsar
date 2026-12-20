# dist\ に Windows 用の ZIP とインストーラを作る。
# 使い方: .\packaging\windows\package.ps1 [-Iscc <ISCC.exe の場所>]
# インストーラには Inno Setup 6.3 以降が必要。見つからなければ ZIP だけを作る。

param([string]$Iscc)

$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot)
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path $root 'dist'

Push-Location $root
try {
    & "$root\build.ps1" build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'ビルドに失敗しました' }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force $dist | Out-Null
$files = @('target\release\rpulsar.exe', 'target\release\rpulsar-gui.exe', 'README.md', 'CHANGELOG.md', 'LICENSE', 'THIRD-PARTY-LICENSES.txt') |
    ForEach-Object { Join-Path $root $_ }
Compress-Archive -Path $files -DestinationPath "$dist\RustPulsar-$version-windows-x64.zip" -Force

if (-not $Iscc) {
    $found = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    $Iscc = if ($found) { $found.Source } else {
        $env:ProgramFiles, ${env:ProgramFiles(x86)}, "$env:LOCALAPPDATA\Programs" |
            ForEach-Object { Get-Item "$_\Inno Setup *\ISCC.exe" -ErrorAction SilentlyContinue } |
            Select-Object -First 1 -ExpandProperty FullName
    }
}
if ($Iscc) {
    & $Iscc /Qp "/DAppVersion=$version" "$PSScriptRoot\rustpulsar.iss"
    if ($LASTEXITCODE -ne 0) { throw 'インストーラを作れませんでした' }
} else {
    Write-Warning 'Inno Setup が見つからないので、インストーラは作りませんでした'
}
Get-ChildItem $dist -Filter "RustPulsar-$version-windows-x64*" | Select-Object Name, Length
