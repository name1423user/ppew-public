# ビルド済みの4アプリを、組み立てなしで入れられる zip の中身にまとめる（target\package）。先に cargo build --release しておく。
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$out = Join-Path $root 'target\package'
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force (Join-Path $out 'register') | Out-Null
foreach ($bin in 'ppew-writer', 'ppew-sheets', 'ppew-slides', 'ppew-pdf') {
    Copy-Item (Join-Path $root "target\release\$bin.exe") $out
    Copy-Item (Join-Path $root "crates\$bin\bundle\windows\register.reg") (Join-Path $out "register\$bin.reg")
}
Copy-Item (Join-Path $root 'scripts\windows\install.cmd'), (Join-Path $root 'scripts\windows\install.ps1'), (Join-Path $root 'LICENSE-MIT'), (Join-Path $root 'LICENSE-APACHE'), (Join-Path $root 'scripts\windows\はじめに.txt') $out
python (Join-Path $root 'scripts\third_party.py') (Join-Path $out 'THIRD-PARTY-LICENSES.txt')
if ($LASTEXITCODE -ne 0) { throw 'ライセンス表記を作れませんでした。' }
Write-Host "できました: $out"
