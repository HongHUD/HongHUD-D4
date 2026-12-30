#Requires -Version 7.0
<#
.SYNOPSIS
Compare current equipment OCR with a signed DirectML runtime in a private test-only copy.
.DESCRIPTION
Originals is the reviewed Phase 8 manifest. Selection is the Phase 4 affix selection.
CpuRuntime contains the packaged Windows x64 1.32.0 DLLs. DirectMLRuntime contains
the three DLLs from onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl
(SHA-256 f2ecb68b7b7b259d2ef3112ae760149f9b5a1e7c0fbb73d539da6250a648a614).
No external download, driver change or installed DLL replacement.
-Compute also builds the D3D11 candidate with the packaged CPU runtime. Add
-Sources for the complete reviewed set in addition to the smaller guide groups.
-Native adds the three fixed-capacity recognition graphs. It requires Python with
ONNX and NumPy. With -Measure each approved primary input is also tried first.
Use -Measure to add interleaved, unprofiled rounds after validating provider placement.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Originals,
    [Parameter(Mandatory)][string]$Selection,
    [Parameter(Mandatory)][string]$CpuRuntime,
    [Parameter(Mandatory)][string]$DirectMLRuntime,
    [switch]$Measure,
    [switch]$Native,
    [switch]$Compute,
    [string]$Sources,
    [string]$Python = 'python'
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
    throw 'Use Windows x64 PowerShell 7.'
}
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../../..").Path
if ($Sources -and !$Compute) { throw '-Sources requires -Compute.' }
if ($Sources) { $Sources = (Resolve-Path -LiteralPath $Sources).Path }
if ($Compute) { $Native = $true }
$Originals = (Resolve-Path -LiteralPath $Originals).Path
$Selection = (Resolve-Path -LiteralPath $Selection).Path
$lab = (New-Item -ItemType Directory -Path "$root/.local/ocr-probe-$([guid]::NewGuid().ToString('N'))").FullName
Write-Host "Private replay output: $lab"
function Copy-VerifiedRuntime([string]$Name, [string]$Folder, [hashtable]$Hashes) {
    $dest = (New-Item -ItemType Directory -Path "$lab/$Name").FullName
    foreach ($dll in $Hashes.Keys) {
        Copy-Item -LiteralPath (Join-Path $Folder $dll) -Destination $dest
        $file = Join-Path $dest $dll
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -cne $Hashes[$dll] -or
            (Get-AuthenticodeSignature -LiteralPath $file).Status -ne 'Valid') {
            throw "Unexpected $Name binary: $dll"
        }
    }
}
Copy-VerifiedRuntime 'cpu' $CpuRuntime @{
    'onnxruntime.dll' = '348C3D29D6995EEE37E3451825EADDB7EA7400BE3AFDA6CA2286B12BC775F042'
    'onnxruntime_providers_shared.dll' = '6CAF57AC07C9CF72FB4E73C5BB0FE156F02DD60BBBD7385530C9A5654F10F950'
}
Copy-VerifiedRuntime 'dml' $DirectMLRuntime @{
    'onnxruntime.dll' = '302C69F9779D63EF4AB90316E59444C4ACBACA7FE3455020D79D10BCFCB00715'
    'onnxruntime_providers_shared.dll' = 'F6BBAE3AF4C0673B0D1E6CA8DB900DC85AD959A395B69D361038EC7995CC2652'
    'DirectML.dll' = 'B73972115320E906A49602F2027A3266622881B0D325BA685E0F165A9482A8D7'
}

