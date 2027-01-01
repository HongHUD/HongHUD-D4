# Only durable user choices. No WebView profile, session files, logs, F7
# reports, update files or consent from a different point in time.
function Test-ProfileName([string]$name) {
    return ($name -cin 'last.json','last-complete.json','settings.json','game-language.txt','world-boss.json','guides/order.json' -or
        $name -cmatch '\Acore-[a-zA-Z0-9_-]{1,32}\.json\z' -or
        $name -cmatch '\Aguides/(?:[a-f0-9]{2}){1,32}\.(?:guide|note|star|core|removed|v[0-9]{1,20})\z')
}

function Assert-LocalItem([string]$path) {
    if (([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw 'Linked update paths are not supported'
    }
}

function Get-ProfileNames([string]$profileRoot) {
    Assert-LocalItem $profileRoot
    foreach ($prefix in '', 'guides/') {
        $dir = [IO.Path]::Combine($profileRoot,$prefix)
        if (![IO.Directory]::Exists($dir)) { continue }
        Assert-LocalItem $dir
        foreach ($file in [IO.Directory]::EnumerateFiles($dir)) {
            $name = $prefix + [IO.Path]::GetFileName($file)
            if (Test-ProfileName $name) {
                Assert-LocalItem $file
                $name
            }
        }
    }
}

function Read-Settings([string]$path) {
    if (![IO.File]::Exists($path)) { return [pscustomobject]@{} }
    Assert-LocalItem $path
    $doc = [IO.File]::ReadAllText($path) | ConvertFrom-Json
    if ($doc -isnot [pscustomobject]) { throw 'Invalid settings document' }
    $doc
}

function Write-SettingsEntry($stream, $settings) {
    $json = ConvertTo-Json -InputObject $settings -Compress -Depth 32
    $bytes = [Text.Encoding]::UTF8.GetBytes($json)
    $stream.Write($bytes,0,$bytes.Length)
}

function Save-Profile([string]$profileRoot, [string]$archive) {
    $zip = [IO.Compression.ZipFile]::Open($archive, 'Create')
    try {
        foreach ($name in Get-ProfileNames $profileRoot) {
            $path = Join-Path $profileRoot $name
            $entry = $zip.CreateEntry($name, 'Optimal')
            $out = $entry.Open()
            try {
                if ($name -ceq 'settings.json') {
                    $settings = Read-Settings $path
                    $settings.PSObject.Properties.Remove('quality_sharing')
                    Write-SettingsEntry $out $settings
                } else {
                    $inputFile = [IO.File]::OpenRead($path)
                    try { $inputFile.CopyTo($out) } finally { $inputFile.Dispose() }
                }
            } finally { $out.Dispose() }
        }
    } finally { $zip.Dispose() }
    return (Get-UpdateDigest -Path $archive)
}

function Restore-Profile([string]$profileRoot, [string]$archive, [string]$expected) {
    # Validate and extract into a private staging area before changing any file.
    Assert-LocalItem $archive
    $source = [IO.File]::OpenRead($archive)
    $stage = Join-Path ([IO.Path]::GetDirectoryName($archive)) ('restore-' + [guid]::NewGuid().ToString('N'))
    $files = @{}
    $prior = @{}
    $changed = [Collections.Generic.List[string]]::new()
    $committed = $false
    try {
        if ((Get-UpdateDigest -Stream $source) -cne $expected) { throw 'Invalid backup checksum' }
        $source.Position = 0
        $null = [IO.Directory]::CreateDirectory($stage)
        $zip = [IO.Compression.ZipArchive]::new($source,'Read',$true)
        try {
            foreach ($entry in $zip.Entries) {
                $name = $entry.FullName
                if (!(Test-ProfileName $name) -or $files.ContainsKey($name)) { throw 'Invalid backup entry' }
                $files[$name] = Join-Path $stage ('new-' + $files.Count)
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$files[$name])
            }
        } finally { $zip.Dispose() }

        $existing = @(Get-ProfileNames $profileRoot)
        # Even if the older snapshot has no settings file, preserve today's
        # privacy decision and the independent settings.quality-off stop file.
        $current = Read-Settings (Join-Path $profileRoot 'settings.json')
        if ($files.ContainsKey('settings.json') -or $null -ne $current.quality_sharing) {
            $settings = [pscustomobject]@{}
            if ($files.ContainsKey('settings.json')) { $settings = Read-Settings $files['settings.json'] }
            else { $files['settings.json'] = Join-Path $stage 'new-settings' }
            $settings.PSObject.Properties.Remove('quality_sharing')
            if ($null -ne $current.quality_sharing) {
                $settings | Add-Member -NotePropertyName quality_sharing -NotePropertyValue $current.quality_sharing
            }
            $out = [IO.File]::Create($files['settings.json'])
            try { Write-SettingsEntry $out $settings } finally { $out.Dispose() }
        }

        # Never replace a whole directory. Files outside the allowlist stay put.
        $null = [IO.Directory]::CreateDirectory((Join-Path $profileRoot 'guides'))
        Assert-LocalItem (Join-Path $profileRoot 'guides')
        foreach ($name in @($existing + @($files.Keys) | Select-Object -Unique)) {
            $dest = Join-Path $profileRoot $name
            $old = Join-Path $stage ('old-' + $changed.Count)
            if ([IO.File]::Exists($dest)) {
                Assert-LocalItem $dest
                if ($files.ContainsKey($name)) { [IO.File]::Replace($files[$name],$dest,$old) }
                else { [IO.File]::Move($dest,$old) }
                $prior[$name] = $old
            } else {
                [IO.File]::Move($files[$name],$dest)
            }
            $changed.Add($name)
        }
        $committed = $true
    } catch {
        # On a failed replacement put back the original bytes in reverse order.
        $changed.Reverse()
        foreach ($name in $changed) {
            $dest = Join-Path $profileRoot $name
            if (!$prior.ContainsKey($name)) { [IO.File]::Delete($dest) }
            elseif ([IO.File]::Exists($dest)) { [IO.File]::Replace($prior[$name],$dest,(Join-Path $stage ('undo-' + $changed.IndexOf($name)))) }
            else { [IO.File]::Move($prior[$name],$dest) }
        }
        $committed = $true
        throw
    } finally {
        $source.Dispose()
        if ($committed -and [IO.Directory]::Exists($stage)) {
            # Only temporary single-level files created by this operation.
            foreach ($file in [IO.Directory]::EnumerateFiles($stage)) {
                if ([IO.Path]::GetFileName($file) -cmatch '\A(?:new|old|undo)-(?:[0-9]+|settings)\z') {
                    Remove-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue
                }
            }
            try { [IO.Directory]::Delete($stage) } catch {}
        }
    }
}
