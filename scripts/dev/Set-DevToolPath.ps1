# Windows resource compiler setup shared by the launcher, tests and isolated
# capture builds. Callers restore Path and WINDRES_PREPROCESSOR in finally.
$ErrorActionPreference = 'Stop'
$tools = Join-Path $env:LOCALAPPDATA 'HongHUD-Dev/tools'
if (Test-Path -LiteralPath $tools -PathType Container) {
    if ($tools -notin ($env:Path -split ';')) { $env:Path = "$tools;$env:Path" }
    if (!$env:WINDRES_PREPROCESSOR -and (Test-Path -LiteralPath "$tools/cpp-passthrough.exe" -PathType Leaf)) {
        $env:WINDRES_PREPROCESSOR = "$tools/cpp-passthrough.exe"
    }
}
