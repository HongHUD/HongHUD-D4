#requires -Version 7.0
# Read-only comparison of a pair of ZIPs from the same isolated release build.
param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$LightStage,
    [Parameter(Mandatory)][string]$Cache,
    [Parameter(Mandatory)][string]$Runtime
)
$ErrorActionPreference = 'Stop'
$Source = (Resolve-Path -LiteralPath $Source).Path
$Cache = (Resolve-Path -LiteralPath $Cache).Path
$Runtime = (Resolve-Path -LiteralPath $Runtime).Path
$LightStage = (Resolve-Path -LiteralPath $LightStage).Path

function Get-PackageMap([string]$suffix) {
    $name = "HongHUD-D4-$Version-windows-x64$suffix.zip"
    $zip = Join-Path $Source "dist/$name"
    $hash = (Get-FileHash -LiteralPath $zip).Hash
    if ((Get-Content -LiteralPath "$zip.sha256" -Raw).TrimEnd() -cne "$hash  $name") {
        throw "Incorrect checksum file for $name"
    }
    & "$Source/scripts/release/Test-ReleasePayload.ps1" -Package $zip -Offline:($suffix -eq '-offline')
    & "$Source/scripts/build/Test-HellwyrmPayload.ps1" -Stage $LightStage -Package $zip
    $files = [Collections.Generic.Dictionary[string,object]]::new([StringComparer]::Ordinal)
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        foreach ($entry in $archive.Entries) {
            $path = $entry.FullName.Replace('\','/')
            if (!$seen.Add($path)) { throw "Duplicate ZIP entry: $path" }
            $stream = $entry.Open()
            try {
                $files.Add($path, @{
                    Hash = (Get-FileHash -InputStream $stream).Hash
                    Size = $entry.Length
                    Crc = $entry.Crc32
                })
            }
            finally { $stream.Dispose() }
        }
    } finally { $archive.Dispose() }
    Write-Host "$name  $hash  $($files.Count) files"
    return $files
}

function Test-Entry($entry, $file) {
    if (!$entry -or $entry.Size -ne $file.Length -or
        $entry.Hash -cne (Get-FileHash -LiteralPath $file.FullName).Hash) {
        throw "ZIP content mismatch: $($file.Name)"
    }
    $checks.Add(@{ path = $file.FullName; crc = $entry.Crc })
}

$checks = [Collections.Generic.List[object]]::new()
$light = Get-PackageMap ''
$offline = Get-PackageMap '-offline'
foreach ($path in $light.Keys) {
    $row = $light[$path]
    $other = $offline[$path]
    if (!$other -or $other.Hash -cne $row.Hash -or $other.Size -ne $row.Size -or $other.Crc -ne $row.Crc) {
        throw "Mismatch between ZIPs: $path"
    }
    Test-Entry $row (Get-Item -LiteralPath "$LightStage/$path")
    $null = $offline.Remove($path)
    $inputPath = switch -Regex ($path) {
        '^Start-HongHUD\.bat$' { 'packaging/windows/Start-HongHUD.bat' }
        '^使用说明\.md$' { 'docs/player-guide.md' }
        '^HongHUD-D4\.exe$' { 'src/desktop/target/release/HongHUD-D4.exe' }
        '^bin/HongHUD-Overlay\.exe$' { 'src/overlay/target/release/HongHUD-Overlay.exe' }
        '^(data/assets/|data/hellwyrm/.*\.(bin|json)$|brand/|LICENSE$|NOTICE\.md$)' { $path }
    }
    if ($inputPath -and (Get-FileHash -LiteralPath "$Source/$inputPath").Hash -cne $row.Hash) {
        throw "Source file mismatch: $path"
    }
}

