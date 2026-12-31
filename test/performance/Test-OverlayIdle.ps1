#Requires -Version 7.2
# Use a verified, unpacked Windows build and an unchanged Phase 4 session.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory)][string]$Selection,
    [ValidateRange(15,14400)][int]$Seconds = 3600
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'This check requires Windows.' }
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
$exe = (Get-Item -LiteralPath (Join-Path $Stage 'bin/HongHUD-Overlay.exe')).FullName
$source = (Get-Item -LiteralPath $Selection).FullName
$pin = (Get-Content -Raw -LiteralPath "$root/test/baselines/phase4-slots.json" | ConvertFrom-Json).selectionSha256
if ((Get-FileHash -LiteralPath $source).Hash -ne $pin) { throw 'Unknown selection revision.' }
function Assert-IdleDesktop {
    if ([Diagnostics.Process]::GetProcessesByName('Diablo IV').Length -or
        [Diagnostics.Process]::GetProcessesByName('HongHUD-D4').Length) {
        throw 'The no-game check needs an idle desktop.'
    }
}
Assert-IdleDesktop
if ([Diagnostics.Process]::GetProcessesByName('HongHUD-Overlay').Length) { throw 'An overlay is already running.' }
$work = Join-Path $root ('.local/phase8/idle-' + [guid]::NewGuid().ToString('N'))
$session = (New-Item -ItemType Directory -Path "$work/session").FullName
Write-Host "Isolated evidence: $work"
node "$root/test/overlay/live-capture/copy-session.cjs" $source $work
if ($LASTEXITCODE -or (Get-FileHash -LiteralPath "$session/selection.json").Hash -ne $pin) {
    throw 'Could not verify the session copy.'
}
$selectionData = Get-Content -Raw -LiteralPath "$session/selection.json" | ConvertFrom-Json -AsHashtable
$log = Join-Path $work 'idle.jsonl'
$info = [Diagnostics.ProcessStartInfo]::new($exe)
$info.WorkingDirectory = (Get-Item -LiteralPath $Stage).FullName
$info.UseShellExecute = $false
$info.WindowStyle = 'Hidden'
$info.ArgumentList.Add('--desktop')
$info.ArgumentList.Add($session)
# Confine diagnostics and preferences to this child, never a normal desktop session.
$info.Environment['LOCALAPPDATA'] = $work
$info.Environment['D4_PERF_LOG'] = $log
[void]$info.Environment.Remove('D4_RIM_DUMP')
$timer = [Diagnostics.Stopwatch]::StartNew()
$child = [Diagnostics.Process]::Start($info)
$samples = [Collections.Generic.List[object]]::new()
try {
    $next = 0
    do {
        if ($child.WaitForExit(200)) { throw "Overlay exited early ($($child.ExitCode))" }
        Assert-IdleDesktop
        $ms = $timer.ElapsedMilliseconds
        if ($ms -lt $next) { continue }
        if (!(Test-Path -LiteralPath "$session/status.json")) {
            if ($ms -gt 10000) { throw 'No initial overlay status.' }
            continue
        }
        $status = Get-Content -Raw -LiteralPath "$session/status.json" | ConvertFrom-Json
        if ($status.state -cne 'waiting_game' -or $status.error -or $status.affix_issue -or
            $status.PSObject.Properties['game_class'] -or $status.PSObject.Properties['hero'] -or
            $status.PSObject.Properties['previous_hero'] -or $status.last_match -or $status.last_problem -or
            $status.bd -cne $selectionData.build.bd -or $status.revision -ne $selectionData.revision -or
            $status.variant -ne $selectionData.variant) {
            throw 'Unexpected status in the isolated no-game session.'
        }
        $child.Refresh()
        $row = [ordered]@{
            elapsed_ms = $ms
            cpu_ms = $child.TotalProcessorTime.TotalMilliseconds
            private_bytes = $child.PrivateMemorySize64
            working_set_bytes = $child.WorkingSet64
            handles = $child.HandleCount
            threads = $child.Threads.Count
        }
        $samples.Add([pscustomobject]$row)
        $row | ConvertTo-Json -Compress | Add-Content -LiteralPath "$work/process.jsonl"
        $next = $ms + 5000
    } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
} finally {
    $stop = $timer.ElapsedMilliseconds
    [IO.File]::WriteAllText("$session/stop", '')
    if (!$child.WaitForExit(10000)) {
        # This is the child we started, never an instance located by process name.
        $child.Kill()
        throw 'Isolated overlay did not shut down via the session stop file.'
    }
}
$shutdownMs = $timer.ElapsedMilliseconds - $stop
if ($child.ExitCode -ne 0 -or $samples.Count -lt 2) { throw 'Failed shutdown or insufficient samples.' }
$rows = Get-Content -LiteralPath $log | ForEach-Object { ConvertFrom-Json -InputObject $_ }
$windows = @($rows | Where-Object kind -eq 'perf')
if (@($rows | Where-Object event -eq 'overlay_start').Count -ne 1 -or
    @($rows | Where-Object event -eq 'overlay_exit').Count -ne 1 -or
    ($rows | Where-Object { $_.level -in 'warn','error' -or ($_.event -eq 'overlay_state_changed' -and $_.message -cne 'waiting_game') })) {
    throw 'Telemetry reported a problem or lost the run boundaries.'
}
$duration = ($windows | Measure-Object -Property window_ms -Sum).Sum
if ($windows.Count -lt 2 -or [Math]::Abs($duration - $stop) -gt 2000) { throw 'Incomplete telemetry coverage.' }
$totals = [ordered]@{}
$startup = [ordered]@{}
$startupStages = @('hud_startup','hud_startup_selection','hud_startup_templates','hud_startup_window',
    'hud_startup_dc','hud_startup_fonts','hud_startup_map','hud_startup_readers')
