#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Capture','Apply','Rollback','Status')][string]$Action,
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$ExpectedHash,
    [Parameter(Mandatory)][string]$EvidenceDirectory,
    [ValidateSet('Anton','DM Pulse')][string]$StartupName = 'Anton',
    [string]$SnapshotPath,
    [ValidatePattern('^$|^[A-Fa-f0-9]{64}$')][string]$ExpectedSnapshotHash
)

# Native Windows administration only. The desktop executable is built in Docker.
# No Add-Type, registry layout hacks, Explorer restart, task scheduler or service.
$ErrorActionPreference = 'Stop'
$exe = [IO.Path]::GetFullPath($Executable)
$evidence = [IO.Path]::GetFullPath($EvidenceDirectory)
$runSubKey = 'Software\Microsoft\Windows\CurrentVersion\Run'
$approvalSubKey = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$layoutSubKey = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StuckRects3'
$valueName = $StartupName
$dataDirectory = Join-Path ([IO.Path]::GetDirectoryName($exe)) 'data'
$ownerSid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$expectedCommand = '"' + $exe + '" --desktop'
$script:cliIndex = 0

function Test-ApprovedEvidencePath([string]$Path) {
    $resolved = [IO.Path]::GetFullPath($Path).TrimEnd([IO.Path]::DirectorySeparatorChar)
    foreach ($root in @('D:\dm-hub\temp\smooth', 'D:\dm-hub\apps\smooth\runtime\windows\recovery')) {
        if ($resolved.Equals($root, [StringComparison]::OrdinalIgnoreCase) -or
            $resolved.StartsWith($root + '\', [StringComparison]::OrdinalIgnoreCase)) {
            return $true
        }
    }
    $false
}

function Assert-UnredirectedPath([string]$Path) {
    $current = [IO.Path]::GetFullPath($Path)
    while ($current) {
        if ((Test-Path -LiteralPath $current) -and
            ((Get-Item -LiteralPath $current -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Redirected path is not supported: $current"
        }
        $parent = [IO.Directory]::GetParent($current)
        $current = if ($parent) { $parent.FullName } else { $null }
    }
}

if (!$exe.StartsWith('D:\dm-hub\apps\smooth\runtime\windows\', [StringComparison]::OrdinalIgnoreCase) -or
    [IO.Path]::GetFileName($exe) -inotmatch '^(anton|dmpulse)\.exe$') {
    throw 'Use a versioned desktop executable in the canonical runtime/windows directory.'
}
if (!(Test-ApprovedEvidencePath $evidence)) {
    throw 'Use project job temporaries under D:\dm-hub\temp\smooth or canonical private recovery under D:\dm-hub\apps\smooth\runtime\windows\recovery.'
}
Assert-UnredirectedPath $exe
Assert-UnredirectedPath $evidence
Assert-UnredirectedPath $dataDirectory
if ((Get-PSDrive D).Free -lt 20GB) { throw 'The 20 GiB reserve on D: is not available.' }
if ($Action -ne 'Rollback' -and (!(Test-Path -LiteralPath $exe -PathType Leaf) -or
    (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ine $ExpectedHash)) {
    throw 'The reviewed executable is missing or has a different hash.'
}
foreach ($scope in @('Process','User','Machine')) {
    $override = [Environment]::GetEnvironmentVariable('SMOOTH_HOME', $scope)
    if ($override -and [IO.Path]::GetFullPath($override) -ine $dataDirectory) {
        throw "SMOOTH_HOME in $scope would select a different profile; no setting was changed."
    }
}
$marker = Join-Path ([IO.Path]::GetDirectoryName($exe)) 'dmpulse.portable'
Assert-UnredirectedPath $marker
if ($Action -ne 'Rollback' -and !(Test-Path -LiteralPath $marker -PathType Leaf)) {
    throw 'The stable executable needs its portable marker before desktop activation.'
}
if ($Action -in @('Capture','Apply')) {
    $ownershipNote = Join-Path $dataDirectory 'taskbar.txt'
    Assert-UnredirectedPath $ownershipNote
    if (Test-Path -LiteralPath $ownershipNote) {
        throw 'This profile still owns the native taskbar in shell mode; restore that ownership before desktop activation.'
    }
}
$runDirectory = Join-Path $evidence ('desktop-' + $Action.ToLowerInvariant() + '-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '-' + [guid]::NewGuid().ToString('N').Substring(0,8))
[IO.Directory]::CreateDirectory($runDirectory) | Out-Null
$script:journal = Join-Path $runDirectory 'journal.jsonl'

function Write-Journal([string]$Operation, [string]$State, [object]$Detail) {
    [ordered]@{ Time=(Get-Date).ToString('o'); Operation=$Operation; State=$State; Detail=$Detail } |
        ConvertTo-Json -Depth 8 -Compress | Add-Content -LiteralPath $script:journal -Encoding utf8
}
function Save-Json([string]$Name, [object]$Value) {
    $path = Join-Path $runDirectory $Name
    if (Test-Path -LiteralPath $path) { throw "Receipt already exists: $path" }
    [IO.File]::WriteAllText($path, ($Value | ConvertTo-Json -Depth 12), [Text.UTF8Encoding]::new($false))
    $path
}
function Read-RegistryValue([string]$SubKey, [string]$Name) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($SubKey, $false)
    try {
        $exists = $null -ne $key -and $key.GetValueNames() -contains $Name
        $kind = if ($exists) { $key.GetValueKind($Name).ToString() } else { $null }
        $raw = if ($exists) { $key.GetValue($Name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } else { $null }
        $stored = switch ($kind) {
            { $_ -in 'Binary','None' } { [Convert]::ToBase64String([byte[]]$raw) }
            'QWord' { ([long]$raw).ToString([Globalization.CultureInfo]::InvariantCulture) }
            default { $raw }
        }
        [pscustomobject][ordered]@{ SubKey=$SubKey; Name=$Name; KeyExists=($null -ne $key); Exists=[bool]$exists; Kind=$kind; Data=$stored }
    } finally { if ($key) { $key.Dispose() } }
}
function Same-Value([object]$Left, [object]$Right) {
    if ([bool]$Left.Exists -ne [bool]$Right.Exists) { return $false }
    if (!$Left.Exists) { return $true }
    $a = [ordered]@{ Kind=$Left.Kind; Data=$Left.Data } | ConvertTo-Json -Depth 5 -Compress
    $b = [ordered]@{ Kind=$Right.Kind; Data=$Right.Data } | ConvertTo-Json -Depth 5 -Compress
    $a -ceq $b
}
function Set-RegistryValue([object]$Value) {
    if ($Value.SubKey -notin @($runSubKey,$approvalSubKey) -or $Value.Name -cne $valueName) {
        throw 'Snapshot addresses a value outside this tool.'
    }
    if (!$Value.Exists) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Value.SubKey, $true)
        if (!$key) { return }
        try { $key.DeleteValue($Value.Name, $false) } finally { $key.Dispose() }
        return
    }
    $kind = [Microsoft.Win32.RegistryValueKind][Enum]::Parse([Microsoft.Win32.RegistryValueKind], $Value.Kind)
    $data = switch ($Value.Kind) {
        { $_ -in 'Binary','None' } { ,([Convert]::FromBase64String([string]$Value.Data)) }
        'DWord' { [int]$Value.Data }
        'QWord' { [long]::Parse([string]$Value.Data, [Globalization.CultureInfo]::InvariantCulture) }
        'MultiString' { ,([string[]]@($Value.Data)) }
        default { [string]$Value.Data }
    }
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($Value.SubKey, $true)
    try { $key.SetValue($Value.Name, $data, $kind) } finally { $key.Dispose() }
}
function Preserve-SharedParent([object]$Original) {
    if ($Original.KeyExists) { return }
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Original.SubKey, $false)
    if (!$key) { return }
    try { $empty = $key.ValueCount -eq 0 -and $key.SubKeyCount -eq 0 } finally { $key.Dispose() }
    if ($empty) {
        # Deleting a shared Run key has a race with writers of unrelated values. Restoring
        # the owned value's absence is sufficient; preserve an empty parent as metadata.
        Write-Journal 'shared-registry-key' 'Preserved' @{ SubKey=$Original.SubKey; Reason='Originally absent parent is empty; no shared key deletion attempted.' }
    }
}
function Invoke-Pulse([string]$Program, [string[]]$Arguments) {
    $script:cliIndex++
    $prefix = '{0:d2}-native' -f $script:cliIndex
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $Program
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.WorkingDirectory = [IO.Path]::GetDirectoryName($Program)
    $info.Environment['SMOOTH_HOME'] = $dataDirectory
    foreach ($argument in $Arguments) { [void]$info.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $info
    try {
        if (!$process.Start()) { throw 'The native helper did not start.' }
        $outTask = $process.StandardOutput.ReadToEndAsync()
        $errTask = $process.StandardError.ReadToEndAsync()
        if (!$process.WaitForExit(15000)) {
            Write-Journal 'native-helper' 'Pending' @{ ProcessId=$process.Id; Arguments=$Arguments; Reason='Timeout; helper was not killed.' }
            throw 'Native helper exceeded its wait limit; preserve the pending process for review.'
        }
        $stdout = $outTask.GetAwaiter().GetResult()
        $stderr = $errTask.GetAwaiter().GetResult()
        [IO.File]::WriteAllText((Join-Path $runDirectory ($prefix + '-stdout.txt')), $stdout, [Text.UTF8Encoding]::new($false))
        [IO.File]::WriteAllText((Join-Path $runDirectory ($prefix + '-stderr.txt')), $stderr, [Text.UTF8Encoding]::new($false))
        Write-Journal 'native-helper' 'Completed' @{ ProcessId=$process.Id; Arguments=$Arguments; ExitCode=$process.ExitCode }
        if ($process.ExitCode -ne 0) { throw "Native helper exited $($process.ExitCode); inspect its logs." }
        $stdout
    } finally { $process.Dispose() }
}
function Read-NativeState([string]$Program) {
    $state = (Invoke-Pulse $Program @('--native-taskbar-state')) | ConvertFrom-Json
    if ($null -eq $state.state -or [int]$state.state -notin 0..3 -or
        $null -eq $state.auto_hide -or [bool]$state.auto_hide -ne (([int]$state.state -band 1) -ne 0)) {
        throw 'Native helper returned an inconsistent taskbar state.'
    }
    $layout = Read-RegistryValue $layoutSubKey 'Settings'
    if (!$layout.Exists -or $layout.Kind -ne 'Binary') { throw 'Windows taskbar layout metadata is unavailable; preserve the current settings.' }
    $bytes = [Convert]::FromBase64String([string]$layout.Data)
    if ($bytes.Length -lt 12 -or $bytes.Length -gt 1024 -or [BitConverter]::ToUInt32($bytes,0) -ne $bytes.Length) {
        throw 'The taskbar layout metadata has an unrecognized format; no raw bytes will be written.'
    }
    $metadataFlags = [BitConverter]::ToUInt32($bytes,8)
    if ($metadataFlags -notin 0..3) { throw 'Taskbar metadata contains unsupported flags.' }
    # Observed on this Windows build: ABM_SETSTATE changes the live API state while
    # StuckRects3 can remain byte-identical. The registry blob is evidence, not a
    # postcondition or proof that the live setting will survive another logon.
    [pscustomobject][ordered]@{
        state=[int]$state.state; auto_hide=[bool]$state.auto_hide
        metadata_flags_observed=[int]$metadataFlags
        metadata_matches_live_auto_hide=(($metadataFlags -band 1) -eq ([int]$state.state -band 1))
        metadata_is_persistence_proof=$false
        layout_settings=$layout
    }
}
function Get-NativeMetadataFlags([object]$State) {
    # Earlier reviewed snapshots called this field persisted_flags. Accept those
    # immutable snapshots without repeating their now-disproved persistence claim.
    $flags = if ($null -ne $State.PSObject.Properties['metadata_flags_observed']) { $State.metadata_flags_observed } else { $State.persisted_flags }
    if ($null -eq $flags -or [int]$flags -notin 0..3) { throw 'Snapshot has unsupported taskbar metadata flags.' }
    [int]$flags
}
function Original-NativeFlags([object]$State) {
    # GETSTATE can omit ALWAYS_ON_TOP. Retain that metadata bit, but the original
    # AUTOHIDE bit comes from the live API, including when metadata was stale.
    ((Get-NativeMetadataFlags $State) -band 2) -bor ([int]$State.state -band 1)
}
function Write-NativeState([string]$Program, [int]$Flags) {
    $state = (Invoke-Pulse $Program @('--native-taskbar-set-state', [string]$Flags)) | ConvertFrom-Json
    if ($null -eq $state.state -or [int]$state.state -notin 0..3 -or $null -eq $state.auto_hide -or
        [bool]$state.auto_hide -ne (($Flags -band 1) -ne 0)) {
        throw 'The requested native taskbar autohide bit was not confirmed.'
    }
    $observed = Read-NativeState $Program
    if ([bool]$observed.auto_hide -ne (($Flags -band 1) -ne 0)) { throw 'The live native taskbar autohide bit did not reconcile.' }
    $observed | Add-Member -NotePropertyName requested_flags -NotePropertyValue $Flags
    $observed | Add-Member -NotePropertyName live_api_confirmed -NotePropertyValue $true
    $observed | Add-Member -NotePropertyName metadata_matches_requested_flags -NotePropertyValue ((Get-NativeMetadataFlags $observed) -eq $Flags)
    $observed
}
function Assert-ManagedValue([object]$Original, [object]$Desired) {
    $current = Read-RegistryValue $Original.SubKey $Original.Name
    if (!(Same-Value $current $Original) -and !(Same-Value $current $Desired)) {
        throw "Value changed outside this activation: HKCU\$($Original.SubKey)\$($Original.Name)."
    }
}
function Restore-Activation([object]$Saved, [string]$Helper, [object]$DesiredRun, [object]$DesiredApproval) {
    # Compare before every write. Never replace an unrelated later edit.
    Assert-ManagedValue $Saved.Registry.Run $DesiredRun
    Assert-ManagedValue $Saved.Registry.StartupApproved $DesiredApproval
    $currentNative = Read-NativeState $Helper
    if (((Get-NativeMetadataFlags $currentNative) -band 2) -ne ((Get-NativeMetadataFlags $Saved.Native) -band 2)) {
        throw 'Unrelated taskbar metadata flags changed outside this activation; preserve them for review.'
    }
    $originalFlags = Original-NativeFlags $Saved.Native
    Write-Journal 'rollback-native-taskbar' 'Started' @{ OriginalLiveState=$Saved.Native.state; RequestedFlags=$originalFlags }
    $native = Write-NativeState $Helper $originalFlags
    Write-Journal 'rollback-native-taskbar' 'Completed' $native
    foreach ($pair in @(@($Saved.Registry.Run,$DesiredRun), @($Saved.Registry.StartupApproved,$DesiredApproval))) {
        Assert-ManagedValue $pair[0] $pair[1]
        Write-Journal 'rollback-registry' 'Started' @{ SubKey=$pair[0].SubKey; Name=$valueName }
        Set-RegistryValue $pair[0]
        Preserve-SharedParent $pair[0]
        if (!(Same-Value (Read-RegistryValue $pair[0].SubKey $valueName) $pair[0])) { throw 'Registry rollback did not reconcile.' }
        Write-Journal 'rollback-registry' 'Completed' @{ SubKey=$pair[0].SubKey; Name=$valueName }
    }
    $native
}

$saved = $null
$helper = $exe
$mutationStarted = $false
try {
    if ($Action -in @('Apply','Rollback')) {
        if (!$SnapshotPath -or !$ExpectedSnapshotHash) { throw 'Apply and Rollback require a reviewed snapshot and its hash.' }
        $snapshotFile = [IO.Path]::GetFullPath($SnapshotPath)
        if (!(Test-ApprovedEvidencePath $snapshotFile)) { throw 'Snapshot is outside the project temporary or canonical private recovery roots.' }
        Assert-UnredirectedPath $snapshotFile
        if ((Get-Item -LiteralPath $snapshotFile).Length -gt 262144 -or
            (Get-FileHash -LiteralPath $snapshotFile -Algorithm SHA256).Hash -ine $ExpectedSnapshotHash) { throw 'Snapshot hash or size mismatch.' }
        $saved = Get-Content -LiteralPath $snapshotFile -Raw -Encoding utf8 | ConvertFrom-Json
        if ($saved.Schema -ne 1 -or $saved.OwnerSid -cne $ownerSid -or $saved.Machine -ine $env:COMPUTERNAME -or
            $saved.Executable -ine $exe -or $saved.ExecutableSHA256 -ine $ExpectedHash -or $saved.DataDirectory -ine $dataDirectory) {
            throw 'Snapshot does not describe this user, machine and executable.'
        }
        # Earlier immutable schema-1 snapshots predate the Anton name and own
        # only DM Pulse. Require the caller to select that legacy identity.
        $snapshotStartupName = if ($null -ne $saved.PSObject.Properties['StartupName']) { [string]$saved.StartupName } else { 'DM Pulse' }
        if ($snapshotStartupName -cne $valueName -or $saved.DesiredCommand -cne $expectedCommand) {
            throw 'Snapshot does not describe this startup name and desktop command.'
        }
        if ($saved.Registry.Run.SubKey -cne $runSubKey -or $saved.Registry.Run.Name -cne $valueName -or
            $saved.Registry.StartupApproved.SubKey -cne $approvalSubKey -or $saved.Registry.StartupApproved.Name -cne $valueName -or
            $null -eq $saved.Native.state -or [int]$saved.Native.state -notin 0..3) { throw 'Snapshot addresses unexpected settings.' }
        [void](Get-NativeMetadataFlags $saved.Native)
        $helper = Join-Path ([IO.Path]::GetDirectoryName($snapshotFile)) 'dmpulse-recovery.exe'
        Assert-UnredirectedPath $helper
        if ((Get-FileHash -LiteralPath $helper -Algorithm SHA256).Hash -ine $ExpectedHash) { throw 'Recovery helper hash mismatch.' }
    }
    $desiredRun = [pscustomobject]@{ SubKey=$runSubKey; Name=$valueName; KeyExists=$true; Exists=$true; Kind='String'; Data=$expectedCommand }
    $desiredApproval = [pscustomobject]@{ SubKey=$approvalSubKey; Name=$valueName; KeyExists=$true; Exists=$false; Kind=$null; Data=$null }

    if ($Action -eq 'Capture') {
        $snapshot = [ordered]@{
            Schema=1; Time=(Get-Date).ToString('o'); Machine=$env:COMPUTERNAME; OwnerSid=$ownerSid
            StartupName=$valueName
            Executable=$exe; ExecutableSHA256=$ExpectedHash.ToLowerInvariant(); DataDirectory=$dataDirectory
            Native=(Read-NativeState $exe)
            Registry=[ordered]@{ Run=(Read-RegistryValue $runSubKey $valueName); StartupApproved=(Read-RegistryValue $approvalSubKey $valueName) }
            DesiredCommand=$expectedCommand
            NativeFlagsLimitation='Windows 7 and later may omit ABS_ALWAYSONTOP from GETSTATE. The live API AUTOHIDE bit is authoritative. StuckRects3 can remain stale after ABM_SETSTATE and is captured as evidence only, never edited or treated as persistence proof.'
        }
        $snapshot.Registry['StuckRects3Settings'] = $snapshot.Native.layout_settings
        Copy-Item -LiteralPath $exe -Destination (Join-Path $runDirectory 'dmpulse-recovery.exe')
        if ((Get-FileHash -LiteralPath (Join-Path $runDirectory 'dmpulse-recovery.exe') -Algorithm SHA256).Hash -ine $ExpectedHash) { throw 'Recovery copy did not match.' }
        $config = Join-Path $dataDirectory 'config.toml'
        if (Test-Path -LiteralPath $config -PathType Leaf) {
            Assert-UnredirectedPath $config
            Copy-Item -LiteralPath $config -Destination (Join-Path $runDirectory 'config-before.toml')
            $snapshot['ConfigBackupSHA256'] = (Get-FileHash -LiteralPath (Join-Path $runDirectory 'config-before.toml') -Algorithm SHA256).Hash.ToLowerInvariant()
        }
        $written = Save-Json 'snapshot.json' $snapshot
        [pscustomobject]@{ Action=$Action; Changed=$false; Snapshot=$written; SnapshotSHA256=(Get-FileHash -LiteralPath $written -Algorithm SHA256).Hash.ToLowerInvariant(); Evidence=$runDirectory } | ConvertTo-Json
        return
    }
    if ($Action -eq 'Status') {
        $status = [ordered]@{ Action=$Action; StartupName=$valueName; Native=(Read-NativeState $exe); Run=(Read-RegistryValue $runSubKey $valueName); StartupApproved=(Read-RegistryValue $approvalSubKey $valueName); DataDirectory=$dataDirectory; Evidence=$runDirectory }
        [void](Save-Json 'status.json' $status)
        $status | ConvertTo-Json -Depth 6
        return
    }
    if ($Action -eq 'Apply') {
        Assert-ManagedValue $saved.Registry.Run $desiredRun
        Assert-ManagedValue $saved.Registry.StartupApproved $desiredApproval
        $nativeBefore = Read-NativeState $helper
        if (((Get-NativeMetadataFlags $nativeBefore) -band 2) -ne ((Get-NativeMetadataFlags $saved.Native) -band 2)) { throw 'Unrelated native metadata flags changed since capture.' }
        foreach ($pair in @(@($saved.Registry.Run,$desiredRun), @($saved.Registry.StartupApproved,$desiredApproval))) {
            Assert-ManagedValue $pair[0] $pair[1]
            Write-Journal 'apply-registry' 'Started' @{ SubKey=$pair[1].SubKey; Name=$valueName }
            $mutationStarted = $true
            Set-RegistryValue $pair[1]
            if (!(Same-Value (Read-RegistryValue $pair[1].SubKey $valueName) $pair[1])) { throw 'Registry activation did not reconcile.' }
            Write-Journal 'apply-registry' 'Completed' @{ SubKey=$pair[1].SubKey; Name=$valueName }
        }
        $desiredNativeFlags = (Original-NativeFlags $saved.Native) -bor 1
        Write-Journal 'apply-native-taskbar' 'Started' @{ DesiredFlags=$desiredNativeFlags }
        $native = Write-NativeState $helper $desiredNativeFlags
        Write-Journal 'apply-native-taskbar' 'Completed' $native
        $receipt = [ordered]@{ Action=$Action; StartupName=$valueName; Complete=$true; Time=(Get-Date).ToString('o'); Command=$expectedCommand; Native=$native; Snapshot=$snapshotFile; SnapshotSHA256=$ExpectedSnapshotHash; Evidence=$runDirectory; LogonExecutionTested=$false; RestartPerformed=$false }
    } else {
        # The saved helper can restore the settings even if the main executable is absent.
        if ((Test-Path -LiteralPath $exe) -and (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ine $ExpectedHash) {
            throw 'The main executable changed; preserve the new version and review rollback.'
        }
        $quitResult = Invoke-Pulse $helper @('--quit')
        $quitDeadline = [DateTime]::UtcNow.AddSeconds(5)
        do {
            $left = @(Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($exe)) -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $exe })
            if (!$left.Count) { break }
            Start-Sleep -Milliseconds 125
        } while ([DateTime]::UtcNow -lt $quitDeadline)
        $native = Restore-Activation $saved $helper $desiredRun $desiredApproval
        $receipt = [ordered]@{ Action=$Action; StartupName=$valueName; Complete=($left.Count -eq 0); Time=(Get-Date).ToString('o'); RemainingProcessIds=@($left | ForEach-Object { $_.Id }); Native=$native; NativeMetadataByteExactOriginal=($native.layout_settings.Data -ceq $saved.Native.layout_settings.Data); Snapshot=$snapshotFile; SnapshotSHA256=$ExpectedSnapshotHash; Evidence=$runDirectory; ConfigModified=$false; FilesDeleted=$false }
        if ($left.Count) { Write-Journal 'quit' 'Pending' @{ ProcessIds=@($left | ForEach-Object { $_.Id }); Reason='Normal shutdown did not finish; no force termination attempted.' } }
    }
    [void](Save-Json 'receipt.json' $receipt)
    $receipt | ConvertTo-Json -Depth 6
    if (!$receipt.Complete) { throw 'Rollback settings were restored, but the application still requires a normal exit.' }
} catch {
    $reason = $_.Exception.Message
    $automaticRollback = $null
    if ($Action -eq 'Apply' -and $saved -and $mutationStarted) {
        try {
            $automaticRollback = Restore-Activation $saved $helper $desiredRun $desiredApproval
            Write-Journal 'automatic-rollback' 'Completed' $automaticRollback
        } catch { Write-Journal 'automatic-rollback' 'Pending' $_.Exception.Message }
    }
    [void](Save-Json 'failed-receipt.json' ([ordered]@{ Action=$Action; Complete=$false; Time=(Get-Date).ToString('o'); Error=$reason; AutomaticRollback=$automaticRollback; Evidence=$runDirectory; FilesDeleted=$false }))
    throw "Desktop activation did not complete. Preserve $runDirectory. $reason"
}
