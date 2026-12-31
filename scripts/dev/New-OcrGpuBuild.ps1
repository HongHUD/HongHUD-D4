#Requires -Version 7.0
<#
.SYNOPSIS
Build an opt-in Windows x64 compute or DirectML candidate without launching the app.
.DESCRIPTION
Use -Compute with a verified CPU development stage, or specify the pinned DirectML wheel.
The wheel is read as an archive. Nothing is installed into Python or Windows.
CI uses -CompileOnly to compile the same overlay and preflight features without staging.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory,ParameterSetName='DirectML')][string]$DirectMLWheel,
    [Parameter(Mandatory,ParameterSetName='Compute')][switch]$Compute,
    [string]$Python = 'python',
    [Parameter(Mandatory,ParameterSetName='Check')][ValidateSet('Compute','DirectML')][string]$CompileOnly,
    [Parameter(ParameterSetName='Check')][switch]$Release
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
    throw 'Use Windows x64 PowerShell 7.'
}
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
$layout = & "$root/scripts/build/Get-SourceLayout.ps1" -Root $root
$dev = "$root/dist/dev/run"
$backend = if ($CompileOnly) { $CompileOnly } else { $PSCmdlet.ParameterSetName }
# The two check steps share dependencies, never a candidate or release directory.
$target = if ($CompileOnly) { "$root/dist/ocr-check-target" } else { "$root/dist/ocr-gpu-target/$backend" }
if ($backend -eq 'Compute') {
    $releaseFeatures = '--features','ocr-compute'
    $testFeatures = '--features','ocr-compute,ocr-directml'
    $expectedFeatures = 'default','ocr-compute','ocr-gpu'
} else {
    $releaseFeatures = '--no-default-features','--features','ocr-gpu'
    $testFeatures = '--no-default-features','--features','ocr-directml'
    $expectedFeatures = @('ocr-gpu')
}

function Get-OcrBuildArtifact([string]$Name, [switch]$Tests) {
    $project = $layout.Overlay
    $expected = $expectedFeatures
    $options = @('build','--locked')
    if ($Tests) {
        $options = @('test','--locked','--no-run') + $testFeatures
        $expected = $expected + 'ocr-directml'
    } elseif ($Name -eq 'HongHUD-D4') {
        $project = $layout.Desktop
        $expected = @()
    } else {
        $options += $releaseFeatures
    }
    if (!$CompileOnly) { $options += '--offline' }
    $configuration = 'debug'
    if (!$CompileOnly -or $Release) { $options += '--release'; $configuration = 'release' }
    $manifest = (Get-Item -LiteralPath "$root/$project/Cargo.toml").FullName
    $messages = cargo @options --manifest-path $manifest --bin $Name --target-dir $target --message-format=json-render-diagnostics
    if ($LASTEXITCODE) { throw "Cargo failed for $Name ($backend, tests=$Tests)." }
    $found = @($messages | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.executable -and $_.target.name -ceq $Name -and
        $_.target.kind -ccontains 'bin' -and $_.manifest_path -eq $manifest -and $_.profile.test -eq [bool]$Tests
    })
    if ($found.Count -ne 1) { throw "Expected exactly one Cargo artifact for $Name (tests=$Tests)." }
    $features = @($found[0].features | Sort-Object)
    if (($features -join ',') -cne (($expected | Sort-Object) -join ',')) {
        throw "Unexpected $backend features for $Name (tests=$Tests): $features"
    }
    $file = Get-Item -LiteralPath $found[0].executable
    $profile = [IO.Path]::GetFullPath("$target/$configuration")
    $allowed = $file.DirectoryName -eq $profile -and $file.Name -ceq "$Name.exe"
    if ($Tests) {
        # Cargo can place the test binary in deps or in its package's
        # hashed build output. Require the same unit hash in both names.
        $allowed = $false
        if ($file.Name -cmatch '^HongHUD_Overlay-([0-9a-f]{16})[.]exe$') {
            $unit = $Matches[1]
            $allowed = $file.DirectoryName -in @(
                [IO.Path]::GetFullPath("$profile/deps")
                [IO.Path]::GetFullPath("$profile/build/honghud-overlay/$unit/out")
            )
        }
    }
    if (!$file.Length -or !$allowed) { throw "Unexpected Cargo executable: $file" }
    [pscustomobject]@{ Path = $file.FullName; Features = $features; Hash = (Get-FileHash -LiteralPath $file.FullName).Hash }
}

