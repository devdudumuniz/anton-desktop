#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[A-Za-z0-9][A-Za-z0-9_.:-]{0,79}$')][string]$Id,
    [Parameter(Mandatory)][ValidateLength(1,80)][string]$Agent,
    [Parameter(Mandatory)][ValidateLength(1,160)][string]$Task,
    [ValidateSet('running','waiting','completed','failed')][string]$State = 'running',
    [string]$DataDirectory = (Join-Path $env:LOCALAPPDATA 'SmoothDM')
)

# Publish only metadata supplied by the caller. No process, account or chat discovery.
$ErrorActionPreference = 'Stop'
$State = $State.ToLowerInvariant()
$directory = [IO.Path]::GetFullPath($DataDirectory)
if (![IO.Path]::IsPathFullyQualified($DataDirectory)) { throw 'Use an absolute data directory.' }
if ($Agent -match '\p{Cc}' -or $Task -match '\p{Cc}') { throw 'Control characters are not accepted.' }
if ([string]::IsNullOrWhiteSpace($Agent) -or [string]::IsNullOrWhiteSpace($Task)) { throw 'Agent and task must contain text.' }
if ((Test-Path -LiteralPath $directory) -and ((Get-Item -LiteralPath $directory -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'The data directory must not be a reparse point.'
}
$path = Join-Path $directory 'activity.json'
$mutex = [Threading.Mutex]::new($false, 'Local\SmoothDM.ActivityPublisher.v1')
$owned = $false
$temporary = $null
try {
    try { $owned = $mutex.WaitOne(5000) } catch [Threading.AbandonedMutexException] { $owned = $true }
    if (!$owned) { throw 'Another activity publisher is busy.' }
    [IO.Directory]::CreateDirectory($directory) | Out-Null
    $rows = @()
    if (Test-Path -LiteralPath $path) {
        $item = Get-Item -LiteralPath $path -Force
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $item.Length -gt 262144) { throw 'Unsafe or oversized activity feed.' }
        $existing = Get-Content -LiteralPath $path -Raw -Encoding utf8 | ConvertFrom-Json
        if ($existing.version -ne 1) { throw 'Unsupported feed version; existing data preserved.' }
        $rows = @($existing.activities)
        if ($rows.Count -gt 64) { throw 'Existing feed exceeds 64 activities.' }
    }
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $previous = @($rows | Where-Object { $_.id -eq $Id })
    if ($previous.Count -gt 1) { throw 'Duplicate activity ID; existing data preserved.' }
    $started = if ($previous.Count -eq 1 -and $previous[0].state -in @('running','waiting')) { [Math]::Clamp([long]$previous[0].started_at,0,$now) } else { $now }
    $rows = @($rows | Where-Object { $_.id -ne $Id })
    # Completed metadata is not a history database; free its slot on the next publication.
    $rows = @($rows | Where-Object { $_.state -in @('running','waiting') -and [long]$_.heartbeat_at -ge ($now - 120) -and [long]$_.heartbeat_at -le $now })
    $rows += [ordered]@{ id=$Id; agent=$Agent.Trim(); task=$Task.Trim(); state=$State; started_at=$started; heartbeat_at=$now }
    if ($rows.Count -gt 64) { throw 'At most 64 activity records are accepted.' }
    $json = [ordered]@{ version=1; updated_at=$now; activities=$rows } | ConvertTo-Json -Depth 5
    if ([Text.Encoding]::UTF8.GetByteCount($json) -gt 262144) { throw 'Activity feed is too large.' }
    $temporary = Join-Path $directory ('activity-' + [guid]::NewGuid().ToString('N') + '.tmp')
    [IO.File]::WriteAllText($temporary, $json, [Text.UTF8Encoding]::new($false))
    [IO.File]::Move($temporary, $path, $true)
    $temporary = $null
    [pscustomobject]@{ Path=$path; Id=$Id; State=$State; UpdatedAt=$now; Rows=$rows.Count } | ConvertTo-Json -Compress
}
finally {
    # A failed temporary write is preserved for inspection, never cleaned automatically.
    if ($temporary -and [IO.File]::Exists($temporary)) { Write-Warning "Uncommitted publication preserved at $temporary" }
    if ($owned) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
