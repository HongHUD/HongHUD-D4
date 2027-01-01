# Only used by the isolated restart tests. Exercise both sides of the point
# where the startup pointer becomes authoritative.
$ErrorActionPreference = 'Stop'
if (!$work -or [IO.Path]::GetFileName($work) -notmatch '^hud-restart-[0-9a-f]{32}$' -or
    $env:HUD_HOME -ne "$work/profile" -or $env:HUD_CACHE -ne "$work/profile/updates" -or
    $env:HUD_ROOT -ne "$work/install" -or $env:HUD_BASE -ne 'https://test.invalid') { throw 'Missing test installation' }
function Test-InterruptedSwitch([bool]$committed, [bool]$changedCandidate=$false) {
    $id = [guid]::NewGuid().ToString('N')
    $store = Join-Path $env:HUD_ROOT '.honghud-updates'
    $current = Get-CurrentId $store
    $next = Join-Path $store $id
    $null = [IO.Directory]::CreateDirectory($next)
    $null = Get-ProgramDigest $env:HUD_CURRENT $next
    $backups = Join-Path $env:HUD_CACHE 'backups'
    $file = Join-Path $backups "$id.zip"
    $journal = Join-Path $env:HUD_HOME 'version-switch.pending'
    $pin = Join-Path $env:HUD_CACHE 'pinned'
    $note = Join-Path $env:HUD_HOME 'guides/4142.note'
    [IO.File]::WriteAllText($note,'before')
    $record = [ordered]@{
        schema=1;id=$id;previous=$current;version=$env:HUD_VERSION;current='v1.5.0'
        data=(Save-Profile $env:HUD_HOME $file);revertPin=$true
        program=(Get-ProgramDigest $env:HUD_CURRENT);installed=(Get-ProgramDigest $next)
    }
    Write-NewState "$store/$id.pending" $id
    Save-SwitchState $journal $next $record
    Save-InterruptedProfile $env:HUD_HOME $backups $id
    if (@(Get-ChildItem -LiteralPath $backups -Filter "$id.interrupted-*.zip").Count) {
        throw 'Unchanged data duplicated its pre-switch backup'
    }
    [IO.File]::WriteAllText($pin,'1')
    [IO.File]::WriteAllText($note,'interrupted')
    if ($committed) {
        Set-ActiveVersion $store $id $current
        $env:HUD_CURRENT = [IO.Path]::GetFullPath($next)
        $env:HUD_VERSION = $record.current
    }
    # Use the actual command entry point and Windows PowerShell, with the
    # same two locks held by the desktop during interrupted startup.
    $env:HUD_MODE = 'repair'
    $gate = Open-SwitchGate
    $desktop = Get-DesktopLock
    try {
        $blocked = $false
        try { $other = Open-SwitchGate; $other.Dispose() } catch { $blocked = $true }
        if (!$blocked) { throw 'Second installation could enter the profile' }
        $engine = "$PSScriptRoot/../../src/desktop/src/update.ps1"
        $binary = Join-Path $next 'WebView2Loader.dll'
        function Assert-RejectedRepair([string]$reason) {
            powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $engine
            if (!$LASTEXITCODE -or !(Test-Path -LiteralPath $journal) -or
                [IO.File]::ReadAllText($note) -ne 'interrupted' -or !(Test-Path -LiteralPath $pin)) {
                throw "Unsafe repair: $reason"
            }
        }
        if ($committed) {
            $program = [IO.File]::ReadAllBytes($binary)
            [IO.File]::Move($binary,"$binary.missing")
            try { Assert-RejectedRepair 'incomplete committed program' }
            finally { [IO.File]::Move("$binary.missing",$binary) }
            [IO.File]::AppendAllText($binary,'changed')
            try { Assert-RejectedRepair 'modified committed program' }
            finally { [IO.File]::WriteAllBytes($binary,$program) }
        } elseif ($changedCandidate) {
            [IO.File]::AppendAllText($binary,'keep user changes')
            $altered = Get-UpdateDigest -Path $binary
            # This lock belongs to the repair child even after the original
            # desktop dies and its two parent-owned handles disappear.
            $repair = [IO.File]::Open("$env:HUD_HOME/version-repair.lock",'OpenOrCreate','ReadWrite','None')
            try { Assert-RejectedRepair 'another repair is already running' }
            finally { $repair.Dispose() }
            [IO.File]::SetAttributes($note,[IO.FileAttributes]::ReadOnly)
            try { Assert-RejectedRepair 'read-only profile' }
            finally { [IO.File]::SetAttributes($note,[IO.FileAttributes]::Normal) }
            if (@(Get-ChildItem -LiteralPath $backups -Filter "$id.interrupted-*.zip").Count) {
                throw 'Blocked repairs should not write rescue archives'
            }
            # Allow reading the data for a safety copy but deny replacement.
            $held = [IO.File]::Open($note,'Open','Read','Read')
            try {
                Assert-RejectedRepair 'locked target'
                Assert-RejectedRepair 'same locked target'
            } finally { $held.Dispose() }
            if (@(Get-ChildItem -LiteralPath $backups -Filter "$id.interrupted-*.zip").Count -ne 1) {
                throw 'Repeated failed repair duplicated or lost the safety copy'
            }
            # Equal length and timestamp do not imply equal content.
            $time = [IO.File]::GetLastWriteTimeUtc($note)
            [IO.File]::WriteAllText($note,'latest-edit')
            [IO.File]::SetLastWriteTimeUtc($note,$time)
        } else {
            $saved = [IO.File]::ReadAllBytes($file)
            [IO.File]::WriteAllText($file,'broken')
            Assert-RejectedRepair 'broken backup'
            [IO.File]::WriteAllBytes($file,$saved)
            $recordFile = Join-Path $next 'recovery.json'
            $metadata = [IO.File]::ReadAllBytes($recordFile)
            [IO.File]::AppendAllText($recordFile,' ')
            Assert-RejectedRepair 'unrelated checkpoint'
            [IO.File]::WriteAllBytes($recordFile,$metadata)
        }
        powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $engine
        if ($LASTEXITCODE -or (Test-Path $journal)) { throw 'Interrupted switch not resolved' }
        if ($committed) {
            if ([IO.File]::ReadAllText($note) -ne 'interrupted' -or !(Test-Path $pin) -or
                (Get-CurrentId $store) -cne $id) { throw 'Committed profile overwritten' }
        } else {
            if ([IO.File]::ReadAllText($note) -ne 'before' -or (Test-Path $pin) -or
                (Get-CurrentId $store) -cne $current) { throw 'Pending switch did not roll back' }
            $rescue = @(Get-ChildItem -LiteralPath $backups -File -Filter "$id.interrupted-*.zip")
            $notes = @(foreach ($copy in $rescue) {
                $zip = [IO.Compression.ZipFile]::OpenRead($copy.FullName)
                try {
                    $reader = [IO.StreamReader]::new($zip.GetEntry('guides/4142.note').Open())
                    try { $reader.ReadToEnd() } finally { $reader.Dispose() }
                } finally { $zip.Dispose() }
            })
            if ($notes -notcontains 'interrupted') { throw 'Interrupted data lost' }
            if ($changedCandidate) {
                if ($notes.Count -ne 2 -or $notes -notcontains 'latest-edit') { throw 'Later edit lost' }
                if ((Get-UpdateDigest -Path $binary) -cne $altered) { throw 'Modified candidate was deleted' }
            } elseif ($notes.Count -ne 1 -or [IO.File]::Exists($binary)) {
                throw 'Unexpected pending switch cleanup'
            }
        }
    } finally { $desktop.Dispose(); $gate.Dispose() }
}

