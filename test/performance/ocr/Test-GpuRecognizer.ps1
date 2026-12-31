#Requires -Version 7.0
<#
.SYNOPSIS
Check detection masks, text boxes and recognition tokens against the CPU reference.
.DESCRIPTION
Runner uses --features ocr-compute,ocr-directml for the D3D11 preflight and
--no-default-features --features ocr-directml for DirectML. The stage is read only. All profiles, results and fixtures stay outside it.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$Stage,
    [switch]$Compute
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../../..").Path
$stageRoot = (Resolve-Path -LiteralPath $Stage).Path
$assets = Join-Path $stageRoot 'data/assets/ocr'
$lab = (New-Item -ItemType Directory -Path "$root/.local/ocr-preflight-$([guid]::NewGuid().ToString('N'))").FullName
Write-Host "OCR preflight evidence: $lab"
$capacities = 320,768,1280
Copy-Item -LiteralPath $Runner -Destination "$lab/replay.exe"
if ($Compute) {
    $api = 31
    $dlls = @{
        'onnxruntime.dll' = '348C3D29D6995EEE37E3451825EADDB7EA7400BE3AFDA6CA2286B12BC775F042'
        'onnxruntime_providers_shared.dll' = '6CAF57AC07C9CF72FB4E73C5BB0FE156F02DD60BBBD7385530C9A5654F10F950'
    }
    foreach ($role in 'det','rec') {
        if (!(Test-Path -LiteralPath "$assets/tiny_$($role)_gpu.bin" -PathType Leaf)) {
            throw "Missing compute weights for $role."
        }
    }
} else {
    $api = 24
    if (!(Test-Path -LiteralPath "$assets/tiny_det_gpu.onnx" -PathType Leaf)) { throw 'Missing GPU detector.' }
    foreach ($n in $capacities) {
        if (!(Test-Path -LiteralPath "$assets/tiny_rec_$n.onnx" -PathType Leaf)) { throw "Missing OCR model $n." }
    }
    $dlls = @{
        'onnxruntime.dll' = '302C69F9779D63EF4AB90316E59444C4ACBACA7FE3455020D79D10BCFCB00715'
        'onnxruntime_providers_shared.dll' = 'F6BBAE3AF4C0673B0D1E6CA8DB900DC85AD959A395B69D361038EC7995CC2652'
        'DirectML.dll' = 'B73972115320E906A49602F2027A3266622881B0D325BA685E0F165A9482A8D7'
    }
}
foreach ($name in $dlls.Keys) {
    Copy-Item -LiteralPath "$stageRoot/bin/$name" -Destination $lab
    if ((Get-FileHash -LiteralPath "$lab/$name").Hash -ne $dlls[$name] -or
        (Get-AuthenticodeSignature -LiteralPath "$lab/$name").Status -ne 'Valid') {
        throw "Unexpected OCR runtime: $name"
    }
}
$approved = Get-Content -LiteralPath "$root/test/overlay/release-originals.json" -Raw | ConvertFrom-Json
$cases = foreach ($file in '25cq-helm.png','25cq-pants.png','blacksmith-salvage.png') {
    $match = @($approved | Where-Object file -CEQ $file)
    if ($match.Count -ne 1 -or !$match[0].source) { throw "Unreviewed original: $file" }
    $ref = $match[0]
    $path = Join-Path $root "test/fixtures/$file"
    if ($ref.client.Count -ne 2 -or $ref.client[1] -lt 1080 -or
        (Get-FileHash -LiteralPath $path).Hash -ne $ref.sha256) { throw "Invalid client or original: $file" }
    # These are reviewed whole-client PNGs. Refuse to infer a crop from another image.
    $bytes = [IO.File]::ReadAllBytes($path)
    $dim = 16,20 | ForEach-Object { [Net.IPAddress]::NetworkToHostOrder([BitConverter]::ToInt32($bytes, $_)) }
    if (($dim -join ',') -ne ($ref.client -join ',')) { throw "Not a full client: $file" }
    @{ id = [IO.Path]::GetFileNameWithoutExtension($file); path = $path; client = @(0,0) + $ref.client }
}
$cases | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$lab/inputs.json" -Encoding utf8NoBOM
$start = [Diagnostics.ProcessStartInfo]::new("$lab/replay.exe")
$layout = & "$root/scripts/build/Get-SourceLayout.ps1" -Root $root
$start.WorkingDirectory = Join-Path $root $layout.Overlay
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.Arguments = '--ignored --exact capture::vision::tests::real_frames::replay --test-threads=1 --nocapture'
foreach ($key in @($start.Environment.Keys)) {
    if ($key -like 'D4_*') { [void]$start.Environment.Remove($key) }
}
$start.Environment['D4_REAL_FRAMES'] = "$lab/inputs.json"
$start.Environment['D4_REAL_RESULTS'] = "$lab/results.jsonl"
$start.Environment['D4_REAL_COMPARE_CPU'] = '1'
$start.Environment['D4_REAL_OCR'] = $assets
$start.Environment['D4_REAL_OCR_TRACE'] = '1'
$start.Environment['D4_OCR_PROVIDER'] = 'full-gpu'
$start.Environment['D4_OCR_PROFILE'] = '1'
$start.Environment['D4_OCR_PROBE'] = "$lab/probe"
$process = [Diagnostics.Process]::Start($start)
try {
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    if (!$process.WaitForExit(120000)) { $process.Kill($true); throw "OCR preflight timed out: $lab" }
    $log = $stdout.Result + [Environment]::NewLine + $stderr.Result
    [IO.File]::WriteAllText("$lab/process.log", $log)
    if ($process.ExitCode -or $log -notmatch '1 passed; 0 failed') { throw "OCR preflight failed: $lab/process.log" }
} finally { $process.Dispose() }

