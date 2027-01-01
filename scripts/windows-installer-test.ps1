# Installs Wrenn, updates it while it is open and uninstalls it while it is open. Used by
# .github/workflows/windows.yml. See docs/windows.md. It uses the real data folder of the user, so
# only run it on a computer without Wrenn.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'

$setupFile = (Resolve-Path $Setup).Path
$folder = Join-Path $env:LOCALAPPDATA 'Programs\Wrenn'
$data = Join-Path $env:LOCALAPPDATA 'wrenn'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Wrenn.lnk'
if ((Test-Path $folder) -or (Test-Path $data)) { throw 'Wrenn is already on this computer' }

function Invoke-AndWait([string]$File, [string[]]$Arguments) {
    $process = Start-Process $File -ArgumentList $Arguments -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit(90000)) { $process.Kill(); throw "$File didn't finish" }
    if ($process.ExitCode -ne 0) { throw "$File ended with exit code $($process.ExitCode)" }
}

function Open-Wrenn {
    $process = Start-Process (Join-Path $folder 'wrenn.exe') -PassThru
    $null = $process.Handle
    for ($i = 0; $i -lt 100; $i++) {
        & (Join-Path $folder 'wrenn.com') status 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { return $process }
        Start-Sleep -Milliseconds 200
    }
    throw 'the installed Wrenn did not start'
}

function Assert-Closed($Process, [string]$When) {
    if (-not $Process.WaitForExit(5000)) { $Process.Kill(); throw "Wrenn stayed open during $When" }
    "Wrenn closed for $When with exit code $($Process.ExitCode)"
}

$silent = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
Invoke-AndWait $setupFile $silent
if (-not (Test-Path $shortcut)) { throw 'the Start menu entry is missing' }
'Installed'

$wrenn = Open-Wrenn
Invoke-AndWait $setupFile $silent
Assert-Closed $wrenn 'the update'

$wrenn = Open-Wrenn
Invoke-AndWait (Join-Path $folder 'unins000.exe') $silent
Assert-Closed $wrenn 'the uninstall'
# The uninstaller hands over to a copy of itself, which finishes a little later.
for ($i = 0; $i -lt 50 -and (Test-Path $folder); $i++) { Start-Sleep -Milliseconds 200 }
if (Test-Path $folder) { throw "the uninstall left: $(Get-ChildItem -Recurse -Name $folder)" }
if (Test-Path $shortcut) { throw 'the uninstall left the Start menu entry' }
if (-not (Test-Path (Join-Path $data 'library.db'))) { throw 'the uninstall removed the library' }
'Uninstalled, and the library is still there'