if (@(Get-ChildItem -LiteralPath "$env:HUD_CACHE/backups" -File -Filter '*.zip' |
    Where-Object { $_.Name -cmatch '\A[a-f0-9]{32}\.zip\z' }).Count -ne 1) {
    throw 'Uncommitted switch retained a second profile'
}
if (@(Get-ChildItem -LiteralPath $store -File -Filter '*.previous').Count) { throw 'Obsolete pointers left on disk' }

# A real sharing violation clears after the first failed replacement. The
# original and its replacement must both survive the bounded retry.
$from = "$work/write-new"
$to = "$work/write-current"
$prior = "$work/write-prior"
[IO.File]::WriteAllText($from,'new')
[IO.File]::WriteAllText($to,'current')
$hold = [IO.File]::Open($to,'Open','Read','Read')
$counter = @{ attempts=0 }
try {
    Invoke-FileChange {
        $counter.attempts++
        try { [IO.File]::Replace($from,$to,$prior) }
        finally { $hold.Dispose() }
    } $prior
} finally { $hold.Dispose() }
if ($counter.attempts -ne 2 -or [IO.File]::ReadAllText($to) -cne 'new' -or
    [IO.File]::ReadAllText($prior) -cne 'current') { throw 'Transient replacement lock not recovered' }

Test-InterruptedSwitch $false
Test-InterruptedSwitch $false $true
Test-InterruptedSwitch $true
Write-Host 'Interrupted and committed activation recovery passed'
