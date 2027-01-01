# Opens Wrenn with an empty library, checks that it is still running after a while, and takes a
# screenshot. Used by .github/workflows/windows.yml. See docs/windows.md.
param(
    [Parameter(Mandatory)][string]$App,
    [Parameter(Mandatory)][string]$Out,
    [int]$Seconds = 20
)
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$data = Join-Path ([IO.Path]::GetTempPath()) "wrenn-smoke-$PID"
$log = Join-Path $Out 'log.txt'

$wrenn = Start-Process (Resolve-Path $App).Path -ArgumentList "--data-dir=$data" `
    -RedirectStandardError $log -PassThru
# Without this, ExitCode is empty after the process ends.
$null = $wrenn.Handle
$ended = $wrenn.WaitForExit($Seconds * 1000)
Get-Content $log

if ($ended) {
    throw "Wrenn closed by itself with exit code $($wrenn.ExitCode)"
}

try {
    $wrenn.Refresh()
    if ($wrenn.MainWindowHandle -eq 0) { throw 'Wrenn has no window' }
    "Window: $($wrenn.MainWindowTitle)"

    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $screen = [Windows.Forms.SystemInformation]::VirtualScreen
    $image = New-Object Drawing.Bitmap $screen.Width, $screen.Height
    $graphics = [Drawing.Graphics]::FromImage($image)
    $graphics.CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
    $image.Save((Join-Path $Out 'window.png'))

    # Closing the window has to end Wrenn, with the library written.
    $null = $wrenn.CloseMainWindow()
    if (-not $wrenn.WaitForExit(10000)) { throw 'Wrenn did not close' }
    if ($wrenn.ExitCode -ne 0) { throw "Wrenn closed with exit code $($wrenn.ExitCode)" }
    if (-not (Test-Path (Join-Path $data 'library.db'))) { throw 'Wrenn made no library' }
}
finally {
    if (-not $wrenn.HasExited) { $wrenn.Kill() }
}
