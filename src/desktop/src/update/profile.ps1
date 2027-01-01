# Durable user data only. No WebView, runtime sessions, diagnostics or consent.
function Test-ProfileName([string]$name) {
    if ($name -cmatch '\A(?:last(?:-complete)?\.json|settings\.json|game-language\.txt|world-boss\.json|guides/order\.json|core-[a-zA-Z0-9_-]{1,32}\.json)\z') {
        return $true
    }
    # shelf.rs encodes the 1..32 ASCII bytes of [A-Za-z0-9_-] as lower-case hex.
    if ($name -cnotmatch '\Aguides/(?:2d|3[0-9]|[46][1-9a-f]|5[0-9af]|7[0-9a]){1,32}\.(?:guide|note|star|core|removed|v(0|[1-9][0-9]{0,19}))\z') {
        return $false
    }
    [uint64]$stamp = 0
    return (!$Matches[1] -or [uint64]::TryParse($Matches[1],[ref]$stamp))
}

function Assert-LocalItem([string]$path) {
    if (([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw 'Linked update paths are not supported'
    }
}

function Get-ProfileNames([string]$profileRoot, [switch]$Writable) {
    Assert-LocalItem $profileRoot
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($prefix in '', 'guides/') {
        $dir = [IO.Path]::Combine($profileRoot,$prefix)
        if ($prefix -and ![IO.Directory]::Exists($dir)) { continue }
        Assert-LocalItem $dir
        foreach ($file in [IO.Directory]::EnumerateFileSystemEntries($dir)) {
            $name = $prefix + [IO.Path]::GetFileName($file)
            if ([StringComparer]::OrdinalIgnoreCase.Equals($name,'guides')) {
                if ($name -cne 'guides' -or ![IO.Directory]::Exists($file)) { throw 'Invalid guide directory' }
                Assert-LocalItem $file
            } elseif (Test-ProfileName $name) {
                Assert-LocalItem $file
                if (![IO.File]::Exists($file) -or !$seen.Add($name)) { throw 'Ambiguous profile file' }
                # Move can silently remove a read-only file even when Replace fails.
                if ($Writable -and ([IO.File]::GetAttributes($file) -band [IO.FileAttributes]::ReadOnly)) {
                    throw 'Read-only profile file'
                }
                $name
            } elseif (Test-ProfileName $name.ToLowerInvariant()) {
                # Windows may open this spelling for a canonical requested path.
                # Never replace a file which was omitted from the safety copy.
                throw 'Non-canonical profile file'
            }
        }
    }
}

# PS 5.1 ConvertFrom-Json unwraps singleton arrays, folds key case, accepts
# invalid JSON and ConvertTo-Json truncates nested values. Validate each JSON
# value and retain the original top-level member text, including u64 epochs.
function Read-SettingValue($state, [int]$depth) {
    $tokens = $state.tokens
    if ($depth -gt 64 -or $state.at -ge $tokens.Count) { throw 'Invalid settings depth or value' }
    $token = $tokens[$state.at].Groups[1].Value
    $state.at++
    if ($token -ceq '{') {
        $close = '}'
        $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    } elseif ($token -ceq '[') {
        $close = ']'
    } else {
        if ($token -cin '}',']',':',',') { throw 'Invalid settings value' }
        if ($token -cmatch '\A[-0-9]' -and [double]::IsInfinity([double]::Parse($token,[Globalization.CultureInfo]::InvariantCulture))) {
            throw 'Settings number out of range'
        }
        return
    }
    if ($state.at -ge $tokens.Count) { throw 'Incomplete settings' }
    if ($tokens[$state.at].Groups[1].Value -ceq $close) { $state.at++; return }
    while ($true) {
        $start = $tokens[$state.at].Index
        if ($token -ceq '{') {
            $quoted = $tokens[$state.at].Groups[1].Value
            if (!$quoted.StartsWith('"')) { throw 'Invalid settings key' }
            # Only decode a single, lexically checked JSON string, never its value.
            $key = if ($quoted.Contains('\')) { ConvertFrom-Json -InputObject $quoted }
                   else { $quoted.Substring(1,$quoted.Length-2) }
            if ($key -isnot [string] -or !$seen.Add($key)) { throw 'Duplicate or invalid settings key' }
            $state.at++
            if ($state.at -ge $tokens.Count -or $tokens[$state.at].Groups[1].Value -cne ':') { throw 'Missing colon' }
            $state.at++
        }
        Read-SettingValue $state ($depth + 1)
        if ($state.at -ge $tokens.Count) { throw 'Incomplete settings' }
        $next = $tokens[$state.at]
        if (!$depth) {
            $part = $state.text.Substring($start,$next.Index-$start)
            if ([StringComparer]::Ordinal.Equals($key,'quality_sharing')) { $state.sharing = $part }
            elseif ([StringComparer]::OrdinalIgnoreCase.Equals($key,'quality_sharing')) { throw 'Ambiguous consent key' }
            else { $state.keep.Add($part) }
        }
        $state.at++
        if ($next.Groups[1].Value -ceq $close) { return }
        if ($next.Groups[1].Value -cne ',' -or $state.at -ge $tokens.Count) { throw 'Missing separator' }
    }
}

function Read-Settings([string]$path) {
    $state = @{ at=0; keep=[Collections.Generic.List[string]]::new(); sharing=$null }
    if (!$path) { return $state }
    Assert-LocalItem $path
    $state.text = [Text.UTF8Encoding]::new($false,$true).GetString([IO.File]::ReadAllBytes($path))
    # A Unicode escape must be a scalar or a complete high/low surrogate pair.
    $escape = '\\(?:["\\/bfnrt]|u(?:(?![dD][89A-Fa-f])[A-Fa-f0-9]{4}|[dD][89aAbB][a-fA-F0-9]{2}\\u[dD][c-fC-F][a-fA-F0-9]{2}))'
    $quoted = '"(?>[^"\\\x00-\x1f]+|' + $escape + ')*"'
    $number = '-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?'
    $pattern = '\G[ \r\n\t]*(' + $quoted + '|' + $number + '|true|false|null|[][{}:,])[ \r\n\t]*'
    $state.tokens = [regex]::Matches($state.text, $pattern)
    $last = $state.tokens.Count - 1
    if ($last -lt 0 -or $state.tokens[0].Groups[1].Value -cne '{' -or
        $state.tokens[$last].Index + $state.tokens[$last].Length -ne $state.text.Length) {
        throw 'Invalid settings document'
    }
    Read-SettingValue $state 0
    if ($state.at -ne $state.tokens.Count) { throw 'Unexpected settings content' }
    return $state
}

function Get-SettingsBytes($settings, $sharing=$null) {
    if ($sharing) { $settings.keep.Add($sharing) }
    return ,([Text.Encoding]::UTF8.GetBytes('{' + ($settings.keep -join ',') + '}'))
}

function Open-ProfileInput([string]$profileRoot, [string]$name) {
    $path = Join-Path $profileRoot $name
    if ($name -ceq 'settings.json') {
        return [IO.MemoryStream]::new((Get-SettingsBytes (Read-Settings $path)))
    }
    return [IO.File]::OpenRead($path)
}

function Write-ProfileEntry($zip, [string]$name, $stream, [datetime]$mtime, $hashes) {
    $hashes.Add($name,(Get-UpdateDigest -Stream $stream))
    $stream.Position = 0
    $entry = $zip.CreateEntry($name, 'Optimal')
    $local = $mtime.ToLocalTime()
    if ($local.Year -ge 1980 -and $local.Year -le 2107) { $entry.LastWriteTime = [DateTimeOffset]$local }
    $out = $entry.Open()
    try { $stream.CopyTo($out) } finally { $out.Dispose() }
}

function Save-Profile([string]$profileRoot, [string]$archive) {
    # Create and verify the entire archive under a unique sibling name. Never
    # truncate an existing backup, even after a failed write or rename.
    $parent = [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($archive))
    Assert-LocalItem $parent
    $temp = Join-Path $parent ('profile-' + [guid]::NewGuid().ToString('N') + '.tmp')
    $hashes = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
    $times = [Collections.Generic.List[string]]::new()
    $file = [IO.File]::Open($temp,'CreateNew','ReadWrite','None')
    try {
        try {
            $zip = [IO.Compression.ZipArchive]::new($file,'Create',$true)
            try {
                foreach ($name in Get-ProfileNames $profileRoot) {
                    $path = Join-Path $profileRoot $name
                    $mtime = [IO.File]::GetLastWriteTimeUtc($path)
                    $times.Add("$($mtime.Ticks) $name")
                    $stream = Open-ProfileInput $profileRoot $name
                    try { Write-ProfileEntry $zip $name $stream $mtime $hashes }
                    finally { $stream.Dispose() }
                }
                # DOS timestamps round to two seconds. A legacy shelf without
                # order.json sorts by file modification time, down to milliseconds.
                $stream = [IO.MemoryStream]::new([Text.Encoding]::ASCII.GetBytes(($times -join [char]10)))
                try { Write-ProfileEntry $zip 'profile-times.v1' $stream ([DateTime]::UtcNow) $hashes }
                finally { $stream.Dispose() }
            } finally { $zip.Dispose() }
            $file.Flush($true)
            $file.Position = 0
            $zip = [IO.Compression.ZipArchive]::new($file,'Read',$true)
            try {
                foreach ($entry in $zip.Entries) {
                    $stream = $entry.Open()
                    try {
                        if ($hashes[$entry.FullName] -cne (Get-UpdateDigest -Stream $stream)) {
                            throw 'Backup verification failed'
                        }
                        $null = $hashes.Remove($entry.FullName)
                    } finally { $stream.Dispose() }
                }
                if ($hashes.Count) { throw 'Incomplete backup' }
            } finally { $zip.Dispose() }
            $file.Position = 0
            $digest = Get-UpdateDigest -Stream $file
        } finally { $file.Dispose() }
        [IO.File]::Move($temp,$archive)
        $temp = $null
        return $digest
    } finally {
        if ($temp) { [IO.File]::Delete($temp) }
    }
}

function Read-ProfileTimes($entry, $files) {
    # This internal record is never extracted. Every listed path must be one
    # actual archive member with exactly the same spelling, once and only once.
    $times = [Collections.Generic.Dictionary[string,datetime]]::new([StringComparer]::Ordinal)
    if ($entry.Length -gt 128L * $files.Count) { throw 'Invalid backup timestamps' }
    $reader = [IO.StreamReader]::new($entry.Open(),[Text.UTF8Encoding]::new($false,$true),$false)
    try {
        while ($null -ne ($line = $reader.ReadLine())) {
            if ($line -cnotmatch '\A([0-9]{1,19}) (.+)\z' -or !$files.ContainsKey($Matches[2])) {
                throw 'Invalid backup timestamp'
            }
            $time = [DateTime]::new([long]$Matches[1],[DateTimeKind]::Utc)
            $null = $time.ToFileTimeUtc()
            $times.Add($Matches[2],$time)
        }
    } finally { $reader.Dispose() }
    if ($times.Count -ne $files.Count) { throw 'Missing backup timestamps' }
    return $times
}

# Check the actual members, not just length, dates or the outer ZIP digest.
# Repeated repair attempts may encounter edits made with preserved timestamps.
function Test-ProfileCopy($profileRoot, $archive, $expected) {
    Assert-LocalItem $archive
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $metadata = $zip.GetEntry('profile-times.v1')
        if (!$metadata -or $zip.Entries.Count -ne ($expected.Count + 1)) { return $false }
        $times = Read-ProfileTimes $metadata $expected
        foreach ($name in $expected.Keys) {
            if ($times[$name] -ne $expected[$name]) { return $false }
            $entry = $zip.GetEntry($name)
            if (!$entry) { return $false }
            $live = Open-ProfileInput $profileRoot $name
            try {
                if ($entry.Length -ne $live.Length) { return $false }
                $stored = $entry.Open()
                try {
                    if ((Get-UpdateDigest -Stream $live) -cne (Get-UpdateDigest -Stream $stored)) { return $false }
                } finally { $stored.Dispose() }
            } finally { $live.Dispose() }
        }
        return $true
    } finally { $zip.Dispose() }
}

function Restore-Profile([string]$profileRoot, [string]$archive, [string]$expected) {
    Assert-LocalItem $archive
    $parent = [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($archive))
    Assert-LocalItem $parent
    $stage = Join-Path $parent ('restore-' + [guid]::NewGuid().ToString('N'))
    $files = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
    $aliases = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $changed = [Collections.Generic.List[object]]::new()
    $removeStage = $false
    $createdGuides = $false
    $source = [IO.File]::OpenRead($archive)
    try {
        if (![StringComparer]::Ordinal.Equals((Get-UpdateDigest -Stream $source),$expected)) { throw 'Invalid backup checksum' }
        $source.Position = 0
        if ([IO.Directory]::Exists($stage)) { throw 'Existing staging folder' }
        $null = [IO.Directory]::CreateDirectory($stage)
        Assert-LocalItem $stage
        $removeStage = $true
        $zip = [IO.Compression.ZipArchive]::new($source,'Read',$true)
        $metadata = $null
        $times = [Collections.Generic.Dictionary[string,datetime]]::new([StringComparer]::Ordinal)
        try {
            foreach ($entry in $zip.Entries) {
                $name = $entry.FullName
                if (!$aliases.Add($name)) { throw 'Duplicate backup entry' }
                if ([StringComparer]::Ordinal.Equals($name,'profile-times.v1')) { $metadata = $entry; continue }
                if (!(Test-ProfileName $name)) { throw 'Invalid backup entry' }
                $path = Join-Path $stage ('new-' + $files.Count)
                $files.Add($name,$path)
                $times.Add($name,$entry.LastWriteTime.UtcDateTime)
                # Flush the original writer. Immediately reopening every file
                # exclusively can race an indexing or antivirus reader.
                $out = [IO.File]::Open($path,'CreateNew','Write','None')
                try {
                    $stream = $entry.Open()
                    try { $stream.CopyTo($out) } finally { $stream.Dispose() }
                    if ($out.Length -ne $entry.Length) { throw 'Truncated backup entry' }
                    $out.Flush($true)
                } finally { $out.Dispose() }
            }
            if ($metadata) { $times = Read-ProfileTimes $metadata $files }
        } finally { $zip.Dispose() }

        $existing = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::OrdinalIgnoreCase)
        $plan = [Collections.Generic.List[string]]::new()
        foreach ($name in Get-ProfileNames $profileRoot -Writable) {
            $existing.Add($name,$name)
            $plan.Add($name)
        }
        # Never copy a grant from the archive, even if it is an older format.
        # If settings disappeared during a crash, there is no current grant.
        $sharing = $null
        if ($existing.ContainsKey('settings.json')) {
            $sharing = (Read-Settings (Join-Path $profileRoot 'settings.json')).sharing
        }
        if ($files.ContainsKey('settings.json') -or $sharing) {
            $settings = Read-Settings $files['settings.json']
            if (!$files.ContainsKey('settings.json')) {
                $files.Add('settings.json',(Join-Path $stage 'new-settings'))
                $times.Add('settings.json',[IO.File]::GetLastWriteTimeUtc((Join-Path $profileRoot 'settings.json')))
            }
            $bytes = Get-SettingsBytes $settings $sharing
            $out = [IO.File]::Open($files['settings.json'],'Create','Write','Read')
            try { $out.Write($bytes,0,$bytes.Length); $out.Flush($true) } finally { $out.Dispose() }
        }

        # Old core-A.json and core-a.json can refer to different guides. Retire
        # the current spelling before adding the requested spelling, never alias
        # an existing file that was not included in the safety copy.
        foreach ($name in $files.Keys) {
            $dest = Join-Path $profileRoot $name
            if ([IO.Directory]::Exists($dest) -or ([IO.File]::Exists($dest) -and !$existing.ContainsKey($name))) {
                throw 'Unexpected profile destination'
            }
            [IO.File]::SetLastWriteTimeUtc($files[$name],$times[$name])
            if (![StringComparer]::Ordinal.Equals($existing[$name],$name)) { $plan.Add($name) }
        }
        $guides = Join-Path $profileRoot 'guides'
        if ($plan -cmatch '\Aguides/') {
            if (![IO.Directory]::Exists($guides)) {
                $null = [IO.Directory]::CreateDirectory($guides)
                $createdGuides = $true
            }
            Assert-LocalItem $guides
        }
        foreach ($name in $plan) {
            $dest = Join-Path $profileRoot $name
            $old = $null
            if ([StringComparer]::Ordinal.Equals($existing[$name],$name)) {
                Assert-LocalItem $dest
                $old = Join-Path $stage ('old-' + $changed.Count)
                try {
                    Invoke-FileChange {
                        if ($files.ContainsKey($name)) { [IO.File]::Replace($files[$name],$dest,$old) }
                        else { [IO.File]::Move($dest,$old) }
                    } $old
                } catch {
                    if ([IO.File]::Exists($old)) { $changed.Add(@{path=$dest; old=$old}) }
                    throw
                }
            } else {
                Invoke-FileChange { [IO.File]::Move($files[$name],$dest) } $dest
            }
            $changed.Add(@{path=$dest; old=$old})
        }
    } catch {
        # Always attempt every undo in reverse order. An incomplete undo must
        # stop automatic relaunch and keep its staging area for recovery.
        $undoFailed = $false
        for ($i=$changed.Count-1; $i -ge 0; $i--) {
            $item = $changed[$i]
            try {
                Assert-LocalItem ([IO.Path]::GetDirectoryName($item.path))
                if (!$item.old) { Invoke-FileChange { [IO.File]::Delete($item.path) } }
                elseif ([IO.File]::Exists($item.path)) {
                    Assert-LocalItem $item.path
                    $undo = Join-Path $stage "undo-$i"
                    Invoke-FileChange { [IO.File]::Replace($item.old,$item.path,$undo) } $undo
                } else { Invoke-FileChange { [IO.File]::Move($item.old,$item.path) } $item.path }
            } catch { $undoFailed = $true }
        }
        if ($createdGuides -and !$undoFailed) {
            try { Assert-LocalItem $guides; [IO.Directory]::Delete($guides) }
            catch { $undoFailed = $true }
        }
        if ($undoFailed) {
            $removeStage = $false
            if (!$script:status) { $script:status = @{} }
            $script:status.code = 'recovery'
            throw 'Profile undo failed'
        }
        throw
    } finally {
        # Cleanup is independent of the restore result. Even enumerating a
        # staging folder may fail after all data has already been replaced.
        try { $source.Dispose() } catch {}
        try {
            if ($removeStage -and [IO.Directory]::Exists($stage)) {
                Assert-LocalItem $stage
                foreach ($file in [IO.Directory]::EnumerateFiles($stage)) {
                    if ([IO.Path]::GetFileName($file) -cmatch '\A(?:new|old|undo)-(?:[0-9]+|settings)\z') {
                        Assert-LocalItem $file
                        [IO.File]::Delete($file)
                    }
                }
                [IO.Directory]::Delete($stage)
            }
        } catch {}
    }
}
