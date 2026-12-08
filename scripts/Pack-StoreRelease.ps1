#Requires -Version 7.4
param([string]$MakeAppx)
$ErrorActionPreference = 'Stop'
$tag = $env:GITHUB_REF_NAME
if ($tag -cnotmatch '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$') {
    throw "Store releases require a stable vMAJOR.MINOR.PATCH tag."
}
$parts = @(([int]$Matches[1] + 1), [int]$Matches[2], [int]$Matches[3], 0)
if (($parts | Measure-Object -Maximum).Maximum -gt 65535) { throw 'MSIX version component exceeds 65535.' }
$version = $parts -join '.'
$temp = [IO.Directory]::CreateTempSubdirectory('HongHUD-StoreRelease-').FullName
try {
    $name = "HongHUD-D4-$tag-test-windows-x64.zip"
    gh release download $tag --repo $env:GITHUB_REPOSITORY --pattern $name --pattern "$name.sha256" --dir $temp
    if ($LASTEXITCODE) { throw 'Cannot download the release payload and checksum.' }
    $zip = Join-Path $temp $name
    $expected = ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -split '\s+')[0]
    if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) { throw 'Release ZIP checksum mismatch.' }
    $stage = Join-Path $temp 'stage'
    [IO.Compression.ZipFile]::ExtractToDirectory($zip, $stage)
    if (!$MakeAppx) {
        $sdk = Get-ChildItem "${env:ProgramFiles(x86)}/Windows Kits/10/bin/*/x64/makeappx.exe" |
            Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
        if (!$sdk) { throw 'Windows SDK x64 MakeAppx was not found.' }
        $MakeAppx = $sdk.FullName
    }
    & "$PSScriptRoot/Build-StoreMsix.ps1" -Stage $stage -Version $version -MakeAppx $MakeAppx `
        -IdentityName $env:STORE_IDENTITY_NAME -Publisher $env:STORE_PUBLISHER `
        -PublisherDisplayName $env:STORE_PUBLISHER_DISPLAY_NAME -DisplayName $env:STORE_DISPLAY_NAME
    "version=$version" >> $env:GITHUB_OUTPUT
} finally {
    if ([IO.Path]::GetDirectoryName($temp) -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        [IO.Path]::GetFileName($temp) -like 'HongHUD-StoreRelease-*') {
        Remove-Item -LiteralPath $temp -Recurse -Force
    }
}
