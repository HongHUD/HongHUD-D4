#Requires -Version 7.4
[CmdletBinding(DefaultParameterSetName='Store')]
param(
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory, ParameterSetName='Preview')][switch]$Preview,
    [Parameter(Mandatory, ParameterSetName='Store')][string]$IdentityName,
    [Parameter(Mandatory, ParameterSetName='Store')][string]$Publisher,
    [Parameter(Mandatory, ParameterSetName='Store')][string]$PublisherDisplayName,
    [Parameter(Mandatory, ParameterSetName='Store')][string]$DisplayName,
    [ValidatePattern('^[1-9]\d*\.\d+\.\d+\.0$')][string]$Version = '1.0.0.0',
    [string]$MakeAppx = 'makeappx.exe',
    [string]$OutputDirectory = "$PSScriptRoot/../../dist/store"
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/../..").Path
$stagePath = (Resolve-Path -LiteralPath $Stage).Path
$packer = (Get-Command $MakeAppx -CommandType Application).Source
foreach ($item in 'HongHUD-D4.exe','bin/HongHUD-Overlay.exe','WebView2Loader.dll','bin/onnxruntime.dll','data/assets/ocr','licenses','LICENSE','NOTICE.md') {
    if (!(Test-Path -LiteralPath (Join-Path $stagePath $item))) { throw "Missing staged payload: $item" }
}
$out = [IO.Directory]::CreateDirectory([IO.Path]::GetFullPath($OutputDirectory)).FullName
$temp = [IO.Directory]::CreateTempSubdirectory('HongHUD-MSIX-').FullName
try {
    $manifest = [xml](Get-Content "$root/packaging/store/AppxManifest.xml" -Raw -Encoding utf8)
    if ($PSCmdlet.ParameterSetName -eq 'Store') {
        $manifest.Package.Identity.SetAttribute('Name', $IdentityName)
        $manifest.Package.Identity.SetAttribute('Publisher', $Publisher)
        $manifest.Package.Properties.PublisherDisplayName = $PublisherDisplayName
        $manifest.Package.Properties.DisplayName = $DisplayName
        $manifest.Package.Applications.Application.VisualElements.SetAttribute('DisplayName', $DisplayName)
    }
    $manifest.Package.Identity.SetAttribute('Version', $Version)
    $manifest.Save("$temp/AppxManifest.xml")

    Add-Type -AssemblyName System.Drawing
    $icon = [Drawing.Image]::FromFile("$root/brand/variants-3d-open/app-black.png")
    try {
        foreach ($logo in @{StoreLogo=50; Square44=44; Square150=150}.GetEnumerator()) {
            $bitmap = [Drawing.Bitmap]::new($logo.Value,$logo.Value)
            try {
                $graphics = [Drawing.Graphics]::FromImage($bitmap)
                try {
                    $graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                    $graphics.DrawImage($icon, 0, 0, $bitmap.Width, $bitmap.Height)
                } finally { $graphics.Dispose() }
                $bitmap.Save("$temp/$($logo.Key).png", [Drawing.Imaging.ImageFormat]::Png)
            } finally { $bitmap.Dispose() }
        }
    } finally { $icon.Dispose() }

    # Use one mapping for MakeAppx and for byte verification of its output.
    $sources = [Collections.Specialized.OrderedDictionary]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($file in Get-ChildItem -LiteralPath $stagePath -File -Recurse) {
        $relative = [IO.Path]::GetRelativePath($stagePath, $file.FullName).Replace('\','/')
        if ($relative -in 'Start-HongHUD.bat','Start-HongHUD-D4.bat','NOTICE.md') { continue }
        $sources.Add($relative, $file.FullName)
    }
    $sources.Add('NOTICE.md', (Join-Path $root 'NOTICE.md'))
    $sources.Add('AppxManifest.xml', (Join-Path $temp 'AppxManifest.xml'))
    foreach ($logoName in 'StoreLogo','Square44','Square150') {
        $sources.Add("StoreAssets/$logoName.png", (Join-Path $temp "$logoName.png"))
    }
    $mapping = @(
        '[Files]'
        foreach ($part in $sources.GetEnumerator()) {
            '"{0}" "{1}"' -f $part.Value, $part.Key.Replace('/','\')
        }
    )
    $mapping | Set-Content -LiteralPath "$temp/mapping.txt" -Encoding utf8BOM
    $suffix = if ($Preview) { '-preview' } else { '' }
    $destination = Join-Path $out "HongHUD-D4-$Version-x64$suffix.msix"
    & $packer pack /f "$temp/mapping.txt" /p "$temp/product.msix" /o
    if ($LASTEXITCODE) { throw "MakeAppx failed with exit code $LASTEXITCODE." }
    & "$PSScriptRoot/Test-HellwyrmPayload.ps1" -Stage $stagePath -Package "$temp/product.msix"
    & "$PSScriptRoot/../release/Test-ReleasePayload.ps1" -Package "$temp/product.msix" -Msix -MsixSources $sources
    Move-Item -LiteralPath "$temp/product.msix" -Destination $destination -Force
    Write-Output $destination
} finally {
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    if ([IO.Path]::GetDirectoryName($temp) -eq $tempRoot -and [IO.Path]::GetFileName($temp) -like 'HongHUD-MSIX-*') {
        Remove-Item -LiteralPath $temp -Recurse -Force
    }
}
