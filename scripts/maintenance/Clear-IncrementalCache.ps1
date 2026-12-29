#Requires -Version 7.0
<#
.SYNOPSIS
List inactive rustc incremental directories. Only -Apply removes them.
.DESCRIPTION
Only the four project-owned Cargo targets are considered. Never follow links,
accept a target parameter or remove the target itself. Close all builds first.
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateRange(1,3650)][int]$OlderThanDays = 7,
    [switch]$Apply
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
$cutoff = [datetime]::UtcNow.AddDays(-$OlderThanDays)
$targets = 'src/desktop/target','src/overlay/target','dist/dev-target','dist/live-capture-target'

function Test-CacheDirectory([string]$Path) {
    if (!(Test-Path -LiteralPath $Path -PathType Container)) { return $false }
    $dir = Get-Item -LiteralPath $Path -Force
    return !($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)
}

function Get-IncrementalRoot([string]$Target, [string]$Profile) {
    if (!(Test-CacheDirectory $root)) { return }
    $base = $root
    foreach ($part in $Target.Split('/')) {
        $base = Join-Path $base $part
        if (!(Test-CacheDirectory $base)) { return }
    }
    $tag = Join-Path $base 'CACHEDIR.TAG'
    if (!(Test-Path -LiteralPath $tag -PathType Leaf) -or
        ((Get-Item -LiteralPath $tag -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-Content -LiteralPath $tag -TotalCount 1) -cne 'Signature: 8a477f597d28d172789f06886806bc55') { return }
    $dir = Join-Path $base $Profile
    $parent = Join-Path $dir 'incremental'
    if ((Test-CacheDirectory $dir) -and (Test-CacheDirectory $parent)) { return $parent }
}

function Get-InactiveCache([string]$Parent, [string]$Name) {
    # Accept only rustc's crate/session naming scheme and generated files.
    if ($Name -cnotmatch '^[A-Za-z_][A-Za-z_0-9]*-[a-z0-9]{13}$') { return }
    $path = Join-Path $Parent $Name
    if (!(Test-CacheDirectory $path)) { return }
    $cache = Get-Item -LiteralPath $path -Force
    if ($cache.LastWriteTimeUtc -ge $cutoff -or $cache.Parent.FullName -cne $Parent) { return }
    $size = 0L
    foreach ($session in Get-ChildItem -LiteralPath $path -Force) {
        if ($session.LastWriteTimeUtc -ge $cutoff -or ($session.Attributes -band [IO.FileAttributes]::ReparsePoint)) { return }
        if (!$session.PSIsContainer) {
            if ($session.Name -cnotmatch '^s-[a-z0-9]+-[a-z0-9]+[.]lock$') { return }
            continue
        }
        if ($session.Name -cnotmatch '^s-[a-z0-9]+-[a-z0-9]+-[a-z0-9]+$' -or $session.Name.EndsWith('-working')) { return }
        foreach ($file in Get-ChildItem -LiteralPath $session.FullName -Force) {
            if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                $file.LastWriteTimeUtc -ge $cutoff -or
                $file.Name -cnotmatch '^([a-z0-9]+[.]o|(dep-graph|query-cache|work-products)[.]bin|metadata[.]rmeta)$') { return }
            $size += $file.Length
        }
    }
    if ($size) { [pscustomobject]@{Path = $path; Bytes = $size} }
}

function Test-BuildIdle {
    if (Get-Process -Name cargo,rustc -ErrorAction SilentlyContinue) {
        throw 'A Rust build is active. Finish it before clearing incremental caches.'
    }
}

if ($Apply) { Test-BuildIdle }
foreach ($target in $targets) {
    foreach ($profile in 'debug','release') {
        $parent = Get-IncrementalRoot $target $profile
        if (!$parent) { continue }
        foreach ($crate in Get-ChildItem -LiteralPath $parent -Directory -Force) {
            $row = Get-InactiveCache $parent $crate.Name
            if (!$row) { continue }
            $action = 'Preview'
            if ($Apply -and $PSCmdlet.ShouldProcess($row.Path, 'Remove inactive compiler cache')) {
                Test-BuildIdle
                if ((Get-IncrementalRoot $target $profile) -cne $parent) { throw 'Cache root changed.' }
                $absolute = (Resolve-Path -LiteralPath $row.Path).Path
                if ($absolute -cne $row.Path -or (Split-Path -Parent $absolute) -cne $parent -or
                    !(Get-InactiveCache $parent $crate.Name)) { throw 'Cache path or contents changed.' }
                Remove-Item -LiteralPath $absolute -Force -Recurse
                $action = 'Removed'
            }
            [pscustomobject]@{Action = $action; Bytes = $row.Bytes; Path = [IO.Path]::GetRelativePath($root,$row.Path)}
        }
    }
}
