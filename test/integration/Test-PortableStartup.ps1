#Requires -Version 7.2
# Verify an already reviewed, unpacked local candidate. Do not use an installed copy.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory)][string]$Selection,
    [switch]$Offline,
    [switch]$RequireManagedSession
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Windows is required.' }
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
$log = Join-Path $work 'events.jsonl'
Write-Host "Isolated evidence: $work"
# startup() reads build and variant from the last snapshot. Never use the player's cache.
Copy-Item -LiteralPath $Selection -Destination "$profile/last.json"
if ((Get-FileHash -LiteralPath "$profile/last.json").Hash -ne $pin) { throw 'Selection changed.' }
$expected = Get-Content -Raw -LiteralPath "$profile/last.json" | ConvertFrom-Json -AsHashtable
$expectedCards = $expected.build.variants[$expected.variant].gearAffixes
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
$child = [Diagnostics.Process]::Start($info)
$timer = [Diagnostics.Stopwatch]::StartNew()
try {
    do {
        if ($child.WaitForExit(250)) { throw "Desktop exited early ($($child.ExitCode))." }
        if ([Diagnostics.Process]::GetProcessesByName('Diablo IV').Length) { throw 'Game detected.' }
        if ($timer.Elapsed.TotalSeconds -gt 45) { throw 'Waiting for the isolated session timed out.' }
        if (!(Test-Path -LiteralPath "$session/status.json")) { continue }
        $status = Get-Content -Raw -LiteralPath "$session/status.json" | ConvertFrom-Json
        if ($status.state -cne 'waiting_game' -or $status.error -or $status.affix_issue -or
            $status.bd -cne $expected.build.bd -or $status.variant -ne $expected.variant) {
            throw 'Unexpected initial status or selection.'
        }
        $cards = @(Get-ChildItem -LiteralPath $session -File -Filter 'target-*.card')
        if ($cards.Count -eq $expectedCards.Count) { break }
    } while ($true)
    $sent = Get-Content -Raw -LiteralPath "$session/selection.json" | ConvertFrom-Json -AsHashtable
    if ($RequireManagedSession -and ($sent.session_id -cnotmatch '^[0-9a-f]{32}$' -or
        $sent.session_id -cne $status.session_id -or $sent.variant_revision -ne $sent.revision)) {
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
Write-Host 'Both packaged programs exited successfully.'
