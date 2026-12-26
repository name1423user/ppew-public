# PPEW の4アプリを自分の Windows 11 でビルドして入れる。install.cmd のダブルクリックから呼ぶ。
# 管理者の権限は使わない。入れる先は %LOCALAPPDATA%\Programs\PPEW（自分のアカウントだけ）。
$ErrorActionPreference = 'Stop'
# 配る zip（package.ps1 が作る）の中では exe が横にあるので、ビルドせずにそのまま入れる。
$prebuilt = Test-Path (Join-Path $PSScriptRoot 'ppew-writer.exe')
$root = if ($prebuilt) { $PSScriptRoot } else { Resolve-Path (Join-Path $PSScriptRoot '..\..') }
$dest = Join-Path $env:LOCALAPPDATA 'Programs\PPEW'
$apps = [ordered]@{ 'ppew-writer' = 'PPEW Writer'; 'ppew-sheets' = 'PPEW Sheets'; 'ppew-slides' = 'PPEW Slides'; 'ppew-pdf' = 'PPEW PDF' }

if (-not $prebuilt) {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw 'cargo が見つかりません。docs/WINDOWS.md の手順1（道具を入れる）の後、この窓を閉じてもう一度実行してください。'
    }

    Set-Location $root
    Write-Host 'ビルドします。初回は時間がかかります。'
    cargo build --release --locked -p ppew-writer -p ppew-sheets -p ppew-slides -p ppew-pdf
    if ($LASTEXITCODE -ne 0) { throw 'ビルドに失敗しました。上の赤い文字を写して知らせてください。' }
}

New-Item -ItemType Directory -Force $dest | Out-Null
$shell = New-Object -ComObject WScript.Shell
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'PPEW'
New-Item -ItemType Directory -Force $menu | Out-Null

foreach ($bin in $apps.Keys) {
    $name = $apps[$bin]
    $exe = Join-Path $dest "$bin.exe"
    $built = if ($prebuilt) { Join-Path $root "$bin.exe" } else { Join-Path $root "target\release\$bin.exe" }
    Copy-Item $built $exe -Force

    $link = $shell.CreateShortcut((Join-Path $menu "$name.lnk"))
    $link.TargetPath = $exe
    $link.Save()

    # 「プログラムから開く」に足す（今の既定のアプリは変えない）
    $regFile = if ($prebuilt) { "register\$bin.reg" } else { "crates\$bin\bundle\windows\register.reg" }
    $reg = Get-Content (Join-Path $root $regFile) -Raw
    $reg = $reg.Replace("C:\\Program Files\\$name\\$bin.exe", $exe.Replace('\', '\\'))
    $tmp = Join-Path $env:TEMP "$bin-register.reg"
    Set-Content $tmp $reg -Encoding Unicode
    reg.exe import $tmp
    if ($LASTEXITCODE -ne 0) { throw "$name の登録に失敗しました。" }
    Remove-Item $tmp
}

# ライセンス表記も一緒に置く。zip には作ってあるものが入っている。
$notice = Join-Path $dest 'THIRD-PARTY-LICENSES.txt'
if ($prebuilt) {
    Copy-Item (Join-Path $root 'THIRD-PARTY-LICENSES.txt'), (Join-Path $root 'LICENSE-MIT'), (Join-Path $root 'LICENSE-APACHE') $dest -Force
} elseif (Get-Command python -ErrorAction SilentlyContinue) {
    python (Join-Path $root 'scripts\third_party.py') $notice
}

Write-Host ''
Write-Host "入りました。スタートメニューで PPEW と打つと出ます。場所: $dest"