if ($CompileOnly) {
    $null = Get-OcrBuildArtifact 'HongHUD-Overlay'
    return (Get-OcrBuildArtifact 'HongHUD-Overlay' -Tests).Path
}
if (!$Compute) { $wheel = (Resolve-Path -LiteralPath $DirectMLWheel).Path }
$pythonExe = (Get-Command $Python -CommandType Application).Source

function Assert-FileHash([string]$File, [string]$Expected) {
    if ((Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash -ne $Expected) {
        throw "Unexpected SHA-256 for $File"
    }
}
function Assert-SignedDll([string]$File) {
    $signature = Get-AuthenticodeSignature -LiteralPath $File
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') {
        throw "Expected a valid Microsoft signature on $File"
    }
}

function Assert-OcrSnapshot([string]$Stage, [hashtable]$Expected) {
    # Check both presence and absence. In particular, a compute candidate must
    # never contain DirectML.dll or a second set of accelerated models.
    foreach ($file in Get-ChildItem -LiteralPath $Stage -File -Force -Recurse) {
        $relative = [IO.Path]::GetRelativePath($Stage, $file.FullName).Replace('\','/')
        if ($relative -like 'bin/*' -or $relative -like 'data/assets/ocr/*' -or $file.Extension -in '.exe','.dll','.onnx') {
            if ($relative -cnotin $Expected.Keys) { throw "Unexpected OCR snapshot file: $relative" }
        }
    }
    foreach ($relative in $Expected.Keys) { Assert-FileHash "$Stage/$relative" $Expected[$relative] }
}
# D3D11 uses the signed CPU runtime for fallback. DirectML requires its own ABI and notices.
$cpu = @{
    'onnxruntime.dll' = '348C3D29D6995EEE37E3451825EADDB7EA7400BE3AFDA6CA2286B12BC775F042'
    'onnxruntime_providers_shared.dll' = '6CAF57AC07C9CF72FB4E73C5BB0FE156F02DD60BBBD7385530C9A5654F10F950'
}
foreach ($name in $cpu.Keys) {
    Assert-FileHash "$dev/bin/$name" $cpu[$name]
    Assert-SignedDll "$dev/bin/$name"
}
if (!$Compute) { Assert-FileHash $wheel 'F2ECB68B7B7B259D2EF3112AE760149F9B5A1E7C0FBB73D539DA6250A648A614' }
$dml = @{
    'onnxruntime.dll' = '302C69F9779D63EF4AB90316E59444C4ACBACA7FE3455020D79D10BCFCB00715'
    'onnxruntime_providers_shared.dll' = 'F6BBAE3AF4C0673B0D1E6CA8DB900DC85AD959A395B69D361038EC7995CC2652'
    'DirectML.dll' = 'B73972115320E906A49602F2027A3266622881B0D325BA685E0F165A9482A8D7'
}

# A failed build never acquires the launcher. No recursive copying from dev/run.
$id = [guid]::NewGuid().ToString('N')
$stage = (New-Item -ItemType Directory -Path "$root/dist/ocr-gpu-$id").FullName
[void][IO.Directory]::CreateDirectory($target)
$snapshot = @{}
$inputs = 'tiny_det.onnx','tiny_rec.onnx','tiny_dict.txt','LICENSE-APACHE'
foreach ($name in $inputs) {
    $snapshot["data/assets/ocr/$name"] = (Get-FileHash -LiteralPath "$root/data/assets/ocr/$name").Hash
}
foreach ($folder in 'bin','licenses','brand','data/assets','data/hellwyrm') {
    [void][IO.Directory]::CreateDirectory("$stage/$folder")
}
$ocr = "$stage/data/assets/ocr"
if ($Compute) {
    foreach ($name in $cpu.Keys) {
        [IO.File]::Copy("$dev/bin/$name", "$stage/bin/$name")
        $snapshot["bin/$name"] = $cpu[$name]
        Assert-SignedDll "$stage/bin/$name"
    }
    foreach ($name in 'onnxruntime-LICENSE','onnxruntime-ThirdPartyNotices.txt') {
        [IO.File]::Copy("$dev/licenses/$name", "$stage/licenses/$name")
    }
    $models = @{
        'detector' = @('tiny_det_gpu.bin','2BDBF4DC45551D307F854E0878D2DFC39344CABF98913E57BEB5763C945FA593')
        'recognizer' = @('tiny_rec_gpu.bin','D185295D6AC36F183BDD2948BB5769FC785CF6FEE256A90F6877D9A917334AD3')
    }
    [void][IO.Directory]::CreateDirectory($ocr)
    foreach ($role in $models.Keys) {
        $dir = Join-Path $target ("$role-" + [guid]::NewGuid().ToString('N'))
        & $pythonExe "$root/scripts/assets/build-ocr-compute-$role.py" --write --output $dir | Out-Host
        if ($LASTEXITCODE) { throw "Failed to prepare the GPU $role." }
        $name, $hash = $models[$role]
        $snapshot["data/assets/ocr/$name"] = $hash
        Move-Item -LiteralPath "$dir/$name" -Destination "$ocr/$name"
        Remove-Item -LiteralPath $dir
    }
} else {
    $archive = [IO.Compression.ZipFile]::OpenRead($wheel)
    try {
        foreach ($name in $dml.Keys) {
            $file = "$stage/bin/$name"
            [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry("onnxruntime/capi/$name"), $file)
            $snapshot["bin/$name"] = $dml[$name]
            Assert-SignedDll $file
        }
        foreach ($name in 'LICENSE','ThirdPartyNotices.txt') {
            [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry("onnxruntime/$name"), "$stage/licenses/onnxruntime-$name")
        }
    } finally { $archive.Dispose() }

    & $pythonExe "$root/scripts/assets/build-ocr-recognizer.py" --output $ocr --write | Out-Host
    if ($LASTEXITCODE) { throw 'Failed to generate the three OCR models.' }
    $snapshot['data/assets/ocr/tiny_rec_320.onnx'] = 'DDF7116BA2829AF0DEDCD04417D0DA79AED76B4044F7551C42FDBF7098274FBF'
    $snapshot['data/assets/ocr/tiny_rec_768.onnx'] = 'BD3C13CED7EE0D970FEE1D47F518B29DC8308DAA8AC4402394A5CCE44825FEAD'
    $snapshot['data/assets/ocr/tiny_rec_1280.onnx'] = 'D7F4853DEFE6BABD7B4ECAF46412FEA94F9C7DEDBF30D241C28D7B1D1FAD02B3'
    $detector = Join-Path $target ("detector-" + [guid]::NewGuid().ToString('N'))
    & $pythonExe "$root/scripts/assets/build-ocr-detector.py" --write --output $detector | Out-Host
    if ($LASTEXITCODE) { throw 'Detector graph generation failed.' }
    $snapshot['data/assets/ocr/tiny_det_gpu.onnx'] = 'F9D7EBE6687B6C98831DDCA04CF50C0F233ED45805ABDB8499362DAD0E62C197'
    Move-Item -LiteralPath "$detector/tiny_det_gpu.onnx" -Destination "$ocr/tiny_det_gpu.onnx"
    Remove-Item -LiteralPath $detector
}
foreach ($name in $inputs) {
    [IO.File]::Copy("$root/data/assets/ocr/$name", "$ocr/$name")
}
foreach ($file in 'WebView2Loader.dll','bin/msvcp140.dll','bin/msvcp140_1.dll','bin/vcruntime140.dll','bin/vcruntime140_1.dll') {
    $snapshot[$file] = (Get-FileHash -LiteralPath "$dev/$file").Hash
    [IO.File]::Copy("$dev/$file", "$stage/$file")
    Assert-SignedDll "$stage/$file"
}
foreach ($file in 'terrain-2.idx','terrain-3.idx') {
    [IO.File]::Copy("$dev/data/hellwyrm/$file", "$stage/data/hellwyrm/$file")
}
Assert-FileHash "$stage/data/hellwyrm/terrain-2.idx" '2C698421700BA4954E666C1ED68801BDAB6CB036FD95BD112511E00E77151DC7'
Assert-FileHash "$stage/data/hellwyrm/terrain-3.idx" 'D80982AB3A7117FDC18A82B5B3D402684589292273187976D55EA2E63CC8267F'
foreach ($file in 'LICENSE','NOTICE.md','brand/honghud-preview.png','data/hellwyrm/zones.json','data/hellwyrm/terrain.bin') {
    [IO.File]::Copy("$root/$file", "$stage/$file")
}
& "$root/scripts/build/Test-HellwyrmPayload.ps1" -Stage $stage
$catalog = Get-Content -LiteralPath "$root/$($layout.Catalog)" -Raw | ConvertFrom-Json
$icons = @($catalog.icons.PSObject.Properties | ForEach-Object Value | Sort-Object -Unique)
if (!$icons.Count) { throw 'Missing skill icons.' }
foreach ($icon in $icons) {
    if ($icon -cnotmatch '^[0-9]+$') { throw 'Invalid skill icon identifier.' }
    [IO.File]::Copy("$root/data/assets/$icon.webp", "$stage/data/assets/$icon.webp")
}
foreach ($hub in 'basic','core','defensive','brawling','weapon_mastery','ultimate') {
    [IO.File]::Copy("$root/data/assets/hub_$hub.webp", "$stage/data/assets/hub_$hub.webp")
}
Assert-OcrSnapshot $stage $snapshot

# Cargo releases its own lock between commands. Keep the backend cache exclusive
# through the last snapshot copy, including concurrent builds of the same kind.
try {
    $lock = [IO.File]::Open("$target/snapshot.lock", 'OpenOrCreate', 'ReadWrite', 'None')
} catch { throw "Cannot lock the $backend OCR build directory: $_" }
$previous = @{}
foreach ($name in 'Path','WINDRES_PREPROCESSOR','CARGO_ENCODED_RUSTFLAGS','HONGHUD_VERSION',
    'HONGHUD_UPDATE_BASE','HONGHUD_UPDATE_PUBLIC_KEY') {
    $previous[$name] = [Environment]::GetEnvironmentVariable($name)
}
Push-Location -LiteralPath $root
try {
    & "$PSScriptRoot/Set-DevToolPath.ps1"
    $prefixes = $env:USERPROFILE, $env:CARGO_HOME, $env:RUSTUP_HOME, $root
    $env:CARGO_ENCODED_RUSTFLAGS = ($prefixes | Where-Object { $_ } | ForEach-Object { "--remap-path-prefix=$_=." }) -join [char]31
    $env:HONGHUD_UPDATE_BASE = ''
    $env:HONGHUD_UPDATE_PUBLIC_KEY = ''
    $version = Select-String -LiteralPath "$root/$($layout.Desktop)/Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (!$version) { throw 'Missing desktop package version.' }
    $env:HONGHUD_VERSION = 'v' + $version.Matches[0].Groups[1].Value + '-dev.ocr-gpu'
    $desktop = Get-OcrBuildArtifact 'HongHUD-D4'
    $overlay = Get-OcrBuildArtifact 'HongHUD-Overlay'
    $tests = Get-OcrBuildArtifact 'HongHUD-Overlay' -Tests
    $snapshot['HongHUD-D4.exe'] = $desktop.Hash
    $snapshot['bin/HongHUD-Overlay.exe'] = $overlay.Hash
    [IO.File]::Copy($desktop.Path, "$stage/HongHUD-D4.exe")
    [IO.File]::Copy($overlay.Path, "$stage/bin/HongHUD-Overlay.exe")
    $runner = "$target/$id.tests.exe"
    [IO.File]::Copy($tests.Path, $runner)
} finally {
    $lock.Dispose()
    Pop-Location
    foreach ($name in $previous.Keys) {
        if ($null -eq $previous[$name]) {
            if (Test-Path -LiteralPath "Env:$name") { Remove-Item -LiteralPath "Env:$name" }
        } else {
            [Environment]::SetEnvironmentVariable($name, $previous[$name])
        }
    }
}

try {
    Assert-FileHash $runner $tests.Hash
    Assert-OcrSnapshot $stage $snapshot
    & "$root/test/performance/ocr/Test-GpuRecognizer.ps1" -Runner $runner -Stage $stage -Compute:$Compute
    Assert-OcrSnapshot $stage $snapshot
} finally {
    Remove-Item -LiteralPath $runner
}
# Keep build evidence outside the candidate, alongside its backend cache.
@{
    backend = $backend; overlayFeatures = $overlay.Features; testFeatures = $tests.Features
    testSha256 = $tests.Hash; files = $snapshot
} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$target/$id.json" -Encoding utf8NoBOM
# Scope the profile override to the manually launched process tree.
@(
    '@echo off'
    'setlocal DisableDelayedExpansion'
    'cd /d "%~dp0" || exit /b 1'
    'set "LOCALAPPDATA=%CD%.profile"'
    'start "" "%~dp0HongHUD-D4.exe"'
    'exit /b %errorlevel%'
) | Set-Content -LiteralPath "$stage/Start-HongHUD.bat" -Encoding ascii
Write-Output $stage
