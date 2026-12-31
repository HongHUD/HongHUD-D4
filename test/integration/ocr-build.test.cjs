'use strict';
const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

const root = path.resolve(__dirname, '../..');
const script = 'scripts/dev/New-OcrGpuBuild.ps1';
const windows = {skip: process.platform !== 'win32'};

function check(t, command) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'HongHUD OCR '));
  t.after(() => fs.rmSync(dir, {recursive: true, force: true}));
  return execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command',
    "$ErrorActionPreference='Stop'\n" + command + '\nexit 0'], {
    cwd: root, windowsHide: true, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'],
    env: {...process.env, OCR_TEST_DIR: dir, OCR_TEST_SCRIPT: path.join(root, script)}
  }).trim();
}

test('OCR checks build both exact feature pairs and reject mismatched Cargo artifacts', windows, t => {
  // Replace only Cargo. No compiler, runtime, model, GPU or desktop launch here.
  const output = check(t, String.raw`
    $root = $env:OCR_TEST_DIR
    foreach ($file in 'scripts/dev/New-OcrGpuBuild.ps1','scripts/build/Get-SourceLayout.ps1',
                       'src/desktop/Cargo.toml','src/overlay/Cargo.toml','src/shared/catalog.json') {
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent "$root/$file"))
        Copy-Item -LiteralPath $file -Destination "$root/$file"
    }
    $calls = [Collections.Generic.List[object]]::new()
    function cargo {
        $global:LASTEXITCODE = 0
        $tests = $args[0] -eq 'test'
        $manifest = $args[$args.IndexOf('--manifest-path') + 1]
        $target = $args[$args.IndexOf('--target-dir') + 1]
        $name = $args[$args.IndexOf('--bin') + 1]
        $flags = $args[$args.IndexOf('--features') + 1]
        $defaults = '--no-default-features' -notin $args
        $expectedRoot = (Resolve-Path -LiteralPath $env:OCR_TEST_DIR).Path
        $expectedTarget = [IO.Path]::GetFullPath("$expectedRoot/dist/ocr-check-target")
        if ('--locked' -notin $args -or $tests -ne ('--no-run' -in $args) -or
            $name -cne 'HongHUD-Overlay' -or [IO.Path]::GetFullPath($target) -ne $expectedTarget) {
            throw "Bad Cargo invocation: $args (expected target $expectedTarget)"
        }
        $calls.Add(@($args[0],$flags,$defaults))
        $features = @('ocr-gpu')
        if ($defaults) { $features += 'default' }
        if ($flags -match 'ocr-compute') { $features += 'ocr-compute' }
        if ($flags -match 'ocr-directml') { $features += 'ocr-directml' }
        $profileName = if ('--release' -in $args) { 'release' } else { 'debug' }
        $folder = "$target/$profileName"
        if ($tests) {
            if ($fault -eq 'unit') { $folder += '/build/honghud-overlay/fedcba9876543210/out' }
            elseif ($fault -eq 'package') { $folder += '/build/other/0123456789abcdef/out' }
            elseif ($profileName -eq 'release') { $folder += '/build/honghud-overlay/0123456789abcdef/out' }
            else { $folder += '/deps' }
        }
        if ($fault -eq 'directory') { $folder = "$root/other" }
        [void][IO.Directory]::CreateDirectory($folder)
        $file = if ($tests) { "$folder/HongHUD_Overlay-0123456789abcdef.exe" } else { "$folder/$name.exe" }
        if ($fault -eq 'runner' -and $tests) { $file = "$folder/another.exe" }
        [IO.File]::WriteAllText($file, 'artifact metadata check')
        if ($fault -eq 'features') { $features = @('ocr-gpu') }
        if ($fault -eq 'manifest') { $manifest = "$root/src/desktop/Cargo.toml" }
        $message = @{reason='compiler-artifact'; target=@{kind=@('bin'); name=$name}; executable=$file
          profile=@{test=$tests}; manifest_path=$manifest; features=$features} | ConvertTo-Json -Depth 4 -Compress
        $message
        if ($fault -eq 'duplicate') { $message }
    }
    $tool = "$root/scripts/dev/New-OcrGpuBuild.ps1"
    $null = & $tool -CompileOnly Compute
    $null = & $tool -CompileOnly DirectML -Release
    $calls | ConvertTo-Json -Compress
    foreach ($fault in 'features','manifest','duplicate','directory','runner','unit','package') {
        try { $null = & $tool -CompileOnly Compute } catch {
            if ($_.Exception.Message -notmatch '^(Expected exactly one Cargo artifact|Unexpected Compute features|Unexpected Cargo executable)') { throw }
            continue
        }
        throw "Accepted $fault"
    }
  `);
  assert.deepEqual(JSON.parse(output), [
    ['build','ocr-compute',true], ['test','ocr-compute,ocr-directml',true],
    ['build','ocr-gpu',false], ['test','ocr-directml',false],
  ]);
});

