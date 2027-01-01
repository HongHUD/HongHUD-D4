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
        var trial = System.Environment.GetEnvironmentVariable("HONGHUD_TRIAL_ID");
        var work = System.Environment.GetEnvironmentVariable("HUD_TEST_INSTALLATION");
        if (trial != null && System.Environment.GetEnvironmentVariable("HUD_TEST_CRASH") == "1") {
            var root = Path.GetFullPath(work);
            var here = Path.GetFullPath(Directory.GetCurrentDirectory());
            if (!Path.GetFileName(root).StartsWith("hud-restart-") ||
                Path.GetDirectoryName(root) != Path.GetFullPath(Path.GetTempPath()).TrimEnd('\\') ||
                here != Path.Combine(root,"install",".honghud-updates",trial)) return;
            var guides = Path.Combine(root,"profile","guides");
            File.WriteAllText(Path.Combine(guides,"4142.guide"), "partial migration");
            var other = Path.Combine(guides,"6162.guide");
            if (File.Exists(other)) File.Move(other, Path.Combine(root,trial+".old"));
            File.WriteAllText(Path.Combine(guides,"4344.note"), "temporary");
            File.Move("approved", Path.Combine(root,trial+".approved"));
            File.WriteAllText(Path.Combine(root,"crashed"),trial);
            return;
        }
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
    $env:HUD_TEST_INSTALLATION = $work
    $env:HUD_TEST_CRASH = $null
    $payload = "$work/package.zip"
    [IO.Compression.ZipFile]::CreateFromDirectory($package,$payload)
    function Manifest {
        @{version='v1.0.1';size=(Get-Item -LiteralPath $payload).Length;sha256=(Get-UpdateDigest -Path $payload).ToLowerInvariant()}
    }
    function Download($url,$file) {
        [IO.File]::Copy($payload,$file,$true)
        if ($alterPackage) { [IO.File]::AppendAllText($file,'unexpected change') }
    }
    function Report($state,$id) {
        if ($state -eq 'restart') {
            if ($cancelUpdate) {
                [IO.File]::WriteAllText("$env:HUD_ROOT/.honghud-updates/$id/cancelled",'')
                return
            }
            [IO.File]::WriteAllText("$env:HUD_ROOT/.honghud-updates/$id/approved",'')
            $testParent.Kill()
        }
    }
    $store = "$env:HUD_ROOT/.honghud-updates"
    $pointer = "$store/active"
    function Invoke-TestSwitch($mode,$version,$failure=$null) {
        $env:HUD_STAGE_ID = [guid]::NewGuid().ToString('N')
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
    . "$PSScriptRoot/Test-InterruptedUpdate.ps1"
} finally {
    Start-Sleep -Milliseconds 800
    $expected = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    if ([IO.Path]::GetDirectoryName($work) -eq $expected -and [IO.Path]::GetFileName($work) -match '^hud-restart-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