# The pinned Microsoft DirectML wheel supports API 24. Keep release and normal
# test builds on their original API, with exactly the same ort crate and lock.
$source = Join-Path $lab 'source'
$files = git -C $root -c core.quotePath=false ls-files --cached --others --exclude-standard -- src/overlay src/shared src/build-support
if ($LASTEXITCODE) { throw 'Cannot list development sources.' }
$assets = git -C $root -c core.quotePath=false ls-files --cached -- brand data test/fixtures test/baselines
if ($LASTEXITCODE) { throw 'Cannot list tracked build inputs.' }
foreach ($name in ($files + $assets)) {
    $dest = Join-Path $source $name
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
    Copy-Item -LiteralPath (Join-Path $root $name) -Destination $dest
}
$manifest = Join-Path $source 'src/overlay/Cargo.toml'
if ($Native) {
    & $Python "$root/scripts/assets/build-ocr-recognizer.py" --write --output "$lab/models"
    if ($LASTEXITCODE) { throw 'Recognizer graph generation failed.' }
    Copy-Item -Path "$lab/models/tiny_rec_*.onnx" -Destination "$source/data/assets/ocr"
    & $Python "$root/scripts/assets/build-ocr-detector.py" --write --output "$lab/detector"
    if ($LASTEXITCODE) { throw 'Detector graph generation failed.' }
    Copy-Item -LiteralPath "$lab/detector/tiny_det_gpu.onnx" -Destination "$source/data/assets/ocr"
}
if ($Compute) {
    foreach ($role in 'detector','recognizer') {
        & $Python "$root/scripts/assets/build-ocr-compute-$role.py" --write --output "$lab/$role-compute"
        if ($LASTEXITCODE) { throw "Compute conversion failed: $role" }
        Copy-Item -Path "$lab/$role-compute/*.bin" -Destination "$source/data/assets/ocr"
    }
    $computeBin = (New-Item -ItemType Directory -Path "$lab/compute").FullName
    Copy-Item -Path "$lab/cpu/*.dll" -Destination $computeBin
    $fallback = (New-Item -ItemType Directory -Path "$lab/fallback-models").FullName
    foreach ($name in 'tiny_det.onnx','tiny_rec.onnx','tiny_dict.txt') {
        Copy-Item -LiteralPath "$source/data/assets/ocr/$name" -Destination $fallback
    }
}
$oldPath = $env:Path
$oldCpp = $env:WINDRES_PREPROCESSOR
try {
    & "$root/scripts/dev/Set-DevToolPath.ps1"
    $messages = cargo test --locked --offline --release --manifest-path $manifest --target-dir "$lab/target" --no-default-features --features ocr-directml --bin HongHUD-Overlay --no-run --message-format=json-render-diagnostics
    if ($LASTEXITCODE) { throw 'Failed to build the isolated OCR replay.' }
    if ($Compute) {
        $cs = cargo test --locked --offline --release --manifest-path $manifest --target-dir "$lab/target" --features ocr-compute,ocr-directml --bin HongHUD-Overlay --no-run --message-format=json-render-diagnostics
        if ($LASTEXITCODE) { throw 'Failed to build the compute OCR replay.' }
        $program = @($cs | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object {
            $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable
        })
        if ($program.Count -ne 1) { throw 'Expected one compute runner.' }
        Copy-Item -LiteralPath $program[0].executable -Destination "$computeBin/replay.exe"
    }
} finally {
    $env:Path = $oldPath
    $env:WINDRES_PREPROCESSOR = $oldCpp
}
$runners = @($messages | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object {
    $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable
})
if ($runners.Count -ne 1) { throw 'Expected a single test executable.' }
foreach ($name in 'cpu','dml') {
    Copy-Item -LiteralPath $runners[0].executable -Destination "$lab/$name/replay.exe"
}
$mode = if ($Measure) { 'measure' } else { 'verify' }
$flags = @()
if ($Compute) {
    $flags += '--compute'
    if ($Sources) { $flags += $Sources }
} elseif ($Native) { $flags += '--native' }
node "$PSScriptRoot/compare.cjs" $lab $Originals $Selection $mode @flags
if ($LASTEXITCODE) { throw 'OCR provider verification failed. Inspect the retained evidence.' }
