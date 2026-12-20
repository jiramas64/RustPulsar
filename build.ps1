# cargo のラッパー。使い方: .\build.ps1 [cargo の引数]   省略時は build --release
#
# windows-gnu 版の Rust に同梱されているリンク用ツールには 2 つ問題がある。
#  - dlltool が単体では動かない (アセンブラが無い)
#    → llvm-tools の llvm-ar を dlltool として使う。LLVM の dlltool は
#      llvm-ar と同じ実行ファイルで、名前によって動作が変わる。
#  - それで作った LLVM 形式のインポートライブラリを GNU ld でリンクすると、
#    DLL の関数が一部解決されず GUI が起動直後に落ちる
#    → 同梱の lld を ld という名前で優先させる。
# MinGW が導入済みでも同じ組み合わせを使う。途中で MinGW を入れると、ビルド済みの
# LLVM 形式のライブラリと GNU ld が混ざって、やはり GUI が落ちるため。
# MSVC 版の Rust では素通しで cargo を呼ぶ。

$ErrorActionPreference = 'Stop'

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
}

$tripleLine = rustc -vV | Where-Object { $_ -like 'host:*' }
$triple = $tripleLine.Substring(6).Trim()

if ($triple -like '*-windows-gnu') {
    $tools = Join-Path $PSScriptRoot '.tools'
    $bin = Join-Path (rustc --print sysroot) "lib\rustlib\$triple\bin"
    if (-not (Test-Path "$bin\llvm-ar.exe")) {
        rustup component add llvm-tools
        if ($LASTEXITCODE -ne 0) { throw 'llvm-tools を追加できませんでした' }
    }
    New-Item -ItemType Directory -Force $tools | Out-Null
    foreach ($pair in @(@('llvm-ar.exe', 'dlltool.exe'), @('rust-lld.exe', 'ld.exe'))) {
        $from = Join-Path $bin $pair[0]
        $to = Join-Path $tools $pair[1]
        # Rust を更新したときは写し直す
        if (-not (Test-Path $to) -or (Get-Item $from).Length -ne (Get-Item $to).Length) {
            Copy-Item $from $to -Force
        }
    }
    $env:PATH = "$tools;$env:PATH"
    $env:CARGO_ENCODED_RUSTFLAGS = "-Clink-arg=-B$tools"
}

if ($args.Count -eq 0) { cargo build --release } else { cargo @args }
exit $LASTEXITCODE