$meta = Get-Content -LiteralPath "$lab/probe/session.json" -Raw | ConvertFrom-Json
$gpu = $meta.gpu
$frames = @(Get-Content -LiteralPath "$lab/results.jsonl" | ForEach-Object { $_ | ConvertFrom-Json })
if ($meta.mode -cne 'full-gpu' -or $meta.api -ne $api -or !$meta.profile -or $meta.fallback -or
    $gpu.ready -isnot [bool] -or !$gpu.ready -or $gpu.failed -isnot [bool] -or $gpu.failed -or $gpu.loading -or
    ($frames.id -join ',') -cne ($cases.id -join ',')) { throw 'Missing strict GPU evidence.' }
$expected = @(0,0,0)
$expectedCalls = @(0,0,0)
$positions = 0
$detectorRuns = 0
$checkedPixels = 0
$checkedValues = 0
$maxVectors = 0L
for ($j = 0; $j -lt $frames.Count; $j++) {
    $frame = $frames[$j]
    if (($frame.size -join ',') -ne ($cases[$j].client[2..3] -join ',')) { throw 'Wrong client size.' }
    Write-Host "Equipment cards in $($frame.id) = $($frame.equipment.Count)"
    foreach ($card in $frame.equipment) {
        $trace = $card.ocr_trace
        if ($trace.full_fallback -isnot [bool] -or $trace.model.detector_runs -ne (1 + [int]$trace.full_fallback)) {
            throw "Incomplete detector trace in $($frame.id)."
        }
        # A fallback is a separate pass with its own eligibility. Count only
        # actual input pixels, excluding inactive storage in the fixed plane.
        foreach ($key in 'detector_input','full_input') {
            if ($key -eq 'full_input' -and !$trace.full_fallback) { continue }
            $size = $trace.$key
            if ($size -isnot [array] -or $size.Count -ne 2 -or
                $size.Where({ ($_ -isnot [int] -and $_ -isnot [long]) -or $_ -le 0 }).Count) {
                throw "Invalid $key in $($frame.id)."
            }
            $w, $h = $size
            if ($w -gt 544 -or $h -gt 1280 -or $w % 32 -or $h % 32) { continue }
            $detectorRuns++
            $checkedPixels += $w * $h
            if ($Compute) {
                # 341 pyramid slots and 96 reduction/gain vectors.
                $maxVectors = [math]::Max($maxVectors, [long]($w * $h / 256 * 341 + 96))
            }
        }
        foreach ($batch in $trace.model.batches) {
            $n, $w = $batch
            if ($n -lt 1 -or $n -gt 6 -or $w -lt 320) { throw 'Invalid batch dimensions.' }
            if ($w -gt 1280) { continue }
            if ($Compute) {
                $plane = [long]($n * [math]::Ceiling($w / 4) * 144)
                $maxVectors = [math]::Max($maxVectors, [long](2 * $plane + 48 * $n * $w))
                $maxVectors = [math]::Max($maxVectors, [long](3 * $plane + 480))
            }
            $i = if ($n -eq 6 -and $w -eq 320) { 0 } elseif ($w -le 768) { 1 } else { 2 }
            $expected[$i]++
            # The widest graph processes at most two rows per physical Run.
            $checkedValues += 144 * $n * $w
            $expectedCalls[$i] += $(if (!$Compute -and $i -eq 2) { [math]::Ceiling($n / 2) } else { 1 })
            $positions += $n * [math]::Floor([math]::Ceiling($w / 4) / 2)
        }
    }
}
if (!$detectorRuns -or $gpu.detectorRuns -ne $detectorRuns -or $gpu.checkedPixels -ne $checkedPixels) {
    throw 'Incomplete CPU/GPU detector comparison.'
}
$probabilityBytes = if ($Compute) { 4L * $checkedPixels } else { 4L * 544 * 1280 * $detectorRuns }
if ($gpu.probabilityBytes -ne $probabilityBytes) {
    throw 'Incorrect GPU probability readback size.'
}
Write-Host "Verified $probabilityBytes detector probability bytes, excluding recognition output."
if (!$positions -or $gpu.checkedPositions -ne $positions -or $gpu.positions -ne $positions -or
    ($expected -join ',') -cne ($gpu.batches -join ',')) { throw 'Incomplete CPU/GPU token comparison.' }
