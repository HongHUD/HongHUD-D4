#Requires -Version 7.2
# Verify an already reviewed, unpacked local candidate. Do not use an installed copy.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory)][string]$Selection,
    [switch]$Offline,
    [switch]$RequireManagedSession,
    [switch]$MeasureStartup,
    [ValidateRange(1,32)][int]$LaunchCount = 1,
    [ValidateRange(0,3600)][int]$IdleSeconds = 0
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Windows is required.' }
if ($LaunchCount -gt 1 -and !$RequireManagedSession) {
    throw 'Repeated launches need managed session IDs to distinguish the previous process.'
}
$stageRoot = (Resolve-Path -LiteralPath $Stage).ProviderPath
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../..").ProviderPath
$pin = (Get-Content -LiteralPath "$root/test/baselines/phase4-slots.json" -Raw | ConvertFrom-Json).selectionSha256
if ((Get-FileHash -LiteralPath $Selection).Hash -ne $pin) { throw 'Unexpected input selection.' }
$browser = Join-Path $stageRoot 'WebView2/msedgewebview2.exe'
if ((Test-Path -LiteralPath $browser) -ne $Offline.IsPresent -or
    (Test-Path -LiteralPath "$stageRoot/.honghud-updates")) { throw 'Expected a newly unpacked candidate.' }
