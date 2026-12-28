#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$ExpectedHash,
    [string]$ArchiveRoot = 'D:\dm-hub\temp\smooth'
)
$ErrorActionPreference = 'Stop'
$install = [IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'Programs\SmoothDM'))
$prefs = [IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'SmoothDM'))
$shortcut = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Smooth DM.lnk'
$exe = Join-Path $install 'smooth.exe'
$archiveRootPath = [IO.Path]::GetFullPath($ArchiveRoot)
$approvedRoot = 'D:\dm-hub\temp\smooth'
if ($archiveRootPath -ine $approvedRoot -and !$archiveRootPath.StartsWith($approvedRoot + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Use the approved Smooth temporary directory on D: for recovery.'
}
function Assert-UnredirectedAncestors([string]$path) {
    $current = [IO.Path]::GetFullPath($path)
    while ($current) {
        if ((Test-Path -LiteralPath $current) -and ((Get-Item -LiteralPath $current -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Refusing a redirected ancestor: $current"
        }
        $parent = [IO.Directory]::GetParent($current)
        $current = if ($parent) { $parent.FullName } else { $null }
    }
}
Assert-UnredirectedAncestors $archiveRootPath
if (!(Test-Path -LiteralPath $exe) -or (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ine $ExpectedHash) {
    throw 'Unexpected or absent program. No files were moved.'
}
foreach ($path in @($install, $prefs, $shortcut)) {
    if ((Test-Path -LiteralPath $path) -and ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing a redirected managed path: $path"
    }
}
foreach ($directory in @($install,$prefs)) {
    if ((Test-Path -LiteralPath $directory) -and @(Get-ChildItem -LiteralPath $directory -Recurse -Force -Attributes ReparsePoint).Count) {
        throw 'A managed directory contains a reparse point; preserve it for manual review.'
    }
}
$existingDirectories = @($install,$prefs | Where-Object { Test-Path -LiteralPath $_ })
$needed = (@($existingDirectories | ForEach-Object { Get-ChildItem -LiteralPath $_ -Recurse -File -Force -ErrorAction Stop }) | Measure-Object Length -Sum).Sum
if ((Get-PSDrive D).Free -lt (20GB + $needed)) { throw 'Recovery would violate the free-space reserve on D:.' }
$session = (Get-Process -Id $PID).SessionId
$apps = @(Get-Process smooth -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $exe })
if (@($apps | Where-Object SessionId -NE $session).Count) { throw 'Another session uses this program.' }
$archive = Join-Path $archiveRootPath ('uninstall-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
if (Test-Path -LiteralPath $archive) { throw 'Recovery destination already exists.' }
New-Item -ItemType Directory -Path $archive | Out-Null
$journal = Join-Path $archive 'journal.jsonl'
$operations = @(
    [pscustomobject]@{ Source=$install; Destination=(Join-Path $archive 'Program'); State='Pending' },
    [pscustomobject]@{ Source=$prefs; Destination=(Join-Path $archive 'Preferences'); State='Pending' },
    [pscustomobject]@{ Source=$shortcut; Destination=(Join-Path $archive 'Smooth DM.lnk'); State='Pending' }
)
try {
    if ($apps.Count) {
        # Normal shutdown uses the same data folder and the application's recovery path.
        $beforeHome = [Environment]::GetEnvironmentVariable('SMOOTH_HOME','Process')
        try {
            $env:SMOOTH_HOME = $prefs
            $helper = Start-Process -FilePath $exe -ArgumentList '--quit' -WindowStyle Hidden -PassThru
            if (!$helper.WaitForExit(10000) -or $helper.ExitCode -ne 0) { throw 'Normal shutdown helper did not complete.' }
        }
        finally { [Environment]::SetEnvironmentVariable('SMOOTH_HOME',$beforeHome,'Process') }
        $deadline = (Get-Date).AddSeconds(10)
        do {
            $left = @(Get-Process smooth -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $exe })
            if (!$left.Count) { break }
            Start-Sleep -Milliseconds 150
        } while ((Get-Date) -lt $deadline)
        if ($left.Count) { throw 'Program is still running; files were preserved.' }
    }
    # A crashed full-shell run may have left a recovery note even without a live process.
    # The native restore command does nothing when this data folder has no such note.
    $beforeHome = [Environment]::GetEnvironmentVariable('SMOOTH_HOME','Process')
    try {
        $env:SMOOTH_HOME = $prefs
        $restore = Start-Process -FilePath $exe -ArgumentList '--restore' -WindowStyle Hidden -PassThru
        if (!$restore.WaitForExit(10000) -or $restore.ExitCode -ne 0) { throw 'Native taskbar recovery helper did not complete.' }
        if (Test-Path -LiteralPath (Join-Path $prefs 'taskbar.txt')) { throw 'Native taskbar recovery note remains; preserve the installation.' }
    }
    finally { [Environment]::SetEnvironmentVariable('SMOOTH_HOME',$beforeHome,'Process') }
    foreach ($entry in $operations) {
        if (!(Test-Path -LiteralPath $entry.Source)) { $entry.State='Absent'; continue }
        $entry.State = 'Started'
        [pscustomobject]@{ Time=(Get-Date).ToString('o'); Operation=$entry } | ConvertTo-Json -Compress -Depth 4 | Add-Content -LiteralPath $journal
        Move-Item -LiteralPath $entry.Source -Destination $entry.Destination
        if ((Test-Path -LiteralPath $entry.Source) -or !(Test-Path -LiteralPath $entry.Destination)) { throw 'Move was not confirmed.' }
        $entry.State = 'Completed'
        [pscustomobject]@{ Time=(Get-Date).ToString('o'); Operation=$entry } | ConvertTo-Json -Compress -Depth 4 | Add-Content -LiteralPath $journal
    }
    $receipt = [pscustomobject]@{ Time=(Get-Date).ToString('o'); Complete=$true; Archive=$archive; ExpectedHash=$ExpectedHash.ToLowerInvariant(); Operations=$operations; PermanentlyDeleted=$false; TaskbarRecovery='Native --restore exited 0, recovery note absent; trial profile does not take over the native taskbar' }
    $receipt | ConvertTo-Json -Depth 6 | Tee-Object -FilePath (Join-Path $archive 'receipt.json')
}
catch {
    [pscustomobject]@{ Time=(Get-Date).ToString('o'); Complete=$false; Archive=$archive; Operations=$operations; Error=$_.Exception.Message; PermanentlyDeleted=$false } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $archive 'failed-receipt.json')
    throw "Recovery material preserved in $archive. $($_.Exception.Message)"
}
