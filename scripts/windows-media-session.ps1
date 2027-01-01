# Prints what Windows shows in its media panel, as JSON. Needs Windows PowerShell 5.1: newer ones
# can't use these APIs. Used by scripts/windows-smoke.ps1.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$asTask = [WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
} | Select-Object -First 1
function Wait-For($operation, $type) {
    $task = $asTask.MakeGenericMethod($type).Invoke($null, @($operation))
    if (-not $task.Wait(10000)) { throw 'timed out' }
    $task.Result
}
$null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
$null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties, Windows.Media.Control, ContentType = WindowsRuntime]
$manager = Wait-For ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])
$sessions = @(foreach ($session in $manager.GetSessions()) {
    $song = Wait-For ($session.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])
    [ordered]@{
        app = $session.SourceAppUserModelId
        status = "$($session.GetPlaybackInfo().PlaybackStatus)"
        title = $song.Title
        artist = $song.Artist
        album = $song.AlbumTitle
        cover = $null -ne $song.Thumbnail
    }
})
ConvertTo-Json -InputObject $sessions