if ($null -eq $gpu.PSObject.Properties['calls']) {
    # Older runners used one physical call for every logical batch.
    $expectedCalls = $expected
} elseif (($expectedCalls -join ',') -cne ($gpu.calls -join ',')) {
    throw 'Unexpected number of GPU recognizer calls.'
}
$missing = for ($i = 0; $i -lt $capacities.Count; $i++) {
    if (!$expected[$i]) { $capacities[$i] }
}
if ($missing) { throw "No reviewed input for OCR widths: $($missing -join ', ')." }
if ($Compute) {
    if ($null -ne $gpu.mappedTiles) {
        $tiles = [math]::Ceiling($maxVectors * 16 / 65536)
        if ($gpu.mappedTiles -ne $tiles) { throw 'Unexpected OCR workspace high-water mark.' }
        Write-Host "Verified $tiles active workspace tiles plus one inactive backing tile."
    }
    $checkedValues += 3 * $checkedPixels
    $calls = ($expectedCalls | Measure-Object -Sum).Sum
    # Each hardware invocation starts with one sampling dispatch. Check
    # the compiled detector and recognizer schedules, not an ORT trace.
    $dispatches = 73 * $detectorRuns + 42 * $calls
    if ($gpu.backend -cne 'd3d11' -or $gpu.checkedValues -ne $checkedValues -or
        $gpu.dispatches -ne $dispatches -or $gpu.bytes -ne 4 * $positions) {
        throw 'Incomplete D3D11 sample, dispatch or readback evidence.'
    }
    Write-Host "Verified $checkedValues input values, $checkedPixels detector probabilities and $positions tokens across $dispatches D3D11 dispatches."
    return
}
function Assert-DmlProfile([string]$Model, [int]$ExpectedRuns) {
    $files = @(Get-ChildItem -LiteralPath "$lab/probe" -File -Filter "${Model}_*.json")
    if ($files.Count -ne 1) { throw "Missing or ambiguous profile for $Model." }
    $events = Get-Content -LiteralPath $files[0].FullName -Raw | ConvertFrom-Json
    $ops = $events.Where({ $_.cat -eq 'Node' -and $_.args.provider -and $_.args.op_name -notmatch '^Memcpy' })
    $runs = $events.Where({ $_.cat -eq 'Session' -and $_.name -eq 'model_run' })
    if ($runs.Count -ne $ExpectedRuns -or $ops.Where({ $_.args.provider -cne 'DmlExecutionProvider' }).Count) {
        throw "DirectML operator placement or run count mismatch for $Model."
    }
    # A graph may have several fused operators. Require actual DirectML
    # computation inside every invocation, without counting copies as work.
    foreach ($run in $runs) {
        if (!$ops.Where({ $_.ts -ge $run.ts -and $_.ts -lt ($run.ts + $run.dur) }).Count) {
            throw "No DirectML computation in one $Model run."
        }
    }
    Write-Host "$Model executed $($runs.Count) runs with $($ops.Count) DirectML compute operations."
}
Assert-DmlProfile 'gpuDetect' $detectorRuns
for ($i = 0; $i -lt $capacities.Count; $i++) {
    Assert-DmlProfile "gpu$($capacities[$i])" $expectedCalls[$i]
}
Write-Host "Verified $checkedPixels detector pixels and $positions CPU/GPU tokens across $($expected -join '/') batches."
