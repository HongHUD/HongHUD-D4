[CmdletBinding()]
param(
    [Parameter(Mandatory, ParameterSetName='Release')][ValidateNotNullOrEmpty()][string]$Stage,
    [Parameter(Mandatory, ParameterSetName='Contribution')][switch]$Contribution
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/../..").Path
$messages = cargo test --locked --manifest-path "$root/src/overlay/Cargo.toml" --bin HongHUD-Overlay --no-run --message-format=json-render-diagnostics
if ($LASTEXITCODE) { throw 'Could not compile overlay tests' }
$artifacts = @($messages | ForEach-Object { $_ | ConvertFrom-Json } |
    Where-Object { $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable })
if ($artifacts.Count -ne 1) { throw 'Expected exactly one overlay test executable' }
$exe = (Get-Item -LiteralPath $artifacts[0].executable).FullName
if ($PSCmdlet.ParameterSetName -eq 'Release') {
    foreach ($file in 'onnxruntime.dll', 'onnxruntime_providers_shared.dll') {
        Copy-Item -LiteralPath "$Stage/bin/$file" -Destination (Split-Path -Parent $exe) -Force
    }
    foreach ($file in 'tiny_det.onnx', 'tiny_rec.onnx', 'tiny_dict.txt') {
        $actual = (Get-FileHash -LiteralPath "$Stage/data/assets/ocr/$file" -Algorithm SHA256).Hash
        if ($actual -cne (Get-FileHash -LiteralPath "$root/data/assets/ocr/$file" -Algorithm SHA256).Hash) {
            throw "Packaged OCR input differs from the tested file: $file"
        }
    }
    node "$PSScriptRoot/check-release.cjs" $exe --packaged
} else {
    node "$PSScriptRoot/check-release.cjs" $exe --contribution
}
if ($LASTEXITCODE) { throw 'Overlay checks failed' }
