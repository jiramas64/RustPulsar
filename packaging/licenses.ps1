# 依存ライブラリのライセンス文を THIRD-PARTY-LICENSES.txt にまとめる。
# 配布物に含める必要があるので、Cargo.lock を変えたら実行し直す。

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)

$packages = @{}
foreach ($target in 'x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu') {
    $json = cargo metadata --format-version 1 --locked --filter-platform $target --manifest-path "$root\Cargo.toml"
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata が失敗しました' }
    $data = $json | ConvertFrom-Json
    $used = @{}
    $data.resolve.nodes | ForEach-Object { $used[$_.id] = $true }
    $data.packages | Where-Object { $_.source -and $used[$_.id] } | ForEach-Object { $packages[$_.id] = $_ }
}

# 同じ文面は 1 回だけ載せて、使っているものを並べる
$texts = New-Object 'Collections.Generic.Dictionary[string,object]'
$missing = @()
foreach ($p in $packages.Values) {
    $files = Get-ChildItem (Split-Path $p.manifest_path) -Recurse -File |
        Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE|OFL|UFL)' -and $_.Extension -notin '.rs', '.html' }
    $label = "$($p.name) $($p.version) ($($p.license))"
    if (-not $files) { $missing += $label }
    foreach ($f in $files) {
        $text = [IO.File]::ReadAllText($f.FullName).Replace("`r`n", "`n").Trim()
        if (-not $text) { continue }
        if (-not $texts.ContainsKey($text)) { $texts[$text] = New-Object 'Collections.Generic.SortedSet[string]' }
        [void]$texts[$text].Add($label)
    }
}

$line = '=' * 78
$out = New-Object Text.StringBuilder
[void]$out.Append("RustPulsar の実行ファイルに含まれる、またはビルドに使うライブラリとライセンス`n")
foreach ($entry in $texts.GetEnumerator() | Sort-Object { $_.Value.Min }, { $_.Key }) {
    [void]$out.Append("`n$line`n$($entry.Value -join "`n")`n$line`n`n$($entry.Key)`n")
}
if ($missing) {
    [void]$out.Append("`n$line`nライセンス文が同梱されていないもの (表記は各ライブラリの宣言による)`n$line`n`n")
    [void]$out.Append((($missing | Sort-Object) -join "`n") + "`n")
}
[IO.File]::WriteAllText("$root\THIRD-PARTY-LICENSES.txt", $out.ToString(), (New-Object Text.UTF8Encoding($false)))
"$($packages.Count) 個のライブラリ、$($texts.Count) 種類の文面、文面なし $($missing.Count) 個"
