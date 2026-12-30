#Requires -Version 7.0
<#
.SYNOPSIS
Check staged DirectML recognition against CPU tokens on the reviewed equipment originals.
.DESCRIPTION
Runner is the prebuilt overlay test executable with --no-default-features --features
ocr-directml. The stage is read only. All profiles, results and fixtures stay outside it.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$Stage
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../../..").Path
$stageRoot = (Resolve-Path -LiteralPath $Stage).Path
$assets = Join-Path $stageRoot 'data/assets/ocr'
$lab = (New-Item -ItemType Directory -Path "$root/.local/ocr-preflight-$([guid]::NewGuid().ToString('N'))").FullName
Write-Host "OCR preflight evidence: $lab"
$capacities = 320,768,1280
foreach ($n in $capacities) {
    if (!(Test-Path -LiteralPath "$assets/tiny_rec_$n.onnx" -PathType Leaf)) { throw "Missing OCR model $n." }
}
Copy-Item -LiteralPath $Runner -Destination "$lab/replay.exe"
$dlls = @{
    'onnxruntime.dll' = '302C69F9779D63EF4AB90316E59444C4ACBACA7FE3455020D79D10BCFCB00715'
    'onnxruntime_providers_shared.dll' = 'F6BBAE3AF4C0673B0D1E6CA8DB900DC85AD959A395B69D361038EC7995CC2652'
    'DirectML.dll' = 'B73972115320E906A49602F2027A3266622881B0D325BA685E0F165A9482A8D7'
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
$start.Environment['D4_OCR_PROVIDER'] = 'native'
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
# A shared queue has one group state. Older probes repeat the state for each graph.
$ready = @($gpu.ready)
$failed = @($gpu.failed)
if ($meta.mode -cne 'native' -or $meta.api -ne 24 -or !$meta.profile -or $gpu.checkedPositions -le 0 -or
    $meta.fallback -or $ready.Count -notin @(1,3) -or $failed.Count -ne $ready.Count -or
    $ready.Where({ $_ -isnot [bool] -or !$_ }).Count -or $failed.Where({ $_ -isnot [bool] -or $_ }).Count -or
    ($frames.id -join ',') -cne ($cases.id -join ',')) { throw 'Missing strict DirectML evidence.' }
$expected = @(0,0,0)
$positions = 0
for ($j = 0; $j -lt $frames.Count; $j++) {
    $frame = $frames[$j]
    if (($frame.size -join ',') -ne ($cases[$j].client[2..3] -join ',')) { throw 'Wrong client size.' }
    Write-Host "$($frame.id) returned $($frame.equipment.Count) equipment cards."
    foreach ($card in $frame.equipment) {
        foreach ($batch in $card.ocr_trace.model.batches) {
            $n, $w = $batch
            if ($n -lt 1 -or $n -gt 6 -or $w -lt 320) { throw 'Invalid batch dimensions.' }
            if ($w -gt 1280) { continue }
            $i = if ($n -eq 6 -and $w -eq 320) { 0 } elseif ($w -le 768) { 1 } else { 2 }
            $expected[$i]++
            $positions += $n * [math]::Floor([math]::Ceiling($w / 4) / 2)
        }
    }
}
if (!$positions -or $gpu.checkedPositions -ne $positions -or $gpu.positions -ne $positions -or
    ($expected -join ',') -cne ($gpu.batches -join ',')) { throw 'Incomplete CPU/GPU token comparison.' }
$missing = for ($i = 0; $i -lt $capacities.Count; $i++) {
    if (!$expected[$i]) { $capacities[$i] }
}
if ($missing) { throw "No reviewed input for OCR widths: $($missing -join ', ')." }
for ($i = 0; $i -lt $capacities.Count; $i++) {
    $cap = $capacities[$i]
    $files = @(Get-ChildItem -LiteralPath "$lab/probe" -File -Filter "gpu${cap}_*.json")
    if ($files.Count -ne 1) { throw "Missing or ambiguous profile for width $cap." }
    $events = Get-Content -LiteralPath $files[0].FullName -Raw | ConvertFrom-Json
    $ops = $events.Where({ $_.cat -eq 'Node' -and $_.args.provider -and $_.args.op_name -notmatch '^Memcpy' })
    if (!$ops.Count -or $ops.Where({ $_.args.provider -cne 'DmlExecutionProvider' }).Count -or
        $events.Where({ $_.cat -eq 'Session' -and $_.name -eq 'model_run' }).Count -ne $expected[$i]) {
        throw "DirectML operator placement or run count mismatch for width $cap."
    }
}
Write-Host "Verified $positions CPU/GPU tokens. Batches (320/768/1280): $($expected -join '/')."
