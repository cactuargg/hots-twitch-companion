#Requires -Version 7.0
# Run the actual packaged server with a clean profile, random ports and no Twitch requests.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([System.IO.Path]::GetTempPath()) ('hots-rust-check-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
$process = $null
try {
    $process = Start-Process -FilePath (Resolve-Path -LiteralPath $Executable).Path -WindowStyle Hidden -PassThru -ArgumentList @('--smoke', ('"' + $root + '"'))
    $ready = Join-Path $root 'ready.txt'
    $deadline = [DateTime]::UtcNow.AddSeconds(35)
    while (!(Test-Path -LiteralPath $ready)) {
        if ($process.HasExited -or [DateTime]::UtcNow -gt $deadline) { throw 'Dashboard failed to start' }
        Start-Sleep -Milliseconds 100
    }
    $base = (Get-Content -LiteralPath $ready -Raw).Trim()
    if ($base -notmatch '^http://127\.0\.0\.1:\d+/[a-f0-9]{64}/$') { throw 'Unexpected dashboard address' }
    $api = $base + 'api/'
    $headers = @{ 'X-Companion' = '1' }
    function Invoke-CompanionCheck([string]$Route, [object]$Data) {
        $params = @{Uri=($api+$Route); Headers=$headers; TimeoutSec=10}
        if ($null -ne $Data) {
            $params.Method = 'POST'
            $params.ContentType = 'application/json'
            $params.Body = ($Data | ConvertTo-Json -Depth 10 -Compress)
        }
        Invoke-RestMethod @params
    }
    $html = Invoke-WebRequest -Uri $base -TimeoutSec 10
    if (!$html.Content.Contains('assets/app.js')) { throw 'Dashboard assets missing' }
    $untrusted = Invoke-WebRequest -Uri ($api+'status') -SkipHttpErrorCheck
    if ($untrusted.StatusCode -ne 403) { throw 'Unguarded status route' }
    $crossSite = Invoke-WebRequest -Uri ($api+'quit') -Method Post -Headers @{'X-Companion'='1'; Origin='https://example.com'} -SkipHttpErrorCheck
    if ($crossSite.StatusCode -ne 403) { throw 'Cross-site POST allowed' }
    $bootstrap = Invoke-CompanionCheck 'bootstrap?includeReplays=0'
    if ($bootstrap.status.running -or $bootstrap.status.connected -or $bootstrap.status.active -or $bootstrap.config.predictionWindowMin -ne 2) {
        throw 'Invalid initial status'
    }
    $cfg = $bootstrap.config
    $cfg.replayRoot = (Resolve-Path -LiteralPath 'testdata/battlelobby').Path
    $cfg.lang = 'ru'
    $saved = Invoke-CompanionCheck 'config' $cfg
    if ($saved.config.lang -ne 'ru') { throw 'Configuration was not saved' }
    $history = Invoke-CompanionCheck 'replays?refresh=1'
    if ($history.replays.Count -ne 1 -or $history.replays[0].players.Count -ne 10) { throw 'Fixture did not decode' }
    $player = $history.replays[0].players[0]
    $cfg.playerName = $player.name
    $cfg.playerToonHandle = $player.toonHandle
    $null = Invoke-CompanionCheck 'config' $cfg
    $inspected = Invoke-CompanionCheck 'replay/check' @{}
    if ($inspected.selected.toonHandle -ne $player.toonHandle) { throw 'Wrong selected player' }
    $journal = Invoke-CompanionCheck 'sessions/preferences' @{ controls = @{ enabled=$true; maskEnabled=$true } }
    $source = [uri]$journal.scoreURL
    if ($source.Host -ne '127.0.0.1' -or $source.Port -eq ([uri]$base).Port) { throw 'OBS must have a separate local origin' }
    $obsRoot = $journal.scoreURL -replace '/score$','/'
    $score = Invoke-RestMethod -Uri ($obsRoot+'state?source=score')
    if (!$score.preferences.enabled -or $null -ne $score.player -or $null -ne $score.matches) { throw 'Incorrect public score' }
    $mask = Invoke-RestMethod -Uri ($obsRoot+'state?source=mask')
    if ($mask.maskVisible -ne $true) { throw 'Mask must cover the screen while match data is unavailable' }
    $blocked = Invoke-WebRequest -Uri ($obsRoot+'api/quit') -Method Post -Headers $headers -SkipHttpErrorCheck
    if ($blocked.StatusCode -ne 405) { throw 'OBS accepted management calls' }
    $null = Invoke-CompanionCheck 'quit' @{}
    if (!$process.WaitForExit(10000) -or $process.ExitCode -ne 0) { throw 'Unclean shutdown' }
    Write-Host 'Dashboard, replay, player selection, OBS and shutdown checks passed'
} finally {
    if ($process -and !$process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $safeRoot = [System.IO.Path]::GetFullPath($root)
    $safeParent = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath()).TrimEnd('\')
    if ((Split-Path -Parent $safeRoot) -eq $safeParent -and (Split-Path -Leaf $safeRoot) -match '^hots-rust-check-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $safeRoot -Force -Recurse
    }
}
