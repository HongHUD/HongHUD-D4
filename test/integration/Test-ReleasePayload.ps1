param()
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$check = "$PSScriptRoot/../../scripts/release/Test-ReleasePayload.ps1"
$sample = (Get-Content "$PSScriptRoot/../baselines/mercenary-11.json" -Raw -Encoding UTF8 | ConvertFrom-Json).plans[0].bd
function Assert-RejectedEntry($name, $bytes, $reason, [switch]$Msix, $ExpectedName = $name, $Sources, [switch]$Offline) {
    $file = Join-Path ([IO.Path]::GetTempPath()) ("payload-" + [guid]::NewGuid() + ".zip")
    try {
        $archive = [IO.Compression.ZipFile]::Open($file, 'Create')
        try {
            $stream = $archive.CreateEntry($name).Open()
            try { $stream.Write($bytes, 0, $bytes.Length) } finally { $stream.Dispose() }
        } finally { $archive.Dispose() }
        $options = @{}
        if ($Msix) { $options.Msix = $true }
        if ($Offline) { $options.Offline = $true }
        if ($null -ne $Sources) { $options.MsixSources = $Sources }
        try { & $check -Package $file @options } catch {
            if ($_.Exception.Message -ceq "$($reason): $ExpectedName") { return }
            throw
        }
        throw "Unexpectedly accepted $name"
    } finally {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    }
}
foreach ($name in 'last.json','guides/local.guide','bin/debug.pdb','session/selection.json','logs/app.log') {
    Assert-RejectedEntry $name ([byte[]](1,2)) 'Unexpected or empty release file'
}
Assert-RejectedEntry '使用说明.md' ([Text.Encoding]::UTF8.GetBytes("编号 $sample")) 'Local data in release file'
Assert-RejectedEntry 'AppxManifest.xml' ([byte[]](1,2)) 'Unexpected or empty release file'
Assert-RejectedEntry 'HongHUD-D4.exe' ([Text.Encoding]::UTF8.GetBytes("build_$sample.json")) 'Local data in release file'
Assert-RejectedEntry 'bin/HongHUD-Overlay.exe' ([Text.Encoding]::Unicode.GetBytes("C:\Users\example\project")) 'Local data in release file'
foreach ($entry in 'WebView2/session/selection.json','WebView2/msedgewebview2.exe','WebView2/preferences') {
    Assert-RejectedEntry $entry ([byte[]](1,2)) 'Unexpected offline runtime' -Offline -ExpectedName 'WebView2'
}

# Unit-test individual container entries only. No SDK, installed app or signed package.
foreach ($name in 'Start-HongHUD.bat','StoreAssets/extra.png','StoreAssets%2FSquare44.png',
    'AppxSignature.p7x','WebView2/session/selection.json','test/fixtures/guide.json','logs/desktop.log') {
    Assert-RejectedEntry $name ([byte[]](1,2)) 'Unexpected or empty release file' -Msix
}
Assert-RejectedEntry 'StoreAssets/Square44.png' ([byte[]]@()) 'Unexpected or empty release file' -Msix
Assert-RejectedEntry 'AppxManifest.xml' ([Text.Encoding]::UTF8.GetBytes("<DisplayName>$sample</DisplayName>")) 'Local data in release file' -Msix
Assert-RejectedEntry 'HongHUD-D4.exe' ([Text.Encoding]::UTF8.GetBytes("<script>const guide='$sample'</script>")) 'Local data in release file' -Msix
Assert-RejectedEntry 'bin/HongHUD-Overlay.exe' ([Text.Encoding]::Unicode.GetBytes($PSScriptRoot)) 'Local data in release file' -Msix
$manual = [Uri]::EscapeDataString('使用说明.md')
Assert-RejectedEntry $manual ([Text.Encoding]::UTF8.GetBytes("编号 $sample")) 'Local data in release file' -Msix -ExpectedName '使用说明.md'
Assert-RejectedEntry $manual ([byte[]](1,2)) 'Unexpected or empty release file'
Assert-RejectedEntry 'HongHUD-D4.exe' ([byte[]](1,2)) 'Unmapped MSIX file' -Msix -Sources @{}
Assert-RejectedEntry 'HongHUD-D4.exe' ([byte[]](1,2)) 'MSIX content mismatch' -Msix -Sources @{'HongHUD-D4.exe'=$PSCommandPath}

# Check the controlled parts together, using the exact dictionary type passed
# by the Store build. This archive is deliberately missing the entire app.
$partial = Join-Path ([IO.Path]::GetTempPath()) ("parts-" + [guid]::NewGuid() + '.zip')
try {
    $sources = [Collections.Specialized.OrderedDictionary]::new([StringComparer]::OrdinalIgnoreCase)
    $sources.Add('AppxManifest.xml', "$PSScriptRoot/../../packaging/store/AppxManifest.xml")
    $sources.Add('使用说明.md', "$PSScriptRoot/../../docs/player-guide.md")
    foreach ($logo in 'StoreLogo','Square44','Square150') {
        $sources.Add("StoreAssets/$logo.png", "$PSScriptRoot/../../brand/variants-3d-open/app-black.png")
    }
    $archive = [IO.Compression.ZipFile]::Open($partial, 'Create')
    try {
        foreach ($part in $sources.GetEnumerator()) {
            $entry = if ($part.Key -ceq '使用说明.md') { $manual } else { $part.Key }
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $part.Value, $entry)
        }
        foreach ($part in 'AppxBlockMap.xml','[Content_Types].xml') {
            $writer = [IO.StreamWriter]::new($archive.CreateEntry($part).Open())
            try { $writer.Write('<empty/>') } finally { $writer.Dispose() }
        }
    } finally { $archive.Dispose() }
    try {
        & $check -Package $partial -Msix -MsixSources $sources
        throw 'Unexpectedly accepted an incomplete MSIX payload'
    } catch {
        if (!$_.Exception.Message.StartsWith('Missing release files: ')) { throw }
        $missing = $_.Exception.Message.Substring('Missing release files: '.Length) -split ', '
        if ($missing -cnotcontains 'HongHUD-D4.exe' -or $missing -cnotcontains 'bin/HongHUD-Overlay.exe' -or
            $missing -cmatch '^(Start-HongHUD[.]bat|使用说明[.]md|Appx|StoreAssets/|\[Content_Types\])') { throw }
    }
} finally {
    if (Test-Path -LiteralPath $partial) { Remove-Item -LiteralPath $partial }
}
