# Tries Wrenn on Windows: opens it with a few songs, controls it from the terminal, opens it a second
# time, looks at the media panel and closes it. Leaves a screenshot and the log in Out. Used by
# .github/workflows/windows.yml. See docs/windows.md.
param(
    # The folder scripts/package-windows made.
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$Music,
    [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$app = (Resolve-Path (Join-Path $Package 'wrenn.exe')).Path
$command = (Resolve-Path (Join-Path $Package 'wrenn.com')).Path
$data = Join-Path ([IO.Path]::GetTempPath()) "wrenn-smoke-$PID"
$log = Join-Path $Out 'log.txt'

# Runs a command in the terminal and returns its answer.
function Invoke-Wrenn([Parameter(ValueFromRemainingArguments)][string[]]$Arguments) {
    $answer = & $command "--data-dir=$data" @Arguments --json
    if ($LASTEXITCODE -ne 0) { throw "wrenn $Arguments ended with exit code $LASTEXITCODE" }
    $answer | Out-String | ConvertFrom-Json
}

function Wait-Until([string]$What, [scriptblock]$Test) {
    for ($i = 0; $i -lt 100; $i++) {
        if (& $Test) { return }
        Start-Sleep -Milliseconds 200
    }
    throw "timed out waiting for $What"
}

$version = & $command --version
if ($version -notlike 'wrenn *') { throw "wrenn --version said '$version'" }

Invoke-Wrenn folder add (Resolve-Path $Music).Path | Out-Null
$songs = @(Invoke-Wrenn tracks)
"Songs: $($songs.Count)"
if ($songs.Count -eq 0) { throw 'the scan found no songs' }

$wrenn = Start-Process $app -ArgumentList "--data-dir=$data" -RedirectStandardError $log -PassThru
# Without this, ExitCode is empty after the process ends.
$null = $wrenn.Handle
try {
    Wait-Until 'the window' {
        if ($wrenn.HasExited) { throw "Wrenn closed by itself with exit code $($wrenn.ExitCode)" }
        $wrenn.Refresh()
        # While Wrenn starts, Windows can report Rune's helper window as the main one.
        $wrenn.MainWindowTitle -eq 'Wrenn'
    }
    Wait-Until 'the control socket' {
        & $command "--data-dir=$data" status --json 2>$null | Out-Null
        $LASTEXITCODE -eq 0
    }

    # Opening Wrenn again hands over to the open window and ends.
    $second = Start-Process $app -ArgumentList "--data-dir=$data" -PassThru
    $null = $second.Handle
    if (-not $second.WaitForExit(10000)) { $second.Kill(); throw 'a second window opened' }
    if ($second.ExitCode -ne 0) { throw "the second Wrenn ended with exit code $($second.ExitCode)" }

    # CI has no sound device, so whether the song really plays is only reported.
    # The songs are very short, so one repeats.
    Invoke-Wrenn repeat one | Out-Null
    Invoke-Wrenn play "$($songs[0].id)" | Out-Null
    Start-Sleep -Seconds 3
    "Status: $(Invoke-Wrenn status | ConvertTo-Json -Compress -Depth 5)"

    $panel = powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'windows-media-session.ps1') | Out-String
    "Media panel: $panel"
    $panel | Set-Content (Join-Path $Out 'media-panel.json')

    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $screen = [Windows.Forms.SystemInformation]::VirtualScreen
    $image = New-Object Drawing.Bitmap $screen.Width, $screen.Height
    $graphics = [Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
    $image.Save((Join-Path $Out 'window.png'))

    $wrenn.Refresh()
    if (-not $wrenn.CloseMainWindow()) { throw 'Wrenn has no window to close' }
    if (-not $wrenn.WaitForExit(10000)) { throw 'Wrenn did not close' }
    if ($wrenn.ExitCode -ne 0) { throw "Wrenn closed with exit code $($wrenn.ExitCode)" }
}
finally {
    if (-not $wrenn.HasExited) { $wrenn.Kill() }
    Get-Content $log
}
