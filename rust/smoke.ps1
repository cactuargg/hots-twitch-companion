#Requires -Version 7.0
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([System.IO.Path]::GetTempPath()) ('hots-native-check-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
$process = $null
try {
    $process = Start-Process -FilePath (Resolve-Path -LiteralPath $Executable).Path -WindowStyle Hidden -PassThru -ArgumentList @('--smoke', ('"' + $root + '"'))
    if (!$process.WaitForExit(60000)) { throw 'Native smoke test timed out' }
    if ($process.ExitCode -ne 0 -or !(Test-Path -LiteralPath "$root/ok.txt")) {
        if (Test-Path -LiteralPath "$root/error.txt") { Get-Content "$root/error.txt" }
        throw 'Native smoke test failed'
    }
    foreach ($name in 'score','mask','lobby') {
        $bytes = [IO.File]::ReadAllBytes("$root/obs/$name.png")
        if ($bytes.Length -lt 33 -or [BitConverter]::ToString($bytes,0,8) -ne '89-50-4E-47-0D-0A-1A-0A') {
            throw "Invalid frame for $name"
        }
    }
    Write-Host 'Native panels, replay, player selection, OBS PNG and mask guard passed'
} finally {
    if ($process -and !$process.HasExited) { $process.Kill($true); $process.WaitForExit(5000) | Out-Null }
    $path = (Resolve-Path -LiteralPath $root).Path
    if ([IO.Path]::GetDirectoryName($path) -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        [IO.Path]::GetFileName($path) -match '^hots-native-check-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $path -Recurse -Force
    }
}
