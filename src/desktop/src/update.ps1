# Embedded in the desktop executable. ASCII for Windows PowerShell 5.1.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
$script:status = @{}
function Report($state,$message) {
    $event = $script:status.Clone()
    $event.state = $state
    $event.message = [string]$message
    [Console]::WriteLine(($event | ConvertTo-Json -Compress))
}

. "$PSScriptRoot/update/transfer.ps1"
. "$PSScriptRoot/update/profile.ps1"
. "$PSScriptRoot/update/recovery.ps1"
. "$PSScriptRoot/update/transition.ps1"

function Run {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $script:status = @{stage='check';code='version'}
    $rollback = $env:HUD_MODE -in 'rollback','restore'
    $restore = $env:HUD_MODE -eq 'restore'
    $cache = $env:HUD_CACHE
    $pin = Join-Path $cache 'pinned'
    $journal = Join-Path $env:HUD_HOME 'version-switch.pending'
    if ($env:HUD_MODE -notin 'install','check','rollback','restore') { throw 'Invalid operation' }
    if (!$rollback) {
        if ($env:HUD_MODE -eq 'install' -and [IO.File]::Exists($pin)) { throw 'Version pinned' }
        $base = $env:HUD_BASE.TrimEnd('/')
        if (([uri]$base).Scheme -ne 'https') { throw 'HTTPS required' }
        $m = Manifest $base $env:HUD_KEY
        $script:status.code = 'version'
        if ((StableVersion $m.version) -le (StableVersion $env:HUD_VERSION)) {
            Report current $env:HUD_VERSION
            return
        }
        if ($env:HUD_MODE -eq 'check') { Report available $m.version; return }
        # The user confirmed one specific version. Never install a newer one silently.
        if ($env:HUD_EXPECTED -cne $m.version) { throw 'Version changed' }
    }
    $script:status = @{stage='prepare';code='busy'}
    $parent = [Diagnostics.Process]::GetProcessById([int]$env:HUD_PARENT)
    $null = $parent.Handle
    $gate = $null
    $restartPrevious = $false
    $lock = [IO.File]::Open((Join-Path $cache 'install.lock'),'OpenOrCreate','Write','None')
    try {
        $script:status.code = 'write'
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        Add-Type -AssemblyName System.IO.Compression
        $store = Join-Path $env:HUD_ROOT '.honghud-updates'
        $backups = Join-Path $cache 'backups'
        $null = [IO.Directory]::CreateDirectory($store)
        $null = [IO.Directory]::CreateDirectory($backups)
        foreach ($dir in $store,$backups,$env:HUD_CURRENT) { Assert-LocalItem $dir }
        $previous = Get-CurrentId $store
        $id = $env:HUD_STAGE_ID
        if ($id -cnotmatch '\A[a-f0-9]{32}\z') { throw 'Invalid switch ticket' }
        $next = Join-Path $store $id
        $pending = Join-Path $store "$id.pending"
        $backup = Join-Path $backups "$id.zip"
        $approved = Join-Path $next 'approved'
        $child = $null
        $switched = $false
        $handoffApproved = $false
        $created = $false
        $journaled = $false
        $backupHash = $null
        $restoreOnFailure = $false
        $wasPinned = [IO.File]::Exists($pin)
        $file = $null
        $currentProgram = Get-ProgramDigest $env:HUD_CURRENT
        # Legacy managed versions have no recovery record. Never bless a
        # changed program when the installer recorded its original digest.
        if ($previous -ne 'base' -and (Test-Path -LiteralPath (Join-Path $env:HUD_CURRENT 'recovery.json'))) {
            $script:status.code = 'changed'
            if ((Get-Recovery $store $previous).installed -cne $currentProgram) {
                throw 'Current program changed'
            }
        }
        if ($rollback) {
            $script:status = @{stage='rollback';code='previous'}
            $checkpoint = Get-Recovery $store $previous
            if ($checkpoint.version -cne $env:HUD_EXPECTED) { throw 'Rollback target changed' }
            $version = $checkpoint.version
            $prior = if ($checkpoint.previous -eq 'base') { $env:HUD_ROOT } else { Join-Path $store $checkpoint.previous }
            if ($restore) {
                $script:status.code = 'backup'
                $oldBackup = Join-Path $backups "$previous.zip"
                Assert-LocalItem $oldBackup
                if ((Get-UpdateDigest -Path $oldBackup) -cne $checkpoint.data) { throw 'Invalid backup' }
            }
        } else {
            $version = $m.version
            $file = Join-Path $cache "$($m.sha256).part"
            if ([IO.File]::Exists($file)) { Assert-LocalItem $file }
            $mirror = if ($base -ceq $Official) { "$Releases/download/$version/HongHUD-D4-$version-windows-x64.zip" }
            Download "$base/packages/$($m.sha256).zip" $file $m.size $m.sha256 $parent $mirror
        }
        try {
            $script:status = @{stage='prepare';code='write'}
            Report progress 'prepare'
            if ($parent.HasExited -or [IO.Directory]::Exists($next)) { throw 'Cancelled' }
            $null = [IO.Directory]::CreateDirectory($next)
            $created = $true
            if ($rollback) {
                # Never reuse an old ready flag. Stage the retained application
                # under a new id and use exactly the ordinary startup handshake.
                $script:status.code = 'previous'
                if ((Get-ProgramDigest $prior $next) -cne $checkpoint.program) { throw 'Previous program changed' }
            } else {
                # Verify the bytes on the same read handle used for extraction.
                # Even a valid cached download might have changed since it closed.
                $script:status.code = 'checksum'
                Assert-LocalItem $file
                $source = [IO.File]::OpenRead($file)
                try {
                    if ($source.Length -ne $m.size -or (Get-UpdateDigest -Stream $source) -ne $m.sha256) {
                        throw 'Package checksum mismatch'
                    }
                    $source.Position = 0
                    $script:status.code = 'package'
                    $zip = [IO.Compression.ZipArchive]::new($source,'Read',$true)
                    try { [IO.Compression.ZipFileExtensions]::ExtractToDirectory($zip,$next) }
                    finally { $zip.Dispose() }
                } finally { $source.Dispose() }
            }
            foreach ($rel in 'HongHUD-D4.exe','bin/HongHUD-Overlay.exe','WebView2Loader.dll') {
                Assert-LocalItem (Join-Path $next $rel)
                if (![IO.File]::Exists((Join-Path $next $rel))) { throw 'Incomplete package' }
            }
            foreach ($rel in 'approved','cancelled','ready','recovery.json') {
                if (Test-Path -LiteralPath (Join-Path $next $rel)) { throw 'Unexpected state in package' }
            }
            $script:status.code = 'write'
            $record = [ordered]@{
                schema=1;id=$id;current=$version;previous=$previous;version=$env:HUD_VERSION
                program=$currentProgram;installed=(Get-ProgramDigest $next)
                revertPin=($rollback -and !$wasPinned)
                undo=[bool]$rollback
            }
            Write-NewState $pending $id
            $script:status.code = 'busy'
            $gate = Open-SwitchGate
            if (Test-Path -LiteralPath $journal) { throw 'A switch needs recovery' }
            if (!$rollback -and [IO.File]::Exists($pin)) { throw 'Version pinned' }
            $script:status.code = 'restart'
            Report restart $id
            $cancelled = Join-Path $next 'cancelled'
            $timer = [Diagnostics.Stopwatch]::StartNew()
            while (!$parent.WaitForExit(100)) {
                if ([IO.File]::Exists($cancelled) -or $timer.Elapsed.TotalSeconds -ge 20) { throw 'Restart cancelled' }
            }
            if ([IO.File]::Exists($cancelled) -or ![IO.File]::Exists($approved)) { throw 'Restart cancelled' }
            Assert-LocalItem $approved
            # Only the original desktop can authorize this hand-off. Later
            # failures must be recoverable even if the candidate disappears.
            $handoffApproved = $true

            # The last guide edit may have happened while the ZIP was in flight.
            # Wait for the desktop to release its profile before taking a snapshot.
            $script:status = @{stage='backup';code='backup'}
            $desktop = Get-DesktopLock
            try {
                if ((Get-CurrentId $store) -cne $previous) { throw 'Active version changed' }
                $backupHash = Save-Profile $env:HUD_HOME $backup
                $record.data = $backupHash
                Save-SwitchState $journal $next $record
                $journaled = $true
                if ($restore) {
                    $script:status = @{stage='restore';code='backup'}
                    Restore-Profile $env:HUD_HOME $oldBackup $checkpoint.data
                }
                $restoreOnFailure = $true
                if ($record.revertPin) { Write-NewState $pin '1' }
            } finally { $desktop.Dispose() }
            $script:status = @{stage='restart';code='startup'}
            $env:HONGHUD_TRIAL_ID = $id
            try {
                $child = Start-Process -FilePath (Join-Path $next 'HongHUD-D4.exe') -WorkingDirectory $next -PassThru
            } finally { $env:HONGHUD_TRIAL_ID = $null }
            $deadline = [DateTime]::UtcNow.AddSeconds(45)
            while (!$child.HasExited -and [DateTime]::UtcNow -lt $deadline) {
                if ([IO.File]::Exists((Join-Path $next 'ready'))) {
                    Set-ActiveVersion $store $id $previous
                    $switched = $true
                    [IO.File]::Delete($journal)
                    if ($file) { Remove-Item -LiteralPath $file -ErrorAction SilentlyContinue }
                    try { Remove-RetiredVersion $store $backups $id $previous } catch { }
                    return
                }
                Start-Sleep -Milliseconds 200
            }
            throw 'New version failed to start'
        } catch {
            if (!$switched -and $child -and !$child.HasExited) { $child.Kill(); $child.WaitForExit() }
            if (!$switched -and $handoffApproved) {
                if ($restoreOnFailure) {
                    $desktop = $null
                    try {
                        $desktop = Get-DesktopLock
                        # A failed candidate can already have migrated the
                        # shelf. Retain any changes before restoring our copy.
                        Save-InterruptedProfile $env:HUD_HOME $backups $id
                        if ($record.revertPin) { [IO.File]::Delete($pin) }
                        Restore-Profile $env:HUD_HOME $backup $record.data
                    } catch { $script:status.code = 'recovery' }
                    finally { if ($desktop) { $desktop.Dispose() } }
                }
                # Do not expose a half-restored profile after an undo failed.
                if ($journaled -and $script:status.code -ne 'recovery') {
                    try {
                        [IO.File]::Delete($journal)
                        $journaled = $false
                    } catch { $script:status.code = 'recovery' }
                }
                try { [IO.File]::WriteAllText((Join-Path $cache 'failure'), $script:status.code) } catch { }
                $restartPrevious = $script:status.code -ne 'recovery'
            }
            if (!$switched -and !$journaled -and $created -and $script:status.code -ne 'recovery') {
                try { Remove-OwnBackup $backup $backupHash } catch {}
                try { Clear-UpdateStage $store $id } catch {}
            }
            throw
        }
    } finally {
        if ($gate) { $gate.Dispose() }
        $lock.Dispose()
        if ($restartPrevious) {
            $null = Start-Process -FilePath (Join-Path $env:HUD_CURRENT 'HongHUD-D4.exe') -WorkingDirectory $env:HUD_CURRENT
        }
    }
}
if ($MyInvocation.InvocationName -ne '.') {
    if ($env:HUD_MODE -eq 'repair') {
        try {
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            Add-Type -AssemblyName System.IO.Compression
            Repair-InterruptedSwitch
            exit 0
        } catch { exit 1 }
    }
    try { Run } catch { Report error 'update' }
}
