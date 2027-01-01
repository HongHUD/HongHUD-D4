# Durable checkpoints belong to one verified activation. Program files remain
# in the original folder; only rollback needs to stage a fresh managed copy.
function Get-ProgramFiles($dir) {
    Assert-LocalItem $dir
    $manual = -join ([char[]]@(0x4f7f,0x7528,0x8bf4,0x660e)) + '.md'
    foreach ($name in 'HongHUD-D4.exe','WebView2Loader.dll','Start-HongHUD.bat','LICENSE','NOTICE.md',$manual) {
        if ([IO.File]::Exists((Join-Path $dir $name))) { $name }
    }
    foreach ($part in 'bin','licenses','data','data/assets','data/assets/ocr','data/hellwyrm','brand') {
        $path = Join-Path $dir $part
        if (![IO.Directory]::Exists($path)) { continue }
        Assert-LocalItem $path
        foreach ($file in [IO.Directory]::EnumerateFiles($path)) {
            $name = "$part/" + [IO.Path]::GetFileName($file)
            if ($name -cmatch '[^\x20-\x7E]') { continue }
            if ($name -cin 'bin/HongHUD-Overlay.exe','bin/onnxruntime.dll','bin/onnxruntime_providers_shared.dll',
                'bin/msvcp140.dll','bin/msvcp140_1.dll','bin/vcruntime140.dll','bin/vcruntime140_1.dll',
                'licenses/onnxruntime-LICENSE','licenses/onnxruntime-ThirdPartyNotices.txt',
                'data/assets/ocr/tiny_dict.txt','data/assets/ocr/tiny_det.onnx','data/assets/ocr/tiny_rec.onnx',
                'data/assets/ocr/LICENSE-APACHE','data/hellwyrm/zones.json','data/hellwyrm/terrain.bin',
                'data/hellwyrm/terrain-2.idx','data/hellwyrm/terrain-3.idx','brand/honghud-preview.png' -or
                $name -cmatch '\Adata/assets/(?:[1-9][0-9]{0,9}|hub_(?:basic|core|defensive|brawling|weapon_mastery|ultimate))\.webp\z') {
                $name
            }
        }
    }
}

function Get-ProgramDigest($dir, $copyTo=$null) {
    $rows = [Collections.Generic.List[string]]::new()
    foreach ($name in Get-ProgramFiles $dir) {
        $file = Join-Path $dir $name
        Assert-LocalItem $file
        if ($copyTo) {
            $dest = Join-Path $copyTo $name
            $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
            [IO.File]::Copy($file,$dest)
            $file = $dest
        }
        $rows.Add((Get-UpdateDigest -Path $file) + '  ' + $name)
    }
    $rows.Sort([StringComparer]::Ordinal)
    $stream = [IO.MemoryStream]::new([Text.Encoding]::UTF8.GetBytes(($rows -join [char]10)))
    try { return (Get-UpdateDigest -Stream $stream) }
    finally { $stream.Dispose() }
}

function Get-CurrentId($store) {
    $current = [IO.Path]::GetFullPath($env:HUD_CURRENT)
    $pointer = Join-Path $store 'active'
    if ([IO.File]::Exists($pointer)) {
        Assert-LocalItem $pointer
        $id = [IO.File]::ReadAllText($pointer).Trim()
        if ($id -cnotmatch '\A[a-f0-9]{32}\z' -or $current -ne [IO.Path]::GetFullPath((Join-Path $store $id))) {
            throw 'Not the active version'
        }
        return $id
    }
    if ($current -ne [IO.Path]::GetFullPath($env:HUD_ROOT)) { throw 'No active version' }
    return 'base'
}