# Compare with an independent extraction of the pinned CAB, not the bundled tree.
if (!(Test-Path -LiteralPath "$Runtime/msedgewebview2.exe" -PathType Leaf)) { throw 'Missing fixed runtime' }
foreach ($file in Get-ChildItem -LiteralPath $Runtime -File -Force -Recurse) {
    $path = 'WebView2/' + [IO.Path]::GetRelativePath($Runtime,$file.FullName).Replace('\','/')
    Test-Entry $offline[$path] $file
    $null = $offline.Remove($path)
}
if ($offline.Count) { throw "Unexpected offline files: $($offline.Keys -join ', ')" }

# Equal content hashes do not prove the CRC field will be accepted during extraction.
$verifyCrc = @'
import { readFileSync, createReadStream } from 'node:fs';
import { basename } from 'node:path';
import { crc32 } from 'node:zlib';
for (const { path, crc } of JSON.parse(readFileSync(0, 'utf8'))) {
    let actual = 0;
    for await (const chunk of createReadStream(path)) actual = crc32(chunk, actual);
    if (actual !== crc) throw Error('Invalid CRC: ' + basename(path));
}
'@
$checks | ConvertTo-Json -AsArray -Compress | node --input-type=module -e $verifyCrc
if ($LASTEXITCODE) { throw 'ZIP CRC verification failed' }

# Check dependencies against the pinned build inputs, even when both stages agree.
$ort = "$Cache/ort-1.32.0.nupkg"
if ((Get-FileHash -LiteralPath $ort).Hash -cne 'A9150BC2992CBBB6722070DA9910E1FFA989A8BFC67BDD5BB8E745CA755641DB' -or
    (Get-FileHash -LiteralPath "$Cache/webview-fixed.cab").Hash -cne '46F5D06FA2D0709513F0E92DF5ECE1D95ACD22B2748BB17385BD35E8B0514567') {
    throw 'Expected the Phase 8 NuGet and CAB archives'
}
$pkg = [IO.Compression.ZipFile]::OpenRead($ort)
try {
    foreach ($name in 'onnxruntime.dll','onnxruntime_providers_shared.dll','LICENSE','ThirdPartyNotices.txt') {
        if ($name.EndsWith('.dll')) {
            $inputName = "runtimes/win-x64/native/$name"
            $path = "bin/$name"
        } else {
            $inputName = $name
            $path = "licenses/onnxruntime-$name"
        }
        $stream = $pkg.GetEntry($inputName).Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -cne $light[$path].Hash) { throw "NuGet mismatch: $path" }
        } finally { $stream.Dispose() }
    }
} finally { $pkg.Dispose() }

$target = ((rustc -vV) | Select-String '^host: ').Line.Substring(6)
$meta = cargo metadata --offline --locked --format-version 1 --filter-platform $target --manifest-path "$Source/src/desktop/Cargo.toml"
if ($LASTEXITCODE) { throw 'Cargo metadata failed' }
$loader = @(($meta | ConvertFrom-Json).packages | Where-Object name -eq 'webview2-com-sys')
if ($loader.Count -ne 1) { throw 'Expected one WebView2 loader dependency' }
$dll = Join-Path (Split-Path $loader[0].manifest_path) 'x64/WebView2Loader.dll'
if ((Get-FileHash -LiteralPath $dll).Hash -cne $light['WebView2Loader.dll'].Hash) { throw 'Loader mismatch' }
foreach ($name in 'msvcp140','msvcp140_1','vcruntime140','vcruntime140_1') {
    $file = Join-Path ([Environment]::SystemDirectory) "$name.dll"
    if ((Get-FileHash -LiteralPath $file).Hash -cne $light["bin/$name.dll"].Hash -or
        (Get-AuthenticodeSignature -LiteralPath $file).Status -ne 'Valid') { throw "VC runtime mismatch: $name" }
}

foreach ($path in 'HongHUD-D4.exe','bin/HongHUD-Overlay.exe') {
    $file = Get-Item -LiteralPath "$LightStage/$path"
    $info = $file.VersionInfo
    if ($info.FileVersion -cne $Version.Substring(1) -or $info.ProductVersion -cne $Version.Substring(1)) {
        throw "Windows version mismatch: $path"
    }
    $bytes = [IO.File]::ReadAllBytes($file.FullName)
    $pe = [BitConverter]::ToInt32($bytes,0x3c)
    if ([BitConverter]::ToUInt32($bytes,$pe) -ne 0x4550 -or [BitConverter]::ToUInt16($bytes,$pe+4) -ne 0x8664) {
        throw "Expected x64 PE: $path"
    }
    if ($path -ne 'HongHUD-D4.exe') { continue }
    # One character per byte with ordinal matching, including non-text assets.
    $binary = [Text.Encoding]::Latin1.GetString($bytes)
    if (!$binary.Contains($Version)) { throw 'Missing embedded version' }
    $inputs = @(
        Get-ChildItem -LiteralPath "$Source/src/desktop/web" -Recurse -File
        Get-Item -LiteralPath "$Source/brand/variants-3d-open/app-black.svg","$Source/brand/variants-3d-open/wordmark.svg"
        foreach ($name in 'panel.pack','panel-index.json','panel-meta.json','skilltree_zhCN.json','skills_zhCN.json',
            'prisms.json','equipment-sources.json','import-catalog.json.gz','import-enUS.json.gz') { Get-Item -LiteralPath "$Source/data/$name" }
    )
    foreach ($inputFile in $inputs) {
        $content = [IO.File]::ReadAllBytes($inputFile.FullName)
        if (!$content.Length -or !$binary.Contains([Text.Encoding]::Latin1.GetString($content))) {
            throw "Embedded input missing or changed: $($inputFile.Name)"
        }
    }
    Write-Host "$($inputs.Count) embedded inputs matched"
}
