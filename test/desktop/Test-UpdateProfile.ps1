# Offline, disposable user choices only. No desktop process or user profile.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -AssemblyName System.IO.Compression
. "$PSScriptRoot/../../src/desktop/src/update/transfer.ps1"
. "$PSScriptRoot/../../src/desktop/src/update/profile.ps1"

function Assert-ProfileFailure([scriptblock]$operation, [string]$reason='.') {
    try { & $operation } catch {
        if ($_.Exception.Message -notmatch $reason) { throw }
        return
    }
    throw 'Expected a profile operation to fail'
}

function New-ProfileFixture([string]$archive, $members) {
    $zip = [IO.Compression.ZipFile]::Open($archive,'Create')
    try {
        foreach ($item in $members) {
            $entry = $zip.CreateEntry($item[0])
            $stream = $entry.Open()
            try {
                $bytes = [Text.Encoding]::UTF8.GetBytes($item[1])
                $stream.Write($bytes,0,$bytes.Length)
            } finally { $stream.Dispose() }
        }
    } finally { $zip.Dispose() }
    Get-UpdateDigest -Path $archive
}

$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$work = Join-Path $tempRoot ('hud-profile-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $work
try {
    $old = "$work/old"
    $live = "$work/live"
    $archive = "$work/backup.zip"
    $settings = "$live/settings.json"
    $null = [IO.Directory]::CreateDirectory("$old/guides")
    $null = [IO.Directory]::CreateDirectory("$live/guides")
    foreach ($bad in 'guides/ff.note','guides/00.core','guides/2f.guide','guides/4A.star',
        'guides/41.v99999999999999999999','guides/41.v001','guides/41.v123456789012345678901',
        ('core-'+('a'*33)+'.json'),('guides/'+('41'*33)+'.guide'),('settings'+[char]0xad+'.json')) {
        if (Test-ProfileName $bad) { throw 'Accepted a noncanonical filename' }
    }
    for ($i=0; $i -lt 256; $i++) {
        $valid = [string][char]$i -cmatch '\A[A-Za-z0-9_-]\z'
        if ((Test-ProfileName ('guides/'+$i.ToString('x2')+'.guide')) -ne $valid) { throw 'Invalid guide ID alphabet' }
    }
    $deep = '{"nested":'+('{"n":'*38)+'[1,{"f":true},null,"a\\b",18446744073709551615]'+('}'*38)+'}'
    $before = '{"\u0071uality_sharing":{"enabled":true,"notice":"old","epoch":42},'+$deep.Substring(1)
    [IO.File]::WriteAllText("$old/settings.json",$before)
    [IO.File]::WriteAllText("$old/quality-activity.json",'old-activity')
    [IO.File]::WriteAllText("$old/quality-activity.pending",'pending')
    [IO.File]::WriteAllText("$old/last.json",'old')
    [IO.File]::WriteAllText("$old/core-A.json",'upper')
    [IO.File]::WriteAllText("$old/guides/41.guide",'guide')
    $stamp = [DateTime]::UtcNow.AddDays(-9).AddTicks(76543)
    [IO.File]::SetLastWriteTimeUtc("$old/guides/41.guide",$stamp)
    $stamp = [IO.File]::GetLastWriteTimeUtc("$old/guides/41.guide")
    $locked = [IO.File]::Open("$old/guides/41.guide",'Open','Read','None')
    try { Assert-ProfileFailure { Save-Profile $old $archive } } finally { $locked.Dispose() }
    # A readable ZIP with a truncated member must fail the readback, even
    # when the writer reported success and the outer file can be hashed.
    & {
        $normalWrite = (Get-Command Write-ProfileEntry).ScriptBlock
        function Write-ProfileEntry($zip, $name, $stream, $mtime, $hashes) {
            if ($name -cne 'last.json') { & $normalWrite $zip $name $stream $mtime $hashes; return }
            $hashes.Add($name,(Get-UpdateDigest -Stream $stream))
            $zip.CreateEntry($name).Open().Dispose()
        }
        Assert-ProfileFailure { Save-Profile $old $archive } 'Backup verification failed'
    }
    if ([IO.File]::Exists($archive) -or @(Get-ChildItem $work -Filter '*.tmp').Count) { throw 'Partial archive retained' }
    $hash = Save-Profile $old $archive
    Assert-ProfileFailure { Save-Profile $old $archive }
    if ($hash -cne (Get-UpdateDigest -Path $archive)) { throw 'Backup changed' }
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        if ($zip.GetEntry('quality-activity.json') -or $zip.GetEntry('quality-activity.pending')) {
            throw 'Local activity history leaked into a profile backup'
        }
        $reader = [IO.StreamReader]::new($zip.GetEntry('settings.json').Open())
        try { if ($reader.ReadToEnd() -cne $deep) { throw 'Truncated settings or archived grant' } }
        finally { $reader.Dispose() }
    } finally { $zip.Dispose() }

    [IO.File]::WriteAllText("$live/LAST.JSON",'not covered')
    Assert-ProfileFailure { Restore-Profile $live $archive $hash }
    if ([IO.File]::ReadAllText("$live/LAST.JSON") -cne 'not covered') { throw 'Backup skipped a replaced file' }
    [IO.File]::Move("$live/LAST.JSON","$live/foreign")
    [IO.File]::WriteAllText("$live/guides/00.note",'unrelated')
    [IO.File]::WriteAllText("$live/core-a.json",'lower')
    Restore-Profile $live $archive $hash
    $names = @(Get-ProfileNames $live)
    if ($names -cnotcontains 'core-A.json' -or $names -ccontains 'core-a.json' -or
        [IO.File]::ReadAllText("$live/core-A.json") -cne 'upper' -or
        [IO.File]::ReadAllText("$live/guides/00.note") -cne 'unrelated' -or
        [IO.File]::GetLastWriteTimeUtc("$live/guides/41.guide").Ticks -ne $stamp.Ticks -or
        [IO.File]::ReadAllText($settings) -cne $deep -or [IO.File]::Exists("$live/profile-times.v1")) {
        throw 'Lost old spelling, timestamp, unknown file or nested data'
    }

    # Only the current exact top-level decision may survive. No grant is
    # inferred from single-object arrays, malformed UTF-8 or ambiguous keys.
    $grant = '"quality_sharing":{"enabled":true,"epoch":18446744073709551614,"notice":"{\"host\":\"example.invalid\"}"}'
    [IO.File]::WriteAllText("$live/last.json",'current')
    foreach ($bad in ('[{'+$grant+'}]'),('{'+$grant.Replace('quality_sharing','QUALITY_SHARING')+'}'),
        ('{"quality_sharing":false,'+$grant+'}'),('{"\u0071uality_sharing":false,'+$grant+'}'),
        ('{"item":'+('['*80)+'1'+(']'*80)+'}'),'{','null','{"a":01}','{"a":"\ud800"}',
        '{"a":1}{"b":2}',"{'a':1}",'{"a":1,}','{"a":[1,]}','{"a":1e999}') {
        [IO.File]::WriteAllText($settings,$bad)
        Assert-ProfileFailure { Restore-Profile $live $archive $hash }
        if ([IO.File]::ReadAllText("$live/last.json") -cne 'current' -or
            [IO.File]::ReadAllText($settings) -cne $bad) { throw 'Invalid settings changed data' }
    }
    [IO.File]::WriteAllBytes($settings,[byte[]]@(123,34,255,34,58,49,125))
    Assert-ProfileFailure { Restore-Profile $live $archive $hash }
    [IO.File]::WriteAllText($settings,'{'+$grant+'}')
    Restore-Profile $live $archive $hash
    if ([IO.File]::ReadAllText($settings) -cne ($deep.Substring(0,$deep.Length-1)+','+$grant+'}')) {
        throw 'Changed the active consent or its 64-bit epoch'
    }
    $defaultOn = $grant.Replace('"enabled":true','"default_on":true')
    [IO.File]::WriteAllText($settings,'{'+$defaultOn+'}')
    Restore-Profile $live $archive $hash
    if ([IO.File]::ReadAllText($settings) -cne ($deep.Substring(0,$deep.Length-1)+','+$defaultOn+'}')) {
        throw 'Restoring settings changed the current reporting default'
    }
    $defaultArchive = "$work/default-on.zip"
    $defaultHash = Save-Profile $live $defaultArchive
    [IO.File]::WriteAllText($settings,'{"quality_sharing":{"enabled":false}}')
    Restore-Profile $live $defaultArchive $defaultHash
    if ((Read-Settings $settings).sharing -cne '"quality_sharing":{"enabled":false}') {
        throw 'Restoring a default-on profile lost the current opt-out'
    }
    $legacy = "$work/legacy.zip"
    $legacyHash = New-ProfileFixture $legacy @(,@('settings.json',('{'+$grant+'}')))
    [IO.File]::WriteAllText($settings,'{"quality_sharing":{"enabled":false}}')
    [IO.File]::WriteAllText("$live/settings.quality-off",'')
    Restore-Profile $live $legacy $legacyHash
    if ([IO.File]::ReadAllText($settings) -cne '{"quality_sharing":{"enabled":false}}' -or
        ![IO.File]::Exists("$live/settings.quality-off")) { throw 'Revived consent' }
    [IO.File]::Move($settings,"$live/previous-settings")
    Restore-Profile $live $legacy $legacyHash
    if ([IO.File]::ReadAllText($settings) -cne '{}') { throw 'Restored archived consent into an empty profile' }
    $empty = "$work/empty.zip"
    $emptyHash = New-ProfileFixture $empty @()
    [IO.File]::WriteAllText($settings,'{"quality_sharing":{"enabled":false}}')
    [IO.File]::WriteAllText("$live/last.json",'protected')
    [IO.File]::SetAttributes("$live/last.json",[IO.FileAttributes]::ReadOnly)
    try {
        Assert-ProfileFailure { Restore-Profile $live $empty $emptyHash } 'Read-only profile file'
        if ([IO.File]::ReadAllText("$live/last.json") -cne 'protected') { throw 'Removed read-only data' }
    } finally { [IO.File]::SetAttributes("$live/last.json",[IO.FileAttributes]::Normal) }
    Restore-Profile $live $empty $emptyHash
    if ([IO.File]::ReadAllText($settings) -cne '{"quality_sharing":{"enabled":false}}') { throw 'Lost refusal' }

    [IO.File]::WriteAllText("$live/last.json",'current')
    $row = "$($stamp.Ticks) last.json"
    foreach ($bad in '',"$row$([char]10)$row","$($stamp.Ticks) LAST.JSON","$($stamp.Ticks) ../outside",'0 last.json','bad last.json') {
        $zipPath = "$work/$([guid]::NewGuid().ToString('N')).zip"
        $sha = New-ProfileFixture $zipPath @(@('last.json','old'),@('profile-times.v1',$bad))
        Assert-ProfileFailure { Restore-Profile $live $zipPath $sha }
        if ([IO.File]::ReadAllText("$live/last.json") -cne 'current') { throw 'Metadata changed live data' }
    }
    $aliases = "$work/aliases.zip"
    $aliasHash = New-ProfileFixture $aliases @(@('core-A.json','one'),@('core-a.json','two'))
    Assert-ProfileFailure { Restore-Profile $live $aliases $aliasHash }

    # Interrupt a later replacement after locking the first replacement.
    # Other files must still be undone and the original bytes retained.
    $script:status = @{}
    [IO.File]::WriteAllText("$live/guides/41.guide",'new guide')
    $holder = @{}
    $check = (Get-Command Assert-LocalItem).ScriptBlock
    function Assert-LocalItem([string]$path) {
        & $check $path
        if ([IO.Path]::GetFileName($path) -ceq '41.guide' -and [IO.File]::ReadAllText("$live/last.json") -ceq 'old') {
            $holder.lock = [IO.File]::Open("$live/last.json",'Open','Read','None')
            throw 'Interrupted after changing last.json'
        }
    }
    try { Assert-ProfileFailure { Restore-Profile $live $archive $hash } 'Profile undo failed' }
    finally { if ($holder.lock) { $holder.lock.Dispose() } }
    $stages = @(Get-ChildItem -LiteralPath $work -Filter 'restore-*' -Directory)
    if ($script:status.code -ne 'recovery' -or $stages.Count -ne 1 -or
        [IO.File]::ReadAllText($settings) -cne '{"quality_sharing":{"enabled":false}}' -or
        !(@(Get-ChildItem $stages[0].FullName -Filter 'old-*' -File) |
            Where-Object { [IO.File]::ReadAllText($_.FullName) -ceq 'current' })) {
        throw 'Failed undo was not recoverable'
    }
    Write-Host 'Profile backup, consent, names, timestamps and failed undo passed'
} finally {
    $resolved = (Resolve-Path -LiteralPath $work).ProviderPath
    if ([IO.Path]::GetDirectoryName($resolved) -eq $tempRoot -and
        [IO.Path]::GetFileName($resolved) -cmatch '\Ahud-profile-[a-f0-9]{32}\z') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
