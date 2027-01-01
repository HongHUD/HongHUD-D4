param(
    [Parameter(Mandatory)][string]$Zip,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$OutputFile,
    [string]$Announcement
)
$ErrorActionPreference = 'Stop'
if ($Version -cnotmatch '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$') { throw 'Expected a stable version tag' }
$rsa = [Security.Cryptography.RSA]::Create()
try {
    $rsa.FromXmlString($env:UPDATE_PRIVATE_KEY)
    if ($rsa.KeySize -lt 3072 -or $rsa.ToXmlString($false) -cne $env:HONGHUD_UPDATE_PUBLIC_KEY.Trim()) {
        throw 'Unexpected update signing key'
    }
    $payload = [ordered]@{schema=1; version=$Version; size=(Get-Item -LiteralPath $Zip).Length; sha256=(Get-FileHash -LiteralPath $Zip).Hash.ToLowerInvariant()}
    if ($Announcement) {
        # Preserve exactly the approved annotation. Base64 bounds JSON escaping
        # even for 16 KiB of quotes or non-ASCII text. No extra release asset.
        $utf8 = [Text.UTF8Encoding]::new($false, $true)
        $notes = [IO.File]::ReadAllText((Resolve-Path -LiteralPath $Announcement).Path, $utf8).Trim() -replace "\r\n?", "`n"
        $bytes = $utf8.GetBytes($notes)
        if (!$bytes.Length -or $bytes.Length -gt 16KB) { throw 'Invalid release announcement size' }
        $payload.announcementBase64 = [Convert]::ToBase64String($bytes)
        $payload.announcementDate = [DateTime]::UtcNow.ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture)
    }
    $body = [Text.Encoding]::UTF8.GetBytes(($payload | ConvertTo-Json -Compress))
    $signature = $rsa.SignData($body,[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.RSASignaturePadding]::Pkcs1)
    $envelope = @{payload=[Convert]::ToBase64String($body); signature=[Convert]::ToBase64String($signature)}
    $json = $envelope | ConvertTo-Json -Compress
    if ([Text.Encoding]::UTF8.GetByteCount($json) -gt 32768) { throw 'Manifest exceeds the Windows updater limit' }
    [IO.File]::WriteAllText($OutputFile, $json)
} finally { $rsa.Dispose() }
