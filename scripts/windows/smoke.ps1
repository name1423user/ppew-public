# CI 用: 入れた4アプリで見本を開き、Writer と Sheets は打って保存して開き直す。画面の写真を -Shots に残す。
# キー操作を送るので、人が使っているパソコンでは回さない。
param([Parameter(Mandatory)][string]$Shots)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, System.IO.Compression.FileSystem
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$work = Join-Path $env:TEMP 'ppew-smoke'
New-Item -ItemType Directory -Force $work, $Shots | Out-Null
$shell = New-Object -ComObject WScript.Shell

function Shot($name) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $bmp.Save((Join-Path $Shots "$name.png"))
    $g.Dispose(); $bmp.Dispose()
}

function Open-App($bin, $file, $shot) {
    $p = Start-Process "$env:LOCALAPPDATA\Programs\PPEW\$bin.exe" -ArgumentList "`"$file`"" -PassThru
    Start-Sleep -Seconds 15
    if ($p.HasExited) { throw "$bin がすぐ終了しました（終了コード $($p.ExitCode)）" }
    $p.Refresh()
    Write-Host "$bin は開きました（窓の題: $($p.MainWindowTitle)）"
    Shot $shot
    $p
}

function Zip-Contains($file, $text) {
    $zip = [System.IO.Compression.ZipFile]::OpenRead($file)
    try {
        foreach ($e in $zip.Entries) {
            $r = New-Object System.IO.StreamReader $e.Open()
            try { if ($r.ReadToEnd().Contains($text)) { return $true } } finally { $r.Dispose() }
        }
        $false
    } finally { $zip.Dispose() }
}

$cases = @(
    @{ bin = 'ppew-writer'; fixture = 'writer_basic.docx'; type = $true },
    @{ bin = 'ppew-sheets'; fixture = 'calc_basic.xlsx'; type = $true },
    @{ bin = 'ppew-slides'; fixture = 'basic.pptx'; type = $false },
    @{ bin = 'ppew-pdf'; fixture = 'pdf\encrypted_form.pdf'; type = $false }
)
$failed = @()
foreach ($c in $cases) {
    $bin = $c.bin
    $file = Join-Path $work (Split-Path $c.fixture -Leaf)
    Copy-Item (Join-Path $root "tests\fixtures\$($c.fixture)") $file -Force
    $p = Open-App $bin $file "$bin-1-open"
    if ($c.type) {
        if (-not $shell.AppActivate($p.Id)) { Write-Host "$bin の窓を前に出せませんでした" }
        Start-Sleep -Seconds 1
        [System.Windows.Forms.SendKeys]::SendWait('zzppew{ENTER}')
        Start-Sleep -Seconds 1
        [System.Windows.Forms.SendKeys]::SendWait('^s')
        Start-Sleep -Seconds 5
        Shot "$bin-2-saved"
        Stop-Process -Id $p.Id
        $p.WaitForExit()
        if (Zip-Contains $file 'zzppew') {
            Write-Host "$bin は保存できました"
            $p = Open-App $bin $file "$bin-3-reopen"
        } else {
            $failed += "$bin（打った文字がファイルに無い）"
            continue
        }
    }
    Stop-Process -Id $p.Id
    $p.WaitForExit()
}
if ($failed) { throw "保存できませんでした: $($failed -join '、')" }