$previousEnd = ($rows | Where-Object event -eq 'overlay_start').unix_ms
foreach ($window in $windows) {
    if ($window.dropped -ne 0 -or $window.window_ms -le 0 -or $window.unix_ms -lt $previousEnd -or
        [math]::Abs($window.unix_ms - $window.window_ms - $previousEnd) -gt 1000) {
        throw 'Cannot confirm continuous telemetry. Check dropped events or system clock changes.'
    }
    $previousEnd = $window.unix_ms
    foreach ($property in $window.stages.PSObject.Properties) {
        if ($property.Name -cin $startupStages) {
            if ($property.Value.count -ne 1 -or $startup.Contains($property.Name)) {
                throw "Repeated HUD initialization: $($property.Name)"
            }
            $startup[$property.Name] = $property.Value.max_us
            continue
        }
        if ($property.Name -cnotin 'foreground_image_query','foreground_other_reused','waiting_game_tick','waiting_game_unseen') {
            throw "Unexpected stage: $($property.Name)"
        }
        $totals[$property.Name] += $property.Value.count
    }
}
# The two counters are emitted separately and may straddle a telemetry boundary.
if (!$totals.waiting_game_tick -or $totals.waiting_game_tick -ne $totals.waiting_game_unseen) {
    throw 'Not all waiting ticks were attributed to an unseen game.'
}
$first = $samples[0]
$last = $samples[-1]
$summary = [ordered]@{
    binary_sha256 = (Get-FileHash -LiteralPath $exe).Hash
    run_ms = $stop; shutdown_ms = $shutdownMs; exit_code = $child.ExitCode
    windows = $windows.Count; window_ms = $duration; stages = $totals
    startup_us = $startup
    samples = $samples.Count; first = $first; last = $last
    cpu_one_core_percent = [math]::Round(100 * ($last.cpu_ms - $first.cpu_ms) / ($last.elapsed_ms - $first.elapsed_ms), 4)
}
foreach ($metric in 'private_bytes','working_set_bytes','handles','threads') {
    $summary["peak_sampled_$metric"] = ($samples | Measure-Object -Property $metric -Maximum).Maximum
}
$summary | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$work/summary.json"
$summary | ConvertTo-Json -Depth 5
