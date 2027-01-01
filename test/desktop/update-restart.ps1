# Exercise the production restart handshake with a disposable Windows app.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../../src/desktop/src/update.ps1"
$work = Join-Path ([IO.Path]::GetTempPath()) ("hud-restart-" + [guid]::NewGuid().ToString('N'))
$null = [IO.Directory]::CreateDirectory($work)
$package = Join-Path $work 'package'
$null = [IO.Directory]::CreateDirectory("$package/bin")
$env:HUD_ROOT = "$work/install"
$env:HUD_CURRENT = $env:HUD_ROOT
$env:HUD_HOME = "$work/profile"
$env:HUD_CACHE = "$work/profile/updates"
$null = [IO.Directory]::CreateDirectory("$env:HUD_HOME/guides")
$null = [IO.Directory]::CreateDirectory("$env:HUD_HOME/session")
$env:HUD_BASE = 'https://test.invalid'
$env:HUD_VERSION = 'v1.0.0'
$env:HUD_MODE = 'install'
$null = [IO.Directory]::CreateDirectory($env:HUD_ROOT)
$null = [IO.Directory]::CreateDirectory($env:HUD_CACHE)
try {
    Add-Type -OutputAssembly "$package/HongHUD-D4.exe" -OutputType WindowsApplication -TypeDefinition @'
using System.IO;
class App {
    static void Main() {
        if (File.Exists("fail")) return;
        File.WriteAllText("ready","");
        System.Threading.Thread.Sleep(700);
    }
}
'@
    Copy-Item "$package/HongHUD-D4.exe" "$env:HUD_ROOT/HongHUD-D4.exe"
    $null = [IO.Directory]::CreateDirectory("$env:HUD_ROOT/bin")
    foreach ($rel in 'bin/HongHUD-Overlay.exe','WebView2Loader.dll') { [IO.File]::WriteAllText("$env:HUD_ROOT/$rel",'fixture') }
    foreach ($rel in 'bin/HongHUD-Overlay.exe','WebView2Loader.dll') { [IO.File]::WriteAllText("$package/$rel",'fixture') }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    function Manifest { @{version='v1.0.1';size=1;sha256='fixture'} }
    function Download($url,$file) { [IO.Compression.ZipFile]::CreateFromDirectory($package,$file) }
    function Report($state,$id) {
        if ($state -eq 'restart') {
            [IO.File]::WriteAllText("$env:HUD_ROOT/.honghud-updates/$id/approved",'')
            $testParent.Kill()
        }
    }
    $store = "$env:HUD_ROOT/.honghud-updates"
    $pointer = "$store/active"
    function Invoke-TestSwitch($mode,$version,$failure=$null) {
        $env:HUD_MODE = $mode
        $env:HUD_EXPECTED = $version
        $testParent = Start-Process powershell.exe -ArgumentList '-NoProfile -Command Start-Sleep -Seconds 60' -WindowStyle Hidden -PassThru
        $env:HUD_PARENT = $testParent.Id
        try {
            $active = if (Test-Path $pointer) { [IO.File]::ReadAllText($pointer) }
            if ($failure) {
                try { Run; throw 'Expected switch failure' } catch { if ($_ -notmatch $failure) {throw} }
                $now = if (Test-Path $pointer) { [IO.File]::ReadAllText($pointer) }
                if ($now -ne $active) { throw 'Failure changed the active version' }
            } else {
                Run
                $next = [IO.File]::ReadAllText($pointer)
                if ($next -eq $active -or !(Test-Path "$env:HUD_ROOT/.honghud-updates/$next/ready")) {throw 'No new active version'}
                $env:HUD_CURRENT = [IO.Path]::GetFullPath("$store/$next")
                $env:HUD_VERSION = $version
            }
        } finally { if (!$testParent.HasExited) {$testParent.Kill()} }
        Start-Sleep -Milliseconds 900
    }
    . "$PSScriptRoot/update-recovery.ps1"
} finally {
    Start-Sleep -Milliseconds 800
    $expected = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    if ([IO.Path]::GetDirectoryName($work) -eq $expected -and [IO.Path]::GetFileName($work) -match '^hud-restart-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
