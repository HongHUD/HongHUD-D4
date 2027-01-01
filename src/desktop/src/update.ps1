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

function Get-DesktopLock {
    return [IO.File]::Open((Join-Path $env:HUD_HOME 'desktop.lock'),'OpenOrCreate','Write','None')
}

function Run {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $script:status = @{stage='check';code='version'}
    $rollback = $env:HUD_MODE -in 'rollback','restore'
    $restore = $env:HUD_MODE -eq 'restore'
    $cache = $env:HUD_CACHE
    $pin = Join-Path $cache 'pinned'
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
        $id = [guid]::NewGuid().ToString('N')
        $next = Join-Path $store $id
        $pointer = Join-Path $store 'active'
        $pending = Join-Path $store "$id.pending"
        $backup = Join-Path $backups "$id.zip"
        $approved = Join-Path $next 'approved'
        $child = $null
        $switched = $false
        $created = $false
        $restoreOnFailure = $false
        $wasPinned = [IO.File]::Exists($pin)
        $file = $null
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
                $script:status.code = 'package'
                [IO.Compression.ZipFile]::ExtractToDirectory($file,$next)
            }
            foreach ($rel in 'HongHUD-D4.exe','bin/HongHUD-Overlay.exe','WebView2Loader.dll') {
                Assert-LocalItem (Join-Path $next $rel)
                if (![IO.File]::Exists((Join-Path $next $rel))) { throw 'Incomplete package' }
            }
            foreach ($rel in 'approved','ready','recovery.json') {
                if (Test-Path -LiteralPath (Join-Path $next $rel)) { throw 'Unexpected state in package' }
            }
            $script:status.code = 'write'
            $record = [ordered]@{
                schema=1;id=$id;current=$version;previous=$previous;version=$env:HUD_VERSION
                program=(Get-ProgramDigest $env:HUD_CURRENT);installed=(Get-ProgramDigest $next)
                undo=[bool]$rollback
            }
            [IO.File]::WriteAllText($pending,$id)
            if (!$rollback -and [IO.File]::Exists($pin)) { throw 'Version pinned' }
            $script:status.code = 'restart'
            Report restart $id
            if (!$parent.WaitForExit(20000) -or ![IO.File]::Exists($approved)) { throw 'Restart cancelled' }

            # The last guide edit may have happened while the ZIP was in flight.
            # Wait for the desktop to release its profile before taking a snapshot.
            $script:status = @{stage='backup';code='backup'}
            $desktop = Get-DesktopLock
            try {
                if ((Get-CurrentId $store) -cne $previous) { throw 'Active version changed' }
                $record.data = Save-Profile $env:HUD_HOME $backup
                [IO.File]::WriteAllText((Join-Path $next 'recovery.json'), ($record | ConvertTo-Json -Compress))
                if ($restore) {
                    $script:status = @{stage='restore';code='backup'}
                    Restore-Profile $env:HUD_HOME $oldBackup $checkpoint.data
                }
                $restoreOnFailure = $true
                if ($rollback -and !$wasPinned) { [IO.File]::WriteAllText($pin,'1') }
            } finally { $desktop.Dispose() }
            $script:status = @{stage='restart';code='startup'}
            $child = Start-Process -FilePath (Join-Path $next 'HongHUD-D4.exe') -WorkingDirectory $next -PassThru
            $deadline = [DateTime]::UtcNow.AddSeconds(45)
            while (!$child.HasExited -and [DateTime]::UtcNow -lt $deadline) {
                if ([IO.File]::Exists((Join-Path $next 'ready'))) {
                    if ([IO.File]::Exists($pointer)) { [IO.File]::Replace($pending,$pointer,(Join-Path $store "$id.previous")) }
                    else { [IO.File]::Move($pending,$pointer) }
                    $switched = $true
                    if ($file) { Remove-Item -LiteralPath $file -ErrorAction SilentlyContinue }
                    try { Remove-RetiredVersion $store $backups $id $previous } catch { }
                    return
                }
                Start-Sleep -Milliseconds 200
            }
            throw 'New version failed to start'
        } catch {
            if (!$switched -and $child -and !$child.HasExited) { $child.Kill(); $child.WaitForExit() }
            if (!$switched -and $parent.HasExited -and [IO.File]::Exists($approved)) {
                if ($restoreOnFailure) {
                    $desktop = Get-DesktopLock
                    try {
                        if ($rollback -and !$wasPinned) { [IO.File]::Delete($pin) }
                        Restore-Profile $env:HUD_HOME $backup $record.data
                    } catch { $script:status.code = 'recovery' }
                    finally { $desktop.Dispose() }
                }
                try { [IO.File]::WriteAllText((Join-Path $cache 'failure'), $script:status.code) } catch { }
                if ($script:status.code -ne 'recovery') {
                    $null = Start-Process -FilePath (Join-Path $env:HUD_CURRENT 'HongHUD-D4.exe') -WorkingDirectory $env:HUD_CURRENT
                }
            }
            if (!$switched -and $created -and $script:status.code -ne 'recovery') {
                try { Clear-UpdateStage $store $id } catch {}
            }
            throw
        }
    } finally { $lock.Dispose() }
}
if ($MyInvocation.InvocationName -ne '.') {
    try { Run } catch { Report error 'update' }
}
