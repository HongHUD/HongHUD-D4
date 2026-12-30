#Requires -Version 7.0
<#
.SYNOPSIS
Run the same contribution checks as the Windows CI job.
.DESCRIPTION
Use -Scope Panel, Node, Desktop or Overlay for one part. The default runs all
four. First use installs the locked TypeScript checker in its own directory.
The overlay test inventory is reviewed per case, never run by module prefix.
Use -Scope OcrCompute or OcrDirectML for the separate GPU compile checks.
#>
[CmdletBinding()]
param(
    [ValidateSet('All','Panel','Node','Desktop','Overlay','OcrCompute','OcrDirectML')][string]$Scope = 'All',
    [switch]$Release
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
$oldPath = $env:Path
$oldCpp = $env:WINDRES_PREPROCESSOR
$profileArgs = @()
if ($Release) { $profileArgs += '--release' }
Push-Location -LiteralPath $root
try {
    if ($Scope -in 'All','Panel','Node','Overlay') {
        $major = node -p 'process.versions.node.split(".")[0]'
        if ($LASTEXITCODE -or [int]$major -lt 22) { throw 'Install Node.js 22 or newer.' }
    }
    if ($Scope -in 'All','Panel') {
        Write-Host '== Panel types and assets =='
        $prefix = Join-Path $PSScriptRoot 'panel-types'
        $tsc = Join-Path $prefix 'node_modules/typescript/package.json'
        $version = (Get-Content -LiteralPath "$prefix/package.json" -Raw | ConvertFrom-Json).devDependencies.typescript
        if ($env:CI -or !(Test-Path -LiteralPath $tsc) -or (Get-Content -LiteralPath $tsc -Raw | ConvertFrom-Json).version -cne $version) {
            npm ci --prefix $prefix --include=dev --ignore-scripts --no-audit --no-fund
            if ($LASTEXITCODE) { throw 'Could not install the locked panel type checker.' }
        }
        npm --prefix $prefix run check
        if ($LASTEXITCODE) { throw 'Panel type check failed.' }
        node scripts/assets/panel-assets.mjs --check
        if ($LASTEXITCODE) { throw 'Panel resources failed validation.' }
    }
    if ($Scope -in 'All','Node') {
        $tests = @(Get-ChildItem -LiteralPath test -Recurse -File -Filter '*.test.cjs' | Sort-Object FullName)
        if (!$tests.Count) { throw 'No Node.js tests found.' }
        Write-Host "== Node tests ($($tests.Count) files) =="
        node --test $tests.FullName
        if ($LASTEXITCODE) { throw 'Node tests failed.' }
    }
    if ($Scope -in 'OcrCompute','OcrDirectML') {
        & "$PSScriptRoot/Set-DevToolPath.ps1"
        $backend = if ($Scope -eq 'OcrCompute') { 'Compute' } else { 'DirectML' }
        Write-Host "== $backend OCR overlay and preflight builds =="
        $runner = & "$PSScriptRoot/New-OcrGpuBuild.ps1" -CompileOnly $backend -Release:$Release
        # No hardware or model inputs. Require each name to actually run.
        $cases = @(
            'native_ocr::gpu::recovery::tests::only_known_device_and_temporary_resource_errors_retry'
            'native_ocr::gpu::recovery::tests::retries_are_bounded_until_gpu_success_or_explicit_release'
            'native_ocr::gpu::tests::retired_loader_cannot_override_a_later_request'
        )
        if ($backend -eq 'Compute') {
            $cases += @(
                'native_ocr::gpu::tests::only_validated_readbacks_complete_submitted_batches'
                'native_ocr::compute::detector::tests::bounds_are_model_capacity_not_client_admission'
                'native_ocr::compute::detector::tests::all_supported_shapes_fit_the_workspace'
                'native_ocr::compute::recognizer::tests::all_batch_shapes_use_bounded_disjoint_feature_ranges'
                'native_ocr::compute::recognizer::tests::unsupported_shapes_do_not_enqueue_partial_recognition'
            )
        }
        $log = & $runner --exact --test-threads=1 --color never --format pretty @cases
        $log | Out-Host
        if ($LASTEXITCODE) { throw "$backend OCR checks failed." }
        foreach ($case in $cases) {
            if ($log -cnotcontains "test $case ... ok") { throw "Missing $backend OCR result: $case" }
        }
    }
    if ($Scope -in 'All','Desktop','Overlay') {
        & "$PSScriptRoot/Set-DevToolPath.ps1"
        $layout = & "$root/scripts/build/Get-SourceLayout.ps1" -Root $root
    }
    if ($Scope -in 'All','Desktop') {
        Write-Host '== Desktop build and tests =='
        cargo build --locked @profileArgs --manifest-path "$($layout.Desktop)/Cargo.toml"
        if ($LASTEXITCODE) { throw 'Desktop build failed.' }
        cargo test --locked @profileArgs --manifest-path "$($layout.Desktop)/Cargo.toml"
        if ($LASTEXITCODE) { throw 'Desktop tests failed.' }
    }
    if ($Scope -in 'All','Overlay') {
        Write-Host '== Capture hooks and reviewed overlay tests =='
        git apply --check test/overlay/live-capture/hooks.patch
        if ($LASTEXITCODE) { throw 'Capture hooks no longer match the production sources.' }
        cargo build --locked @profileArgs --manifest-path "$($layout.Overlay)/Cargo.toml"
        if ($LASTEXITCODE) { throw 'Overlay build failed.' }
        cargo check --locked @profileArgs --tests --manifest-path "$($layout.Overlay)/Cargo.toml"
        if ($LASTEXITCODE) { throw 'Overlay test targets failed to compile.' }
        & "$root/test/overlay/Test-ReleaseChecks.ps1" -Contribution -Release:$Release
    }
    if ($Scope -eq 'All') {
        Write-Host '== Release payload rejection checks =='
        & "$root/test/integration/Test-ReleasePayload.ps1"
    }
} finally {
    Pop-Location
    $env:Path = $oldPath
    $env:WINDRES_PREPROCESSOR = $oldCpp
}