function Get-Recovery($store, $currentId) {
    if ($currentId -eq 'base') { throw 'No recovery checkpoint' }
    $path = Join-Path $env:HUD_CURRENT 'recovery.json'
    Assert-LocalItem $path
    $record = [IO.File]::ReadAllText($path) | ConvertFrom-Json
    if ($record.schema -ne 1 -or $record.id -cne $currentId -or $record.current -cne $env:HUD_VERSION -or
        $record.previous -cnotmatch '\A(base|[a-f0-9]{32})\z' -or $record.previous -ceq $currentId -or
        $record.program -cnotmatch '\A[A-F0-9]{64}\z' -or $record.data -cnotmatch '\A[A-F0-9]{64}\z') {
        throw 'Invalid recovery checkpoint'
    }
    if ($record.installed -cnotmatch '\A[A-F0-9]{64}\z') { throw 'Invalid installed program record' }
    $null = StableVersion $record.version
    $record
}

# Every successful switch leaves the version we just left and a fresh backup.
# Retire only a verified older managed version, never the base
# installation, user additions, unowned folders or an altered backup.
function Remove-RetiredVersion($store, $backups, $activeId, $previousId) {
    if ($previousId -eq 'base' -or [IO.File]::ReadAllText((Join-Path $store 'active')) -cne $activeId) { return }
    $checkpoint = Get-Recovery $store $previousId
    # A fresh archive now covers the whole pre-switch profile. Retire just
    # the previous verified ZIP even when its program is the base install.
    $archive = Join-Path $backups "$previousId.zip"
    Remove-OwnBackup $archive $checkpoint.data
    $old = $checkpoint.previous
    if ($old -eq 'base' -or $old -eq $activeId -or $old -eq $previousId) { return }
    $retired = Join-Path $store $old
    $parent = (Resolve-Path -LiteralPath $store).ProviderPath
    $folder = (Resolve-Path -LiteralPath $retired).ProviderPath
    if ([IO.Path]::GetDirectoryName($folder) -ne $parent -or [IO.Path]::GetFileName($folder) -cne $old) { return }
    Assert-LocalItem $folder
    $record = Join-Path $folder 'recovery.json'
    if (![IO.File]::Exists($record)) { return }
    Assert-LocalItem $record
    $original = [IO.File]::ReadAllText($record) | ConvertFrom-Json
    if ($original.id -cne $old -or $original.installed -cne $checkpoint.program) { return }
    if ((Get-ProgramDigest $folder) -cne $checkpoint.program) { return }
    Clear-UpdateStage $store $old
}

# Also used when staging fails, before "active" has moved. Never recursively
# delete an installation directory or follow a link out of the managed store.
function Clear-UpdateStage($store, $id) {
    if ($id -cnotmatch '\A[a-f0-9]{32}\z') { return }
    Assert-LocalItem $store
    $pointer = Join-Path $store 'active'
    if ([IO.File]::Exists($pointer) -and [IO.File]::ReadAllText($pointer).Trim() -eq $id) { return }
    $folder = (Resolve-Path -LiteralPath (Join-Path $store $id)).ProviderPath
    if ([IO.Path]::GetDirectoryName($folder) -ne (Resolve-Path -LiteralPath $store).ProviderPath -or
        [IO.Path]::GetFileName($folder) -cne $id) { return }
    Assert-LocalItem $folder
    $files = @(Get-ProgramFiles $folder) + @('ready','approved','cancelled','recovery.json')
    foreach ($name in $files) {
        $file = Join-Path $folder $name
        if ([IO.File]::Exists($file)) { Assert-LocalItem $file }
    }
    foreach ($name in $files) { [IO.File]::Delete((Join-Path $folder $name)) }
    foreach ($dir in 'data/assets/ocr','data/assets','data/hellwyrm','data','bin','licenses','brand','.') {
        try { [IO.Directory]::Delete((Join-Path $folder $dir)) } catch {}
    }
    $temp = Join-Path $store "$id.pending"
    if ([IO.File]::Exists($temp) -and [IO.File]::ReadAllText($temp) -ceq $id) { [IO.File]::Delete($temp) }
}
