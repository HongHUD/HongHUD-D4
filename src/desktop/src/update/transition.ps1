# One gate per player profile, shared by all installations. The updater holds
# it from before the desktop closes until activation or recovery completes.
function Open-SwitchGate {
    $path = Join-Path $env:HUD_HOME 'version-switch.lock'
    return [IO.File]::Open($path,'OpenOrCreate','ReadWrite','None')
}

function Get-DesktopLock {
    $file = Join-Path $env:HUD_HOME 'desktop.lock'
    for ($attempt=0; ; $attempt++) {
        try { return [IO.File]::Open($file,'OpenOrCreate','Write','None') }
        catch [IO.IOException] {
            if ($attempt -ge 30) { throw }
            Start-Sleep -Milliseconds 100
        }
    }
}

function Write-NewState($path, [string]$text) {
    $temp = $path + '.' + [guid]::NewGuid().ToString('N')
    $stream = [IO.File]::Open($temp, 'CreateNew', 'Write', 'None')
    try {
        try {
            $bytes = [Text.Encoding]::UTF8.GetBytes($text)
            $stream.Write($bytes, 0, $bytes.Length)
            $stream.Flush($true)
        } finally { $stream.Dispose() }
        [IO.File]::Move($temp,$path)
    } finally {
        if ([IO.File]::Exists($temp)) { [IO.File]::Delete($temp) }
    }
}

function Save-SwitchState($journal, $next, $record) {
    # The marker contains no path or guide data. Its digest binds this exact
    # activation, previous program, pre-switch ZIP and original pin choice.
    $file = Join-Path $next 'recovery.json'
    Write-NewState $file ($record | ConvertTo-Json -Compress)
    Write-NewState $journal ($record.id + ' ' + (Get-UpdateDigest -Path $file))
}

function Set-ActiveVersion($store, $id, $previous) {
    if ((Get-CurrentId $store) -cne $previous) { throw 'Active version changed' }
    $pending = Join-Path $store "$id.pending"
    $active = Join-Path $store 'active'
    Assert-LocalItem $pending
    if (![string]::Equals([IO.File]::ReadAllText($pending),$id,[StringComparison]::Ordinal)) {
        throw 'Invalid activation ticket'
    }
    if ($previous -eq 'base') {
        [IO.File]::Move($pending,$active)
    } else {
        # Pass a real null string: PS 5.1 coerces plain $null to an empty filename.
        [IO.File]::Replace($pending,$active,[NullString]::Value)
    }
}

function Remove-OwnBackup($file, $digest) {
    if ($digest -cmatch '\A[A-F0-9]{64}\z' -and [IO.File]::Exists($file)) {
        Assert-LocalItem $file
        if ((Get-UpdateDigest -Path $file) -ceq $digest) { [IO.File]::Delete($file) }
    }
}

function Save-InterruptedProfile($profileRoot, $backups, $id) {
    if ($id -cnotmatch '\A[a-f0-9]{32}\z') { throw 'Invalid switch ticket' }
    Assert-LocalItem $backups
    $expected = [Collections.Generic.Dictionary[string,datetime]]::new([StringComparer]::Ordinal)
    foreach ($name in Get-ProfileNames $profileRoot -Writable) {
        $expected.Add($name,[IO.File]::GetLastWriteTimeUtc((Join-Path $profileRoot $name)))
    }
    # The original checkpoint already covers a failure before any data changed.
    foreach ($file in [IO.Directory]::EnumerateFiles($backups,"$id*.zip")) {
        if ([IO.Path]::GetFileName($file) -cnotmatch "\A$id(?:\.interrupted-[a-f0-9]{32})?\.zip\z") { continue }
        try {
            if (Test-ProfileCopy $profileRoot $file $expected) { return }
        } catch {
            # A damaged or locked copy cannot stand in for a new safety copy.
            continue
        }
    }
    $rescue = Join-Path $backups ("$id.interrupted-" + [guid]::NewGuid().ToString('N') + '.zip')
    $null = Save-Profile $profileRoot $rescue
}

# The parent holds version-switch.lock and desktop.lock, but can itself die
# while this child is still restoring files. Serialize repair across installs.
function Repair-InterruptedSwitch {
    Assert-LocalItem $env:HUD_HOME
    $path = Join-Path $env:HUD_HOME 'version-repair.lock'
    if ([IO.File]::Exists($path)) { Assert-LocalItem $path }
    $repair = [IO.File]::Open($path,'OpenOrCreate','ReadWrite','None')
    try { Restore-SwitchState } finally { $repair.Dispose() }
}

# A committed pointer wins even if power was lost before clearing the journal.
function Restore-SwitchState {
    $journal = Join-Path $env:HUD_HOME 'version-switch.pending'
    Assert-LocalItem $journal
    $token = [IO.File]::ReadAllText($journal)
    if ($token -cnotmatch '\A([0-9a-f]{32}) ([0-9A-F]{64})\z') { throw 'Invalid switch marker' }
    $id = $Matches[1]
    $digest = $Matches[2]
    $store = Join-Path $env:HUD_ROOT '.honghud-updates'
    $next = Join-Path $store $id
    $file = Join-Path $next 'recovery.json'
    foreach ($path in $env:HUD_HOME,$store,$next,$file) { Assert-LocalItem $path }
    if ((Get-UpdateDigest -Path $file) -cne $digest) { throw 'Checkpoint does not match this installation' }
    $record = [IO.File]::ReadAllText($file) | ConvertFrom-Json
    if ($record.schema -ne 1 -or $record.id -cne $id -or $record.data -cnotmatch '\A[A-F0-9]{64}\z' -or
        $record.installed -cnotmatch '\A[A-F0-9]{64}\z' -or $record.program -cnotmatch '\A[A-F0-9]{64}\z' -or
        $record.previous -cnotmatch '\A(base|[a-f0-9]{32})\z' -or $record.revertPin -isnot [bool]) {
        throw 'Invalid recovery checkpoint'
    }
    $current = Get-CurrentId $store
    if ($current -ceq $id) {
        if ($record.current -cne $env:HUD_VERSION -or (Get-ProgramDigest $next) -cne $record.installed) {
            throw 'Unexpected committed version'
        }
        [IO.File]::Delete($journal)
        return
    }
    if ($current -cne $record.previous -or $record.version -cne $env:HUD_VERSION) {
        throw 'Wrong previous version'
    }
    $backups = Join-Path $env:HUD_CACHE 'backups'
    $backup = Join-Path $backups "$id.zip"
    foreach ($path in $backups,$backup) { Assert-LocalItem $path }
    if ((Get-UpdateDigest -Path $backup) -cne $record.data) { throw 'Invalid switch backup' }
    # Preserve any edits made outside this process while the PC was off.
    Save-InterruptedProfile $env:HUD_HOME $backups $id
    Restore-Profile $env:HUD_HOME $backup $record.data
    if ($record.revertPin) { [IO.File]::Delete((Join-Path $env:HUD_CACHE 'pinned')) }
    [IO.File]::WriteAllText((Join-Path $env:HUD_CACHE 'failure'),'interrupted')
    [IO.File]::Delete($journal)
    try {
        if ((Get-ProgramDigest $next) -ceq $record.installed) { Clear-UpdateStage $store $id }
    } catch {}
}