$work = Join-Path $root ('.local/phase8/startup-' + [guid]::NewGuid().ToString('N'))
$profile = (New-Item -ItemType Directory -Path "$work/HongHUD-D4").FullName
$session = Join-Path $profile 'session'
Write-Host "Isolated evidence: $work"
# startup() reads build and variant from the last snapshot. Never use the player's cache.
Copy-Item -LiteralPath $Selection -Destination "$profile/last.json"
if ((Get-FileHash -LiteralPath "$profile/last.json").Hash -ne $pin) { throw 'Selection changed.' }
$expected = Get-Content -Raw -LiteralPath "$profile/last.json" | ConvertFrom-Json -AsHashtable
$expectedCards = $expected.build.variants[$expected.variant].gearAffixes
if (!$expectedCards.Count) { throw 'Expected equipment targets in the checked selection.' }
$previous = $null
for ($round=1; $round -le $LaunchCount; $round++) {
    $suffix = if ($round -eq 1) { '' } else { "-$round" }
    $log = Join-Path $work "events$suffix.jsonl"
    $info = [Diagnostics.ProcessStartInfo]::new((Join-Path $stageRoot 'HongHUD-D4.exe'))
    $info.UseShellExecute = $false
    $info.WindowStyle = 'Hidden'
    $info.WorkingDirectory = $stageRoot
    $info.Environment['LOCALAPPDATA'] = $work
    $info.Environment['D4_PERF_LOG'] = $log
    foreach ($key in 'D4_RIM_DUMP','WEBVIEW2_BROWSER_EXECUTABLE_FOLDER','WEBVIEW2_USER_DATA_FOLDER') {
        [void]$info.Environment.Remove($key)
    }
    $info.Environment['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = '--disable-background-networking --no-first-run'
    if (Get-Process -Name 'Diablo IV','HongHUD-D4','HongHUD-Overlay' -ErrorAction SilentlyContinue) {
        throw 'Exit the game and any other assistant before running this check.'
    }
    # End-to-end wall time includes process creation. File/child milestones use
    # the same UTC origin. The files establish readiness, not a visible paint.
    $began = [DateTime]::UtcNow
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $child = [Diagnostics.Process]::Start($info)
    $createdMs = $timer.Elapsed.TotalMilliseconds
    try {
        $interval = if ($MeasureStartup) { 5 } else { 250 }
        $nextCheck = 0
        $reply = Join-Path $session 'status.json'
        $lastCard = Join-Path $session "target-$($expectedCards.Count - 1).card"
        $hudObservedMs = $null
        do {
            if ($child.WaitForExit($interval)) { throw "Desktop exited early ($($child.ExitCode))." }
            if ($timer.ElapsedMilliseconds -ge $nextCheck) {
                if ([Diagnostics.Process]::GetProcessesByName('Diablo IV').Length) { throw 'Game detected.' }
                $nextCheck = $timer.ElapsedMilliseconds + 100
            }
            if ($timer.Elapsed.TotalSeconds -gt 45) { throw 'Waiting for the isolated session timed out.' }
            if (![IO.File]::Exists($reply)) { continue }
            $complete = [IO.File]::Exists($lastCard)
            if (!$complete -and $null -ne $hudObservedMs) { continue }
            $observedMs = $timer.Elapsed.TotalMilliseconds
            try { $status = [IO.File]::ReadAllText($reply) | ConvertFrom-Json }
            catch [IO.FileNotFoundException] { continue } # Startup retired the previous status.
            if ($previous -and $status.session_id -ceq $previous) { continue }
            if ($status.state -cne 'waiting_game' -or $status.error -or $status.affix_issue -or
                $status.bd -cne $expected.build.bd -or $status.variant -ne $expected.variant) {
                throw 'Unexpected initial status or selection.'
            }
            if ($null -eq $hudObservedMs) {
                $hudObservedMs = $observedMs
                $firstStatus = $status
                $statusTime = [IO.File]::GetLastWriteTimeUtc($reply)
            }
            if (!$complete) { continue }
            $cards = @(Get-ChildItem -LiteralPath $session -File -Filter 'target-*.card')
            if ($cards.Count -eq $expectedCards.Count) {
                $readyMs = $observedMs
                break
            }
        } while ($true)
        $sent = Get-Content -Raw -LiteralPath "$session/selection.json" | ConvertFrom-Json -AsHashtable
        if ($RequireManagedSession -and ($sent.session_id -cnotmatch '^[0-9a-f]{32}$' -or
            $sent.session_id -ceq $previous -or $sent.session_id -cne $firstStatus.session_id -or
            $sent.session_id -cne $status.session_id -or $firstStatus.revision -ne $sent.revision -or
            $sent.variant_revision -ne $sent.revision)) {
            throw 'Missing startup identity or explicit variant handoff.'
        }
        if ($sent.build.bd -cne $expected.build.bd -or $sent.build.source.platform -cne $expected.build.source.platform -or
            $sent.build.source.revision -cne $expected.build.source.revision -or $sent.revision -ne $status.revision -or
            $sent.variant -ne $expected.variant) { throw 'Wrong revision or source in desktop handoff.' }
        for ($i=0; $i -lt $expectedCards.Count; $i++) {
            $card = Get-Content -Raw -LiteralPath "$session/target-$i.card" | ConvertFrom-Json
            if ($RequireManagedSession -and $card.session_id -cne $sent.session_id) {
                throw "Wrong target card session at $i."
            }
            if ($card.revision -ne $sent.revision -or $card.index -ne $i -or $card.variant -ne $sent.variant -or
                $card.slot -cne $expectedCards[$i].slot -or 'title' -notin $card.rows.kind) { throw "Target card mismatch at $i." }
        }
        $children = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($child.Id)"
        $runtime = @($children | Where-Object Name -eq 'msedgewebview2.exe')
        $overlay = @($children | Where-Object Name -eq 'HongHUD-Overlay.exe')
        if ($overlay.Count -ne 1 -or $overlay[0].ExecutablePath -ne (Join-Path $stageRoot 'bin/HongHUD-Overlay.exe')) {
            throw 'Expected the bundled overlay as a direct child.'
        }
        if (!$runtime.Count -or ($runtime | Where-Object { !$_.ExecutablePath -or ($_.ExecutablePath -eq $browser) -ne $Offline.IsPresent })) {
            throw 'Unexpected WebView2 runtime.'
        }
        # Keep a handle until we have read the child's exit code after the parent exits.
        $engine = [Diagnostics.Process]::GetProcessById($overlay[0].ProcessId)
        [void]$engine.Handle
        if ($MeasureStartup) {
            $end = ($cards | Measure-Object -Property LastWriteTimeUtc -Maximum).Maximum
            $browserTime = ($runtime.CreationDate | Measure-Object -Minimum).Minimum
            $report = [ordered]@{
                launch = $round
                fresh_profile = $round -eq 1
                hud_observed_ms = $hudObservedMs
                ready_ms = $readyMs
                process_created_ms = $createdMs
                desktop_ms = ($child.StartTime.ToUniversalTime() - $began).TotalMilliseconds
                browser_ms = ($browserTime.ToUniversalTime() - $began).TotalMilliseconds
                selection_ms = ([IO.File]::GetLastWriteTimeUtc("$session/selection.json") - $began).TotalMilliseconds
                child_ms = ($engine.StartTime.ToUniversalTime() - $began).TotalMilliseconds
                status_ms = ($statusTime - $began).TotalMilliseconds
                hud_process_to_status_ms = ($statusTime - $engine.StartTime.ToUniversalTime()).TotalMilliseconds
                cards_ms = if ($end) { ($end - $began).TotalMilliseconds } else { $null }
                cards = $cards.Count
                offline = $Offline.IsPresent
                desktop_sha256 = (Get-FileHash -LiteralPath $info.FileName).Hash
                overlay_sha256 = (Get-FileHash -LiteralPath $engine.MainModule.FileName).Hash
            }
        }
        if ($IdleSeconds) {
            $baseline = @($child.TotalProcessorTime, $engine.TotalProcessorTime)
            $idle = [Diagnostics.Stopwatch]::StartNew()
            for ($i=0; $i -lt $IdleSeconds; $i++) {
                if ($child.WaitForExit(1000) -or $engine.HasExited) { throw 'Exited during idle measurement.' }
                if ([Diagnostics.Process]::GetProcessesByName('Diablo IV').Length) { throw 'Game detected.' }
            }
            $idle.Stop()
            $processes = @($child, $engine)
            $samples = foreach ($i in 0,1) {
                $proc = $processes[$i]
                $proc.Refresh()
                [ordered]@{
                    name = $proc.ProcessName
                    cpu_ms = ($proc.TotalProcessorTime - $baseline[$i]).TotalMilliseconds
                    interval_ms = $idle.Elapsed.TotalMilliseconds
                    private_bytes = $proc.PrivateMemorySize64
                    working_bytes = $proc.WorkingSet64
                    threads = $proc.Threads.Count
                    handles = $proc.HandleCount
                }
            }
        }
        Write-Host "Verified selection, $($cards.Count) cards and WebView2 (bundled=$($Offline.IsPresent))."
    } finally {
        $child.Refresh()
        if (!$child.HasExited) {
            if (!$child.CloseMainWindow() -or !$child.WaitForExit(10000)) {
                if (Test-Path -LiteralPath $session) { [IO.File]::WriteAllText("$session/stop", '') }
                if (!$child.HasExited) { $child.Kill($true) }
                throw 'The isolated desktop did not close normally.'
            }
        }
    }
    if (!$engine.WaitForExit(3000)) { throw 'Overlay still running after the desktop exited.' }
    if ($child.ExitCode -ne 0 -or $engine.ExitCode -ne 0) {
        throw "Shutdown failed. Desktop=$($child.ExitCode), overlay=$($engine.ExitCode)"
    }
    $events = Get-Content -LiteralPath $log | ForEach-Object { ConvertFrom-Json -InputObject $_ }
    foreach ($event in 'desktop_start','overlay_start','overlay_exit','desktop_exit') {
        if (@($events | Where-Object event -eq $event).Count -ne 1) { throw "Missing or repeated $event" }
    }
    if ($events | Where-Object level -in 'warn','error') { throw 'Warnings or errors in the isolated session.' }
    if ($MeasureStartup) {
        $report | ConvertTo-Json | Set-Content -LiteralPath "$work/startup$suffix.json" -Encoding utf8NoBOM
        Write-Host (ConvertTo-Json $report -Compress)
    }
    if ($IdleSeconds) {
        $samples | ConvertTo-Json | Set-Content -LiteralPath "$work/idle$suffix.json" -Encoding utf8NoBOM
    }
    Write-Host 'Both packaged programs exited successfully.'
    $previous = $sent.session_id
    if ($round -lt $LaunchCount) {
        # Let the old WebView2 finish writing its own profile before reusing it.
        foreach ($browserProcess in $runtime) {
            $p = Get-Process -Id $browserProcess.ProcessId -ErrorAction SilentlyContinue
            if ($p -and !$p.WaitForExit(10000)) { throw 'WebView2 still using the isolated profile.' }
        }
    }
}
