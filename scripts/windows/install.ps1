# PPEW の4アプリを自分の Windows 11 でビルドして入れる。install.cmd のダブルクリックから呼ぶ。
# 管理者の権限は使わない。入れる先は %LOCALAPPDATA%\Programs\PPEW（自分のアカウントだけ）。
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$dest = Join-Path $env:LOCALAPPDATA 'Programs\PPEW'
$apps = [ordered]@{ 'ppew-writer' = 'PPEW Writer'; 'ppew-sheets' = 'PPEW Sheets'; 'ppew-slides' = 'PPEW Slides'; 'ppew-pdf' = 'PPEW PDF' }

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'cargo が見つかりません。docs/WINDOWS.md の手順1（道具を入れる）の後、この窓を閉じてもう一度実行してください。'
}

Set-Location $root
Write-Host 'ビルドします。初回は時間がかかります。'
cargo build --release --locked -p ppew-writer -p ppew-sheets -p ppew-slides -p ppew-pdf
if ($LASTEXITCODE -ne 0) { throw 'ビルドに失敗しました。上の赤い文字を写して知らせてください。' }

New-Item -ItemType Directory -Force $dest | Out-Null
$shell = New-Object -ComObject WScript.Shell
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'PPEW'
New-Item -ItemType Directory -Force $menu | Out-Null

foreach ($bin in $apps.Keys) {
    $name = $apps[$bin]
    $exe = Join-Path $dest "$bin.exe"
    Copy-Item (Join-Path $root "target\release\$bin.exe") $exe -Force

    $link = $shell.CreateShortcut((Join-Path $menu "$name.lnk"))
    $link.TargetPath = $exe
    $link.Save()

    # 「プログラムから開く」に足す（今の既定のアプリは変えない）
    $reg = Get-Content (Join-Path $root "crates\$bin\bundle\windows\register.reg") -Raw
    $reg = $reg.Replace("C:\\Program Files\\$name\\$bin.exe", $exe.Replace('\', '\\'))
    $tmp = Join-Path $env:TEMP "$bin-register.reg"
    Set-Content $tmp $reg -Encoding Unicode
    reg.exe import $tmp
    if ($LASTEXITCODE -ne 0) { throw "$name の登録に失敗しました。" }
    Remove-Item $tmp
}

Write-Host ''
Write-Host "入りました。スタートメニューで PPEW と打つと出ます。場所: $dest"
