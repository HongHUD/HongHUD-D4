# Run only from update-restart.ps1 with its private temporary installation.
if (!$work -or [IO.Path]::GetFileName($work) -notmatch '^hud-restart-[0-9a-f]{32}$' -or
    $env:HUD_HOME -ne "$work/profile" -or $env:HUD_CACHE -ne "$work/profile/updates" -or
    $env:HUD_ROOT -ne "$work/install" -or $env:HUD_BASE -ne 'https://test.invalid') {throw 'Missing test installation'}
$settings = "$env:HUD_HOME/settings.json"
$guide = "$env:HUD_HOME/guides/4142.guide"
$second = "$env:HUD_HOME/guides/6162.guide"
[IO.File]::WriteAllText($guide,'before')
[IO.File]::WriteAllText("$env:HUD_HOME/guides/4142.note",'before-note')
foreach ($suffix in 'core','star','v1786000000000') {
    [IO.File]::WriteAllText("$env:HUD_HOME/guides/4142.$suffix",'before')
}
[IO.File]::WriteAllText("$env:HUD_HOME/guides/order.json",'[]')
[IO.File]::WriteAllText($settings,'{"diagnostics_max_mb":2,"quality_sharing":{"enabled":true,"epoch":12}}')
[IO.File]::WriteAllText("$env:HUD_HOME/diagnostics.jsonl",'not a backup')
[IO.File]::WriteAllText("$env:HUD_HOME/session/selection.json",'transient')
[IO.File]::WriteAllText("$env:HUD_HOME/guides/unrelated.txt",'user file')
[IO.File]::WriteAllText("$env:HUD_CACHE/pinned",'1')
Invoke-TestSwitch install 'v1.0.1' 'Version pinned'
[IO.File]::Delete("$env:HUD_CACHE/pinned")
Invoke-TestSwitch install 'v1.0.2' 'Version changed'
Invoke-TestSwitch install 'v1.0.1'
$id = [IO.File]::ReadAllText($pointer)
$saved = "$env:HUD_CACHE/backups/$id.zip"
$zip = [IO.Compression.ZipFile]::OpenRead($saved)
try {
    if ($zip.Entries.Count -ne 7 -or $zip.GetEntry('diagnostics.jsonl')) { throw 'Incorrect backup scope' }
    foreach ($suffix in 'guide','core','star','note','v1786000000000') {
        if (!$zip.GetEntry("guides/4142.$suffix")) {throw 'Missing retained guide data'}
    }
    $reader = [IO.StreamReader]::new($zip.GetEntry('settings.json').Open())
    try { if ($reader.ReadToEnd().Contains('quality_sharing')) { throw 'Consent in backup' } }
    finally { $reader.Dispose() }
} finally { $zip.Dispose() }
[IO.File]::WriteAllText($guide,'after')
[IO.File]::WriteAllText($second,'other case')
[IO.File]::WriteAllText($settings,'{"diagnostics_max_mb":5,"quality_sharing":{"enabled":false}}')
[IO.File]::WriteAllText("$env:HUD_HOME/settings.quality-off",'')
$bytes = [IO.File]::ReadAllBytes($saved)
[IO.File]::WriteAllText($saved,'broken')
Invoke-TestSwitch restore 'v1.0.0' 'Invalid backup'
[IO.File]::WriteAllBytes($saved,$bytes)
foreach ($bad in '../session/stop','guides/../../../settings.json','guides/name.note','webview/config','session/status.json','guides/4142.dll','settings.quality-off') {
    if (Test-ProfileName $bad) {throw 'Non-profile file accepted'}
}
$badZip = "$work/other.zip"
$zip = [IO.Compression.ZipFile]::Open($badZip, 'Create')
try {
    $null = $zip.CreateEntry('settings.json')
    $null = $zip.CreateEntry('../session/stop')
} finally { $zip.Dispose() }
try {
    Restore-Profile $env:HUD_HOME $badZip (Get-UpdateDigest -Path $badZip)
    throw 'Accepted a foreign path'
} catch { if ($_ -notmatch 'Invalid backup entry') {throw} }
if ((Test-Path "$env:HUD_HOME/session/stop") -or [IO.File]::ReadAllText($guide) -ne 'after') {throw 'Unexpected change'}

# Lock one of several destinations. Earlier replacements must be undone.
$locked = [IO.File]::Open($guide,'Open','Read','None')
try {
    $rejected=$false
    try { Restore-Profile $env:HUD_HOME $saved (Get-UpdateDigest -Path $saved) }
    catch { $rejected=$true }
} finally { $locked.Dispose() }
if (!$rejected -or (Read-Settings $settings).diagnostics_max_mb -ne 5 -or
    [IO.File]::ReadAllText($second) -ne 'other case') { throw 'Partial profile restore' }
[IO.File]::WriteAllText("$env:HUD_ROOT/WebView2Loader.dll",'changed')
Invoke-TestSwitch rollback 'v1.0.0' 'Previous program changed'
if (@(Get-ChildItem -LiteralPath $store -Directory).Count -ne 1) {throw 'Failed rollback left a duplicate application'}
[IO.File]::WriteAllText("$env:HUD_ROOT/WebView2Loader.dll",'fixture')
Invoke-TestSwitch restore 'v1.0.0'
if (Test-Path $saved) { throw 'Previous snapshot not retired' }
$old = Read-Settings $settings
if ($old.diagnostics_max_mb -ne 2 -or $old.quality_sharing.enabled -ne $false -or
    !(Test-Path "$env:HUD_HOME/settings.quality-off") -or !(Test-Path "$env:HUD_CACHE/pinned") -or
    [IO.File]::ReadAllText($guide) -ne 'before' -or (Test-Path $second) -or
    [IO.File]::ReadAllText("$env:HUD_HOME/guides/unrelated.txt") -ne 'user file') {throw 'Bad data restore'}
Invoke-TestSwitch restore 'v1.0.1'
if ([IO.File]::ReadAllText($guide) -ne 'after' -or [IO.File]::ReadAllText($second) -ne 'other case') {
    throw 'Cannot undo a rollback'
}
[IO.File]::WriteAllText($guide,'most recent')
Invoke-TestSwitch rollback 'v1.0.0'
if ([IO.File]::ReadAllText($guide) -ne 'most recent') {throw 'Program-only rollback changed data'}
if (!(Test-Path "$env:HUD_ROOT/HongHUD-D4.exe") -or (Test-Path "$store/$id/HongHUD-D4.exe")) {
    throw 'Expected clean base and retirement of the oldest managed folder'
}
[IO.File]::Delete("$env:HUD_CACHE/pinned")
[IO.File]::WriteAllText("$package/fail",'')
[IO.File]::Delete("$env:HUD_CURRENT/ready")
Invoke-TestSwitch install 'v1.0.1' 'New version failed to start'
if (!(Test-Path "$env:HUD_CURRENT/ready") -or [IO.File]::ReadAllText($guide) -ne 'most recent') {
    throw 'Failed startup did not restore previous program and profile'
}
Write-Host 'Update, pin, validation, both rollback modes, undo and failed startup passed'