test('both GPU configurations require every named success even on a clean exit', windows, t => {
  check(t, String.raw`
    $folder = "$env:OCR_TEST_DIR/scripts/dev"
    [void][IO.Directory]::CreateDirectory($folder)
    Copy-Item -LiteralPath scripts/dev/Test-HongHUD.ps1,scripts/dev/Set-DevToolPath.ps1 -Destination $folder
    [IO.File]::WriteAllText("$folder/New-OcrGpuBuild.ps1", 'param($CompileOnly,[switch]$Release) "Invoke-Results"')
    function Invoke-Results {
        $global:LASTEXITCODE = 0
        $names = @($args | Where-Object { $_ -like 'native_ocr::*' } | Sort-Object -Unique)
        if ($names.Count -ne $expectedCount -or '--exact' -notin $args) { throw 'Bad test filters' }
        foreach ($case in $names) {
            if ($omit -and $case -eq $names[0]) { continue }
            "test $case ... ok"
        }
    }
    foreach ($scope in 'OcrCompute','OcrDirectML') {
        $expectedCount = if ($scope -eq 'OcrCompute') { 8 } else { 3 }
        $omit = $false
        & "$folder/Test-HongHUD.ps1" -Scope $scope
        $omit = $true
        try { & "$folder/Test-HongHUD.ps1" -Scope $scope } catch {
            if ($_.Exception.Message -notlike 'Missing * OCR result:*') { throw }
            continue
        }
        throw 'Missing test went unnoticed'
    }
  `);
});

test('OCR snapshot refuses replaced executables, changed weights and foreign runtimes', windows, t => {
  check(t, String.raw`
    $stage = $env:OCR_TEST_DIR
    $ast = [Management.Automation.Language.Parser]::ParseFile($env:OCR_TEST_SCRIPT, [ref]$null, [ref]$null)
    foreach ($node in $ast.FindAll({param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and
        $n.Name -in 'Assert-FileHash','Assert-OcrSnapshot'}, $false)) { . ([scriptblock]::Create($node.Extent.Text)) }
    $expected = @{}
    foreach ($relative in 'HongHUD-D4.exe','bin/HongHUD-Overlay.exe','bin/onnxruntime.dll','data/assets/ocr/tiny_rec_gpu.bin') {
        $file = "$stage/$relative"
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $file))
        [IO.File]::WriteAllText($file, $relative)
        $expected[$relative] = (Get-FileHash -LiteralPath $file).Hash
    }
    Assert-OcrSnapshot $stage $expected
    foreach ($relative in @($expected.Keys) + 'bin/DirectML.dll' + 'data/assets/ocr/tiny_det_gpu.onnx') {
        $file = "$stage/$relative"
        [IO.File]::WriteAllText($file, 'replaced')
        try { Assert-OcrSnapshot $stage $expected } catch {
            if ($_.Exception.Message -notmatch '^Unexpected (SHA-256|OCR snapshot file)') { throw }
            if ($expected.ContainsKey($relative)) { [IO.File]::WriteAllText($file, $relative) }
            else { Remove-Item -LiteralPath $file }
            continue
        }
        throw "Accepted $relative"
    }
  `);
});

test('release ZIP checks reject both kinds of candidate payloads', windows, t => {
  check(t, String.raw`
    foreach ($name in 'bin/DirectML.dll','data/assets/ocr/tiny_det_gpu.onnx','data/assets/ocr/tiny_rec_gpu.bin') {
        $archive = Join-Path $env:OCR_TEST_DIR ((Split-Path -Leaf $name) + '.zip')
        $zip = [IO.Compression.ZipFile]::Open($archive, 'Create')
        try {
            $stream = $zip.CreateEntry($name).Open()
            try { $stream.WriteByte(1) } finally { $stream.Dispose() }
        } finally { $zip.Dispose() }
        try { & ./scripts/release/Test-ReleasePayload.ps1 -Package $archive } catch {
            if ($_.Exception.Message -cne "Unexpected or empty release file: $name") { throw }
            continue
        }
        throw "Unexpected release file allowed: $name"
    }
  `);
});
