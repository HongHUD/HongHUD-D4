# Build only. No access to the game, live desktop session or user selection.
[CmdletBinding()]
param([string]$RuntimeBin)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../../..").Path
$layout = & "$root/scripts/build/Get-SourceLayout.ps1" -Root $root
if ($layout.Overlay -ne 'src/overlay') { throw 'The probe requires the current src/overlay layout.' }
if (!$RuntimeBin) { $RuntimeBin = "$root/dist/dev/run/bin" }
$relative = '.local/live-capture/' + [guid]::NewGuid().ToString('N')
$work = "$root/$relative"
$target = "$root/dist/live-capture-target"
$oldPath = $env:Path
$oldCpp = $env:WINDRES_PREPROCESSOR
Push-Location -LiteralPath $root
try {
    foreach ($dir in 'bin','logs','session') {
        [void](New-Item -ItemType Directory -Path "$work/$dir")
    }
    foreach ($dll in 'onnxruntime','onnxruntime_providers_shared','msvcp140','msvcp140_1','vcruntime140','vcruntime140_1') {
        Copy-Item -LiteralPath "$RuntimeBin/$dll.dll" -Destination "$work/bin"
    }
    # Use working-tree contents, including new Rust modules. Do not copy Cargo caches.
    $files = git -c core.quotePath=false ls-files --cached --others --exclude-standard -- src/overlay src/shared src/build-support
    if ($LASTEXITCODE) { throw 'Cannot enumerate source files.' }
    $assets = git -c core.quotePath=false ls-files --cached -- brand data
    if ($LASTEXITCODE) { throw 'Cannot enumerate assets.' }
    foreach ($file in ($files + $assets)) {
        if (!(Test-Path -LiteralPath $file -PathType Leaf)) { continue }
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName("$work/$file"))
        Copy-Item -LiteralPath $file -Destination "$work/$file"
    }
    git apply --directory=$relative "$PSScriptRoot/hooks.patch"
    if ($LASTEXITCODE) { throw 'Review the capture hooks against this checkout before continuing.' }
    Copy-Item -LiteralPath "$PSScriptRoot/live_capture.rs" -Destination "$work/src/overlay/src"
    $tools = Join-Path $env:LOCALAPPDATA 'HongHUD-Dev/tools'
    if (Test-Path -LiteralPath $tools) {
        $env:Path = "$tools;$env:Path"
        if (!$oldCpp -and (Test-Path -LiteralPath "$tools/cpp-passthrough.exe")) {
            $env:WINDRES_PREPROCESSOR = "$tools/cpp-passthrough.exe"
        }
    }
    cargo build --release --locked --manifest-path "$work/src/overlay/Cargo.toml" --target-dir $target --config 'profile.release.lto=false' --config 'profile.release.codegen-units=16' | Out-Host
    if ($LASTEXITCODE) { throw 'Capture overlay build failed.' }
    Copy-Item -LiteralPath "$target/release/HongHUD-Overlay.exe" -Destination "$work/bin"
    $work
} finally {
    $env:Path = $oldPath
    $env:WINDRES_PREPROCESSOR = $oldCpp
    Pop-Location
}
